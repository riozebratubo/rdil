// The smallest program with std: what a desktop rdil app pays before any rdil code.
// It prints one line, so the formatter-free write path is measured, and it reads
// one env var, so a panic path can exist (`floor 1` aborts through an index check).
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let _ = std::io::stdout().write_all(b"floor\n");
    if args.len() > 1 {
        let v = [1u8, 2, 3];
        let i = args[1].len() + 2;
        std::process::exit(v[i] as i32);
    }
}
