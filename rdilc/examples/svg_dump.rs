//! rdilc's side of the SVG parity check (tools/image-parity/README.md): the lines
//! tools/image-parity/svg_dump.cpp prints from dilc's compile_svg, for every file named
//! on stdin.

use std::io::{BufRead, Write};

fn mix(h: &mut u64, b: &[u8]) {
    for &x in b {
        *h ^= x as u64;
        *h = h.wrapping_mul(1099511628211);
    }
}

/// printf's %.9g.
fn g9(v: f32) -> String {
    rdilc::sema::cfmt::format_g_prec(v as f64, 9)
}

fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in std::io::stdin().lock().lines() {
        let path = line.expect("stdin");
        let path = path.trim_end_matches('\r');
        if path.is_empty() {
            continue;
        }
        let Ok(text) = std::fs::read(path) else {
            writeln!(out, "{path}\tunreadable").unwrap();
            continue;
        };
        match rdilc::svg::compile_svg(&text) {
            Err(why) => writeln!(out, "{path}\terr: {why}").unwrap(),
            Ok(icon) => {
                let mut h = 1469598103934665603u64;
                for p in &icon.paths {
                    mix(&mut h, &p.ops);
                    for v in &p.pts {
                        mix(&mut h, &v.to_le_bytes());
                    }
                    mix(&mut h, &p.fill.to_le_bytes());
                    mix(&mut h, &p.stroke.to_le_bytes());
                    mix(&mut h, &p.stroke_width.to_le_bytes());
                    mix(&mut h, &p.miter_limit.to_le_bytes());
                    mix(&mut h, &[p.cap, p.join, p.even_odd]);
                }
                writeln!(
                    out,
                    "{path}\t{} {} {} {}\t{} x {}\t{}\t{h:016x}",
                    g9(icon.vb_x),
                    g9(icon.vb_y),
                    g9(icon.vb_w),
                    g9(icon.vb_h),
                    g9(icon.width),
                    g9(icon.height),
                    icon.paths.len()
                )
                .unwrap();
            }
        }
    }
}
