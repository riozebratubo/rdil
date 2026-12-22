//! The SVG path subset (dil_path.cpp 3081..3301): M m L l H h V v C c S s Q q T t A a Z z,
//! numbers read as C's strtof reads them.

use super::*;

/// C's isspace, in the C locale.
fn isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// C's strtof: the value of the longest number at the front of `s` (after white space)
/// and how many bytes it took; 0 taken for none. A decimal is rounded once, to f32, as the
/// UCRT rounds it; NaN is the UCRT's (every mantissa bit set).
pub(crate) fn strtof(s: &[u8]) -> (f32, usize) {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut i = 0;
    while isspace(at(i)) {
        i += 1;
    }
    let num_start = i;
    let neg = at(i) == b'-';
    if at(i) == b'-' || at(i) == b'+' {
        i += 1;
    }
    let low = |k: usize, w: &[u8]| (0..w.len()).all(|j| at(k + j).to_ascii_lowercase() == w[j]);
    let sign = |v: f32| if neg { -v } else { v };
    if low(i, b"inf") {
        let n = if low(i, b"infinity") { 8 } else { 3 };
        return (sign(f32::INFINITY), i + n);
    }
    if low(i, b"nan") {
        let mut k = i + 3;
        if at(k) == b'(' {
            let mut j = k + 1;
            while at(j).is_ascii_alphanumeric() || at(j) == b'_' {
                j += 1;
            }
            if at(j) == b')' {
                k = j + 1;
            }
        }
        return (sign(f32::from_bits(0x7FFF_FFFF)), k);
    }
    if at(i) == b'0' && (at(i + 1) == b'x' || at(i + 1) == b'X') && (at(i + 2).is_ascii_hexdigit() || (at(i + 2) == b'.' && at(i + 3).is_ascii_hexdigit())) {
        let mut k = i + 2;
        let mut m = 0f64;
        let mut exp = 0i64;
        while at(k).is_ascii_hexdigit() {
            m = m * 16.0 + (at(k) as char).to_digit(16).expect("hex") as f64;
            k += 1;
        }
        if at(k) == b'.' {
            k += 1;
            while at(k).is_ascii_hexdigit() {
                m = m * 16.0 + (at(k) as char).to_digit(16).expect("hex") as f64;
                exp -= 4;
                k += 1;
            }
        }
        if (at(k) == b'p' || at(k) == b'P') && (at(k + 1).is_ascii_digit() || ((at(k + 1) == b'-' || at(k + 1) == b'+') && at(k + 2).is_ascii_digit())) {
            let mut j = k + 1;
            let eneg = at(j) == b'-';
            if at(j) == b'-' || at(j) == b'+' {
                j += 1;
            }
            let mut e = 0i64;
            while at(j).is_ascii_digit() {
                e = (e * 10 + (at(j) - b'0') as i64).min(1 << 20);
                j += 1;
            }
            exp += if eneg { -e } else { e };
            k = j;
        }
        return (sign((m * 2f64.powi(exp.clamp(-2000, 2000) as i32)) as f32), k);
    }
    let mut k = i;
    let mut digits = false;
    while at(k).is_ascii_digit() {
        k += 1;
        digits = true;
    }
    if at(k) == b'.' {
        k += 1;
        while at(k).is_ascii_digit() {
            k += 1;
            digits = true;
        }
    }
    if !digits {
        return (0.0, 0);
    }
    if (at(k) == b'e' || at(k) == b'E') && (at(k + 1).is_ascii_digit() || ((at(k + 1) == b'-' || at(k + 1) == b'+') && at(k + 2).is_ascii_digit())) {
        k += 2;
        while at(k).is_ascii_digit() {
            k += 1;
        }
    }
    let text = std::str::from_utf8(&s[num_start..k]).unwrap_or("0");
    // Rust takes "1." and ".5" and a leading '+' as C does
    let v = rdil_sys::parse_f32(text.as_ref()).unwrap_or(0.0);
    (v, k)
}

struct Reader<'s> {
    s: &'s [u8],
    at: usize,
}

impl Reader<'_> {
    fn ch(&self) -> u8 {
        self.s.get(self.at).copied().unwrap_or(0)
    }
    fn space(&mut self) {
        while matches!(self.ch(), b' ' | b'\t' | b'\r' | b'\n' | b',') {
            self.at += 1;
        }
    }
    fn number(&mut self) -> Option<f32> {
        self.space();
        let (v, n) = strtof(&self.s[self.at.min(self.s.len())..]);
        if n == 0 {
            return None;
        }
        self.at += n;
        Some(v)
    }
    /// A flag may be written without a separator ("a1 1 0 011 1").
    fn flag(&mut self) -> Option<bool> {
        self.space();
        let c = self.ch();
        if c != b'0' && c != b'1' {
            return None;
        }
        self.at += 1;
        Some(c == b'1')
    }
}

