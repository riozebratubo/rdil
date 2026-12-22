//! How a value reads in a failure message, and how `compare!` compares.
//!
//! `show`: strings in double quotes with C escapes, numbers as DIL Test writes them
//! (a float as the shortest text that reads back the same), and anything else through
//! `Debug`. `equal`: `==`, except that floats compare fuzzily and
//! DIL Test's do (equal to about 12 significant digits for f64, 5 for f32).
//!
//! The macros pick the specific form when there is one and fall back to `Debug` /
//! `PartialEq` otherwise, through autoref: `(&&Probe(v)).show_it()` finds `ShowExact`
//! (implemented for `&Probe<T>` where `T: Show`) before `ShowDebug` (for `Probe<T>`).

/// A value with a specific failure text.
pub trait Show {
    fn show(&self) -> String;
}

/// Writes `s` in double quotes with C escapes; UTF-8 passes through (DIL's `quote`).
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str("\\x");
                let v = c as u32;
                for shift in [4, 0] {
                    let d = (v >> shift) & 15;
                    out.push(char::from_digit(d, 16).unwrap().to_ascii_uppercase());
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A double as DIL Test writes it: `nan`, `inf`, `-inf`, or the shortest text that
/// reads back the same, without a trailing `.0` (`%g`'s style: `1`, `0.1`, `1e+21`).
pub fn show_f64(d: f64) -> String {
    if d.is_nan() {
        return "nan".into();
    }
    if d.is_infinite() {
        return if d < 0.0 { "-inf".into() } else { "inf".into() };
    }
    g_style(&format!("{d:e}"), d)
}

pub fn show_f32(f: f32) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "-inf".into() } else { "inf".into() };
    }
    g_style(&format!("{f:e}"), f as f64)
}

/// Turns Rust's shortest scientific form ("1.25e-7") into `%g`'s choice between plain
/// and exponent notation: plain when -5 <= exponent < precision, as printf does.
fn g_style(sci: &str, d: f64) -> String {
    let (mant, exp) = sci.split_once('e').unwrap_or((sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let prec = digits.len().max(6) as i32;
    if d == 0.0 {
        return if d.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if exp < -4 || exp >= prec {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let e = exp.unsigned_abs();
        if e < 10 {
            out.push('0');
        }
        out.push_str(&e.to_string());
    } else if exp < 0 {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(&digits);
            for _ in digits.len()..int_len {
                out.push('0');
            }
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    }
    out
}

impl Show for str {
    fn show(&self) -> String {
        quote(self)
    }
}
impl Show for String {
    fn show(&self) -> String {
        quote(self)
    }
}
impl Show for f64 {
    fn show(&self) -> String {
        show_f64(*self)
    }
}
impl Show for f32 {
    fn show(&self) -> String {
        show_f32(*self)
    }
}
impl Show for bool {
    fn show(&self) -> String {
        if *self { "true".into() } else { "false".into() }
    }
}
impl Show for char {
    fn show(&self) -> String {
        let mut b = [0u8; 4];
        let q = quote(self.encode_utf8(&mut b));
        let inner = &q[1..q.len() - 1];
        let inner = if *self == '"' { "\"" } else if *self == '\'' { "\\'" } else { inner };
        format!("'{inner}'")
    }
}
macro_rules! show_int {
    ($($t:ty),*) => { $(impl Show for $t { fn show(&self) -> String { self.to_string() } })* };
}
show_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl<T: Show> Show for Option<T> {
    fn show(&self) -> String {
        match self {
            None => "nullopt".into(),
            Some(v) => v.show(),
        }
    }
}
impl<T: Show> Show for Vec<T> {
    fn show(&self) -> String {
        self.as_slice().show()
    }
}
impl<T: Show> Show for [T] {
    fn show(&self) -> String {
        let mut s = String::from("[");
        for (i, v) in self.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push_str(&v.show());
        }
        s.push(']');
        s
    }
}
impl<T: Show, const N: usize> Show for [T; N] {
    fn show(&self) -> String {
        self.as_slice().show()
    }
}
impl<T: Show + ?Sized> Show for &T {
    fn show(&self) -> String {
        (**self).show()
    }
}
impl<A: Show, B: Show> Show for (A, B) {
    fn show(&self) -> String {
        format!("({}, {})", self.0.show(), self.1.show())
    }
}
impl<A: Show, B: Show, C: Show> Show for (A, B, C) {
    fn show(&self) -> String {
        format!("({}, {}, {})", self.0.show(), self.1.show(), self.2.show())
    }
}

/// Floats compare fuzzily; everything else with `==`.
pub trait Fuzzy {
    fn fuzzy_eq(&self, other: &Self) -> bool;
}

pub fn fuzzy_f64(a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a == b {
        return true;
    }
    if a.is_infinite() || b.is_infinite() {
        return false;
    }
    if a == 0.0 || b == 0.0 {
        return (a + b).abs() <= 1e-12;
    }
    (a - b).abs() * 1e12 <= a.abs().min(b.abs())
}

pub fn fuzzy_f32(a: f32, b: f32) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a == b {
        return true;
    }
    if a.is_infinite() || b.is_infinite() {
        return false;
    }
    if a == 0.0 || b == 0.0 {
        return (a + b).abs() <= 1e-5;
    }
    (a - b).abs() * 100000.0 <= a.abs().min(b.abs())
}

impl Fuzzy for f64 {
    fn fuzzy_eq(&self, o: &f64) -> bool {
        fuzzy_f64(*self, *o)
    }
}
impl Fuzzy for f32 {
    fn fuzzy_eq(&self, o: &f32) -> bool {
        fuzzy_f32(*self, *o)
    }
}
impl<T: Fuzzy> Fuzzy for [T] {
    fn fuzzy_eq(&self, o: &[T]) -> bool {
        self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.fuzzy_eq(b))
    }
}
impl<T: Fuzzy> Fuzzy for Vec<T> {
    fn fuzzy_eq(&self, o: &Vec<T>) -> bool {
        self.as_slice().fuzzy_eq(o.as_slice())
    }
}
impl<T: Fuzzy> Fuzzy for Option<T> {
    fn fuzzy_eq(&self, o: &Option<T>) -> bool {
        match (self, o) {
            (Some(a), Some(b)) => a.fuzzy_eq(b),
            (None, None) => true,
            _ => false,
        }
    }
}

