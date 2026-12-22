//! SVG, compiled at build time into what a vector icon holds (dil/compiler/dil_svg.cpp's
//! compile_svg; its C++ writer is the emitter's, R3).
//!
//! An icon a person draws in an editor is an SVG, and the phone should not have to know
//! that: rdilc reads the file, keeps the shapes it draws -- every command of every path made
//! absolute and reduced to moves, lines and cubics, every transform applied, every colour
//! and stroke setting resolved.
//!
//! The subset is what an icon set uses: svg, g, path, rect, circle, ellipse, line, polyline
//! and polygon; fill, stroke, stroke-width, -linecap, -linejoin, -miterlimit, fill-rule and
//! the three opacities, as attributes, in `style` or in a <style> sheet; transform; a
//! viewBox. Anything else that would change what is drawn is an error that says so.
//!
//! The file is read as bytes, as dilc reads it; the C library's number readers (strtod,
//! strtol) are mirrored where dilc uses them, so the same text gives the same numbers.

use std::collections::BTreeMap;
use std::f64::consts::PI;

/// One drawn shape. The operations are 0 move, 1 line, 2 cubic, 3 close.
#[derive(Clone, Debug)]
pub struct SvgPath {
    pub ops: Vec<u8>,
    pub pts: Vec<f32>,
    /// 0xAABBGGRR; alpha 0 is not painted
    pub fill: u32,
    pub stroke: u32,
    pub stroke_width: f32,
    pub miter_limit: f32,
    /// butt, square, round
    pub cap: u8,
    /// miter, bevel, round
    pub join: u8,
    pub even_odd: u8,
}

impl Default for SvgPath {
    fn default() -> Self {
        SvgPath { ops: Vec::new(), pts: Vec::new(), fill: 0, stroke: 0, stroke_width: 0.0, miter_limit: 4.0, cap: 0, join: 0, even_odd: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SvgIcon {
    pub vb_x: f32,
    pub vb_y: f32,
    pub vb_w: f32,
    pub vb_h: f32,
    /// in dp: what the file says, or the viewBox's size
    pub width: f32,
    pub height: f32,
    pub paths: Vec<SvgPath>,
}

struct Failure {
    line: i32,
    what: String,
}

type R<T> = Result<T, Failure>;

fn fail<T>(line: i32, what: impl Into<String>) -> R<T> {
    Err(Failure { line, what: what.into() })
}

/// C's isspace, in the C locale.
fn isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// C's strtod: the value of the longest number at the front of `s` (after white space),
/// and how many bytes it took; 0 taken for none.
fn strtod(s: &[u8]) -> (f64, usize) {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut i = 0;
    while isspace(at(i)) {
        i += 1;
    }
    let start = i;
    let neg = at(i) == b'-';
    if at(i) == b'-' || at(i) == b'+' {
        i += 1;
    }
    let low = |k: usize, w: &[u8]| (0..w.len()).all(|j| at(k + j).to_ascii_lowercase() == w[j]);
    let sign = |v: f64| if neg { -v } else { v };
    if low(i, b"inf") {
        let n = if low(i, b"infinity") { 8 } else { 3 };
        return (sign(f64::INFINITY), i + n);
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
        return (sign(f64::NAN), k);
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
        return (sign(m * 2f64.powi(exp.clamp(-2000, 2000) as i32)), k);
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
    let text = std::str::from_utf8(&s[start..k]).expect("ascii");
    // (Rust reads "1." and ".5" as C does; a leading '+' too.)
    (text.parse::<f64>().unwrap_or(0.0), k)
}

/// C's strtol in base 10 or 16, saturated (a 32-bit long, as on Windows).
fn strtol(s: &[u8], base: u32) -> i64 {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut i = 0;
    while isspace(at(i)) {
        i += 1;
    }
    let neg = at(i) == b'-';
    if at(i) == b'-' || at(i) == b'+' {
        i += 1;
    }
    if base == 16 && at(i) == b'0' && (at(i + 1) == b'x' || at(i + 1) == b'X') && at(i + 2).is_ascii_hexdigit() {
        i += 2;
    }
    let mut v: i64 = 0;
    while let Some(d) = (at(i) as char).to_digit(base) {
        v = (v * base as i64 + d as i64).min(1 << 40);
        i += 1;
    }
    let v = if neg { -v } else { v };
    v.clamp(i32::MIN as i64, i32::MAX as i64)
}

fn trim(s: &[u8]) -> &[u8] {
    let (mut a, mut b) = (0, s.len());
    while a < b && isspace(s[a]) {
        a += 1;
    }
    while b > a && isspace(s[b - 1]) {
        b -= 1;
    }
    &s[a..b]
}

// ---- XML ----
//
// Enough of it for a file an editor wrote: elements, attributes in either kind of quote,
// the five entities and numeric references, comments, processing instructions, a DOCTYPE
// and CDATA -- the last three skipped, as text is, because nothing here draws any.

#[derive(Default)]
struct Node {
    /// without a namespace prefix
    name: String,
    /// as written, "" for none
    prefix: String,
    /// a prefix not bound to SVG's namespace
    foreign: bool,
    attrs: Vec<(String, Vec<u8>)>,
    kids: Vec<Node>,
    line: i32,
    /// a <style>'s CSS; other text is not kept
    text: Vec<u8>,
}

impl Node {
    fn attr(&self, n: &str) -> Option<&[u8]> {
        self.attrs.iter().find(|a| a.0 == n).map(|a| a.1.as_slice())
    }
}

struct Xml<'a> {
    s: &'a [u8],
    i: usize,
    line: i32,
    /// the DOCTYPE's own
    entities: BTreeMap<Vec<u8>, Vec<u8>>,
}

fn name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' || c == b':'
}

impl Xml<'_> {
    fn parse(&mut self) -> R<Node> {
        let mut root = None;
        self.skip_misc()?;
        while self.i < self.s.len() {
            if self.s[self.i] != b'<' {
                return fail(self.line, "expected an element");
            }
            if root.is_some() {
                return fail(self.line, "more than one root element");
            }
            root = Some(self.element(0, vec!["svg".into()])?);
            self.skip_misc()?;
        }
        match root {
            Some(r) => Ok(r),
            None => fail(self.line, "no element in the file"),
        }
    }

    fn at(&self, lit: &[u8]) -> bool {
        self.s[self.i..].starts_with(lit)
    }

    fn bump(&mut self) {
        if self.s[self.i] == b'\n' {
            self.line += 1;
        }
        self.i += 1;
    }

    fn skip_to(&mut self, lit: &[u8], what: &str) -> R<()> {
        while self.i < self.s.len() && !self.at(lit) {
            self.bump();
        }
        if self.i >= self.s.len() {
            return fail(self.line, format!("unterminated {what}"));
        }
        for _ in 0..lit.len() {
            self.bump();
        }
        Ok(())
    }

    fn skip_space(&mut self) {
        while self.i < self.s.len() && isspace(self.s[self.i]) {
            self.bump();
        }
    }

    /// Everything between elements that is not one: text, comments, `<?...?>`,
    /// `<!DOCTYPE ...>` (with an internal subset in brackets) and CDATA.
    fn skip_misc(&mut self) -> R<()> {
        loop {
            while self.i < self.s.len() && self.s[self.i] != b'<' {
                self.bump();
            }
            if self.i >= self.s.len() {
                return Ok(());
            }
            if self.at(b"<!--") {
                self.skip_to(b"-->", "comment")?;
            } else if self.at(b"<?") {
                self.skip_to(b"?>", "processing instruction")?;
            } else if self.at(b"<![CDATA[") {
                self.skip_to(b"]]>", "CDATA section")?;
            } else if self.at(b"<!") {
                let from = self.i;
                let mut depth = 0;
                while self.i < self.s.len() {
                    let c = self.s[self.i];
                    if c == b'[' {
                        depth += 1;
                    }
                    if c == b']' {
                        depth -= 1;
                    }
                    self.bump();
                    if c == b'>' && depth <= 0 {
                        break;
                    }
                }
                let decl = self.s[from..self.i].to_vec();
                self.read_entities(&decl);
            } else {
                return Ok(());
            }
        }
    }

    /// The `<!ENTITY name "value">` lines of a DOCTYPE's internal subset, as Illustrator
    /// writes them (`xmlns="&ns_svg;"`): dilc review 2026-10-19.
    fn read_entities(&mut self, decl: &[u8]) {
        let mut k = 0;
        while let Some(f) = find(decl, b"<!ENTITY", k) {
            k = f + 8;
            while k < decl.len() && isspace(decl[k]) {
                k += 1;
            }
            if k < decl.len() && decl[k] == b'%' {
                continue; // a parameter entity: nothing an attribute names
            }
            let nb = k;
            while k < decl.len() && name_char(decl[k]) {
                k += 1;
            }
            let nm = decl[nb..k].to_vec();
            while k < decl.len() && isspace(decl[k]) {
                k += 1;
            }
            if nm.is_empty() || k >= decl.len() || (decl[k] != b'"' && decl[k] != b'\'') {
                continue; // SYSTEM / PUBLIC: an outside file, not read
            }
            let q = decl[k];
            let Some(ve) = decl[k + 1..].iter().position(|&c| c == q).map(|p| p + k + 1) else { return };
            self.entities.insert(nm, decl[k + 1..ve].to_vec());
            k = ve + 1;
        }
    }

    fn decode(&self, v: &[u8], line: i32, nest: i32) -> R<Vec<u8>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < v.len() {
            if v[i] != b'&' {
                out.push(v[i]);
                i += 1;
                continue;
            }
            let Some(semi) = v[i..].iter().position(|&c| c == b';').map(|p| p + i) else {
                return fail(line, "an '&' with no ';'");
            };
            let ent = &v[i + 1..semi];
            if let Some(own) = self.entities.get(ent) {
                if nest > 8 {
                    return fail(line, format!("the entity &{}; refers to itself", lossy(ent)));
                }
                out.extend(self.decode(own, line, nest + 1)?);
            } else {
                match ent {
                    b"amp" => out.push(b'&'),
                    b"lt" => out.push(b'<'),
                    b"gt" => out.push(b'>'),
                    b"quot" => out.push(b'"'),
                    b"apos" => out.push(b'\''),
                    _ if !ent.is_empty() && ent[0] == b'#' => {
                        let cp = if ent.len() > 1 && (ent[1] == b'x' || ent[1] == b'X') { strtol(&ent[2..], 16) } else { strtol(&ent[1..], 10) };
                        out.push(if cp > 0 && cp < 128 { cp as u8 } else { b'?' });
                    }
                    _ => return fail(line, format!("an entity, &{};, that is not defined", lossy(ent))),
                }
            }
            i = semi + 1;
        }
        Ok(out)
    }

