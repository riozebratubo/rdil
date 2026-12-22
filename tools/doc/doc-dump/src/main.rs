//! What rdil-doc does with a chapter, dumped in DIL's doc_dump format
//! (an app's files) so the two can be compared line for line.
//!
//!   rdil-doc-dump <listfile> <font.ttf> [--pt 12] [--margin 24] [--lh 1.0] [--justify]
//!                 [--pw 390] [--ph 700] [--nokern] [--flow] [--ext .rdil.txt]
//!
//! `listfile` has one HTML path per line; each result goes next to it as <html><ext>
//! (default `.rdil.txt`, beside DIL's `.dil.txt`). Images are sized from the files next to
//! the HTML, as DIL's tool does.
//!
//! The dump:
//!   D <pages> <width> <height> <docHeight>
//!   B <pos> <len> <top> <bottom> <lines>
//!   L <x> <y> <w> <start> <len>
//!   I <pos> <w> <h>

use rdil_doc::{Document, Options, Pictures};
use rdil_render::font;
use std::fmt::Write as _;
use std::path::Path;

/// The natural size of a picture next to the chapter, `#fragment` stripped.
fn image_size(dir: &Path, href: &str) -> Option<(f32, f32)> {
    let rel = href.split('#').next().unwrap_or("");
    if rel.is_empty() {
        return None;
    }
    let bytes = std::fs::read(dir.join(rel)).ok()?;
    // max 0: the full size, as the markup's natural size is
    let d = if rdil_image::jpeg::is_jpeg(&bytes) { rdil_image::jpeg::decode_jpeg(&bytes, 0, 0) } else { rdil_image::png::decode_png(&bytes) };
    d.ok().map(|d| (d.width as f32, d.height as f32))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut list, mut font_file) = (String::new(), String::new());
    let (mut pt, mut margin, mut lh, mut pw, mut ph) = (12.0f64, 24.0f64, 1.0f64, 390.0f64, 700.0f64);
    let (mut justify, mut flow) = (false, false);
    let mut ext = ".rdil.txt".to_string();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut next = || {
            i += 1;
            args.get(i).cloned().unwrap_or_default()
        };
        match a {
            "--pt" => pt = next().parse().unwrap_or(0.0),
            "--margin" => margin = next().parse().unwrap_or(0.0),
            "--lh" => lh = next().parse().unwrap_or(0.0),
            "--pw" => pw = next().parse().unwrap_or(0.0),
            "--ph" => ph = next().parse().unwrap_or(0.0),
            "--ext" => ext = next(),
            "--justify" => justify = true,
            "--nokern" => {}
            "--flow" => flow = true,
            _ if list.is_empty() => list = a.to_string(),
            _ => font_file = a.to_string(),
        }
        i += 1;
    }
    if list.is_empty() || font_file.is_empty() {
        eprintln!("usage: rdil-doc-dump <listfile> <font.ttf> [options]");
        std::process::exit(2);
    }
    let face = font::load_file(&font_file);
    if face.is_none() {
        eprintln!("cannot load {font_file}");
        std::process::exit(2);
    }
    font::set_em_sizes(true);
    font::set_default(face, pt as f32);

    let Ok(list_text) = std::fs::read(&list) else {
        eprintln!("cannot open {list}");
        std::process::exit(2);
    };
    let list_text = String::from_utf8_lossy(&list_text).into_owned();
    let mut done = 0;
    for path in list_text.lines() {
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        let Ok(html) = std::fs::read(path) else { continue };
        let opt = Options { font_px: pt as f32, margin: margin as f32, line_height: lh as f32, justify, page_w: pw as f32, page_h: if flow { -1.0 } else { ph as f32 }, ..Options::default() };
        let mut doc = Document::new();
        let dir = Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default();
        doc.set_pictures(Pictures { size: Some(Box::new(move |href| image_size(&dir, href))), ..Pictures::default() });
        doc.set_options(&opt);
        doc.set_html(&html);
        doc.layout();
        let pages = doc.page_count();
        let doc_h = doc.document_height();
        let page_h_out = if flow { doc_h as f64 } else { ph };
        let mut out = String::new();
        let _ = writeln!(out, "D {} {:.2} {:.2} {:.2}", pages, pw, page_h_out, doc_h as f64);
        for b in doc.dump() {
            let _ = writeln!(out, "B {} {} {:.2} {:.2} {}", b.pos, b.len, b.top as f64, b.bottom as f64, b.lines.len());
            for l in &b.lines {
                let _ = writeln!(out, "L {:.2} {:.2} {:.2} {} {}", l.x as f64, l.y as f64, l.w as f64, l.start, l.len);
            }
            for im in &b.images {
                let _ = writeln!(out, "I {} {:.2} {:.2}", im.pos, im.w as f64, im.h as f64);
            }
        }
        if std::fs::write(format!("{path}{ext}"), out).is_ok() {
            done += 1;
        }
    }
    eprintln!("rdil-doc-dump: {done} chapters");
}
