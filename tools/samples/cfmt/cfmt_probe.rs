//! calc.rs's C-format helpers against Python's (C's) printf: tools/samples/cfmt/check.py.
#![allow(dead_code)]
pub fn c_fmt_e(v: f64, prec: usize) -> String {
    let s = format!("{v:.prec$e}");
    let (man, ex) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = ex.parse().unwrap_or(0);
    format!("{man}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}
pub fn c_fmt_g(v: f64, prec: usize) -> String {
    if !v.is_finite() {
        return if v.is_nan() { "nan".into() } else if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let p = prec.max(1);
    // the exponent %e would write at this precision (after its rounding)
    let x: i32 = format!("{v:.*e}", p - 1).split_once('e').map_or(0, |(_, e)| e.parse().unwrap_or(0));
    let trim = |s: String| -> String {
        if !s.contains('.') {
            return s;
        }
        let t = s.trim_end_matches('0');
        t.trim_end_matches('.').to_string()
    };
    if x < -4 || x >= p as i32 {
        let e = c_fmt_e(v, p - 1);
        let (man, ex) = e.split_once('e').unwrap_or((&e, ""));
        format!("{}e{ex}", trim(man.to_string()))
    } else {
        trim(format!("{v:.*}", (p as i32 - 1 - x) as usize))
    }
}

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    for l in text.lines() {
        let v: f64 = l.parse().unwrap();
        println!("{}|{}|{}|{}", c_fmt_g(v, 12), c_fmt_g(v, 17), c_fmt_e(v, 10), c_fmt_g(v, 6));
    }
}