    fn name(&mut self) -> R<String> {
        let from = self.i;
        while self.i < self.s.len() && name_char(self.s[self.i]) {
            self.bump();
        }
        if self.i == from {
            return fail(self.line, "expected a name");
        }
        Ok(lossy(&self.s[from..self.i]))
    }

    /// `svg_prefixes`: the prefixes bound to SVG's namespace here -- `svg` always, and any
    /// `xmlns:x="http://www.w3.org/2000/svg"` above or on the element (dilc review
    /// 2026-10-19).
    fn element(&mut self, depth: i32, mut svg_prefixes: Vec<String>) -> R<Node> {
        if depth > 64 {
            return fail(self.line, "elements nested more than 64 deep");
        }
        let mut n = Node { line: self.line, ..Node::default() };
        self.bump(); // '<'
        let mut full = self.name()?;
        if let Some(colon) = full.find(':') {
            // `svg:path` is a path; `inkscape:foo` is somebody else's.
            n.prefix = full[..colon].to_string();
            full = full[colon + 1..].to_string();
        }
        n.name = full;

        loop {
            self.skip_space();
            if self.i >= self.s.len() {
                return fail(self.line, format!("unterminated <{}>", n.name));
            }
            if self.at(b"/>") {
                self.bump();
                self.bump();
                n.foreign = !n.prefix.is_empty() && !svg_prefixes.contains(&n.prefix);
                return Ok(n);
            }
            if self.s[self.i] == b'>' {
                self.bump();
                break;
            }
            let key = self.name()?;
            self.skip_space();
            if self.i >= self.s.len() || self.s[self.i] != b'=' {
                return fail(self.line, format!("attribute '{key}' has no value"));
            }
            self.bump();
            self.skip_space();
            if self.i >= self.s.len() || (self.s[self.i] != b'"' && self.s[self.i] != b'\'') {
                return fail(self.line, format!("attribute '{key}' is not quoted"));
            }
            let q = self.s[self.i];
            self.bump();
            let (from, at_line) = (self.i, self.line);
            while self.i < self.s.len() && self.s[self.i] != q {
                self.bump();
            }
            if self.i >= self.s.len() {
                return fail(at_line, format!("unterminated attribute '{key}'"));
            }
            let raw = self.s[from..self.i].to_vec();
            self.bump(); // the quote

            if let Some(px) = key.strip_prefix("xmlns:") {
                // Bound to SVG's namespace, this prefix is SVG from here down. An entity never
                // declared: not SVG's, and not drawn.
                let uri = if raw.contains(&b'&') { self.decode(&raw, at_line, 0).unwrap_or_default() } else { raw };
                if uri == b"http://www.w3.org/2000/svg" {
                    svg_prefixes.push(px.to_string());
                }
            }
            // xlink:, inkscape:, xmlns: are not drawn; nor is xmlns itself, which may name an
            // entity that is never declared.
            else if !key.contains(':') && key != "xmlns" {
                let v = self.decode(&raw, at_line, 0)?;
                n.attrs.push((key, v));
            }
        }
        n.foreign = !n.prefix.is_empty() && !svg_prefixes.contains(&n.prefix);

        // A <style>'s text is its CSS, kept (dilc review 2026-10-21c #3): CDATA as written,
        // the rest with its entities decoded.
        if n.name == "style" && !n.foreign {
            let mut chunk = Vec::new();
            let mut chunk_line = self.line;
            loop {
                if self.i >= self.s.len() {
                    return fail(self.line, "<style> is never closed");
                }
                if self.at(b"<![CDATA[") {
                    n.text.extend(self.decode(&chunk, chunk_line, 0)?);
                    chunk.clear();
                    self.i += 9;
                    let Some(e) = find(self.s, b"]]>", self.i) else { return fail(self.line, "unterminated CDATA section") };
                    n.text.extend_from_slice(&self.s[self.i..e]);
                    while self.i < e + 3 {
                        self.bump();
                    }
                    chunk_line = self.line;
                } else if self.at(b"<!--") {
                    n.text.extend(self.decode(&chunk, chunk_line, 0)?);
                    chunk.clear();
                    self.skip_to(b"-->", "comment")?;
                    chunk_line = self.line;
                } else if self.at(b"</") {
                    n.text.extend(self.decode(&chunk, chunk_line, 0)?);
                    break;
                } else if self.s[self.i] == b'<' {
                    return fail(self.line, "an element inside <style>");
                } else {
                    chunk.push(self.s[self.i]);
                    self.bump();
                }
            }
        }

        // Content: elements and things to skip, until the matching close.
        loop {
            self.skip_misc()?;
            if self.i >= self.s.len() {
                return fail(self.line, format!("<{}> is never closed", n.name));
            }
            if self.at(b"</") {
                self.bump();
                self.bump();
                let mut close = self.name()?;
                if let Some(c2) = close.find(':') {
                    close = close[c2 + 1..].to_string();
                }
                self.skip_space();
                if self.i >= self.s.len() || self.s[self.i] != b'>' {
                    return fail(self.line, "expected '>'");
                }
                self.bump();
                if close != n.name {
                    return fail(self.line, format!("</{close}> closes <{}>", n.name));
                }
                return Ok(n);
            }
            let kid = self.element(depth + 1, svg_prefixes.clone())?;
            n.kids.push(kid);
        }
    }
}

