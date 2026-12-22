//! rdil-doc against the results recorded from dil::doc in tests/snapshots/doc (its
//! doc_snapshot.cpp, whose lines and configurations this writes the same way): a rewrite of
//! either engine is held to them.
//!
//!   cargo test -p rdil-doc --test snapshots

use rdil_doc::{Document, Options, Pictures};
use rdil_render::font;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// The records: tests/snapshots/doc, or RDIL_SNAPSHOT_ROOT (a scratch copy recorded from
/// the engine being compared with).
fn root() -> String {
    std::env::var("RDIL_SNAPSHOT_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/tests/snapshots/doc").to_string())
}

/// name, pt, page width, page height, line height, justify
const CONFIGS: [(&str, f32, f32, f32, f32, bool); 5] = [
    ("a", 12.0, 390.0, 700.0, 1.0, false),
    ("b", 18.0, 390.0, 700.0, 1.0, false),
    ("c", 12.0, 600.0, 900.0, 1.0, false),
    ("d", 18.0, 600.0, 900.0, 1.0, false),
    ("e", 14.0, 390.0, 700.0, 1.5, true),
];

/// Roboto Flex's three faces as sans-serif and the default, as DIL Test's screen installs
/// them.
fn install_fonts() -> font::FaceId {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/dil/fonts/roboto-flex/");
    let mut regular = font::FaceId::default();
    for (weight, name) in [(400, "Regular"), (500, "Medium"), (700, "Bold")] {
        let f = font::load_file(&format!("{dir}RobotoFlex-{name}.ttf"));
        assert!(f != font::FaceId::default(), "RobotoFlex-{name} loads");
        font::register_face("sans-serif", weight, false, f);
        if weight == 400 {
            regular = f;
        }
    }
    font::set_default_family("sans-serif");
    font::set_em_sizes(true);
    regular
}

/// "name w h" lines: the natural size of each picture, by file name.
fn picture_sizes(dir: &Path) -> HashMap<String, (f32, f32)> {
    let text = std::fs::read_to_string(dir.join("images.txt")).unwrap_or_default();
    let words: Vec<&str> = text.split_whitespace().collect();
    words.chunks_exact(3).map(|c| (c[0].to_string(), (c[1].parse().unwrap(), c[2].parse().unwrap()))).collect()
}

fn base_name(href: &str) -> &str {
    let href = href.split('#').next().unwrap_or("");
    href.rsplit('/').next().unwrap_or(href)
}

/// Every id="..." and name="..." of the markup, in order, once each.
fn anchors_of(html: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for key in [" id=\"", " name=\""] {
        for (at, _) in html.match_indices(key) {
            let rest = &html[at + key.len()..];
            let Some(end) = rest.find('"') else { break };
            if seen.insert(&rest[..end]) {
                out.push(&rest[..end]);
            }
        }
    }
    out
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

fn dump(doc: &mut Document, pw: f32, ph: f32, html: &str) -> String {
    let mut out = String::new();
    let pages = doc.page_count();
    let (height, length) = (doc.document_height(), doc.length());
    writeln!(out, "D {pages} {pw:.2} {ph:.2} {height:.2} {length}").unwrap();
    writeln!(out, "T {}", one_line(doc.title())).unwrap();
    for b in doc.dump() {
        writeln!(out, "B {} {} {:.2} {:.2} {}", b.pos, b.len, b.top, b.bottom, b.lines.len()).unwrap();
        for l in &b.lines {
            writeln!(out, "L {:.2} {:.2} {:.2} {} {}", l.x, l.y, l.w, l.start, l.len).unwrap();
        }
        for im in &b.images {
            writeln!(out, "I {} {:.2} {:.2}", im.pos, im.w, im.h).unwrap();
        }
    }
    for p in 0..pages {
        writeln!(out, "P {p} {}", doc.first_position_of_page(p)).unwrap();
    }
    for name in anchors_of(html) {
        let pos = doc.position_of_anchor(name);
        let page = if pos < 0 { -1 } else { doc.page_of_position(pos) };
        let y = if pos < 0 { -1.0 } else { doc.y_of_position(pos) };
        writeln!(out, "A {name} {pos} {page} {y:.2}").unwrap();
    }

    let page_h = doc.page_height();
    let xs = [2.0, pw * 0.25, pw * 0.5, pw * 0.75, pw - 2.0];
    let ys = [2.0, page_h * 0.25, page_h * 0.5, page_h * 0.75, page_h - 2.0];
    for p in 0..pages {
        for y in ys {
            for x in xs {
                let doc_y = p as f32 * page_h + y;
                let fuzzy = doc.hit_test(x, doc_y, false);
                let exact = doc.hit_test(x, doc_y, true);
                let page = if fuzzy < 0 { -1 } else { doc.page_of_position(fuzzy) };
                writeln!(out, "H {p} {x:.1} {y:.1} {fuzzy} {exact} {page}").unwrap();
            }
        }
    }

    let (mut links, mut pictures) = (HashSet::new(), HashSet::new());
    for p in 0..pages {
        let mut y = 4.0f32;
        while y < page_h {
            let mut x = 4.0f32;
            while x < pw {
                let doc_y = p as f32 * page_h + y;
                let link = doc.link_at(x, doc_y);
                if !link.is_empty() && links.insert(link.clone()) {
                    writeln!(out, "K {p} {x:.1} {y:.1} {}", one_line(&link)).unwrap();
                }
                let image = doc.image_at(x, doc_y);
                if !image.is_empty() && pictures.insert(image.clone()) {
                    writeln!(out, "G {p} {x:.1} {y:.1} {}", one_line(&image)).unwrap();
                }
                x += 12.0;
            }
            y += 8.0;
        }
    }
    out
}

fn chapters(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("a folder of chapters")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "html" || x == "xhtml"))
        .collect();
    out.sort();
    out
}

