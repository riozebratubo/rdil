//! The C++ namespace `calc` of calculatorsample, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `calc::kPi` (dil2rdil)
pub const KPI: f64 = 3.14159265358979323846;

/// C++: `calc::kE` (dil2rdil)
pub const KE: f64 = 2.71828182845904523536;

/// C++: `calc::Err` (dil2rdil)
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Err {
    #[default]
    None,
    Syntax,
    DivZero,
    Domain,
    Overflow,
}

/// C++: `calc::Result` (dil2rdil)
#[derive(Clone)]
pub struct Result {
    pub value: f64,
    pub err: crate::calc::Err,
}

#[allow(unreachable_code)]
impl Default for Result {
    fn default() -> Self {
        Result {
            value: 0.0,
            err: crate::calc::Err::None,
        }
    }
}

/// C++: `calc::is_digit_tok` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn is_digit_tok(mut t: &str) -> bool {
    return ((((t.len()) as u64) == 1) && (((t.as_bytes()[0]) as i32) >= (('0') as i32))) && (((t.as_bytes()[0]) as i32) <= (('9') as i32));
}

/// C++: `calc::is_num_tok` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn is_num_tok(mut t: &str) -> bool {
    return (crate::calc::is_digit_tok(t) || (t == ".")) || (t == "E");
}

/// C++: `calc::is_func_tok` (finished by hand)
pub fn is_func_tok(t: &str) -> bool {
    t.len() > 1 && t.ends_with('(')
}

/// C++: `calc::is_postfix_tok` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn is_postfix_tok(mut t: &str) -> bool {
    return ((((t == "%") || (t == "!")) || (t == "sq")) || (t == "cube")) || (t == "inv");
}

/// C++: `calc::is_const_tok` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn is_const_tok(mut t: &str) -> bool {
    return ((t == "pi") || (t == "e")) || (t == "Ans");
}

/// C++: `calc::is_infix_tok` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn is_infix_tok(mut t: &str) -> bool {
    return ((((t == "+") || (t == "-")) || (t == "*")) || (t == "/")) || (t == "^");
}

/// C++: `calc::ends_value` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn ends_value(mut t: &str) -> bool {
    return ((crate::calc::is_num_tok(t) || (t == ")")) || crate::calc::is_postfix_tok(t)) || crate::calc::is_const_tok(t);
}

/// C++: `calc::starts_value` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn starts_value(mut t: &str) -> bool {
    return ((crate::calc::is_num_tok(t) || (t == "(")) || crate::calc::is_func_tok(t)) || crate::calc::is_const_tok(t);
}

/// C++: `calc::Parser` (finished by hand: it holds the tokens by reference, which dil2rdil
/// leaves to a person)
struct Parser<'a> {
    t: &'a [String],
    i: usize,
    deg: bool,
    ans: f64,
    err: Err,
}

unsafe extern "C" {
    /// C's tgamma (libm): what the C++ calls, for the same digits
    fn tgamma(x: f64) -> f64;
}