fn find(h: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > h.len() {
        return None;
    }
    h[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

// ---- Numbers, lengths, colours, transforms ----

#[derive(Clone, Copy)]
struct Mat {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Default for Mat {
    fn default() -> Self {
        Mat { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 }
    }
}

impl Mat {
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// self * n: n is applied first.
    fn mul(&self, n: &Mat) -> Mat {
        Mat {
            a: self.a * n.a + self.c * n.b,
            b: self.b * n.a + self.d * n.b,
            c: self.a * n.c + self.c * n.d,
            d: self.b * n.c + self.d * n.d,
            e: self.a * n.e + self.c * n.f + self.e,
            f: self.b * n.e + self.d * n.f + self.f,
        }
    }

    fn scale(&self) -> f64 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
}

/// Reads numbers the way SVG lets them be written: "1.5.5" is two, "-1-2" is two, and a
/// comma is a space. Past the end (or at a NUL, as C's string would) it reads 0.
struct Scan<'a> {
    s: &'a [u8],
    p: usize,
    line: i32,
}

impl Scan<'_> {
    fn c(&self, k: usize) -> u8 {
        self.s.get(self.p + k).copied().unwrap_or(0)
    }
    fn skip(&mut self) {
        while self.c(0) != 0 && (isspace(self.c(0)) || self.c(0) == b',') {
            self.p += 1;
        }
    }
    fn skip_space(&mut self) {
        while self.c(0) != 0 && isspace(self.c(0)) {
            self.p += 1;
        }
    }
    fn end(&mut self) -> bool {
        self.skip();
        self.c(0) == 0
    }
    fn number_ahead(&mut self) -> bool {
        self.skip();
        matches!(self.c(0), b'-' | b'+' | b'.') || self.c(0).is_ascii_digit()
    }
    fn number(&mut self) -> R<f64> {
        self.skip();
        let s = self.p;
        if self.c(0) == b'-' || self.c(0) == b'+' {
            self.p += 1;
        }
        let mut digits = false;
        while self.c(0).is_ascii_digit() {
            self.p += 1;
            digits = true;
        }
        if self.c(0) == b'.' {
            self.p += 1;
            while self.c(0).is_ascii_digit() {
                self.p += 1;
                digits = true;
            }
        }
        if !digits {
            // (what is left of the C string, cut at 12 bytes)
            let rest = &self.s[s.min(self.s.len())..];
            let rest = &rest[..rest.iter().position(|&c| c == 0).unwrap_or(rest.len())];
            return fail(self.line, format!("a number was expected here: '{}'", lossy(&rest[..rest.len().min(12)])));
        }
        if (self.c(0) == b'e' || self.c(0) == b'E') && (self.c(1).is_ascii_digit() || ((self.c(1) == b'-' || self.c(1) == b'+') && self.c(2).is_ascii_digit())) {
            self.p += 2;
            while self.c(0).is_ascii_digit() {
                self.p += 1;
            }
        }
        Ok(strtod(&self.s[s..self.p]).0)
    }
    /// An arc's flag: one character, with nothing needed after it.
    fn flag(&mut self) -> R<bool> {
        self.skip();
        if self.c(0) != b'0' && self.c(0) != b'1' {
            return fail(self.line, "an arc flag, 0 or 1, was expected here");
        }
        self.p += 1;
        Ok(self.s[self.p - 1] == b'1')
    }
}

/// A length: a number and, optionally, a unit, in dp (a CSS pixel is one).
fn length(text: &[u8], line: i32, what: &str) -> R<f64> {
    let t = trim(text);
    let (v, used) = strtod(t);
    if used == 0 {
        return fail(line, format!("{what} '{}' is not a length", lossy(t)));
    }
    let unit = trim(&t[used..]);
    match unit {
        b"" | b"px" => Ok(v),
        b"pt" => Ok(v * 96.0 / 72.0),
        b"pc" => Ok(v * 16.0),
        b"mm" => Ok(v * 96.0 / 25.4),
        b"cm" => Ok(v * 96.0 / 2.54),
        b"in" => Ok(v * 96.0),
        _ => fail(line, format!("{what} '{}' uses a unit, '{}', that an icon cannot resolve at build time; write it in px", lossy(t), lossy(unit))),
    }
}

/// CSS Color 4's named colours, all 148 (dilc review 2026-10-19).
const NAMED: [(&str, u32); 148] = [
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("grey", 0x808080),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

fn pack(r: i64, g: i64, b: i64, a: i64) -> u32 {
    let c = |v: i64| v.clamp(0, 255) as u32;
    c(r) | (c(g) << 8) | (c(b) << 16) | (c(a) << 24)
}

/// C's lround: half away from zero, saturated as MSVC's long is.
fn lround(v: f64) -> i64 {
    if v.is_nan() {
        return i32::MIN as i64;
    }
    v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i64
}

/// A paint. `none` is alpha 0; currentColor is black, which the tint the icon is drawn
/// with replaces anyway.
fn colour(text: &[u8], line: i32, what: &str) -> R<u32> {
    let t = trim(text);
    let low = t.to_ascii_lowercase();
    let not_colour = || fail(line, format!("{what} '{}' is not a colour", lossy(t)));
    if low == b"none" || low == b"transparent" {
        return Ok(0);
    }
    if low == b"currentcolor" {
        return Ok(pack(0, 0, 0, 255));
    }
    if t.first() == Some(&b'#') {
        let n = t.len() - 1;
        let mut v = [0i64; 8];
        for i in 0..n.min(8) {
            match (t[i + 1] as char).to_digit(16) {
                Some(d) => v[i] = d as i64,
                None => return not_colour(),
            }
        }
        return match n {
            3 | 4 => Ok(pack(v[0] * 17, v[1] * 17, v[2] * 17, if n == 4 { v[3] * 17 } else { 255 })),
            6 | 8 => Ok(pack(v[0] * 16 + v[1], v[2] * 16 + v[3], v[4] * 16 + v[5], if n == 8 { v[6] * 16 + v[7] } else { 255 })),
            _ => not_colour(),
        };
    }
    if low.starts_with(b"rgb(") || low.starts_with(b"rgba(") {
        let open = low.iter().position(|&c| c == b'(').expect("checked");
        if !low.contains(&b')') {
            return fail(line, format!("{what} '{}' is missing its ')'", lossy(t)));
        }
        let mut sc = Scan { s: &low, p: open + 1, line };
        let mut ch = [0f64; 3];
        for c in &mut ch {
            *c = sc.number()?;
            sc.skip_space();
            if sc.c(0) == b'%' {
                *c = *c * 255.0 / 100.0;
                sc.p += 1;
            }
        }
        let mut a = 1.0;
        sc.skip();
        if sc.c(0) == b'/' {
            sc.p += 1;
        }
        if sc.number_ahead() {
            a = sc.number()?;
            sc.skip_space();
            if sc.c(0) == b'%' {
                a /= 100.0;
            }
        }
        return Ok(pack(lround(ch[0]), lround(ch[1]), lround(ch[2]), lround(a * 255.0)));
    }
    if low.starts_with(b"url(") {
        return fail(line, format!("{what} refers to a gradient or pattern ('{}'), which an icon cannot use; give the shape a colour", lossy(t)));
    }
    if let Some(&(_, rgb)) = NAMED.iter().find(|n| n.0.as_bytes() == low.as_slice()) {
        return Ok(pack(((rgb >> 16) & 255) as i64, ((rgb >> 8) & 255) as i64, (rgb & 255) as i64, 255));
    }
    fail(line, format!("{what} '{}' is not a colour DIL knows", lossy(t)))
}

fn transform(text: &[u8], line: i32) -> R<Mat> {
    let mut m = Mat::default();
    let mut sc = Scan { s: text, p: 0, line };
    let whole = || lossy(trim(text));
    loop {
        sc.skip();
        if sc.c(0) == 0 {
            return Ok(m);
        }
        let s = sc.p;
        while sc.c(0).is_ascii_alphabetic() {
            sc.p += 1;
        }
        let fname = lossy(&text[s..sc.p]);
        sc.skip_space();
        if fname.is_empty() || sc.c(0) != b'(' {
            return fail(line, format!("transform '{}' cannot be read", whole()));
        }
        sc.p += 1;
        let mut a = Vec::new();
        while sc.number_ahead() {
            a.push(sc.number()?);
        }
        sc.skip_space();
        if sc.c(0) != b')' {
            return fail(line, format!("transform '{}' is missing its ')'", whole()));
        }
        sc.p += 1;

        let mut t = Mat::default();
        let need = |lo: usize, hi: usize| {
            if a.len() < lo || a.len() > hi { fail(line, format!("{fname}() in a transform takes a different number of arguments")) } else { Ok(()) }
        };
        match fname.as_str() {
            "translate" => {
                need(1, 2)?;
                t.e = a[0];
                t.f = a.get(1).copied().unwrap_or(0.0);
            }
            "scale" => {
                need(1, 2)?;
                t.a = a[0];
                t.d = a.get(1).copied().unwrap_or(a[0]);
            }
            "rotate" => {
                need(1, 3)?;
                let r = a[0] * PI / 180.0;
                (t.a, t.b, t.c, t.d) = (r.cos(), r.sin(), -r.sin(), r.cos());
                if a.len() == 3 {
                    let to = Mat { e: a[1], f: a[2], ..Mat::default() };
                    let back = Mat { e: -a[1], f: -a[2], ..Mat::default() };
                    t = to.mul(&t).mul(&back);
                }
            }
            "skewX" => {
                need(1, 1)?;
                t.c = (a[0] * PI / 180.0).tan();
            }
            "skewY" => {
                need(1, 1)?;
                t.b = (a[0] * PI / 180.0).tan();
            }
            "matrix" => {
                need(6, 6)?;
                t = Mat { a: a[0], b: a[1], c: a[2], d: a[3], e: a[4], f: a[5] };
            }
            _ => return fail(line, format!("'{fname}' is not a transform")),
        }
        m = m.mul(&t); // written left to right, so each one is applied before those before it
    }
}

// ---- Style ----

#[derive(Clone, Copy)]
struct Style {
    fill: u32,
    stroke: u32,
    stroke_width: f64,
    miter: f64,
    cap: u8,
    join: u8,
    even_odd: bool,
    fill_opacity: f64,
    stroke_opacity: f64,
    opacity: f64,
    /// Inherited, and a child may say visible inside a hidden group (dilc review
    /// 2026-10-21c #5); only display: none cuts what is inside.
    visible: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            fill: pack(0, 0, 0, 255),
            stroke: 0,
            stroke_width: 1.0,
            miter: 4.0,
            cap: 0,
            join: 0,
            even_odd: false,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            opacity: 1.0,
            visible: true,
        }
    }
}

