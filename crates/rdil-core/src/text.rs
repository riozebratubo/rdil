//! Building text without `core::fmt`.
//!
//! `format!` and `write!` pull the whole formatting machinery into a binary. rdil's own code writes text with `Text`, which knows
//! strings, characters and whole numbers, and nothing else. Numbers with a fraction are
//! written by the builtins (R3), which follow DIL's (JavaScript's) rules for them.
//!
//! ```text
//! let line = Text::new().s("frame ").u(n).s(" took ").i(dt).s(" us").into_string();
//! ```

/// A growing string, written to by chained calls.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Text(String);

impl Text {
    pub const fn new() -> Self {
        Text(String::new())
    }

    pub fn with_capacity(n: usize) -> Self {
        Text(String::with_capacity(n))
    }

    /// Appends a string.
    #[inline]
    pub fn s(mut self, s: &str) -> Self {
        self.0.push_str(s);
        self
    }

    /// Appends a character.
    #[inline]
    pub fn ch(mut self, c: char) -> Self {
        self.0.push(c);
        self
    }

    /// Appends an unsigned number, in decimal.
    pub fn u(mut self, n: u64) -> Self {
        push_u64(&mut self.0, n);
        self
    }

    /// Appends a signed number, in decimal.
    pub fn i(mut self, n: i64) -> Self {
        push_i64(&mut self.0, n);
        self
    }

    /// Appends a number in hexadecimal, lower case, with no prefix.
    pub fn hex(mut self, n: u64) -> Self {
        push_hex(&mut self.0, n);
        self
    }

    /// Appends `true` or `false`.
    pub fn b(self, v: bool) -> Self {
        self.s(if v { "true" } else { "false" })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The same calls on a `&mut String` someone else owns.
    pub fn push_to(out: &mut String) -> TextMut<'_> {
        TextMut(out)
    }
}

impl From<Text> for String {
    fn from(t: Text) -> String {
        t.0
    }
}

/// `Text`'s calls on a borrowed `String`.
pub struct TextMut<'a>(&'a mut String);

impl TextMut<'_> {
    pub fn s(self, s: &str) -> Self {
        self.0.push_str(s);
        self
    }
    pub fn ch(self, c: char) -> Self {
        self.0.push(c);
        self
    }
    pub fn u(self, n: u64) -> Self {
        push_u64(self.0, n);
        self
    }
    pub fn i(self, n: i64) -> Self {
        push_i64(self.0, n);
        self
    }
    pub fn hex(self, n: u64) -> Self {
        push_hex(self.0, n);
        self
    }
}

/// Writes `n` in decimal at the end of `out`.
/// `v` with `places` decimals, for a log: whole numbers do it, so the program does not carry
/// the exact float printer for its sake.
#[inline(never)]
pub fn fixed(v: f64, places: usize) -> String {
    let mut out = String::new();
    if !v.is_finite() {
        out.push('?');
        return out;
    }
    let unit = 10u64.pow(places.min(9) as u32);
    let n = (v.abs() * unit as f64 + 0.5) as u64;
    if v < 0.0 && n > 0 {
        out.push('-');
    }
    push_u64(&mut out, n / unit);
    if places > 0 {
        out.push('.');
        push_pad(&mut out, n % unit, places.min(9));
    }
    out
}

pub fn push_u64(out: &mut String, mut n: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    // SAFETY-free: the bytes are ASCII digits
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

/// Writes `n` in decimal with at least `width` digits (leading zeros: `"%0*u"`).
pub fn push_pad(out: &mut String, n: u64, width: usize) {
    let mut digits = 1;
    let mut m = n;
    while m >= 10 {
        m /= 10;
        digits += 1;
    }
    for _ in digits..width {
        out.push('0');
    }
    push_u64(out, n);
}

/// Writes `n` in decimal, with a `-` when negative, at the end of `out`.
pub fn push_i64(out: &mut String, n: i64) {
    if n < 0 {
        out.push('-');
    }
    push_u64(out, n.unsigned_abs());
}

/// Writes `n` in lower-case hexadecimal at the end of `out`.
pub fn push_hex(out: &mut String, mut n: u64) {
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    loop {
        i -= 1;
        let d = (n & 15) as u8;
        buf[i] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
        n >>= 4;
        if n == 0 {
            break;
        }
    }
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(Text::new().u(0).into_string(), "0");
        assert_eq!(Text::new().u(u64::MAX).into_string(), "18446744073709551615");
        assert_eq!(Text::new().i(i64::MIN).into_string(), "-9223372036854775808");
        assert_eq!(Text::new().i(-7).s(",").i(42).into_string(), "-7,42");
        assert_eq!(Text::new().hex(0).s(" ").hex(0xdead_beef).into_string(), "0 deadbeef");
        let mut s = String::new();
        push_pad(&mut s, 5, 2);
        push_pad(&mut s, 123, 2);
        push_pad(&mut s, 0, 3);
        push_pad(&mut s, 7, 0);
        assert_eq!(s, "051230007");
    }

    #[test]
    fn chained() {
        let t = Text::new().s("a").ch('é').b(true).u(3);
        assert_eq!(t.as_str(), "aétrue3");
        let mut s = String::from(">");
        Text::push_to(&mut s).s("x=").i(-1);
        assert_eq!(s, ">x=-1");
    }

    #[test]
    fn fixed_for_logs() {
        let t = [(1.005, 1, "1.0"), (0.0, 2, "0.00"), (-2.346, 2, "-2.35"), (99.96, 1, "100.0"), (7.0, 0, "7"), (-0.001, 2, "0.00")];
        for (v, p, want) in t {
            assert_eq!(super::fixed(v, p), want);
        }
    }
}