impl Parser<'_> {
    fn at_end(&self) -> bool {
        self.i >= self.t.len()
    }

    fn peek(&self) -> &str {
        self.t.get(self.i).map_or("", String::as_str)
    }

    fn fail(&mut self, e: Err) {
        if self.err == Err::None {
            self.err = e;
        }
    }

    // expr := term (('+'|'-') term)*
    fn expr(&mut self) -> f64 {
        let mut v = self.term();
        while !self.at_end() && self.err == Err::None && (self.peek() == "+" || self.peek() == "-") {
            let plus = self.peek() == "+";
            self.i += 1;
            let r = self.term();
            v = if plus { v + r } else { v - r };
        }
        v
    }

    // term := unary (('*'|'/'|implicit) unary)*
    fn term(&mut self) -> f64 {
        let mut v = self.unary();
        while !self.at_end() && self.err == Err::None {
            let p = self.peek().to_string();
            if p == "*" || p == "/" {
                let mul = p == "*";
                self.i += 1;
                let r = self.unary();
                if !mul && r == 0.0 {
                    self.fail(Err::DivZero);
                    return 0.0;
                }
                v = if mul { v * r } else { v / r };
            } else if starts_value(&p) && self.i > 0 && ends_value(&self.t[self.i - 1]) {
                v *= self.unary();
            } else {
                break;
            }
        }
        v
    }

    // unary := ('-'|'+') unary | power
    fn unary(&mut self) -> f64 {
        if self.peek() == "-" {
            self.i += 1;
            return -self.unary();
        }
        if self.peek() == "+" {
            self.i += 1;
            return self.unary();
        }
        self.power()
    }

    // power := postfix ('^' unary)?  -- right associative, binds tighter than unary minus
    // on its left: -2^2 = -4, as a scientific calculator does.
    fn power(&mut self) -> f64 {
        let b = self.postfix();
        if self.peek() == "^" {
            self.i += 1;
            let x = self.unary();
            let r = b.powf(x);
            if r.is_nan() {
                self.fail(Err::Domain);
            }
            return r;
        }
        b
    }

    fn factorial(x: f64, e: &mut Err) -> f64 {
        if x < 0.0 && x == x.floor() {
            *e = Err::Domain;
            return 0.0;
        }
        if x > 170.5 {
            *e = Err::Overflow;
            return 0.0;
        }
        if x == x.floor() {
            let mut f = 1.0;
            for k in 2..=(x as i32) {
                f *= k as f64;
            }
            return f;
        }
        // SAFETY: a plain libm call.
        unsafe { tgamma(x + 1.0) }
    }

    fn postfix(&mut self) -> f64 {
        let mut v = self.primary();
        while !self.at_end() && self.err == Err::None {
            match self.peek() {
                "%" => v /= 100.0,
                "sq" => v = v * v,
                "cube" => v = v * v * v,
                "inv" => {
                    if v == 0.0 {
                        self.fail(Err::DivZero);
                        return 0.0;
                    }
                    v = 1.0 / v;
                }
                "!" => {
                    let mut e = Err::None;
                    v = Self::factorial(v, &mut e);
                    if e != Err::None {
                        self.fail(e);
                    }
                }
                _ => break,
            }
            self.i += 1;
        }
        v
    }

    fn number(&mut self) -> f64 {
        let mut s = String::new();
        while !self.at_end() && is_num_tok(self.peek()) {
            if self.peek() == "E" {
                s.push('e');
                self.i += 1;
                // The exponent's own sign belongs to it: 1E-5.
                if self.peek() == "-" || self.peek() == "+" {
                    s.push_str(self.peek());
                    self.i += 1;
                }
                continue;
            }
            s.push_str(self.peek());
            self.i += 1;
        }
        if s == "." || s.is_empty() {
            self.fail(Err::Syntax);
            return 0.0;
        }
        if s.ends_with(['e', '-', '+']) {
            s.push('0');
        }
        strtod(&s)
    }

    fn to_rad(&self, x: f64) -> f64 {
        if self.deg { x * (KPI / 180.0) } else { x }
    }

    fn from_rad(&self, x: f64) -> f64 {
        if self.deg { x * (180.0 / KPI) } else { x }
    }

    // Degrees land on the exact values where a person expects them: sin 180 is 0, cos 90
    // is 0, tan 45 is 1, and tan 90 has none.
    fn trig(&mut self, f: &str, x: f64) -> f64 {
        if self.deg && (f == "sin(" || f == "cos(" || f == "tan(") {
            let mut a = x % 360.0;
            if a < 0.0 {
                a += 360.0;
            }
            if f == "tan(" {
                if a % 180.0 == 90.0 {
                    self.fail(Err::Domain);
                    return 0.0;
                }
                if a % 180.0 == 0.0 {
                    return 0.0;
                }
                if a == 45.0 || a == 225.0 {
                    return 1.0;
                }
                if a == 135.0 || a == 315.0 {
                    return -1.0;
                }
            }
            let s = if f == "sin(" { a } else { a + 90.0 }; // cos is sin a quarter on
            let m = s % 360.0;
            if m == 0.0 || m == 180.0 {
                return 0.0;
            }
            if m == 90.0 {
                return 1.0;
            }
            if m == 270.0 {
                return -1.0;
            }
            if m == 30.0 || m == 150.0 {
                return 0.5;
            }
            if m == 210.0 || m == 330.0 {
                return -0.5;
            }
        }
        // pi in radians is not quite pi: sin pi comes out 1.2e-16, which is 0.
        if f == "sin(" || f == "cos(" {
            let v = if f == "sin(" { self.to_rad(x).sin() } else { self.to_rad(x).cos() };
            return if v.abs() < 1e-14 { 0.0 } else { v };
        }
        if f == "tan(" {
            let c = self.to_rad(x).cos();
            if c.abs() < 1e-15 {
                self.fail(Err::Domain);
                return 0.0;
            }
            return self.to_rad(x).tan();
        }
        if (x < -1.0 || x > 1.0) && f != "atan(" {
            self.fail(Err::Domain);
            return 0.0;
        }
        match f {
            "asin(" => self.from_rad(x.asin()),
            "acos(" => self.from_rad(x.acos()),
            _ => self.from_rad(x.atan()),
        }
    }

    fn apply(&mut self, f: &str, x: f64) -> f64 {
        match f {
            "sin(" | "cos(" | "tan(" | "asin(" | "acos(" | "atan(" => self.trig(f, x),
            "ln(" | "log(" | "log2(" => {
                if x <= 0.0 {
                    self.fail(Err::Domain);
                    return 0.0;
                }
                match f {
                    "ln(" => x.ln(),
                    "log(" => x.log10(),
                    _ => x.log2(),
                }
            }
            "sqrt(" => {
                if x < 0.0 {
                    self.fail(Err::Domain);
                    return 0.0;
                }
                x.sqrt()
            }
            "cbrt(" => x.cbrt(),
            "abs(" => x.abs(),
            "exp(" => x.exp(),
            "pow10(" => 10f64.powf(x),
            "pow2(" => 2f64.powf(x),
            // "(" alone: grouping.
            _ => x,
        }
    }

    fn primary(&mut self) -> f64 {
        if self.at_end() {
            self.fail(Err::Syntax);
            return 0.0;
        }
        let p = self.peek().to_string();
        if is_num_tok(&p) {
            return self.number();
        }
        match p.as_str() {
            "pi" => {
                self.i += 1;
                return KPI;
            }
            "e" => {
                self.i += 1;
                return KE;
            }
            "Ans" => {
                self.i += 1;
                return self.ans;
            }
            _ => {}
        }
        if p == "(" || is_func_tok(&p) {
            self.i += 1;
            let x = self.expr();
            if self.peek() == ")" {
                self.i += 1;
            } else if !self.at_end() {
                self.fail(Err::Syntax);
            }
            // An open parenthesis at the very end closes itself.
            return self.apply(&p, x);
        }
        self.fail(Err::Syntax);
        0.0
    }
}