const STYLE_PROPS: &[&str] = &[
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "fill-rule",
    "fill-opacity",
    "stroke-opacity",
    "opacity",
    "display",
    "visibility",
    "stroke-dasharray",
    "clip-path",
    "mask",
    "filter",
    "vector-effect",
    "marker",
    "marker-start",
    "marker-mid",
    "marker-end",
    "paint-order",
];

type Decls = BTreeMap<Vec<u8>, Vec<u8>>;

/// `name: value; ...` into `out`, a later one winning; one marked `!important` goes into
/// `imp` instead, which the cascade lays over everything else (dilc review 2026-10-21d #5).
fn declarations(st: &[u8], out: &mut Decls, imp: &mut Decls) {
    for decl in st.split(|&c| c == b';') {
        let Some(colon) = decl.iter().position(|&c| c == b':') else { continue };
        let mut v = trim(&decl[colon + 1..]);
        let important = v.iter().rposition(|&c| c == b'!').filter(|&bang| trim(&v[bang + 1..]) == b"important");
        if let Some(bang) = important {
            v = trim(&v[..bang]);
        }
        let to = if important.is_some() { &mut *imp } else { &mut *out };
        to.insert(trim(&decl[..colon]).to_vec(), v.to_vec());
    }
}

/// A <style>'s rule (dilc review 2026-10-21c #3, the user's decision): a selector is
/// `.class`, `#id`, an element name, `*`, or an element name with classes (`path.st0`); a
/// comma lists several. Anything else is refused: the icon would draw wrong without a word.
struct Rule {
    /// "" for any
    tag: String,
    id: Vec<u8>,
    classes: Vec<Vec<u8>>,
    specificity: i32,
    order: i32,
    decls: Decls,
    important: Decls,
}

fn css_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn selector(sel_in: &[u8], line: i32) -> R<Rule> {
    let sel = trim(sel_in);
    let shown = lossy(sel);
    let mut r = Rule { tag: String::new(), id: Vec::new(), classes: Vec::new(), specificity: 0, order: 0, decls: Decls::new(), important: Decls::new() };
    let mut i = 0;
    let ident = |i: &mut usize| -> R<Vec<u8>> {
        let from = *i;
        while *i < sel.len() && css_ident_char(sel[*i]) {
            *i += 1;
        }
        if *i == from {
            return fail(line, format!("the <style> selector '{shown}' is not one DIL reads; write .class, #id, an element name, or an element name with classes"));
        }
        Ok(sel[from..*i].to_vec())
    };
    if sel.is_empty() {
        return fail(line, "an empty selector in <style>");
    }
    if sel[0] == b'*' {
        i += 1;
    } else if sel[0] != b'.' && sel[0] != b'#' {
        r.tag = lossy(&ident(&mut i)?);
    }
    while i < sel.len() {
        let c = sel[i];
        i += 1;
        if c == b'.' {
            r.classes.push(ident(&mut i)?);
        } else if c == b'#' && r.id.is_empty() {
            r.id = ident(&mut i)?;
        } else {
            return fail(
                line,
                format!(
                    "the <style> selector '{shown}' uses '{}', which DIL does not read in an icon (no combinators, attribute or pseudo-class selectors); put the colours on the shapes, or give them a class",
                    lossy(&[c])
                ),
            );
        }
    }
    r.specificity = if r.id.is_empty() { 0 } else { 100 } + 10 * r.classes.len() as i32 + if r.tag.is_empty() { 0 } else { 1 };
    Ok(r)
}