// ---- autoref dispatch, used by the macros ----------------------------------

#[doc(hidden)]
pub struct Probe<'a, T: ?Sized>(pub &'a T);

// Called as `(&&&Probe(v)).show_it()`: method lookup tries the receiver `&&&Probe`
// first, which a `&self` method of an impl for `&&Probe` takes; then `&&Probe` (an impl
// for `&Probe`), then `&Probe` (an impl for `Probe`). So the most specific impl sits on
// `&&Probe`, Debug on `&Probe`, and "no printer" on `Probe`.

#[doc(hidden)]
pub trait ShowExact {
    fn show_it(&self) -> String;
}
impl<T: Show + ?Sized> ShowExact for &&Probe<'_, T> {
    fn show_it(&self) -> String {
        self.0.show()
    }
}

#[doc(hidden)]
pub trait ShowDebug {
    fn show_it(&self) -> String;
}
impl<T: core::fmt::Debug + ?Sized> ShowDebug for &Probe<'_, T> {
    fn show_it(&self) -> String {
        format!("{:?}", self.0)
    }
}

#[doc(hidden)]
pub trait ShowNone {
    fn show_it(&self) -> String;
}
impl<T: ?Sized> ShowNone for Probe<'_, T> {
    fn show_it(&self) -> String {
        "<no Show or Debug for this type>".into()
    }
}

#[doc(hidden)]
pub struct Pair<'a, A: ?Sized, B: ?Sized>(pub &'a A, pub &'a B);

#[doc(hidden)]
pub trait EqFuzzy {
    fn eq_it(&self) -> bool;
}
impl<T: Fuzzy> EqFuzzy for &Pair<'_, T, T> {
    fn eq_it(&self) -> bool {
        self.0.fuzzy_eq(self.1)
    }
}

#[doc(hidden)]
pub trait EqPlain {
    fn eq_it(&self) -> bool;
}
impl<A: PartialEq<B> + ?Sized, B: ?Sized> EqPlain for Pair<'_, A, B> {
    fn eq_it(&self) -> bool {
        self.0 == self.1
    }
}

#[cfg(test)]
// the autoref calls below are the dispatch under test, not needless borrows
#[allow(clippy::needless_borrow, dead_code)]
mod tests {
    use super::*;

    #[test]
    fn doubles_as_g() {
        assert_eq!(show_f64(1.0), "1");
        assert_eq!(show_f64(0.1), "0.1");
        assert_eq!(show_f64(-1.5), "-1.5");
        assert_eq!(show_f64(1e21), "1e+21");
        assert_eq!(show_f64(123456.0), "123456");
        assert_eq!(show_f64(1234567.0), "1234567");
        assert_eq!(show_f64(0.0001), "0.0001");
        assert_eq!(show_f64(0.00001), "1e-05");
        assert_eq!(show_f64(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(show_f64(f64::NAN), "nan");
        assert_eq!(show_f64(f64::NEG_INFINITY), "-inf");
        assert_eq!(show_f32(0.1), "0.1");
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a\"b\\c\n\u{1}é"), "\"a\\\"b\\\\c\\n\\x01é\"");
    }

    #[test]
    fn fuzzy() {
        assert!(fuzzy_f64(0.1 + 0.2, 0.3));
        assert!(!fuzzy_f64(0.1, 0.1001));
        assert!(fuzzy_f64(f64::NAN, f64::NAN));
        assert!(fuzzy_f32(1.0, 1.000001));
    }

    #[test]
    fn dispatch() {
        assert_eq!((&&&Probe(&"x")).show_it(), "\"x\"");
        assert_eq!((&&&Probe(&1.0f64)).show_it(), "1");
        #[derive(Debug)]
        struct P(i32);
        assert_eq!((&&&Probe(&P(3))).show_it(), "P(3)");
        assert!((&&Pair(&(0.1 + 0.2), &0.3)).eq_it());
        assert!((&&Pair(&String::from("a"), &"a")).eq_it());
    }
}
