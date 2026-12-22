//! Bodies (DIL's dil_net_body.cpp): multipart/form-data, with file parts read as they are
//! sent, and the content type a file name suggests.

use crate::{body_source, BodyOpen, BodySource, Request, BODY_FAILED};
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

fn make_boundary() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("----dil{:08x}{n:08x}", (&COUNTER as *const AtomicU32 as usize as u32) ^ 0x5bd1_e995)
}

fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        if c == '\r' || c == '\n' {
            continue;
        }
        out.push(c);
    }
    out
}

/// What a file most likely is, from its name ("application/octet-stream" otherwise).
pub fn content_type_for_path(path: &str) -> String {
    let Some(dot) = path.rfind('.') else { return "application/octet-stream".to_string() };
    match path[dot + 1..].to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
    .to_string()
}

fn size_of(path: &str) -> i64 {
    std::fs::metadata(path).map_or(-1, |m| m.len() as i64)
}

#[derive(Clone)]
struct Part {
    name: String,
    filename: String,
    content_type: String,
    data: Vec<u8>,
    path: String,
    is_file: bool,
}

enum Segment {
    Bytes(Vec<u8>),
    File { path: String, length: i64 },
}

struct Cursor {
    segments: Arc<Vec<Segment>>,
    at: usize,
    offset: usize,
    file: Option<File>,
    read: i64,
}

impl Cursor {
    fn pull(&mut self, buf: &mut [u8]) -> usize {
        while self.at < self.segments.len() {
            match &self.segments[self.at] {
                Segment::Bytes(b) => {
                    let left = b.len() - self.offset;
                    if left == 0 {
                        self.at += 1;
                        self.offset = 0;
                        continue;
                    }
                    let n = left.min(buf.len());
                    buf[..n].copy_from_slice(&b[self.offset..self.offset + n]);
                    self.offset += n;
                    return n;
                }
                Segment::File { path, length } => {
                    if self.file.is_none() {
                        match File::open(path) {
                            Ok(f) => self.file = Some(f),
                            Err(_) => return BODY_FAILED,
                        }
                        self.read = 0;
                    }
                    let r = self.file.as_mut().map(|f| f.read(buf));
                    match r {
                        Some(Ok(0)) => {
                            self.file = None;
                            if *length >= 0 && self.read != *length {
                                return BODY_FAILED; // shorter than promised: it changed
                            }
                            self.at += 1;
                        }
                        Some(Ok(n)) => {
                            self.read += n as i64;
                            if *length >= 0 && self.read > *length {
                                return BODY_FAILED;
                            }
                            return n;
                        }
                        _ => {
                            self.file = None;
                            return BODY_FAILED;
                        }
                    }
                }
            }
        }
        0
    }
}

/// multipart/form-data: fields and files in one body; a file part is read as it is sent.
#[derive(Clone)]
pub struct Multipart {
    boundary: String,
    parts: Vec<Part>,
}

impl Default for Multipart {
    fn default() -> Self {
        Multipart::new()
    }
}

impl Multipart {
    pub fn new() -> Multipart {
        Multipart { boundary: make_boundary(), parts: Vec::new() }
    }

    pub fn with_boundary(boundary: &str) -> Multipart {
        Multipart { boundary: if boundary.is_empty() { make_boundary() } else { boundary.to_string() }, parts: Vec::new() }
    }

    pub fn field(mut self, name: &str, value: &str) -> Multipart {
        self.parts.push(Part { name: name.to_string(), filename: String::new(), content_type: String::new(), data: value.as_bytes().to_vec(), path: String::new(), is_file: false });
        self
    }

    /// Bytes in hand, as a file part.
    pub fn bytes(mut self, name: &str, filename: &str, data: Vec<u8>, content_type: &str) -> Multipart {
        self.parts.push(Part { name: name.to_string(), filename: filename.to_string(), content_type: content_type.to_string(), data, path: String::new(), is_file: false });
        self
    }

    /// A file on disk, read while the request is sent. An empty content type is guessed.
    pub fn file(mut self, name: &str, path: &str, content_type: &str) -> Multipart {
        let filename = path.rfind(['/', '\\']).map_or(path, |c| &path[c + 1..]).to_string();
        let ct = if content_type.is_empty() { content_type_for_path(path) } else { content_type.to_string() };
        self.parts.push(Part { name: name.to_string(), filename, content_type: ct, data: Vec::new(), path: path.to_string(), is_file: true });
        self
    }

    pub fn boundary(&self) -> &str {
        &self.boundary
    }

    pub fn content_type(&self) -> String {
        format!("multipart/form-data; boundary={}", self.boundary)
    }

    fn header_for(&self, p: &Part) -> String {
        let mut out = format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"", self.boundary, quoted(&p.name));
        if !p.filename.is_empty() {
            out.push_str(&format!("; filename=\"{}\"", quoted(&p.filename)));
        }
        out.push_str("\r\n");
        if !p.content_type.is_empty() {
            out.push_str(&format!("Content-Type: {}\r\n", p.content_type));
        }
        out.push_str("\r\n");
        out
    }

    /// The exact length of the body, or -1 if a file could not be measured.
    pub fn length(&self) -> i64 {
        let mut total = 0i64;
        for p in &self.parts {
            total += self.header_for(p).len() as i64;
            if p.is_file {
                let n = size_of(&p.path);
                if n < 0 {
                    return -1;
                }
                total += n;
            } else {
                total += p.data.len() as i64;
            }
            total += 2;
        }
        total + self.boundary.len() as i64 + 6
    }

    /// Sets the request's Content-Type, its body source and its length.
    pub fn apply(&self, r: &mut Request) {
        let mut segments = Vec::new();
        for p in &self.parts {
            segments.push(Segment::Bytes(self.header_for(p).into_bytes()));
            segments.push(if p.is_file { Segment::File { path: p.path.clone(), length: size_of(&p.path) } } else { Segment::Bytes(p.data.clone()) });
            segments.push(Segment::Bytes(b"\r\n".to_vec()));
        }
        segments.push(Segment::Bytes(format!("--{}--\r\n", self.boundary).into_bytes()));
        r.headers.set("Content-Type", &self.content_type());
        r.body.clear();
        r.upload_from.clear();
        r.body_length = self.length();
        let held = Arc::new(segments);
        let open: BodyOpen = Arc::new(move || -> Option<BodySource> {
            let mut c = Cursor { segments: held.clone(), at: 0, offset: 0, file: None, read: 0 };
            Some(body_source(move |buf| c.pull(buf)))
        });
        r.body_source = open();
        r.body_open = Some(open);
    }
}