fn read_sheet(css_in: &[u8], line: i32, sheet: &mut Vec<Rule>) -> R<()> {
    // Comments out first.
    let mut css = Vec::new();
    let mut i = 0;
    while i < css_in.len() {
        if css_in[i..].starts_with(b"/*") {
            let Some(e) = find(css_in, b"*/", i + 2) else { return fail(line, "an unterminated comment in <style>") };
            i = e + 2;
            continue;
        }
        css.push(css_in[i]);
        i += 1;
    }
    let mut i = 0;
    loop {
        while i < css.len() && isspace(css[i]) {
            i += 1;
        }
        if i >= css.len() {
            return Ok(());
        }
        if css[i] == b'@' {
            let semi = css[i..].iter().position(|&c| c == b';').map(|p| p + i);
            let brace = css[i..].iter().position(|&c| c == b'{').map(|p| p + i);
            let stop = semi.unwrap_or(usize::MAX).min(brace.unwrap_or(usize::MAX)).min(css.len());
            let at = trim(&css[i..stop]);
            if (at.starts_with(b"@charset") || at.starts_with(b"@namespace"))
                && let Some(semi) = semi
                && brace.is_none_or(|b| semi < b)
            {
                i = semi + 1;
                continue;
            }
            let word = &at[..at.iter().position(|&c| c == b' ').unwrap_or(at.len())];
            return fail(line, format!("'{}' in <style> is not supported in an icon", lossy(word)));
        }
        let Some(open) = css[i..].iter().position(|&c| c == b'{').map(|p| p + i) else { return fail(line, "a rule in <style> has no '{'") };
        let Some(close) = css[open..].iter().position(|&c| c == b'}').map(|p| p + open) else { return fail(line, "a rule in <style> has no '}'") };
        let (mut decls, mut important) = (Decls::new(), Decls::new());
        declarations(&css[open + 1..close], &mut decls, &mut important);
        for sel in css[i..open].split(|&c| c == b',') {
            let mut r = selector(sel, line)?;
            r.order = sheet.len() as i32;
            r.decls = decls.clone();
            r.important = important.clone();
            sheet.push(r);
        }
        i = close + 1;
    }
}

fn matches(r: &Rule, n: &Node) -> bool {
    if !r.tag.is_empty() && r.tag != n.name {
        return false;
    }
    if !r.id.is_empty() && n.attr("id").is_none_or(|id| trim(id) != r.id.as_slice()) {
        return false;
    }
    if !r.classes.is_empty() {
        let Some(cl) = n.attr("class") else { return false };
        let cl = &cl[..cl.iter().position(|&c| c == 0).unwrap_or(cl.len())];
        let has: Vec<&[u8]> = cl.split(|&c| isspace(c)).filter(|w| !w.is_empty()).collect();
        if !r.classes.iter().all(|want| has.contains(&want.as_slice())) {
            return false;
        }
    }
    true
}

/// An element's presentation attributes, then the <style> rules that match it (by
/// specificity, then order), then its `style`; then, over all of those, the `!important`
/// declarations of the rules and then of the `style`: CSS's cascade (dilc review
/// 2026-10-21d #5).
fn presentation(n: &Node, sheet: &[Rule]) -> Decls {
    let mut out = Decls::new();
    for &p in STYLE_PROPS {
        if let Some(v) = n.attr(p) {
            out.insert(p.as_bytes().to_vec(), v.to_vec());
        }
    }
    let mut hit: Vec<&Rule> = sheet.iter().filter(|r| matches(r, n)).collect();
    hit.sort_by_key(|r| (r.specificity, r.order));
    for r in &hit {
        for (k, v) in &r.decls {
            out.insert(k.clone(), v.clone());
        }
    }
    let mut style_imp = Decls::new();
    if let Some(st) = n.attr("style") {
        declarations(st, &mut out, &mut style_imp);
    }
    for r in &hit {
        for (k, v) in &r.important {
            out.insert(k.clone(), v.clone());
        }
    }
    out.extend(style_imp);
    out
}

fn fraction(text: &[u8], line: i32, what: &str) -> R<f64> {
    let t = trim(text);
    let (mut v, used) = strtod(t);
    if used == 0 {
        return fail(line, format!("{what} '{}' is not a number", lossy(t)));
    }
    if t.get(used) == Some(&b'%') {
        v /= 100.0;
    }
    // (a NaN stays, as it does through C's `v < 0 ? 0 : v > 1 ? 1 : v`)
    Ok(v.clamp(0.0, 1.0))
}

/// Applies an element's settings to what it inherited. Returns false when it, and so what
/// is inside it, is not drawn.
fn apply_style(n: &Node, st: &mut Style, sheet: &[Rule]) -> R<bool> {
    let p = presentation(n, sheet);
    let get = |k: &str| p.get(k.as_bytes()).map(|v| v.as_slice());
    let trimmed = |k: &str| get(k).map(trim);
    let not_none = |k: &str| trimmed(k).is_some_and(|v| v != b"none");

    if trimmed("display") == Some(b"none") {
        return Ok(false);
    }
    if let Some(v) = trimmed("visibility") {
        if v == b"hidden" || v == b"collapse" {
            st.visible = false;
        } else if v == b"visible" {
            st.visible = true;
        }
    }
    // CSS's `transform` property was ignored without a word; the attribute is what DIL
    // reads (dilc review 2026-10-21d #4). presentation() takes `transform` from CSS only.
    if not_none("transform") {
        return fail(n.line, "a CSS transform (in <style> or style=\"\") is not read in an icon; write it as the element's transform attribute, as in transform=\"rotate(45)\"");
    }
    if not_none("clip-path") {
        return fail(n.line, "clip-path is not supported in an icon; draw the shape already cut");
    }
    if not_none("mask") {
        return fail(n.line, "mask is not supported in an icon");
    }
    if not_none("filter") {
        return fail(n.line, "filter is not supported in an icon");
    }
    if not_none("stroke-dasharray") {
        return fail(n.line, "dashed strokes are not supported in an icon; draw the dashes as shapes");
    }
    // Markers (arrowheads) and a stroke painted under the fill vanished silently (dilc
    // review 2026-10-19 T-11): refused like the rest.
    for mk in ["marker", "marker-start", "marker-mid", "marker-end"] {
        if not_none(mk) {
            return fail(n.line, format!("{mk} is not supported in an icon; draw the arrowhead as a shape"));
        }
    }
    if let Some(v) = trimmed("paint-order")
        && v != b"normal"
        && !v.starts_with(b"fill")
    {
        return fail(n.line, format!("paint-order '{}' (the stroke under the fill) is not supported in an icon; draw the stroke as a shape beneath", lossy(v)));
    }

    if let Some(v) = get("fill") {
        st.fill = colour(v, n.line, "fill")?;
    }
    if let Some(v) = get("stroke") {
        st.stroke = colour(v, n.line, "stroke")?;
    }
    if let Some(v) = get("stroke-width") {
        st.stroke_width = length(v, n.line, "stroke-width")?;
    }
    if let Some(v) = get("stroke-miterlimit") {
        st.miter = strtod(v).0;
    }
    if let Some(v) = trimmed("stroke-linecap") {
        st.cap = match v {
            b"butt" => 0,
            b"square" => 1,
            b"round" => 2,
            _ => return fail(n.line, format!("stroke-linecap '{}' is not butt, round or square", lossy(v))),
        };
    }
    if let Some(v) = trimmed("stroke-linejoin") {
        st.join = match v {
            b"miter" | b"miter-clip" => 0,
            b"bevel" => 1,
            b"round" => 2,
            _ => return fail(n.line, format!("stroke-linejoin '{}' is not miter, round or bevel", lossy(v))),
        };
    }
    if let Some(v) = trimmed("fill-rule") {
        st.even_odd = match v {
            b"evenodd" => true,
            b"nonzero" => false,
            _ => return fail(n.line, format!("fill-rule '{}' is not nonzero or evenodd", lossy(v))),
        };
    }
    if let Some(v) = get("fill-opacity") {
        st.fill_opacity = fraction(v, n.line, "fill-opacity")?;
    }
    if let Some(v) = get("stroke-opacity") {
        st.stroke_opacity = fraction(v, n.line, "stroke-opacity")?;
    }
    if let Some(v) = get("opacity") {
        st.opacity *= fraction(v, n.line, "opacity")?;
    }
    Ok(true)
}