/// Reads an SVG path into `out`. Err("<why> at offset <n>") where it gave up; what was read
/// before that is still in `out`.
pub fn parse_svg_path(d: &str, out: &mut Path) -> Result<(), String> {
    let mut r = Reader { s: d.as_bytes(), at: 0 };
    let mut op = 0u8;
    let (mut cur, mut start, mut last_c1, mut last_c2) = (Vec2::default(), Vec2::default(), Vec2::default(), Vec2::default());
    let (mut have_curve, mut have_quad, mut closed) = (false, false, false);
    macro_rules! fail {
        ($why:expr) => {
            return Err(format!("{} at offset {}", $why, r.at))
        };
    }
    loop {
        r.space();
        let c = r.ch();
        if c == 0 {
            break;
        }
        if b"MmLlHhVvCcSsQqTtAaZz".contains(&c) {
            if op == 0 && c != b'M' && c != b'm' {
                fail!("a path starts with M or m");
            }
            op = c;
            r.at += 1;
        } else if op == 0 {
            fail!("a path starts with M or m");
        } else {
            // a repeated command: another M is an L, another m an l
            match op {
                b'M' => op = b'L',
                b'm' => op = b'l',
                b'Z' | b'z' => fail!("Z takes no numbers"),
                _ => {}
            }
        }
        let rel = op.is_ascii_lowercase();
        let o = op.to_ascii_uppercase();
        // drawing on after a Z starts where the closed one started
        if closed && o != b'M' && o != b'Z' {
            out.move_to(start);
        }
        closed = false;
        if o != b'C' && o != b'S' {
            have_curve = false;
        }
        if o != b'Q' && o != b'T' {
            have_quad = false;
        }
        let pt = |cur: Vec2, x: f32, y: f32| {
            if rel { Vec2::new(cur.x + x, cur.y + y) } else { Vec2::new(x, y) }
        };
        match o {
            b'M' => {
                let Some(a) = r.number() else { fail!("M wants two numbers") };
                let Some(b) = r.number() else { fail!("M wants two numbers") };
                cur = pt(cur, a, b);
                out.move_to(cur);
                start = cur;
            }
            b'L' => {
                let Some(a) = r.number() else { fail!("L wants two numbers") };
                let Some(b) = r.number() else { fail!("L wants two numbers") };
                cur = pt(cur, a, b);
                out.line_to(cur);
            }
            b'H' => {
                let Some(a) = r.number() else { fail!("H wants a number") };
                cur = if rel { Vec2::new(cur.x + a, cur.y) } else { Vec2::new(a, cur.y) };
                out.line_to(cur);
            }
            b'V' => {
                let Some(a) = r.number() else { fail!("V wants a number") };
                cur = if rel { Vec2::new(cur.x, cur.y + a) } else { Vec2::new(cur.x, a) };
                out.line_to(cur);
            }
            b'C' => {
                let nums: Option<Vec<f32>> = (0..6).map(|_| r.number()).collect();
                let Some(n) = nums else { fail!("C wants six numbers") };
                let (c1, c2, to) = (pt(cur, n[0], n[1]), pt(cur, n[2], n[3]), pt(cur, n[4], n[5]));
                out.cubic_to(c1, c2, to);
                last_c2 = c2;
                cur = to;
                have_curve = true;
                have_quad = false;
            }
            b'S' => {
                let nums: Option<Vec<f32>> = (0..4).map(|_| r.number()).collect();
                let Some(n) = nums else { fail!("S wants four numbers") };
                let c1 = if have_curve { Vec2::new(2.0 * cur.x - last_c2.x, 2.0 * cur.y - last_c2.y) } else { cur };
                let (c2, to) = (pt(cur, n[0], n[1]), pt(cur, n[2], n[3]));
                out.cubic_to(c1, c2, to);
                last_c2 = c2;
                cur = to;
                have_curve = true;
                have_quad = false;
            }
            b'Q' => {
                let nums: Option<Vec<f32>> = (0..4).map(|_| r.number()).collect();
                let Some(n) = nums else { fail!("Q wants four numbers") };
                let (c1, to) = (pt(cur, n[0], n[1]), pt(cur, n[2], n[3]));
                out.quad_to(c1, to);
                last_c1 = c1;
                cur = to;
                have_quad = true;
                have_curve = false;
            }
            b'T' => {
                let Some(c) = r.number() else { fail!("T wants two numbers") };
                let Some(e) = r.number() else { fail!("T wants two numbers") };
                let c1 = if have_quad { Vec2::new(2.0 * cur.x - last_c1.x, 2.0 * cur.y - last_c1.y) } else { cur };
                let to = pt(cur, c, e);
                out.quad_to(c1, to);
                last_c1 = c1;
                cur = to;
                have_quad = true;
                have_curve = false;
            }
            b'A' => {
                let a = r.number();
                let b = a.and_then(|_| r.number());
                let c = b.and_then(|_| r.number());
                let large = c.and_then(|_| r.flag());
                let sweep = large.and_then(|_| r.flag());
                let f = sweep.and_then(|_| r.number());
                let g = f.and_then(|_| r.number());
                let (Some(a), Some(b), Some(c), Some(large), Some(sweep), Some(f), Some(g)) = (a, b, c, large, sweep, f, g) else { fail!("A wants three numbers, two flags and two numbers") };
                let to = pt(cur, f, g);
                out.arc_to(to, a, b, c, large, sweep);
                cur = to;
                have_curve = false;
                have_quad = false;
            }
            b'Z' => {
                out.close();
                cur = start;
                closed = true;
            }
            _ => fail!("unknown command"),
        }
    }
    Ok(())
}
