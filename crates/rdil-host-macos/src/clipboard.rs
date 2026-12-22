//! The system clipboard (DIL's dil_clipboard_apple.mm, the Mac half): NSPasteboard by UTI,
//! with the MIME types the runtime speaks in turned into UTIs and back.

use rdil_sys::macos::appkit::{PB_FILE_URL, PB_HTML, PB_PNG, PB_STRING, PB_TIFF};
use rdil_sys::macos::pasteboard as pb;
use rdil_ui::screen::{ClipImage, ClipboardHost};

/// A MIME type's UTI (None: the system knows no such type).
pub fn uti_of(mime: &str) -> Option<String> {
    Some(match mime {
        "text/plain" | "text/plain;charset=utf-8" => PB_STRING.to_string(),
        "text/html" => PB_HTML.to_string(),
        "image/png" => PB_PNG.to_string(),
        "text/uri-list" => PB_FILE_URL.to_string(),
        _ => return pb::uti_for_mime(mime),
    })
}

/// A UTI's MIME type, or the UTI itself when it has none.
pub fn mime_of(uti: &str) -> String {
    match uti {
        PB_STRING => "text/plain".to_string(),
        PB_HTML => "text/html".to_string(),
        PB_PNG => "image/png".to_string(),
        PB_FILE_URL => "text/uri-list".to_string(),
        _ => pb::mime_for_uti(uti).unwrap_or_else(|| uti.to_string()),
    }
}

/// What an Automatic drag of ours offers, by UTI.
pub fn drag_items(out: &rdil_ui::drop::DragOut) -> Vec<(String, Vec<u8>)> {
    out.data.iter().filter_map(|(mime, body)| uti_of(mime).filter(|u| u != PB_FILE_URL).map(|u| (u, body.as_bytes().to_vec()))).collect()
}

/// The tree's drag-out host: the drag goes to AppKit.
pub(crate) fn drag_out(_tree: &mut rdil_ui::item::Tree, out: &rdil_ui::drop::DragOut) -> bool {
    rdil_sys::macos::appkit::drag_out(&drag_items(out), &out.urls)
}

pub struct Clipboard;

impl ClipboardHost for Clipboard {
    fn read_text(&mut self) -> Option<String> {
        Some(pb::read_string().unwrap_or_default())
    }

    fn write_text(&mut self, text: &str) {
        pb::write(&[(PB_STRING.to_string(), text.as_bytes().to_vec())], &[]);
    }

    fn has_text(&mut self) -> Option<bool> {
        Some(pb::types().iter().any(|t| t == PB_STRING || t == "NSStringPboardType"))
    }

    fn has_image(&mut self) -> bool {
        pb::types().iter().any(|t| t == PB_PNG || t == PB_TIFF || t == "public.jpeg")
    }

    fn read_image(&mut self) -> Option<ClipImage> {
        let types = pb::types();
        if types.iter().any(|t| t == PB_PNG) {
            return pb::read(PB_PNG).map(ClipImage::Encoded);
        }
        if types.iter().any(|t| t == "public.jpeg") {
            return pb::read("public.jpeg").map(ClipImage::Encoded);
        }
        // a screenshot is TIFF: made PNG for the runtime's decoders
        pb::read(PB_TIFF).and_then(|t| pb::tiff_to_png(&t)).map(ClipImage::Encoded)
    }

    fn write_image(&mut self, path: &str, file: &[u8], rgba: &[u8], width: i32, height: i32) -> bool {
        let png = rdil_image::encode::encode_png(rgba, width, height, 1);
        let mut items = vec![(PB_PNG.to_string(), png)];
        let lower = path.to_ascii_lowercase();
        if !file.is_empty() && (lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
            items.push(("public.jpeg".to_string(), file.to_vec()));
        }
        pb::write(&items, &[]);
        true
    }

    fn read_files(&mut self) -> Vec<String> {
        pb::read_files()
    }

    fn read_html(&mut self) -> String {
        pb::read(PB_HTML).map_or_else(String::new, |b| String::from_utf8_lossy(&b).into_owned())
    }

    fn formats(&mut self) -> Vec<String> {
        let mut out: Vec<String> = pb::types().iter().map(|u| mime_of(u)).collect();
        let mut seen = std::collections::HashSet::new();
        out.retain(|m| seen.insert(m.clone()));
        out
    }

    fn read_data(&mut self, mime: &str) -> Vec<u8> {
        if mime == "text/uri-list" {
            let files = pb::read_files();
            return files.iter().map(|f| format!("file://{f}\r\n")).collect::<String>().into_bytes();
        }
        uti_of(mime).and_then(|u| pb::read(&u)).unwrap_or_default()
    }

    fn write_files(&mut self, paths: &[String]) -> bool {
        pb::write(&[(PB_STRING.to_string(), paths.join("\n").into_bytes())], paths);
        true
    }

    fn write_html(&mut self, html: &str, plain: &str) -> bool {
        pb::write(&[(PB_HTML.to_string(), html.as_bytes().to_vec()), (PB_STRING.to_string(), plain.as_bytes().to_vec())], &[]);
        true
    }

    fn write_data(&mut self, mime: &str, bytes: &[u8]) -> bool {
        let Some(u) = uti_of(mime) else { return false };
        pb::write(&[(u, bytes.to_vec())], &[]);
        true
    }
}
