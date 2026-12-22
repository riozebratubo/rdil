//! Prints `a b kern` (px at 1000 px, unscaled through the space's advance) for every pair
//! of printable ASCII whose kerning is not 0, then `space <advance at 1000 px>`.
use rdil_render::font;

fn main() {
    let path = std::env::args().nth(1).expect("a font file");
    let f = font::load_file(&path);
    assert!(f.is_some(), "could not load {path}");
    let px = 1000.0;
    println!("space {}", font::advance(f, 0x20, px));
    if std::env::args().nth(2).as_deref() == Some("advances") {
        for cp in 0x20u32..0x7F {
            println!("adv {cp} {}", font::advance(f, cp, px));
        }
        return;
    }
    for a in 0x21u32..0x7F {
        for b in 0x21u32..0x7F {
            let k = font::kern(f, a, b, px);
            if k != 0.0 {
                println!("{a} {b} {k}");
            }
        }
    }
}