/// C's strtod over what a number token makes (the whole text is a number here).
fn strtod(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}

/// C++: `calc::evaluate` (finished by hand)
pub fn evaluate(toks: &Vec<String>, degrees: bool, ans: f64) -> crate::calc::Result {
    let mut r = crate::calc::Result::default();
    if toks.is_empty() {
        return r;
    }
    let mut p = Parser { t: toks, i: 0, deg: degrees, ans, err: Err::None };
    r.value = p.expr();
    if p.err == Err::None && !p.at_end() {
        p.fail(Err::Syntax);
    }
    r.err = p.err;
    if r.err == Err::None {
        if r.value.is_nan() {
            r.err = Err::Domain;
        } else if r.value.is_infinite() {
            r.err = Err::Overflow;
        }
    }
    r
}

/// C++: `calc::preview` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn preview(mut toks: Vec<String>, mut degrees: bool, mut ans: f64) -> crate::calc::Result {
    while !toks.is_empty() && (((crate::calc::is_infix_tok(&(*toks.last_mut().expect("back() of an empty vector")))) || (((((*toks.last_mut().expect("back() of an empty vector"))).clone()).as_str()) == "E"))) {
        { toks.pop(); };
    }
    return crate::calc::evaluate(&toks, degrees, ans);
}

/// C++: `calc::has_operation` (finished by hand): whether the expression is more than a
/// number on its own, so a preview line would say something the main line does not.
pub fn has_operation(toks: &Vec<String>) -> bool {
    for (k, t) in toks.iter().enumerate() {
        if is_num_tok(t) || (t == "-" && k == 0) {
            continue;
        }
        return true;
    }
    false
}

/// C++: `calc::Separators` (dil2rdil)
#[derive(Clone)]
pub struct Separators {
    pub decimal: String,
    pub group: String,
}

#[allow(unreachable_code)]
impl Default for Separators {
    fn default() -> Self {
        Separators {
            decimal: ".".to_string(),
            group: ",".to_string(),
        }
    }
}

/// C++: `calc::separators` (finished by hand): the active language's separators, read off
/// the locale's own writing of 1000.5 so they follow whatever rdil_text::i18n has active.
pub fn separators() -> crate::calc::Separators {
    let mut s = crate::calc::Separators::default();
    let w = rdil_text::i18n::format_number(1000.5, 1); // "1,000.5", "1.000,5", "1 000,5"
    let Some(d) = w.rfind('5') else { return s };
    if w.len() < 6 || !w.starts_with('1') {
        return s; // native digits: keep the ASCII forms
    }
    let Some(z) = w.find("000") else { return s };
    if z + 3 > d {
        return s;
    }
    s.group = w[1..z].to_string();
    s.decimal = w[z + 3..d].to_string();
    // A no-break or narrow no-break space draws as a plain one: the display face need not
    // have either.
    if s.group == "\u{a0}" || s.group == "\u{202f}" || s.group == "\u{2009}" {
        s.group = " ".to_string();
    }
    if s.decimal.is_empty() {
        s.decimal = ".".to_string();
    }
    s
}

