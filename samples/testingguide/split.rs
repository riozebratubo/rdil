//! The C++ namespace `split` of testingguide, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `split::Bill` (dil2rdil)
#[derive(Clone)]
pub struct Bill {
    pub cents: i64,
    pub people: i32,
    pub tip_percent: i32,
}

#[allow(unreachable_code)]
impl Default for Bill {
    fn default() -> Self {
        Bill {
            cents: 0,
            people: 1,
            tip_percent: 0,
        }
    }
}

/// C++: `split::Split` (dil2rdil)
#[derive(Clone)]
pub struct Split {
    pub tip_cents: i64,
    pub total_cents: i64,
    pub shares: Vec<i64>,
}

#[allow(unreachable_code)]
impl Default for Split {
    fn default() -> Self {
        Split {
            tip_cents: 0,
            total_cents: 0,
            shares: Default::default(),
        }
    }
}

/// C++: `split::parse_amount` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn parse_amount(mut text: &str, cents: &mut i64) -> bool {
    let mut b: usize = 0;
    let mut e: usize = text.len();
    while (b < e) && (((text.as_bytes()[b]) as i32) == ((' ') as i32)) {
        b += 1;
    }
    while (e > b) && (((text.as_bytes()[e.wrapping_sub(1)]) as i32) == ((' ') as i32)) {
        e -= 1;
    }
    if b == e {
        return false;
    }
    let mut whole: i64 = 0;
    let mut frac: i64 = 0;
    let mut frac_digits: i32 = -1;
    let mut any_digit: bool = false;
    {
        let mut i: usize = b;
        while i < e {
            let mut ch: i8 = (text.as_bytes()[i]) as i8;
            if (((ch) as i32) == (('.') as i32)) || (((ch) as i32) == ((',') as i32)) {
                if frac_digits >= 0 {
                    return false;
                }
                frac_digits = 0;
            } else if (((ch) as i32) >= (('0') as i32)) && (((ch) as i32) <= (('9') as i32)) {
                any_digit = true;
                if frac_digits < 0 {
                    if whole > 1000000000000 {
                        return false;
                    }
                    whole = (whole * 10) + (((((ch) as i32) - (('0') as i32))) as i64);
                } else {
                    if ({ frac_digits += 1; frac_digits }) > 2 {
                        return false;
                    }
                    frac = (frac * 10) + (((((ch) as i32) - (('0') as i32))) as i64);
                }
            } else {
                return false;
            }
            i += 1;
        }
    }
    if !any_digit {
        return false;
    }
    if frac_digits == 1 {
        frac *= 10;
    }
    *cents = (whole * 100) + frac;
    return true;
}

/// C++: `split::format_cents` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn format_cents(mut cents: i64) -> String {
    let mut neg: bool = cents < 0;
    if neg {
        cents = -cents;
    }
    let mut out: String = format!("{}.", ((cents / 100).to_string()).as_str());
    let mut c: i64 = cents % 100;
    if c < 10 {
        out.push('0');
    }
    out.push_str(c.to_string().as_str());
    return if neg { format!("-{}", &out) } else { out.clone() };
}

/// C++: `split::compute` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn compute(b: &crate::split::Bill) -> crate::split::Split {
    let mut s = crate::split::Split::default();
    let mut people: i32 = if b.people < 1 { 1 } else { b.people };
    s.tip_cents = (((b.cents * ((b.tip_percent) as i64)) + 50)) / 100;
    s.total_cents = b.cents + s.tip_cents;
    let mut base: i64 = s.total_cents / ((people) as i64);
    let mut rest: i64 = s.total_cents % ((people) as i64);
    s.shares = vec![base; people as usize];
    {
        let mut i: i64 = 0;
        while i < rest {
            s.shares[(i) as usize] += 1;
            i += 1;
        }
    }
    return s.clone();
}

/// C++: `split::share_text` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn share_text(mut amount: &str, mut people: i32, mut tip_percent: i32) -> String {
    let mut cents: i64 = 0;
    if (people < 1) || (!(crate::split::parse_amount(amount, &mut cents))) {
        return String::new();
    }
    let s = crate::split::compute(&crate::split::Bill { cents, people, tip_percent });
    let (first, last) = (s.shares[0], *s.shares.last().unwrap_or(&s.shares[0]));
    if first == last {
        return format!("{} each", crate::split::format_cents(first));
    }
    let mut more: i32 = 0;
    while more < people && s.shares[more as usize] == first {
        more += 1;
    }
    format!("{} for {more}, {} for {}", crate::split::format_cents(first), crate::split::format_cents(last), people - more)
}