fn with_opacity(col: u32, o: f64) -> u32 {
    let a = lround((col >> 24) as f64 * o) as u32;
    (col & 0x00FF_FFFF) | (a << 24)
}

// ---- Shapes ----

/// Builds one path in absolute coordinates, transformed as it goes. Everything SVG can say
/// about a shape reduces to the four calls at the top.
struct Builder<'a> {
    out: &'a mut SvgPath,
    m: Mat,
    cx: f64,
    cy: f64,
    sx: f64,
    sy: f64,
    need_move: bool,
}

impl<'a> Builder<'a> {
    fn new(out: &'a mut SvgPath, m: Mat) -> Self {
        Builder { out, m, cx: 0.0, cy: 0.0, sx: 0.0, sy: 0.0, need_move: false }
    }

    fn mv(&mut self, x: f64, y: f64) {
        self.out.ops.push(0);
        self.put(x, y);
        (self.cx, self.sx) = (x, x);
        (self.cy, self.sy) = (y, y);
        self.need_move = false;
    }

    fn line(&mut self, x: f64, y: f64) {
        self.restart();
        self.out.ops.push(1);
        self.put(x, y);
        (self.cx, self.cy) = (x, y);
    }

    #[allow(clippy::too_many_arguments)]
    fn cubic(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        self.restart();
        self.out.ops.push(2);
        self.put(x1, y1);
        self.put(x2, y2);
        self.put(x, y);
        (self.cx, self.cy) = (x, y);
    }

    fn close(&mut self) {
        if self.out.ops.is_empty() || self.need_move {
            return;
        }
        self.out.ops.push(3);
        (self.cx, self.cy) = (self.sx, self.sy);
        self.need_move = true; // a drawing command with no moveto begins where this began
    }

    fn quad(&mut self, x1: f64, y1: f64, x: f64, y: f64) {
        let (x0, y0) = (self.cx, self.cy);
        self.cubic(x0 + 2.0 / 3.0 * (x1 - x0), y0 + 2.0 / 3.0 * (y1 - y0), x + 2.0 / 3.0 * (x1 - x), y + 2.0 / 3.0 * (y1 - y), x, y);
    }

    /// An elliptical arc from the current point (SVG 1.1, F.6.5), as cubics.
    #[allow(clippy::too_many_arguments)]
    fn arc(&mut self, mut rx: f64, mut ry: f64, phi_deg: f64, large: bool, sweep: bool, x: f64, y: f64) {
        let (x1, y1) = (self.cx, self.cy);
        if x1 == x && y1 == y {
            return;
        }
        rx = rx.abs();
        ry = ry.abs();
        if rx == 0.0 || ry == 0.0 {
            self.line(x, y);
            return;
        }
        let phi = phi_deg * PI / 180.0;
        let (cp, sp) = (phi.cos(), phi.sin());
        let (dx2, dy2) = ((x1 - x) / 2.0, (y1 - y) / 2.0);
        let x1p = cp * dx2 + sp * dy2;
        let y1p = -sp * dx2 + cp * dy2;

        let lambda = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
        if lambda > 1.0 {
            rx *= lambda.sqrt();
            ry *= lambda.sqrt();
        }
        let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
        let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
        let mut coef = if den == 0.0 { 0.0 } else { 0f64.max(num / den).sqrt() };
        if large == sweep {
            coef = -coef;
        }
        let cxp = coef * (rx * y1p / ry);
        let cyp = coef * (-ry * x1p / rx);
        let cx = cp * cxp - sp * cyp + (x1 + x) / 2.0;
        let cy = sp * cxp + cp * cyp + (y1 + y) / 2.0;

        let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        let theta1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
        let mut dtheta = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
        if !sweep && dtheta > 0.0 {
            dtheta -= 2.0 * PI;
        }
        if sweep && dtheta < 0.0 {
            dtheta += 2.0 * PI;
        }
        // At least one segment: a sub-nanoradian sweep would otherwise make n = 0.
        let n = 1.max((dtheta.abs() / (PI / 2.0) - 1e-9).ceil() as i32);
        let delta = dtheta / n as f64;
        let t = 4.0 / 3.0 * (delta / 4.0).tan();
        let map = |ux: f64, uy: f64| (cx + rx * cp * ux - ry * sp * uy, cy + rx * sp * ux + ry * cp * uy);
        for i in 0..n {
            let a1 = theta1 + i as f64 * delta;
            let a2 = a1 + delta;
            let (c1x, c1y) = map(a1.cos() - t * a1.sin(), a1.sin() + t * a1.cos());
            let (c2x, c2y) = map(a2.cos() + t * a2.sin(), a2.sin() - t * a2.cos());
            let (ex, ey) = if i == n - 1 { (x, y) } else { map(a2.cos(), a2.sin()) };
            self.cubic(c1x, c1y, c2x, c2y, ex, ey);
        }
    }

    fn restart(&mut self) {
        if self.need_move {
            self.mv(self.cx, self.cy);
        }
    }

    fn put(&mut self, x: f64, y: f64) {
        let (ox, oy) = self.m.apply(x, y);
        self.out.pts.push(ox as f32);
        self.out.pts.push(oy as f32);
    }
}

