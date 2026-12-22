//! Opens an EPUB (any ZIP), reads every member with rdil-zip and prints what it found, one
//! line per member, in the central directory's order (DIL's epub_dump.cpp):
//!
//!     Z <TAB> name <TAB> size <TAB> crc32-of-the-bytes-read-in-hex
//!     X <TAB> name <TAB> crc32-of-the-canonical-event-stream-in-hex <TAB> ok|error message
//!
//! The X lines are for the members that are XML (or claim to be): the elements, attributes
//! and text rdil-xml's Reader delivers, in the canonical form epub_oracle.py writes from
//! Python's expat.
//!
//!     rdil-epub-dump <file.epub>

use rdil_xml::{Reader, Token};
use rdil_zip::{Archive, crc32};
use std::io::Write;
use std::time::Instant;

fn put_escaped(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

fn looks_xml(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".opf", ".ncx", ".xml", ".xhtml", ".html", ".htm", ".svg", ".smil"].iter().any(|s| l.ends_with(s))
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: rdil-epub-dump <file.epub>");
        std::process::exit(2);
    };
    let t0 = Instant::now();
    let mut z = Archive::new();
    let out = std::io::stdout();
    let mut out = out.lock();
    if !z.open(&path) {
        let _ = writeln!(out, "OPENERR\t{}", z.error());
        std::process::exit(1);
    }
    let mut data = Vec::new();
    let mut total = 0u64;
    let mut xml_ms = 0.0f64;
    for i in 0..z.count() {
        let e = z.entries()[i].clone();
        if e.is_dir {
            continue;
        }
        if !z.read(i, &mut data, 1 << 30) {
            let _ = writeln!(out, "Z\t{}\tERR\t{}", e.name, z.error());
            continue;
        }
        total += data.len() as u64;
        let _ = writeln!(out, "Z\t{}\t{}\t{:08x}", e.name, data.len(), crc32(&data, 0));
        if !looks_xml(&e.name) {
            continue;
        }
        let x0 = Instant::now();
        let (mut canon, mut text) = (String::new(), String::new());
        let flush = |canon: &mut String, text: &mut String| {
            if !text.is_empty() {
                canon.push('T');
                put_escaped(canon, text);
                canon.push('\n');
                text.clear();
            }
        };
        let mut x = Reader::new(&data);
        while !x.at_end() {
            match x.read_next() {
                Token::StartElement => {
                    flush(&mut canon, &mut text);
                    canon.push('S');
                    canon += x.qualified_name();
                    for a in x.attributes() {
                        canon.push(' ');
                        canon += &a.qualified_name;
                        canon.push('=');
                        put_escaped(&mut canon, &a.value);
                    }
                    canon.push('\n');
                }
                Token::EndElement => {
                    flush(&mut canon, &mut text);
                    canon.push('E');
                    canon += x.qualified_name();
                    canon.push('\n');
                }
                Token::Characters => text += x.text(),
                _ => {}
            }
        }
        flush(&mut canon, &mut text);
        xml_ms += x0.elapsed().as_secs_f64() * 1000.0;
        if x.has_error() {
            let er = x.error();
            let _ = writeln!(out, "X\t{}\t-\terror {} ({}:{})", e.name, er.message, er.line, er.column);
        } else {
            let _ = writeln!(out, "X\t{}\t{:08x}\tok", e.name, crc32(canon.as_bytes(), 0));
        }
    }
    eprintln!("{path}: {} members, {:.1} MB read in {:.0} ms (xml parsing {xml_ms:.0} ms)", z.count(), total as f64 / 1048576.0, t0.elapsed().as_secs_f64() * 1000.0);
}