/// C's `%.{prec}e`: the mantissa Rust rounds the same way, the exponent written as C does
/// (a sign and at least two digits).
pub fn c_fmt_e(v: f64, prec: usize) -> String {
    let s = format!("{v:.prec$e}");
    let (man, ex) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = ex.parse().unwrap_or(0);
    format!("{man}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// C's `%.{prec}g`: %e or %f by the exponent, trailing zeros taken off.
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

/// C++: `calc::tokens_of` (finished by hand): a result as tokens: up to 12 significant
/// digits, the float noise of 0.1 + 0.2 rounded away, and E notation for the very large and
/// very small.
pub fn tokens_of(mut v: f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if v == 0.0 || v.abs() < 1e-300 {
        v = 0.0;
    }
    let a = v.abs();
    if a != 0.0 && (a >= 1e12 || a < 1e-9) {
        let s = c_fmt_e(v, 10);
        // Trim the mantissa's trailing zeros: 1.5000000000e+15 -> 1.5e15.
        let (man, ex) = s.split_once('e').unwrap_or((&s, "0"));
        let mut man = man.to_string();
        if man.contains('.') {
            while man.ends_with('0') {
                man.pop();
            }
            if man.ends_with('.') {
                man.pop();
            }
        }
        let e: i32 = ex.parse().unwrap_or(0);
        out.extend(man.chars().map(|c| c.to_string()));
        out.push("E".to_string());
        out.extend(e.to_string().chars().map(|c| c.to_string()));
        return out;
    }
    let mut s = c_fmt_g(v, 12);
    if s.contains('e') {
        // %.12g chose E itself (1e-5 .. 1e-9): twelve significant digits written out in full,
        // 0.0000012345.
        let places = (11 - a.log10().floor() as i32).min(24);
        s = format!("{v:.*}", places.max(0) as usize);
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_string();
    }
    out.extend(s.chars().map(|c| c.to_string()));
    out
}

/// C++: `calc::glyph` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn glyph(mut t: &str, sep: &crate::calc::Separators) -> String {
    if t == "." {
        return sep.decimal.clone();
    }
    if t == "*" {
        return "×".to_string();
    }
    if t == "/" {
        return "÷".to_string();
    }
    if t == "-" {
        return "−".to_string();
    }
    if t == "^" {
        return "^".to_string();
    }
    if t == "pi" {
        return "π".to_string();
    }
    if t == "sq" {
        return "²".to_string();
    }
    if t == "cube" {
        return "³".to_string();
    }
    if t == "inv" {
        return "⁻¹".to_string();
    }
    if t == "E" {
        return "E".to_string();
    }
    if t == "sqrt(" {
        return "√(".to_string();
    }
    if t == "cbrt(" {
        return "∛(".to_string();
    }
    if t == "asin(" {
        return "sin⁻¹(".to_string();
    }
    if t == "acos(" {
        return "cos⁻¹(".to_string();
    }
    if t == "atan(" {
        return "tan⁻¹(".to_string();
    }
    if t == "abs(" {
        return "abs(".to_string();
    }
    if t == "exp(" {
        return "e^(".to_string();
    }
    if t == "pow10(" {
        return "10^(".to_string();
    }
    if t == "pow2(" {
        return "2^(".to_string();
    }
    if t == "log2(" {
        return "log₂(".to_string();
    }
    return t.to_string();
}

/// C++: `calc::glyphs` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn glyphs(toks: &Vec<String>) -> Vec<String> {
    let mut sep = crate::calc::separators();
    let mut out: Vec<String> = Vec::new();
    out.reserve(toks.len());
    for t in toks.iter() {
        out.push(crate::calc::glyph(t, &sep));
    }
    return out.clone();
}

/// C++: `calc::suffixes` (finished by hand): the digit-group separator that follows each
/// token, or "": after an integer digit with a whole multiple of three integer digits still
/// to come.
pub fn suffixes(toks: &Vec<String>) -> Vec<String> {
    let sep = separators();
    let mut out = vec![String::new(); toks.len()];
    let mut k = 0;
    while k < toks.len() {
        if !is_digit_tok(&toks[k]) {
            k += 1;
            continue;
        }
        // An exponent's digits are not grouped.
        if k > 0 && (toks[k - 1] == "E" || (toks[k - 1] == "-" && k > 1 && toks[k - 2] == "E")) {
            while k < toks.len() && is_digit_tok(&toks[k]) {
                k += 1;
            }
            continue;
        }
        let mut end = k;
        while end < toks.len() && is_digit_tok(&toks[end]) {
            end += 1;
        }
        for j in k..end.saturating_sub(1) {
            if (end - j - 1) % 3 == 0 {
                out[j] = sep.group.clone();
            }
        }
        k = end;
        // The fraction after a decimal point stays ungrouped.
        if k < toks.len() && toks[k] == "." {
            k += 1;
            while k < toks.len() && is_digit_tok(&toks[k]) {
                k += 1;
            }
        }
    }
    out
}

/// C++: `calc::pretty` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn pretty(toks: &Vec<String>) -> String {
    let mut g: Vec<String> = crate::calc::glyphs(toks);
    let mut s: Vec<String> = crate::calc::suffixes(toks);
    let mut out: String = String::new();
    {
        let mut k: usize = 0;
        while k < (((g.len()) as u64) as usize) {
            out.push_str((format!("{}{}", &g[k], &s[k])).as_str());
            k += 1;
        }
    }
    return out.clone();
}

/// C++: `calc::format` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn format(mut v: f64) -> String {
    return crate::calc::pretty(&crate::calc::tokens_of(v));
}

/// C++: `calc::error_text` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn error_text(mut e: crate::calc::Err) -> String {
    match e.clone() {
        crate::calc::Err::DivZero => {
            return "Can't divide by zero".to_string();
        }
        crate::calc::Err::Domain => {
            return "Not a number".to_string();
        }
        crate::calc::Err::Overflow => {
            return "Too large".to_string();
        }
        crate::calc::Err::Syntax => {
            return "Incomplete expression".to_string();
        }
        _ => {
            return "".to_string();
        }
    }
}

/// C++: `calc::join` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn join(toks: &Vec<String>) -> String {
    let mut s: String = String::new();
    {
        let mut k: usize = 0;
        while k < (((toks.len()) as u64) as usize) {
            if k != 0 {
                s.push(' ');
            }
            s.push_str(&toks[k]);
            k += 1;
        }
    }
    return s.clone();
}