/// The `d` of a path.
fn path_data(d: &[u8], b: &mut Builder, line: i32) -> R<()> {
    let mut sc = Scan { s: d, p: 0, line };
    let mut cmd = 0u8;
    let (mut lcx, mut lcy) = (0.0, 0.0); // the last control point, for S and T
    let mut prev = 0u8;
    loop {
        sc.skip();
        if sc.c(0) == 0 {
            return Ok(());
        }
        if sc.c(0).is_ascii_alphabetic() {
            cmd = sc.c(0);
            sc.p += 1;
        } else if cmd == 0 {
            return fail(line, "path data has to begin with a command");
        } else if cmd == b'M' {
            cmd = b'L'; // more pairs after a moveto are linetos
        } else if cmd == b'm' {
            cmd = b'l';
        } else if cmd == b'Z' || cmd == b'z' {
            return fail(line, "a number follows a closepath in the path data");
        }

        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (b.cx, b.cy) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let x = sc.number()? + ox;
                let y = sc.number()? + oy;
                b.mv(x, y);
            }
            b'L' => {
                let x = sc.number()? + ox;
                let y = sc.number()? + oy;
                b.line(x, y);
            }
            b'H' => {
                let x = sc.number()? + ox;
                b.line(x, b.cy);
            }
            b'V' => {
                let y = sc.number()? + oy;
                b.line(b.cx, y);
            }
            b'C' => {
                let (x1, y1) = (sc.number()? + ox, sc.number()? + oy);
                let (x2, y2) = (sc.number()? + ox, sc.number()? + oy);
                let (x, y) = (sc.number()? + ox, sc.number()? + oy);
                b.cubic(x1, y1, x2, y2, x, y);
                (lcx, lcy) = (x2, y2);
            }
            b'S' => {
                let after = prev == b'C' || prev == b'S';
                let x1 = if after { 2.0 * b.cx - lcx } else { b.cx };
                let y1 = if after { 2.0 * b.cy - lcy } else { b.cy };
                let (x2, y2) = (sc.number()? + ox, sc.number()? + oy);
                let (x, y) = (sc.number()? + ox, sc.number()? + oy);
                b.cubic(x1, y1, x2, y2, x, y);
                (lcx, lcy) = (x2, y2);
            }
            b'Q' => {
                let (x1, y1) = (sc.number()? + ox, sc.number()? + oy);
                let (x, y) = (sc.number()? + ox, sc.number()? + oy);
                b.quad(x1, y1, x, y);
                (lcx, lcy) = (x1, y1);
            }
            b'T' => {
                let after = prev == b'Q' || prev == b'T';
                let x1 = if after { 2.0 * b.cx - lcx } else { b.cx };
                let y1 = if after { 2.0 * b.cy - lcy } else { b.cy };
                let (x, y) = (sc.number()? + ox, sc.number()? + oy);
                b.quad(x1, y1, x, y);
                (lcx, lcy) = (x1, y1);
            }
            b'A' => {
                let (rx, ry, rot) = (sc.number()?, sc.number()?, sc.number()?);
                let (large, sweep) = (sc.flag()?, sc.flag()?);
                let (x, y) = (sc.number()? + ox, sc.number()? + oy);
                b.arc(rx, ry, rot, large, sweep, x, y);
            }
            b'Z' => b.close(),
            _ => return fail(line, format!("'{}' is not a path command", lossy(&[cmd]))),
        }
        prev = cmd.to_ascii_uppercase();
    }
}

// ---- The tree ----

struct Compiler<'a> {
    out: &'a mut SvgIcon,
    sheet: Vec<Rule>,
}