/// The chapters of one folder; what differs goes into `failures`.
fn run_folder(group: &str, dir: &Path, face: font::FaceId, failures: &mut Vec<String>) {
    let root = root();
    let sizes = picture_sizes(dir);
    let files = chapters(dir);
    assert!(!files.is_empty(), "no chapters in {}", dir.display());
    for file in files {
        let html = std::fs::read(&file).expect("a chapter");
        let stem = file.file_stem().expect("a name").to_string_lossy().into_owned();
        for (cfg, pt, pw, ph, lh, justify) in CONFIGS {
            font::set_default(face, pt);
            let mut doc = Document::new();
            let sizes = sizes.clone();
            doc.set_pictures(Pictures {
                size: Some(Box::new(move |href| sizes.get(base_name(href)).copied())),
                ..Pictures::default()
            });
            doc.set_options(&Options { font_px: pt, page_w: pw, page_h: ph, line_height: lh, justify, ..Options::default() });
            doc.set_html(&html);
            let got = dump(&mut doc, pw, ph, &String::from_utf8_lossy(&html));
            let name = format!("{group}/{stem}.{cfg}.txt");
            let want = std::fs::read_to_string(format!("{root}/expected/{name}")).expect("an expected file");
            if want != got {
                let at = want.lines().zip(got.lines()).position(|(a, b)| a != b);
                let line = at.unwrap_or_else(|| want.lines().count().min(got.lines().count()));
                failures.push(format!(
                    "{name}:{}: expected '{}', got '{}'",
                    line + 1,
                    want.lines().nth(line).unwrap_or("<end>"),
                    got.lines().nth(line).unwrap_or("<end>")
                ));
                let actual = PathBuf::from(format!("{root}/images/actual-rdil/{name}"));
                std::fs::create_dir_all(actual.parent().expect("a folder")).expect("made");
                std::fs::write(actual, got).expect("written");
            }
        }
    }
}

#[test]
fn samples_and_books_as_recorded() {
    let face = install_fonts();
    let root = root();
    let mut failures = Vec::new();
    run_folder("samples", &Path::new(&root).join("samples"), face, &mut failures);
    run_folder("probes", &Path::new(&root).join("probes"), face, &mut failures);
    // books-local is fetched by fetch_books.py and may not be there.
    for group in ["books", "books-local"] {
        let Ok(entries) = std::fs::read_dir(format!("{root}/{group}")) else { continue };
        for e in entries {
            let dir = e.expect("an entry").path();
            if dir.is_dir() {
                let name = dir.file_name().expect("a name").to_string_lossy().into_owned();
                run_folder(&format!("{group}/{name}"), &dir, face, &mut failures);
            }
        }
    }
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}