/// C++: `calc::split` (finished by hand): tokens from their text form (tokens never hold a
/// space).
pub fn split(s: &str) -> Vec<String> {
    s.split(' ').filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// C++: `calc::is_fun` (finished by hand): the numbers that throw confetti.
pub fn is_fun(v: f64) -> bool {
    const FUN: [f64; 5] = [42.0, 1337.0, 8008.0, 31337.0, 7777777.0];
    FUN.contains(&v) || (v - KPI).abs() < 1e-9 || (v - KE).abs() < 1e-9
}

/// C++: `calc::State` (dil2rdil)
#[derive(Clone)]
pub struct State {
    pub tokens: Vec<String>,
    pub just: bool,
    pub deg: bool,
    pub ans: String,
    pub mem: String,
}

#[allow(unreachable_code)]
impl Default for State {
    fn default() -> Self {
        State {
            tokens: Default::default(),
            just: false,
            deg: true,
            ans: "0".to_string(),
            mem: "".to_string(),
        }
    }
}

/// C++: `calc::Outcome` (dil2rdil)
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Outcome {
    #[default]
    Edited,
    Evaluated,
    Fun,
    Error,
    Ignored,
}

/// C++: `calc::Report` (dil2rdil)
#[derive(Clone)]
pub struct Report {
    pub outcome: crate::calc::Outcome,
    pub error: String,
    pub expr: String,
    pub raw: String,
}

#[allow(unreachable_code)]
impl Default for Report {
    fn default() -> Self {
        Report {
            outcome: crate::calc::Outcome::Edited,
            error: String::new(),
            expr: String::new(),
            raw: String::new(),
        }
    }
}

/// C++: `calc::raw_of` (finished by hand): %.17g, which reads back exactly.
pub fn raw_of(v: f64) -> String {
    c_fmt_g(v, 17)
}

/// C++: `calc::value_of` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn value_of(mut raw: &str) -> f64 {
    return if raw.is_empty() { 0.0 } else { raw.trim().parse::<f64>().unwrap_or(0.0) };
}

/// C++: `calc::literal_start` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn literal_start(t: &Vec<String>) -> usize {
    let mut j: usize = t.len();
    while j > 0 {
        let mut p: &str = &t[j.wrapping_sub(1)];
        if crate::calc::is_num_tok(p) {
            j -= 1;
        } else if ((((p == "-") || (p == "+"))) && (j >= 2)) && ((((t[j.wrapping_sub(2)]).clone()).as_str()) == "E") {
            j -= 1;
        } else {
            break;
        }
    }
    return j;
}

/// C++: `calc::literal_has` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn literal_has(t: &Vec<String>, mut what: &str) -> bool {
    {
        let mut k: usize = crate::calc::literal_start(t);
        while k < (((t.len()) as u64) as usize) {
            if (((t[k]).clone()).as_str()) == what {
                return true;
            }
            k += 1;
        }
    }
    return false;
}

/// C++: `calc::open_parens` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn open_parens(t: &Vec<String>) -> i32 {
    let mut n: i32 = 0;
    for p in t.iter() {
        if (p.clone().as_str() == "(") || crate::calc::is_func_tok(p) {
            n += 1;
        } else if p.clone().as_str() == ")" {
            n -= 1;
        }
    }
    return n;
}

/// C++: `calc::append_all` (finished by hand)
pub fn append_all(t: &mut Vec<String>, more: &Vec<String>) {
    t.extend(more.iter().cloned());
}

/// C++: `calc::paste` (finished by hand): text pasted in -- digits, either decimal mark,
/// the operators in their ASCII and their display forms. Group separators and spaces are
/// skipped; anything else ends the paste. Whether anything was taken.
pub fn paste(s: &mut crate::calc::State, text: &str) -> bool {
    let sep = separators();
    let mut got: Vec<String> = Vec::new();
    let mut k = 0;
    let b = text.as_bytes();
    let at = |k: usize, u: &str| text.get(k..).is_some_and(|r| r.starts_with(u)) && !u.is_empty();
    while k < b.len() {
        let ch = b[k];
        if ch.is_ascii_digit() {
            got.push((ch as char).to_string());
            k += 1;
        } else if at(k, &sep.decimal) {
            got.push(".".into());
            k += sep.decimal.len();
        } else if ch == b'.' {
            got.push(".".into());
            k += 1;
        } else if sep.group != " " && at(k, &sep.group) {
            k += sep.group.len();
        } else if matches!(ch, b' ' | b'\t' | b'\n' | b'\r') {
            k += 1;
        } else if b"+-*/^()%!".contains(&ch) {
            got.push((ch as char).to_string());
            k += 1;
        } else if ch == b'x' || ch == b'X' {
            got.push("*".into());
            k += 1;
        } else if ch == b'e' || ch == b'E' {
            got.push("E".into());
            k += 1;
        } else if at(k, "\u{d7}") {
            got.push("*".into());
            k += 2;
        } else if at(k, "\u{f7}") {
            got.push("/".into());
            k += 2;
        } else if at(k, "\u{2212}") {
            got.push("-".into());
            k += 3;
        } else if at(k, "\u{3c0}") {
            got.push("pi".into());
            k += 2;
        } else {
            break;
        }
    }
    if got.is_empty() {
        return false;
    }
    if s.just {
        s.tokens.clear();
    }
    s.just = false;
    append_all(&mut s.tokens, &got);
    true
}