impl Compiler<'_> {
    fn root(&mut self, n: &Node) -> R<()> {
        if n.foreign {
            return fail(
                n.line,
                format!("the file's root is <{}:{}>, and '{}' is not bound to SVG's namespace; write <svg xmlns=\"http://www.w3.org/2000/svg\">", n.prefix, n.name, n.prefix),
            );
        }
        if n.name != "svg" {
            return fail(n.line, format!("the file's root is <{}>, not <svg>", n.name));
        }
        let (mut w, mut h) = (0.0, 0.0);
        if let Some(v) = n.attr("width")
            && !v.contains(&b'%')
        {
            w = length(v, n.line, "width")?;
        }
        if let Some(v) = n.attr("height")
            && !v.contains(&b'%')
        {
            h = length(v, n.line, "height")?;
        }
        if let Some(vb) = n.attr("viewBox") {
            let mut sc = Scan { s: vb, p: 0, line: n.line };
            let (x, y, vw, vh) = (sc.number()?, sc.number()?, sc.number()?, sc.number()?);
            // (C's `vw <= 0`: a NaN passes)
            if vw <= 0.0 || vh <= 0.0 {
                return fail(n.line, "the viewBox has no area");
            }
            (self.out.vb_x, self.out.vb_y, self.out.vb_w, self.out.vb_h) = (x as f32, y as f32, vw as f32, vh as f32);
            if w <= 0.0 && h <= 0.0 {
                (w, h) = (vw, vh);
            } else if w <= 0.0 {
                w = h * vw / vh;
            } else if h <= 0.0 {
                h = w * vh / vw;
            }
        } else {
            if w <= 0.0 || h <= 0.0 {
                return fail(n.line, "the <svg> has neither a viewBox nor a width and a height");
            }
            self.out.vb_w = w as f32;
            self.out.vb_h = h as f32;
        }
        self.out.width = w as f32;
        self.out.height = h as f32;

        // Every <style> in the file, wherever it is (most often in <defs>), before anything
        // is drawn: a rule applies to shapes above it too.
        self.collect_sheets(n)?;

        let mut st = Style::default();
        let mut m = Mat::default();
        if !apply_style(n, &mut st, &self.sheet)? {
            return Ok(());
        }
        // SVG 2 lets the root <svg> carry a transform too, applied inside its viewBox like a
        // <g>'s (dilc review 2026-10-19).
        if let Some(tr) = n.attr("transform") {
            m = transform(tr, n.line)?;
        }
        self.children(n, &st, &m, 0)
    }

    fn collect_sheets(&mut self, n: &Node) -> R<()> {
        if n.foreign {
            return Ok(());
        }
        if n.name == "style" {
            if let Some(ty) = n.attr("type") {
                let ty = trim(ty);
                if ty != b"text/css" && !ty.is_empty() {
                    return fail(n.line, format!("a <style> of type '{}' is not CSS", lossy(ty)));
                }
            }
            return read_sheet(&n.text, n.line, &mut self.sheet);
        }
        for k in &n.kids {
            self.collect_sheets(k)?;
        }
        Ok(())
    }

    /// Whether any of `n` would be drawn, `visible` being what it inherits: display: none
    /// cuts it, visibility hides it until something inside says visible.
    fn shows(&self, n: &Node, mut visible: bool) -> bool {
        if n.foreign {
            return false;
        }
        let p = presentation(n, &self.sheet);
        if p.get(b"display".as_slice()).is_some_and(|d| trim(d) == b"none") {
            return false;
        }
        if let Some(v) = p.get(b"visibility".as_slice()) {
            let w = trim(v);
            if w == b"hidden" || w == b"collapse" {
                visible = false;
            } else if w == b"visible" {
                visible = true;
            }
        }
        visible || n.kids.iter().any(|k| self.shows(k, visible))
    }

    fn children(&mut self, n: &Node, st: &Style, m: &Mat, depth: i32) -> R<()> {
        for k in &n.kids {
            self.node(k, *st, *m, depth + 1)?;
        }
        Ok(())
    }

    fn node(&mut self, n: &Node, mut st: Style, mut m: Mat, depth: i32) -> R<()> {
        if n.foreign {
            return Ok(()); // an editor's own bookkeeping
        }
        let t = n.name.as_str();
        // A <style> was read before drawing (collect_sheets()).
        if matches!(t, "title" | "desc" | "metadata" | "defs" | "style") {
            return Ok(());
        }
        const NO: &[&str] = &[
            "use",
            "image",
            "text",
            "tspan",
            "linearGradient",
            "radialGradient",
            "pattern",
            "clipPath",
            "mask",
            "filter",
            "switch",
            "symbol",
            "marker",
            "foreignObject",
            "script",
            "a",
            "animate",
            "set",
        ];
        if NO.contains(&t) {
            // Nothing of it would be drawn -- hidden, and nothing inside says visible -- so it
            // is skipped (dilc review 2026-10-21d #3).
            if !self.shows(n, st.visible) {
                return Ok(());
            }
            return fail(n.line, format!("<{t}> is not supported in an icon; DIL compiles shapes, their colours and their strokes"));
        }
        if !matches!(t, "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon") {
            return fail(n.line, format!("<{t}> is not an element DIL knows"));
        }
        if t == "svg" {
            return fail(n.line, "an <svg> inside an <svg> is not supported");
        }
        if !apply_style(n, &mut st, &self.sheet)? {
            return Ok(());
        }
        if let Some(tr) = n.attr("transform") {
            m = m.mul(&transform(tr, n.line)?);
        }
        if t == "g" {
            return self.children(n, &st, &m, depth);
        }

        let mut p = SvgPath::default();
        {
            let mut b = Builder::new(&mut p, m);
            let num = |a: &str| -> R<f64> { n.attr(a).map_or(Ok(0.0), |v| length(v, n.line, a)) };
            match t {
                "path" => {
                    let Some(d) = n.attr("d") else { return Ok(()) };
                    path_data(d, &mut b, n.line)?;
                }
                "rect" => {
                    let (x, y, w, h) = (num("x")?, num("y")?, num("width")?, num("height")?);
                    if w <= 0.0 || h <= 0.0 {
                        return Ok(());
                    }
                    let mut rx = if n.attr("rx").is_some() { num("rx")? } else { -1.0 };
                    let mut ry = if n.attr("ry").is_some() { num("ry")? } else { -1.0 };
                    if rx < 0.0 && ry < 0.0 {
                        (rx, ry) = (0.0, 0.0);
                    } else if rx < 0.0 {
                        rx = ry;
                    } else if ry < 0.0 {
                        ry = rx;
                    }
                    rx = rx.min(w / 2.0);
                    ry = ry.min(h / 2.0);
                    if rx <= 0.0 || ry <= 0.0 {
                        b.mv(x, y);
                        b.line(x + w, y);
                        b.line(x + w, y + h);
                        b.line(x, y + h);
                        b.close();
                    } else {
                        b.mv(x + rx, y);
                        b.line(x + w - rx, y);
                        b.arc(rx, ry, 0.0, false, true, x + w, y + ry);
                        b.line(x + w, y + h - ry);
                        b.arc(rx, ry, 0.0, false, true, x + w - rx, y + h);
                        b.line(x + rx, y + h);
                        b.arc(rx, ry, 0.0, false, true, x, y + h - ry);
                        b.line(x, y + ry);
                        b.arc(rx, ry, 0.0, false, true, x + rx, y);
                        b.close();
                    }
                }
                "circle" | "ellipse" => {
                    let (cx, cy) = (num("cx")?, num("cy")?);
                    let (rx, ry) = if t == "circle" {
                        let r = num("r")?;
                        (r, r)
                    } else {
                        (num("rx")?, num("ry")?)
                    };
                    if rx <= 0.0 || ry <= 0.0 {
                        return Ok(());
                    }
                    b.mv(cx + rx, cy);
                    b.arc(rx, ry, 0.0, false, true, cx, cy + ry);
                    b.arc(rx, ry, 0.0, false, true, cx - rx, cy);
                    b.arc(rx, ry, 0.0, false, true, cx, cy - ry);
                    b.arc(rx, ry, 0.0, false, true, cx + rx, cy);
                    b.close();
                }
                "line" => {
                    let (x1, y1) = (num("x1")?, num("y1")?);
                    b.mv(x1, y1);
                    let (x2, y2) = (num("x2")?, num("y2")?);
                    b.line(x2, y2);
                }
                _ => {
                    // polyline, polygon
                    let Some(pts) = n.attr("points") else { return Ok(()) };
                    let mut sc = Scan { s: pts, p: 0, line: n.line };
                    let mut first = true;
                    while !sc.end() {
                        let (x, y) = (sc.number()?, sc.number()?);
                        if first {
                            b.mv(x, y);
                        } else {
                            b.line(x, y);
                        }
                        first = false;
                    }
                    if t == "polygon" {
                        b.close();
                    }
                }
            }
        }

        if p.ops.is_empty() || !st.visible {
            return Ok(());
        }
        p.fill = with_opacity(st.fill, st.fill_opacity * st.opacity);
        p.stroke = with_opacity(st.stroke, st.stroke_opacity * st.opacity);
        p.stroke_width = (st.stroke_width * m.scale()) as f32;
        p.miter_limit = (if st.miter < 1.0 { 1.0 } else { st.miter }) as f32;
        p.cap = st.cap;
        p.join = st.join;
        p.even_odd = st.even_odd as u8;
        // A line has no inside, whatever its fill says.
        if t == "line" {
            p.fill = 0;
        }
        let fills = (p.fill >> 24) != 0;
        let strokes = (p.stroke >> 24) != 0 && p.stroke_width > 0.0;
        if fills || strokes {
            self.out.paths.push(p);
        }
        Ok(())
    }
}

/// Compiles an SVG file's bytes, or says "line N: what is wrong".
pub fn compile_svg(text: &[u8]) -> Result<SvgIcon, String> {
    let mut out = SvgIcon::default();
    let run = |out: &mut SvgIcon| -> R<()> {
        let mut xml = Xml { s: text, i: 0, line: 1, entities: BTreeMap::new() };
        let root = xml.parse()?;
        Compiler { out, sheet: Vec::new() }.root(&root)?;
        if out.paths.is_empty() {
            return fail(1, "nothing in the file is drawn");
        }
        // A vector icon counts its shapes and each shape its commands in 16 bits (dilc
        // review 2026-10-19 T-2).
        if out.paths.len() > 65535 {
            return fail(1, format!("the icon has {} shapes, more than the 65535 an icon may hold; simplify it", out.paths.len()));
        }
        for (i, p) in out.paths.iter().enumerate() {
            if p.ops.len() > 65535 {
                return fail(1, format!("shape {} of the icon has {} path commands, more than the 65535 a shape may hold; simplify it", i + 1, p.ops.len()));
            }
        }
        // ...and a number that overflows to infinity or comes out NaN (T-8).
        if ![out.vb_x, out.vb_y, out.vb_w, out.vb_h, out.width, out.height].iter().all(|v| v.is_finite()) {
            return fail(1, "the icon's size or viewBox is not a finite number");
        }
        for (i, p) in out.paths.iter().enumerate() {
            if !p.stroke_width.is_finite() || !p.miter_limit.is_finite() {
                return fail(1, format!("shape {}'s stroke width is not a finite number", i + 1));
            }
            if !p.pts.iter().all(|v| v.is_finite()) {
                return fail(1, format!("shape {} has a point that is not a finite number (too large, or worked out from one)", i + 1));
            }
        }
        Ok(())
    };
    match run(&mut out) {
        Ok(()) => Ok(out),
        Err(f) => Err(format!("line {}: {}", f.line, f.what)),
    }
}
