//! C's printf number formats, for messages dilc writes with snprintf: `%g` and `%.0f`.

/// printf's `%g`: six significant digits, fixed or scientific by the exponent, trailing
/// zeros dropped.
pub fn format_g(v: f64) -> String {
    format_g_prec(v, 6)
}

/// printf's `%.<p>g`.
pub fn format_g_prec(v: f64, p: usize) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan".into() } else { "nan".into() };
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf".into() } else { "inf".into() };
    }
    let p = p.max(1);
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    // the exponent after rounding to p significant digits
    let sci = format!("{:.*e}", p - 1, v);
    let (mant, exp) = sci.split_once('e').expect("{:e} has an exponent");
    let x: i32 = exp.parse().expect("an exponent");
    if x < -4 || x >= p as i32 {
        let m = strip_zeros(mant);
        let sign = if x < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", x.abs())
    } else {
        let decimals = (p as i32 - 1 - x).max(0) as usize;
        strip_zeros(&format!("{v:.decimals$}")).to_string()
    }
}

fn strip_zeros(s: &str) -> &str {
    if !s.contains('.') {
        return s;
    }
    let t = s.trim_end_matches('0');
    t.strip_suffix('.').unwrap_or(t)
}

/// printf's `%.0f`.
pub fn format_f0(v: f64) -> String {
    format!("{v:.0}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_matches_printf() {
        assert_eq!(format_g(10.0), "10");
        assert_eq!(format_g(0.5), "0.5");
        assert_eq!(format_g(1234567.0), "1.23457e+06");
        assert_eq!(format_g(0.0001), "0.0001");
        assert_eq!(format_g(0.00001), "1e-05");
        assert_eq!(format_g(100000.0), "100000");
        assert_eq!(format_g(-2.5), "-2.5");
        assert_eq!(format_g(999999.5), "1e+06");
    }
}
