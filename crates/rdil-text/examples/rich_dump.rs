//! rdil-text's side of the rich-text parity check (tools/image-parity/README.md,
//! -Rich): the lines tools/image-parity/rich_dump.cpp prints from DIL's parser.

use rdil_text::rich;
use std::io::{BufRead, Write};

const SEED: u64 = 1469598103934665603;

fn fnv(b: &[u8], mut h: u64) -> u64 {
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn one(markup: &str) -> String {
    let p = rich::parse(markup, true);
    let mut r = SEED;
    for x in &p.runs {
        r = fnv(&x.from.to_le_bytes(), r);
        r = fnv(&x.to.to_le_bytes(), r);
        r = fnv(&x.bold.to_le_bytes(), r);
        r = fnv(&x.italic.to_le_bytes(), r);
        r = fnv(&x.px.to_le_bytes(), r);
        r = fnv(&x.color.to_le_bytes(), r);
        r = fnv(&[x.has_color as u8], r);
        r = fnv(&x.scale.to_le_bytes(), r);
        r = fnv(&x.link.to_le_bytes(), r);
        r = fnv(&x.underline.to_le_bytes(), r);
        r = fnv(&x.strike.to_le_bytes(), r);
    }
    let mut l = SEED;
    for s in &p.links {
        l = fnv(s.as_bytes(), l);
        l = fnv(&[0], l); // its NUL, as a separator
    }
    format!("\t{:016x} {:016x} {}:{r:016x} {}:{l:016x}", fnv(markup.as_bytes(), SEED), fnv(p.plain.as_bytes(), SEED), p.runs.len(), p.links.len())
}

fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in std::io::stdin().lock().lines() {
        let path = line.expect("stdin");
        let path = path.trim_end_matches('\r');
        if path.is_empty() {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            writeln!(out, "{path}\tunreadable").unwrap();
            continue;
        };
        // (the corpus is UTF-8 text; DIL reads the bytes, which is the same there)
        let Ok(text) = String::from_utf8(bytes) else {
            writeln!(out, "{path}\tnot UTF-8").unwrap();
            continue;
        };
        writeln!(out, "{path}{}{}\t{}", one(&rich::markdown_to_markup(&text)), one(&text), rich::looks_like_markup(&text) as i32).unwrap();
    }
}