thread_local! {
    /// the rand key's generator (C's rand(), seeded at start as main.cpp's srand)
    static RAND: std::cell::Cell<u64> = std::cell::Cell::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1);
}

fn rand_below(n: u64) -> u64 {
    RAND.with(|c| {
        // xorshift64*
        let mut x = c.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        c.set(x);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    })
}

/// C++: `calc::press` (finished by hand): one key. `id` is the token the key writes, or a
/// command: AC back neg = EE MC MR M+ M- rand root deg.
pub fn press(s: &mut crate::calc::State, id: &str) -> crate::calc::Report {
    let mut r = crate::calc::Report::default();
    let was_just = s.just;
    s.just = false;
    let ignored = |mut r: crate::calc::Report| {
        r.outcome = Outcome::Ignored;
        r
    };

    if id == "AC" {
        s.tokens.clear();
        return r;
    }
    if id == "back" {
        if was_just {
            s.tokens.clear();
        } else {
            s.tokens.pop();
        }
        return r;
    }
    if id == "deg" {
        s.deg = !s.deg;
        s.just = was_just;
        return r;
    }
    if id == "MC" {
        s.mem.clear();
        s.just = was_just;
        return r;
    }
    if id == "M+" || id == "M-" {
        let v = preview(s.tokens.clone(), s.deg, value_of(&s.ans));
        if v.err != Err::None || s.tokens.is_empty() {
            s.just = was_just;
            return ignored(r);
        }
        let m = value_of(&s.mem) + if id == "M+" { v.value } else { -v.value };
        s.mem = raw_of(m);
        s.just = was_just;
        return r;
    }

    // A value key after a result starts a new expression; an operator after a result
    // carries on from it.
    let starts_new = is_digit_tok(id) || matches!(id, "." | "pi" | "e" | "Ans" | "MR" | "rand" | "(");
    if was_just && starts_new {
        s.tokens.clear();
    }
    let t = &mut s.tokens;

    if is_func_tok(id) {
        if was_just && !t.is_empty() {
            // sin after a result is sin of the result.
            let mut w = vec![id.to_string()];
            w.extend(t.iter().cloned());
            w.push(")".into());
            *t = w;
            return r;
        }
        t.push(id.into());
        return r;
    }
    if is_digit_tok(id) {
        // A lone 0 does not take more zeros in front of a number: 007 is 7.
        let j = literal_start(t);
        if t.len() == j + 1 && t[j] == "0" {
            t.pop();
        }
        t.push(id.into());
        return r;
    }
    if id == "." {
        if literal_has(t, ".") || literal_has(t, "E") {
            return ignored(r);
        }
        if t.last().is_none_or(|l| !is_digit_tok(l)) {
            t.push("0".into());
        }
        t.push(".".into());
        return r;
    }
    if id == "EE" {
        if t.last().is_none_or(|l| !is_digit_tok(l)) || literal_has(t, "E") {
            return ignored(r);
        }
        t.push("E".into());
        return r;
    }
    if matches!(id, "pi" | "e" | "Ans") {
        t.push(id.into());
        return r;
    }
    if id == "MR" || id == "rand" {
        let v = if id == "MR" {
            if s.mem.is_empty() {
                return ignored(r);
            }
            value_of(&s.mem)
        } else {
            rand_below(1_000_000) as f64 / 1_000_000.0
        };
        let t = &mut s.tokens;
        // A number after a value is a product: say so, rather than run the digits together.
        if t.last().is_some_and(|l| ends_value(l)) {
            t.push("*".into());
        }
        let n = tokens_of(v);
        if n.first().is_some_and(|f| f == "-") {
            t.push("(".into());
            t.extend(n);
            t.push(")".into());
        } else {
            t.extend(n);
        }
        return r;
    }
    if is_infix_tok(id) {
        let Some(last) = t.last().cloned() else {
            if id == "-" {
                t.push("-".into());
                return r;
            }
            return ignored(r);
        };
        if last == "E" && (id == "-" || id == "+") {
            t.push(id.into());
            return r;
        }
        if is_infix_tok(&last) {
            // A minus after another operator is a sign; anything else replaces it.
            if id == "-" && last != "-" && last != "+" {
                t.push("-".into());
            } else {
                t.pop();
                match t.last() {
                    Some(b) if !is_infix_tok(b) && b != "(" && !is_func_tok(b) => t.push(id.into()),
                    None if id == "-" => t.push("-".into()),
                    _ => {}
                }
            }
            return r;
        }
        if last == "(" || is_func_tok(&last) {
            if id == "-" {
                t.push("-".into());
                return r;
            }
            return ignored(r);
        }
        t.push(id.into());
        return r;
    }
    if id == "root" {
        // x ʸ√ y is x to the 1/y: the key writes ^(1/ and the person the rest.
        if t.last().is_none_or(|l| !ends_value(l)) {
            return ignored(r);
        }
        t.extend(["^", "(", "1", "/"].map(String::from));
        return r;
    }
    if id == "(" {
        t.push("(".into());
        return r;
    }
    if id == ")" {
        if open_parens(t) <= 0 || t.last().is_none_or(|l| !ends_value(l)) {
            return ignored(r);
        }
        t.push(")".into());
        return r;
    }
    if is_postfix_tok(id) {
        if t.last().is_none_or(|l| !ends_value(l) || l == "E") {
            return ignored(r);
        }
        t.push(id.into());
        return r;
    }
    if id == "neg" {
        // ± turns the sign of the number at the end: a binary + and - swap, a leading or
        // unary minus comes and goes.
        let j = literal_start(t);
        if j == t.len() {
            if t.last().is_none_or(|l| !ends_value(l)) {
                t.push("-".into());
                return r;
            }
            return ignored(r);
        }
        if j > 0 && t[j - 1] == "-" {
            let unary = j == 1 || is_infix_tok(&t[j - 2]) || t[j - 2] == "(" || is_func_tok(&t[j - 2]);
            if unary {
                t.remove(j - 1);
            } else {
                t[j - 1] = "+".into();
            }
            return r;
        }
        if j > 0 && t[j - 1] == "+" {
            t[j - 1] = "-".into();
            return r;
        }
        t.insert(j, "-".into());
        return r;
    }
    if id == "=" {
        if t.is_empty() {
            return ignored(r);
        }
        if was_just {
            s.just = true;
            return ignored(r);
        }
        let mut full = t.clone();
        for _ in 0..open_parens(t) {
            full.push(")".into());
        }
        let v = evaluate(&full, s.deg, value_of(&s.ans));
        if v.err != Err::None {
            r.outcome = Outcome::Error;
            r.error = error_text(v.err);
            return r;
        }
        r.expr = join(&full);
        r.raw = raw_of(v.value);
        // What is shown is what is kept: the answer carries on as displayed, so 0.1 + 0.2 =
        // and then - 0.3 = is 0.
        let shown = tokens_of(v.value);
        let kept = evaluate(&shown, s.deg, 0.0).value;
        s.ans = raw_of(kept);
        s.tokens = shown;
        s.just = true;
        r.outcome = if is_fun(kept) { Outcome::Fun } else { Outcome::Evaluated };
        return r;
    }
    ignored(r)
}


