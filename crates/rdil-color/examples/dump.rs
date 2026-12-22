//! rdil-color's side of tools/materialyou/scheme-check (DIL's cpp_dump.cpp): the same
//! schemes in the same order and format, so the two files compare line by line.
//!
//!     cargo run --release -p rdil-color --example dump -- <out.txt>
//!     python tools/rdil-color/compare.py <dil cpp.txt> <out.txt>

use rdil_color::{ROLE_COUNT, Spec, Variant, make_scheme, role_name};
use std::io::Write;

fn seeds() -> Vec<u32> {
    let mut all = vec![0xFF6750A4, 0xFF0078D4, 0xFFB3261E, 0xFF4285F4, 0xFFFFC107, 0xFFFFEB3B, 0xFF00BCD4, 0xFF26C6DA, 0xFF4CAF50, 0xFF9C27B0, 0xFF795548, 0xFF000000, 0xFFFFFFFF, 0xFF808080, 0xFFE91E63, 0xFF3F51B5];
    let mut state: i64 = 12345;
    for _ in 0..24 {
        state = (state * 1103515245 + 12345) & 0x7fffffff;
        all.push(0xFF00_0000 | (state & 0xFFFFFF) as u32);
    }
    all
}

fn main() {
    let out_path = std::env::args().nth(1).expect("usage: dump <out.txt>");
    let mut out = std::io::BufWriter::new(std::fs::File::create(out_path).expect("the file"));
    let variants = [Variant::TonalSpot, Variant::Neutral, Variant::Vibrant, Variant::Expressive, Variant::Fidelity, Variant::Content, Variant::Monochrome, Variant::Rainbow, Variant::FruitSalad];
    let t0 = std::time::Instant::now();
    let mut schemes = 0;
    for seed in seeds() {
        for (v, &variant) in variants.iter().enumerate() {
            for d in 0..2 {
                for contrast in [-1.0, -0.5, 0.0, 0.5, 1.0] {
                    for sv in 0..2 {
                        let spec = if sv == 0 { Spec::Spec2021 } else { Spec::Spec2025 };
                        let s = make_scheme(seed, variant, d == 1, contrast, spec);
                        schemes += 1;
                        for r in 0..ROLE_COUNT {
                            writeln!(out, "{seed:08x} {v} {d} {contrast:.1} {} {} {:08x}", if sv == 0 { 2021 } else { 2025 }, role_name(r as i32), s.argb[r]).expect("written");
                        }
                    }
                }
            }
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("{schemes} schemes, {:.3} ms each (including the file writes)", ms / f64::from(schemes));
}