// DIL's tests/apps-calculator/engine-test.cpp: parsing, precedence, degrees, formatting in
// three languages' separators, and the key machine. One test, as DIL's one main(): the
// language is rdil_text's, for the whole process.
#[cfg(test)]
mod engine_test {
    use super::*;

    fn eval_in(spaced: &str, deg: bool) -> String {
        let r = evaluate(&split(spaced), deg, 0.0);
        if r.err != Err::None {
            return format!("ERR:{}", error_text(r.err));
        }
        format(r.value)
    }

    fn eval(spaced: &str) -> String {
        eval_in(spaced, true)
    }

    fn keys(seq: &str, s: &mut State) -> (String, Report) {
        let mut r = Report::default();
        for id in split(seq) {
            r = press(s, &id);
        }
        (pretty(&s.tokens), r)
    }

    fn k(seq: &str, s: &mut State) -> String {
        keys(seq, s).0
    }

    #[test]
    fn engine() {
        // the locale tables, as the app's start registers them (DIL stubbed format_number)
        for d in rdil_text::tables::loc::ALL {
            rdil_text::locale::register(d);
        }
        rdil_text::i18n::set_language("en");
        let cases: &[(&str, String, &str)] = &[
            // precedence and the forms around it
            ("2+3*4", eval("2 + 3 * 4"), "14"),
            ("(2+3)*4", eval("( 2 + 3 ) * 4"), "20"),
            ("-2^2", eval("- 2 ^ 2"), "\u{2212}4"),
            ("2^3^2", eval("2 ^ 3 ^ 2"), "512"),
            ("2^-1", eval("2 ^ - 1"), "0.5"),
            ("implicit 2pi", eval("2 pi"), "6.28318530718"),
            ("implicit 3(4)", eval("3 ( 4 )"), "12"),
            ("open paren closes", eval("( 2 + 3"), "5"),
            ("50%", eval("5 0 %"), "0.5"),
            ("5!", eval("5 !"), "120"),
            ("0.5!", eval("0 . 5 !"), "0.886226925453"),
            ("3 sq", eval("3 sq"), "9"),
            ("2 cube", eval("2 cube"), "8"),
            ("4 inv", eval("4 inv"), "0.25"),
            ("0.1+0.2", eval("0 . 1 + 0 . 2"), "0.3"),
            ("1/3", eval("1 / 3"), "0.333333333333"),
            ("div 0", eval("1 / 0"), "ERR:Can't divide by zero"),
            ("sqrt -1", eval("sqrt( - 1 )"), "ERR:Not a number"),
            ("ln 0", eval("ln( 0 )"), "ERR:Not a number"),
            ("171!", eval("1 7 1 !"), "ERR:Too large"),
            ("1E3", eval("1 E 3"), "1,000"),
            ("1E-3", eval("1 E - 3"), "0.001"),
            ("dangling", eval("2 +"), "ERR:Incomplete expression"),
            // degrees land exactly; radians do not pretend to
            ("sin 30", eval("sin( 3 0 )"), "0.5"),
            ("sin 180", eval("sin( 1 8 0 )"), "0"),
            ("cos 90", eval("cos( 9 0 )"), "0"),
            ("tan 45", eval("tan( 4 5 )"), "1"),
            ("tan 90", eval("tan( 9 0 )"), "ERR:Not a number"),
            ("asin 1", eval("asin( 1 )"), "90"),
            ("sin pi rad", eval_in("sin( pi )", false), "0"),
            ("cos pi rad", eval_in("cos( pi )", false), "\u{2212}1"),
            ("log 1000", eval("log( 1 0 0 0 )"), "3"),
            ("ln e", eval("ln( e )"), "1"),
            ("exp 0", eval("exp( 0 )"), "1"),
            ("pow10 3", eval("pow10( 3 )"), "1,000"),
            ("cbrt 27", eval("cbrt( 2 7 )"), "3"),
            ("8 root 3", eval("8 ^ ( 1 / 3 )"), "2"),
            // formatting
            ("grouping", format(1234567.25), "1,234,567.25"),
            ("negative", format(-1234.5), "\u{2212}1,234.5"),
            ("big", format(1.5e15), "1.5E15"),
            ("small", format(1.25e-12), "1.25E\u{2212}12"),
            ("tiny fixed", format(0.0000012345), "0.0000012345"),
            ("12 digits", format(123456789012.0), "123,456,789,012"),
            ("neg zero", format(-0.0), "0"),
        ];
        let mut failed = Vec::new();
        let mut check = |what: &str, got: String, want: &str| {
            if got != want {
                failed.push(format!("{what}: got [{got}] want [{want}]"));
            }
        };
        for (what, got, want) in cases {
            check(what, got.clone(), want);
        }

        // other languages' separators, as the locale writes 1000.5
        rdil_text::i18n::set_language("de");
        check("de", format(1234567.25), "1.234.567,25");
        rdil_text::i18n::set_language("fr");
        check("fr", format(1234.5), "1 234,5");
        rdil_text::i18n::set_language("en");

        // the key machine
        check("typing", k("1 2 3 4 . 5", &mut State::default()), "1,234.5");
        {
            let mut s = State::default();
            let (_, r) = keys("2 + 3 * 4 =", &mut s);
            check("= result", pretty(&s.tokens), "14");
            check("= expr", r.expr.clone(), "2 + 3 * 4");
            check("then digit starts anew", k("5", &mut s), "5");
        }
        {
            let mut s = State::default();
            k("9 =", &mut s);
            check("operator carries on", k("+ 1", &mut s), "9+1");
        }
        {
            let mut s = State::default();
            k("3 0 =", &mut s);
            check("func wraps result", k("sin(", &mut s), "sin(30)");
        }
        {
            let mut s = State::default();
            check("op replaces op", k("5 + *", &mut s), "5\u{d7}");
            check("minus after op is a sign", k("-", &mut s), "5\u{d7}\u{2212}");
        }
        check("one dot", k("1 . 2 .", &mut State::default()), "1.2");
        check("leading dot", k(".", &mut State::default()), "0.");
        check("leading zero", k("0 0 7", &mut State::default()), "7");
        {
            let mut s = State::default();
            check("neg", k("5 neg", &mut s), "\u{2212}5");
            check("neg back", k("neg", &mut s), "5");
            check("neg binary", k("3 - 5 neg", &mut State::default()), "3+5");
        }
        {
            let mut s = State::default();
            check("close needs open", k("2 )", &mut s), "2");
            check("back", k("+ 3 back", &mut s), "2+");
        }
        {
            let mut s = State::default();
            let (_, r) = keys("6 * 7 =", &mut s);
            check("fun 42", if r.outcome == Outcome::Fun { "fun" } else { "plain" }.to_string(), "fun");
            let (_, r) = keys("1 / 0 =", &mut s);
            check("error", r.error.clone(), "Can't divide by zero");
        }
        {
            let mut s = State::default();
            k("0 . 1 + 0 . 2 = - 0 . 3 =", &mut s);
            check("kept as shown", pretty(&s.tokens), "0");
        }
        {
            let mut s = State::default();
            k("5 M+ AC 2 * MR", &mut s);
            check("memory", pretty(&s.tokens), "2\u{d7}5");
        }
        {
            let mut s = State::default();
            k("8 root 3 =", &mut s);
            check("root key", pretty(&s.tokens), "2");
        }
        check("EE", k("2 EE - 3", &mut State::default()), "2E\u{2212}3");

        assert!(failed.is_empty(), "{} of the checks failed:\n{}", failed.len(), failed.join("\n"));
    }
}
