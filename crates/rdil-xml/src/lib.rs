//! rdil's XML (DIL's dil/xml, dil_xml.h): a small non-validating pull parser, for the
//! documents an app reads rather than the ones it lays out -- an EPUB's container.xml, its
//! OPF package, its NCX and nav documents, a feed, a config file.
//!
//! ```ignore
//! let mut xml = rdil_xml::Reader::new(text.as_bytes());
//! while !xml.at_end() {
//!     if xml.read_next() != Token::StartElement { continue; }
//!     if xml.name() == "rootfile" { path = xml.attribute("full-path").to_string(); }
//!     else if xml.name() == "title" { title = xml.read_element_text(ElementText::ErrorOnUnexpectedElement); }
//! }
//! ```
//!
//! The shape is a stream reader's, as DIL's: read_next() steps to the next token, name()
//! and attributes() describe the element you are at, read_element_text() collects the text
//! of one.
//!
//! What it does (as DIL's): elements, attributes, text, CDATA, comments, processing
//! instructions (a `<a/>` is a StartElement and then an EndElement); the five predefined
//! entities, numeric character references, and general entities a DOCTYPE's internal subset
//! declares (one it does not know is kept as written; one whose text holds markup is read as
//! markup in content, and its elements have to close inside it); namespaces; UTF-8 (with or
//! without a BOM), UTF-16 with a BOM, a declared ISO-8859-1 or windows-1252, all delivered
//! as UTF-8; line ends normalised to \n in text, whitespace in attribute values to a space.
//! It does not validate, fetch external entities, or resolve entities beyond internal
//! general ones. Malformed input stops the parse this way: the token becomes
//! Invalid, at_end() is true, and error() says what and where; everything read before stays.
//!
//! Rust: the reader keeps the document (a copy, converted to UTF-8 when it had to be), and
//! hands out `&str` views of the current token that last until the next read_next(); text
//! that is not valid UTF-8 is delivered with U+FFFD in its place (DIL passes the bytes
//! through). Nothing panics.

use std::collections::{HashMap, HashSet};

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

/// A hostile document can make a few bytes of entities into gigabytes; a real one does not
/// need more than this from one token.
const MAX_EXPANSION: usize = 1 << 23;
const MAX_ENTITY_DEPTH: usize = 16;
const MAX_ENTITIES: usize = 4096;
/// Looking an attribute or a prefix up is a scan: a document declaring them by the hundred
/// thousand would make a parse quadratic. Real ones have a dozen.
const MAX_ATTRIBUTES: usize = 4096;
const MAX_NAMESPACES: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Token {
    /// nothing read yet
    #[default]
    None,
    /// an error; see error()
    Invalid,
    /// the first token, always
    StartDocument,
    EndDocument,
    StartElement,
    EndElement,
    /// text, or a CDATA section (is_cdata())
    Characters,
    Comment,
    /// `<!DOCTYPE ...>`; text() is what follows the keyword, up to the final '>'
    Dtd,
    /// target in processing_target(), the rest in text()
    ProcessingInstruction,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attribute {
    /// "epub:type"
    pub qualified_name: String,
    /// "epub"
    pub prefix: String,
    /// "type"
    pub name: String,
    /// empty for an unprefixed attribute
    pub namespace_uri: String,
    /// entities resolved
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    /// 1-based
    pub line: u64,
    /// 1-based, in bytes
    pub column: u64,
    /// into the text as delivered (UTF-8)
    pub offset: u64,
}

/// What read_element_text() does about a child element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ElementText {
    /// stop, with an error: what the text is expected to hold is text
    #[default]
    ErrorOnUnexpectedElement,
    /// leave the children out, keep the text around them
    SkipChildElements,
    /// keep the text of the children too
    IncludeChildElements,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}
fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b':' || c >= 0x80
}
fn is_name_char(c: u8) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == b'-' || c == b'.'
}
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > hay.len() || needle.is_empty() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}
fn find_byte(hay: &[u8], c: u8, from: usize) -> Option<usize> {
    hay.get(from..)?.iter().position(|&x| x == c).map(|p| p + from)
}
fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn append_utf8(out: &mut Vec<u8>, cp: u32) {
    let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
    let mut b = [0u8; 4];
    out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
}

/// windows-1252 from 0x80 to 0x9F; the five it leaves undefined stay themselves.
const CP1252: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

fn from_single_byte(p: &[u8], cp1252: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.len() + p.len() / 8 + 16);
    for &b in p {
        let mut c = b as u32;
        if cp1252 && (0x80..0xA0).contains(&c) {
            c = CP1252[(c - 0x80) as usize] as u32;
        }
        append_utf8(&mut out, c);
    }
    out
}

fn from_utf16(p: &[u8], big_endian: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.len() / 2 * 3 / 2 + 16);
    let unit = |i: usize| -> u32 { if big_endian { ((p[i] as u32) << 8) | p[i + 1] as u32 } else { ((p[i + 1] as u32) << 8) | p[i] as u32 } };
    let mut i = 0;
    while i + 1 < p.len() {
        let mut u = unit(i);
        if (0xD800..0xDC00).contains(&u) {
            if i + 3 < p.len() {
                let lo = unit(i + 2);
                if (0xDC00..0xE000).contains(&lo) {
                    u = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00);
                    i += 2;
                } else {
                    u = 0xFFFD;
                }
            } else {
                u = 0xFFFD;
            }
        } else if (0xDC00..0xE000).contains(&u) {
            u = 0xFFFD;
        }
        append_utf8(&mut out, u);
        i += 2;
    }
    out
}

/// The value of a pseudo-attribute (version, encoding, standalone) of an XML declaration;
/// `decl` runs from "<?xml" to just before "?>".
fn pseudo_attr<'d>(decl: &'d [u8], name: &[u8]) -> Option<&'d [u8]> {
    let n = decl.len();
    let mut i = 5;
    while i < n {
        while i < n && is_space(decl[i]) {
            i += 1;
        }
        let nb = i;
        while i < n && is_name_char(decl[i]) {
            i += 1;
        }
        let key = &decl[nb..i];
        while i < n && is_space(decl[i]) {
            i += 1;
        }
        if i >= n || decl[i] != b'=' || key.is_empty() {
            return None;
        }
        i += 1;
        while i < n && is_space(decl[i]) {
            i += 1;
        }
        if i >= n || (decl[i] != b'"' && decl[i] != b'\'') {
            return None;
        }
        let q = decl[i];
        i += 1;
        let end = find_byte(decl, q, i)?;
        if key == name {
            return Some(&decl[i..end]);
        }
        i = end + 1;
    }
    None
}

/// Where the reader is reading: the document, or an entity's text read as markup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Src {
    Doc,
    Entity(usize),
}

#[derive(Clone, Debug)]
struct Open {
    qname: String,
    ns_base: usize,
}

#[derive(Clone, Debug)]
struct Ns {
    prefix: String,
    uri: String,
}

#[derive(Clone, Debug)]
struct Entity {
    value: Vec<u8>,
    /// whether its text holds markup: None not worked out yet
    markup: Option<bool>,
}

/// An entity whose text is markup, being read in place of its reference: where the text it
/// stands in carries on, and how deep the elements were.
#[derive(Clone, Copy, Debug)]
struct Frame {
    src: Src,
    resume: usize,
    depth: usize,
}

/// The pull parser.
#[derive(Debug, Default)]
pub struct Reader {
    doc: Vec<u8>,
    src: Src,
    pos: usize,
    frames: Vec<Frame>,
    /// the reference's position in the document, for whatever an entity's text holds
    frame_ref: usize,
    /// entity text read as markup, all told
    frame_bytes: usize,
    /// where position_of() last counted to (tokens only move forward)
    at: std::cell::Cell<(u64, u64, u64)>,

    token: Token,
    token_start: usize,
    started: bool,
    seen_root: bool,
    /// the EndElement of a `<a/>`
    pending_end: bool,
    max_depth: usize,
    error: Error,

    stack: Vec<Open>,
    ns: Vec<Ns>,
    entities: Vec<Entity>,
    entity_at: HashMap<Vec<u8>, usize>,

    qname: String,
    prefix: String,
    local: String,
    uri: String,
    attrs: Vec<Attribute>,
    text: String,
    pi_target: String,
    /// at an EndElement whose namespaces are not popped yet
    ended: bool,
    ended_ns_base: usize,
    decode_error: &'static str,
    cdata: bool,
    /// bytes entities have grown this token by
    expanded: usize,
    version: String,
    encoding: String,
}

impl Default for Src {
    fn default() -> Self {
        Src::Doc
    }
}

impl Reader {
    /// A reader over `data`, copied (and converted to UTF-8 if it has to be).
    pub fn new(data: &[u8]) -> Reader {
        let mut r = Reader::default();
        r.set_data(data);
        r
    }

    /// Starts over on `data`.
    pub fn set_data(&mut self, data: &[u8]) {
        #[derive(PartialEq)]
        enum Conv {
            None,
            Utf16le,
            Utf16be,
            Latin1,
            Cp1252,
        }
        let b = data;
        let mut conv = Conv::None;
        let mut skip = 0;
        if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
            skip = 3;
        } else if b.starts_with(&[0xFF, 0xFE]) {
            (conv, skip) = (Conv::Utf16le, 2);
        } else if b.starts_with(&[0xFE, 0xFF]) {
            (conv, skip) = (Conv::Utf16be, 2);
        } else if b.starts_with(&[b'<', 0, b'?', 0]) {
            conv = Conv::Utf16le;
        } else if b.starts_with(&[0, b'<', 0, b'?']) {
            conv = Conv::Utf16be;
        }
        if conv == Conv::None {
            let head = &b[skip..];
            if head.len() > 5 && head.starts_with(b"<?xml") && is_space(head[5])
                && let Some(end) = find(head, b"?>", 0)
            {
                let enc = pseudo_attr(&head[..end], b"encoding").unwrap_or_default();
                let is = |n: &str| enc.eq_ignore_ascii_case(n.as_bytes());
                if ["iso-8859-1", "iso_8859-1", "latin1", "latin-1", "l1", "iso-ir-100"].iter().any(|n| is(n)) {
                    conv = Conv::Latin1;
                } else if is("windows-1252") || is("cp1252") {
                    conv = Conv::Cp1252;
                }
            }
        }
        let max_depth = if self.max_depth == 0 { 1024 } else { self.max_depth };
        *self = Reader { max_depth, ..Reader::default() };
        self.doc = match conv {
            Conv::None => b[skip..].to_vec(),
            Conv::Utf16le | Conv::Utf16be => from_utf16(&b[skip..], conv == Conv::Utf16be),
            Conv::Latin1 | Conv::Cp1252 => from_single_byte(&b[skip..], conv == Conv::Cp1252),
        };
        self.at.set((0, 1, 0));
    }

    fn data(&self) -> &[u8] {
        match self.src {
            Src::Doc => &self.doc,
            Src::Entity(i) => &self.entities[i].value,
        }
    }

    fn size(&self) -> usize {
        self.data().len()
    }

    // ---- errors and positions ----

    fn fail(&mut self, message: impl Into<String>) -> Token {
        // Inside an entity's text: the error is where the document uses it.
        if !self.frames.is_empty() {
            self.src = Src::Doc;
            self.pos = self.frame_ref;
            self.frames.clear();
        }
        self.pos = self.pos.min(self.size());
        self.error.message = message.into();
        self.error.offset = self.pos as u64;
        let (l, c) = self.position_of(self.pos as u64);
        (self.error.line, self.error.column) = (l, c);
        self.token = Token::Invalid;
        self.text.clear();
        self.attrs.clear();
        self.token
    }

    fn position_of(&self, offset: u64) -> (u64, u64) {
        let offset = offset.min(self.doc.len() as u64);
        let (mut at_offset, mut l, mut last) = self.at.get();
        if offset < at_offset {
            (at_offset, l, last) = (0, 1, 0);
        }
        for i in at_offset..offset {
            if self.doc[i as usize] == b'\n' {
                l += 1;
                last = i + 1;
            }
        }
        self.at.set((offset, l, last));
        (l, offset - last + 1)
    }

    /// Where the current token started (counted from the start each time asked: ask when
    /// needed).
    pub fn line_number(&self) -> u64 {
        self.position_of(self.token_start as u64).0
    }
    pub fn column_number(&self) -> u64 {
        self.position_of(self.token_start as u64).1
    }
    pub fn offset(&self) -> u64 {
        self.token_start as u64
    }

    // ---- what is read ----

    pub fn token(&self) -> Token {
        self.token
    }
    pub fn at_end(&self) -> bool {
        matches!(self.token, Token::EndDocument | Token::Invalid)
    }
    pub fn has_error(&self) -> bool {
        self.token == Token::Invalid
    }
    pub fn error(&self) -> &Error {
        &self.error
    }
    /// The current element's local name (at a StartElement or EndElement).
    pub fn name(&self) -> &str {
        &self.local
    }
    pub fn qualified_name(&self) -> &str {
        &self.qname
    }
    pub fn prefix(&self) -> &str {
        &self.prefix
    }
    pub fn namespace_uri(&self) -> &str {
        &self.uri
    }
    /// The element's attributes (at a StartElement), in document order.
    pub fn attributes(&self) -> &[Attribute] {
        &self.attrs
    }
    /// One by qualified name ("href", "epub:type"); empty if it is not there.
    pub fn attribute(&self, qualified_name: &str) -> &str {
        self.attrs.iter().find(|a| a.qualified_name == qualified_name).map_or("", |a| a.value.as_str())
    }
    pub fn has_attribute(&self, qualified_name: &str) -> bool {
        self.attrs.iter().any(|a| a.qualified_name == qualified_name)
    }
    /// One by namespace and local name.
    pub fn attribute_ns(&self, namespace_uri: &str, name: &str) -> &str {
        self.attrs.iter().find(|a| a.name == name && a.namespace_uri == namespace_uri).map_or("", |a| a.value.as_str())
    }
    /// Characters, Comment, Dtd or ProcessingInstruction: the data.
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn is_whitespace(&self) -> bool {
        self.token == Token::Characters && self.text.bytes().all(is_space)
    }
    pub fn is_cdata(&self) -> bool {
        self.cdata
    }
    pub fn processing_target(&self) -> &str {
        &self.pi_target
    }
    /// What the document declared, if it had an XML declaration.
    pub fn xml_version(&self) -> &str {
        &self.version
    }
    pub fn document_encoding(&self) -> &str {
        &self.encoding
    }
    /// How deep the elements may nest before it is an error (default 1024).
    pub fn set_max_depth(&mut self, depth: usize) {
        self.max_depth = depth;
    }
    /// The namespace a prefix stands for at the current element ("" for the default
    /// namespace); empty if it is not declared.
    pub fn lookup_namespace(&self, prefix: &str) -> &str {
        self.lookup(prefix, false).unwrap_or("")
    }

    fn lookup(&self, prefix: &str, for_attribute: bool) -> Option<&str> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE);
        }
        if prefix.is_empty() && for_attribute {
            return None;
        }
        self.ns.iter().rev().find(|n| n.prefix == prefix).map(|n| n.uri.as_str())
    }

    // ---- reading ----

    fn read_declaration(&mut self) -> bool {
        let Some(end) = find(&self.doc, b"?>", 0) else {
            self.pos = self.doc.len();
            self.fail("Unterminated XML declaration.");
            return false;
        };
        let decl = &self.doc[..end];
        self.version = pseudo_attr(decl, b"version").map(lossy).unwrap_or_default();
        self.encoding = pseudo_attr(decl, b"encoding").map(lossy).unwrap_or_default();
        self.pos = end + 2;
        true
    }

    /// Reads the next token and returns it. After the end or an error it keeps returning
    /// that.
    pub fn read_next(&mut self) -> Token {
        if self.at_end() {
            return self.token;
        }
        if self.ended {
            self.ns.truncate(self.ended_ns_base);
            self.ended = false;
        }
        self.attrs.clear();
        self.text.clear();
        self.pi_target.clear();
        self.cdata = false;
        self.expanded = 0;

        if !self.started {
            self.started = true;
            self.token_start = 0;
            if self.doc.len() > 5 && self.doc.starts_with(b"<?xml") && is_space(self.doc[5]) && !self.read_declaration() {
                return self.token;
            }
            self.token = Token::StartDocument;
            return self.token;
        }
        if self.pending_end {
            self.pending_end = false;
            self.token_start = if self.frames.is_empty() { self.pos } else { self.frame_ref };
            return self.emit_end();
        }
        // An entity's text read to its end: back to the text it stood in, its elements all
        // closed.
        while self.pos >= self.size() && !self.frames.is_empty() {
            let f = *self.frames.last().expect("a frame");
            if self.stack.len() != f.depth {
                return self.fail("An entity's elements have to close inside it.");
            }
            self.frames.pop();
            self.src = f.src;
            self.pos = f.resume;
        }
        if self.stack.is_empty() {
            while self.pos < self.size() && is_space(self.data()[self.pos]) {
                self.pos += 1;
            }
        }
        self.token_start = if self.frames.is_empty() { self.pos } else { self.frame_ref };
        if self.pos >= self.size() {
            if !self.stack.is_empty() || !self.seen_root {
                return self.fail("Premature end of document.");
            }
            self.token = Token::EndDocument;
            return self.token;
        }
        if self.data()[self.pos] != b'<' {
            if self.stack.is_empty() {
                let m = if self.seen_root { "Extra content at end of document." } else { "Start tag expected." };
                return self.fail(m);
            }
            return self.read_text();
        }
        if self.pos + 1 >= self.size() {
            self.pos = self.size();
            return self.fail("Premature end of document.");
        }
        match self.data()[self.pos + 1] {
            b'!' => self.read_bang(),
            b'?' => self.read_pi(),
            b'/' => {
                if self.stack.is_empty() {
                    let m = if self.seen_root { "Extra content at end of document." } else { "Start tag expected." };
                    return self.fail(m);
                }
                if self.frames.last().is_some_and(|f| self.stack.len() <= f.depth) {
                    return self.fail("An entity's elements have to close inside it.");
                }
                self.read_end_tag()
            }
            _ => {
                if self.stack.is_empty() && self.seen_root {
                    return self.fail("Extra content at end of document.");
                }
                self.read_start_tag()
            }
        }
    }

    fn read_text(&mut self) -> Token {
        let size = self.size();
        let mut end = find_byte(self.data(), b'<', self.pos).unwrap_or(size);
        // An entity whose text is markup is read as markup: the text stops
        // before its reference, and the entity's text is read next as if it stood there.
        let mut amp = self.pos;
        while amp < end {
            let Some(a) = find_byte(&self.data()[..end], b'&', amp) else { break };
            amp = a;
            let lim = end.min(amp + 1026);
            if let Some(s) = find_byte(&self.data()[..lim], b';', amp + 1) {
                let name = self.data()[amp + 1..s].to_vec();
                if s > amp + 1
                    && let Some(e) = self.find_entity(&name)
                    && self.has_markup(e, 0)
                {
                    if amp > self.pos {
                        end = amp; // the text before it first
                        break;
                    }
                    return self.enter_entity(e, s + 1);
                }
            }
            amp += 1;
        }
        let raw = self.data()[self.pos..end].to_vec();
        if !raw.contains(&b'&') && !raw.contains(&b'\r') {
            self.text = lossy(&raw);
        } else {
            let mut out = Vec::new();
            if !self.decode(&raw, false, &mut out, 0) {
                let m = self.decode_error;
                return self.fail(m);
            }
            self.text = lossy(&out);
        }
        self.pos = end;
        // Text that comes to nothing (an empty entity) is no token.
        if self.text.is_empty() {
            return self.read_next();
        }
        self.token = Token::Characters;
        self.token
    }

    fn read_bang(&mut self) -> Token {
        let rest = self.data()[self.pos..].to_vec();
        if rest.starts_with(b"<!--") {
            let Some(end) = find(&rest, b"-->", 4) else {
                self.pos = self.size();
                return self.fail("Unterminated comment.");
            };
            self.text = lossy(&rest[4..end]);
            self.pos += end + 3;
            self.token = Token::Comment;
            return self.token;
        }
        if rest.starts_with(b"<![CDATA[") {
            if self.stack.is_empty() {
                return self.fail("CDATA section outside the root element.");
            }
            let Some(end) = find(&rest, b"]]>", 9) else {
                self.pos = self.size();
                return self.fail("Unterminated CDATA section.");
            };
            let raw = &rest[9..end];
            if raw.contains(&b'\r') {
                let mut t = Vec::with_capacity(raw.len());
                let mut i = 0;
                while i < raw.len() {
                    if raw[i] == b'\r' {
                        t.push(b'\n');
                        if i + 1 < raw.len() && raw[i + 1] == b'\n' {
                            i += 1;
                        }
                    } else {
                        t.push(raw[i]);
                    }
                    i += 1;
                }
                self.text = lossy(&t);
            } else {
                self.text = lossy(raw);
            }
            self.cdata = true;
            self.pos += end + 3;
            self.token = Token::Characters;
            return self.token;
        }
        if rest.starts_with(b"<!DOCTYPE") {
            if self.seen_root || !self.stack.is_empty() {
                return self.fail("A DOCTYPE is only allowed before the root element.");
            }
            let n = rest.len();
            let mut p = 9;
            let mut subset = false;
            while p < n {
                let ch = rest[p];
                if ch == b'"' || ch == b'\'' {
                    match find_byte(&rest, ch, p + 1) {
                        Some(q) => p = q,
                        None => {
                            p = n;
                            break;
                        }
                    }
                } else if ch == b'<' && rest[p..].starts_with(b"<!--") {
                    match find(&rest, b"-->", p + 4) {
                        Some(q) => p = q + 2,
                        None => {
                            p = n;
                            break;
                        }
                    }
                } else if ch == b'[' {
                    subset = true;
                } else if ch == b']' {
                    subset = false;
                } else if ch == b'>' && !subset {
                    break;
                }
                p += 1;
            }
            if p >= n {
                self.pos = self.size();
                return self.fail("Unterminated DOCTYPE.");
            }
            let mut body = &rest[9..p];
            while body.first().is_some_and(|&c| is_space(c)) {
                body = &body[1..];
            }
            self.read_dtd_entities(body);
            self.text = lossy(body);
            self.pos += p + 1;
            self.token = Token::Dtd;
            return self.token;
        }
        self.fail("Unexpected markup after '<!'.")
    }

    fn read_pi(&mut self) -> Token {
        let n = self.size();
        let mut p = self.pos + 2;
        let nb = p;
        while p < n && is_name_char(self.data()[p]) {
            p += 1;
        }
        if p == nb || !is_name_start(self.data()[nb]) {
            self.pos = p;
            return self.fail("Invalid processing instruction target.");
        }
        let target = self.data()[nb..p].to_vec();
        if target.eq_ignore_ascii_case(b"xml") {
            self.pos = nb;
            return self.fail("An XML declaration is only allowed at the start of the document.");
        }
        while p < n && is_space(self.data()[p]) {
            p += 1;
        }
        let Some(end) = find(self.data(), b"?>", p) else {
            self.pos = n;
            return self.fail("Unterminated processing instruction.");
        };
        self.pi_target = lossy(&target);
        self.text = lossy(&self.data()[p..end]);
        self.pos = end + 2;
        self.token = Token::ProcessingInstruction;
        self.token
    }

    fn read_start_tag(&mut self) -> Token {
        if self.stack.len() >= self.max_depth {
            return self.fail("Elements are nested too deeply.");
        }
        let size = self.size();
        let mut p = self.pos + 1;
        let nb = p;
        while p < size && is_name_char(self.data()[p]) {
            p += 1;
        }
        if p == nb || !is_name_start(self.data()[nb]) {
            self.pos = p;
            return self.fail("StartTag: invalid element name.");
        }
        let qname = lossy(&self.data()[nb..p]);
        let ns_base = self.ns.len();
        self.attrs.clear();
        let mut empty = false;
        const HASH_FROM: usize = 32;
        let mut seen: HashSet<String> = HashSet::new(); // filled only past HASH_FROM
        loop {
            let before = p;
            while p < size && is_space(self.data()[p]) {
                p += 1;
            }
            if p >= size {
                self.pos = size;
                return self.fail("Premature end of document.");
            }
            let c = self.data()[p];
            if c == b'>' {
                p += 1;
                break;
            }
            if c == b'/' {
                if p + 1 < size && self.data()[p + 1] == b'>' {
                    p += 2;
                    empty = true;
                    break;
                }
                self.pos = p;
                return self.fail("Expected '>' after '/'.");
            }
            if p == before {
                self.pos = p;
                return self.fail("Expected whitespace between attributes.");
            }
            if !is_name_start(c) {
                self.pos = p;
                return self.fail("Invalid attribute name.");
            }
            let an = p;
            while p < size && is_name_char(self.data()[p]) {
                p += 1;
            }
            let aname = lossy(&self.data()[an..p]);
            while p < size && is_space(self.data()[p]) {
                p += 1;
            }
            if p >= size || self.data()[p] != b'=' {
                self.pos = p;
                return self.fail("Expected '=' after the attribute name.");
            }
            p += 1;
            while p < size && is_space(self.data()[p]) {
                p += 1;
            }
            if p >= size || (self.data()[p] != b'"' && self.data()[p] != b'\'') {
                self.pos = p;
                return self.fail("Expected a quoted attribute value.");
            }
            let quote = self.data()[p];
            p += 1;
            let Some(vend) = find_byte(self.data(), quote, p) else {
                self.pos = size;
                return self.fail("Premature end of document.");
            };
            let raw = self.data()[p..vend].to_vec();
            if let Some(lt) = raw.iter().position(|&c| c == b'<') {
                self.pos = p + lt;
                return self.fail("'<' is not allowed in attribute values.");
            }
            if self.attrs.len() >= MAX_ATTRIBUTES || self.ns.len() >= MAX_NAMESPACES {
                self.pos = an;
                return self.fail("Too many attributes or namespace declarations.");
            }
            let value = if raw.iter().any(|&c| matches!(c, b'&' | b'\t' | b'\n' | b'\r')) {
                let mut out = Vec::new();
                if !self.decode(&raw, true, &mut out, 0) {
                    self.pos = p;
                    let m = self.decode_error;
                    return self.fail(m);
                }
                lossy(&out)
            } else {
                lossy(&raw)
            };
            if aname == "xmlns" {
                self.ns.push(Ns { prefix: String::new(), uri: value });
            } else if let Some(pre) = aname.strip_prefix("xmlns:") {
                // `xmlns:` with no prefix declares nothing, but books have it (a tool's typo
                // for xmlns=): dropped.
                if !pre.is_empty() {
                    self.ns.push(Ns { prefix: pre.to_string(), uri: value });
                }
            } else {
                // A dozen are looked through; past HASH_FROM they are hashed (review
                // 2026-11-21b A4).
                let again = if self.attrs.len() < HASH_FROM {
                    self.attrs.iter().any(|a| a.qualified_name == aname)
                } else {
                    if seen.is_empty() {
                        seen.extend(self.attrs.iter().map(|a| a.qualified_name.clone()));
                    }
                    !seen.insert(aname.clone())
                };
                if again {
                    self.pos = an;
                    return self.fail("Attribute redefined.");
                }
                self.attrs.push(Attribute { qualified_name: aname, value, ..Attribute::default() });
            }
            p = vend + 1;
        }
        // Now that every declaration on the element is known, names can be resolved.
        self.finish_element_names(&qname);
        match self.lookup(&self.prefix.clone(), false).map(str::to_string) {
            None if !self.prefix.is_empty() => {
                self.pos = nb;
                let m = format!("Namespace prefix '{}' not declared.", self.prefix);
                return self.fail(m);
            }
            u => self.uri = u.unwrap_or_default(),
        }
        for i in 0..self.attrs.len() {
            let q = self.attrs[i].qualified_name.clone();
            match q.find(':') {
                Some(colon) if colon > 0 && colon + 1 < q.len() => {
                    let (pre, name) = (q[..colon].to_string(), q[colon + 1..].to_string());
                    let Some(u) = self.lookup(&pre, true).map(str::to_string) else {
                        self.pos = nb;
                        return self.fail(format!("Namespace prefix '{pre}' not declared."));
                    };
                    let a = &mut self.attrs[i];
                    (a.prefix, a.name, a.namespace_uri) = (pre, name, u);
                }
                _ => self.attrs[i].name = q,
            }
        }
        self.stack.push(Open { qname, ns_base });
        self.seen_root = true;
        self.pos = p;
        self.pending_end = empty;
        self.token = Token::StartElement;
        self.token
    }

    fn read_end_tag(&mut self) -> Token {
        let size = self.size();
        let mut p = self.pos + 2;
        let nb = p;
        while p < size && is_name_char(self.data()[p]) {
            p += 1;
        }
        let qname = self.data()[nb..p].to_vec();
        while p < size && is_space(self.data()[p]) {
            p += 1;
        }
        if p >= size {
            self.pos = size;
            return self.fail("Premature end of document.");
        }
        if self.data()[p] != b'>' {
            self.pos = p;
            return self.fail("Expected '>' to close the end tag.");
        }
        if self.stack.last().is_none_or(|o| o.qname.as_bytes() != qname.as_slice()) {
            self.pos = nb;
            return self.fail("Opening and ending tag mismatch.");
        }
        self.pos = p + 1;
        self.emit_end()
    }

    /// The EndElement of the innermost open element.
    fn emit_end(&mut self) -> Token {
        let top = self.stack.pop().expect("an open element");
        self.finish_element_names(&top.qname);
        self.uri = self.lookup(&self.prefix.clone(), false).unwrap_or("").to_string();
        self.ended = true;
        self.ended_ns_base = top.ns_base;
        self.token = Token::EndElement;
        self.token
    }

    fn finish_element_names(&mut self, qname: &str) {
        self.qname = qname.to_string();
        match qname.find(':') {
            Some(colon) if colon > 0 && colon + 1 < qname.len() => {
                self.prefix = qname[..colon].to_string();
                self.local = qname[colon + 1..].to_string();
            }
            _ => {
                self.prefix.clear();
                self.local = qname.to_string();
            }
        }
    }

    // ---- entities and text ----

    fn read_dtd_entities(&mut self, dtd: &[u8]) {
        let n = dtd.len();
        // The index just past the '>' that closes a declaration, quoted text skipped.
        let past_gt = |mut p: usize| -> usize {
            while p < n {
                let ch = dtd[p];
                if ch == b'"' || ch == b'\'' {
                    match find_byte(dtd, ch, p + 1) {
                        Some(q) => p = q + 1,
                        None => return n,
                    }
                } else if ch == b'>' {
                    return p + 1;
                } else {
                    p += 1;
                }
            }
            n
        };
        let mut i = 0;
        while i < n {
            if dtd[i..].starts_with(b"<!--") {
                match find(dtd, b"-->", i + 4) {
                    Some(q) => {
                        i = q + 3;
                        continue;
                    }
                    None => return,
                }
            }
            if !dtd[i..].starts_with(b"<!ENTITY") {
                i += 1;
                continue;
            }
            let mut p = i + 8;
            while p < n && is_space(dtd[p]) {
                p += 1;
            }
            if p < n && dtd[p] != b'%' {
                // a parameter entity is not one that text can use
                let nb = p;
                while p < n && is_name_char(dtd[p]) {
                    p += 1;
                }
                let name = &dtd[nb..p];
                while p < n && is_space(dtd[p]) {
                    p += 1;
                }
                if !name.is_empty() && p < n && (dtd[p] == b'"' || dtd[p] == b'\'') && self.entities.len() < MAX_ENTITIES {
                    let q = dtd[p];
                    if let Some(end) = find_byte(dtd, q, p + 1) {
                        // The first declaration is the one that counts.
                        if !self.entity_at.contains_key(name) {
                            self.entity_at.insert(name.to_vec(), self.entities.len());
                            self.entities.push(Entity { value: dtd[p + 1..end].to_vec(), markup: None });
                        }
                    }
                }
            }
            i = past_gt(p);
        }
    }

    fn find_entity(&self, name: &[u8]) -> Option<usize> {
        if self.entities.is_empty() {
            return None;
        }
        self.entity_at.get(name).copied()
    }

    /// Whether an entity's text holds markup: a '<' of its own, or a reference to an entity
    /// that holds some. Worked out once; a loop of references is not markup (decode()
    /// refuses it as recursive).
    fn has_markup(&mut self, e: usize, depth: usize) -> bool {
        if let Some(m) = self.entities[e].markup {
            return m;
        }
        if depth >= MAX_ENTITY_DEPTH {
            return false;
        }
        let value = self.entities[e].value.clone();
        let mut markup = value.contains(&b'<');
        let mut i = 0;
        while !markup {
            let Some(a) = find_byte(&value, b'&', i) else { break };
            let Some(semi) = find_byte(&value, b';', a + 1) else { break };
            if let Some(inner) = self.find_entity(&value[a + 1..semi])
                && inner != e
            {
                markup = self.has_markup(inner, depth + 1);
            }
            i = a + 1;
        }
        self.entities[e].markup = Some(markup);
        markup
    }

    /// Reads entity `e`'s text in place of the reference that ends at `resume`.
    fn enter_entity(&mut self, e: usize, resume: usize) -> Token {
        self.frame_bytes += self.entities[e].value.len() + 1;
        if self.frames.len() >= MAX_ENTITY_DEPTH || self.frame_bytes > MAX_EXPANSION {
            return self.fail("Entity expansion is too large or recursive.");
        }
        if self.frames.is_empty() {
            self.frame_ref = self.pos;
        }
        self.frames.push(Frame { src: self.src, resume, depth: self.stack.len() });
        self.src = Src::Entity(e);
        self.pos = 0;
        self.read_next()
    }

    fn decode(&mut self, raw: &[u8], attribute: bool, out: &mut Vec<u8>, depth: usize) -> bool {
        let n = raw.len();
        let mut i = 0;
        while i < n {
            let c = raw[i];
            if c == b'&' {
                let semi = find_byte(raw, b';', i + 1);
                let Some(semi) = semi.filter(|&s| s != i + 1 && s - i <= 1024) else {
                    self.decode_error = "Invalid entity reference: a '&' has to be written &amp;.";
                    return false;
                };
                let r = &raw[i + 1..semi];
                if r[0] == b'#' {
                    let mut cp: u32 = 0;
                    let mut ok = r.len() > 1;
                    if ok && (r[1] == b'x' || r[1] == b'X') {
                        ok = r.len() > 2;
                        for &d in r.iter().skip(2) {
                            if !ok {
                                break;
                            }
                            match (d as char).to_digit(16) {
                                Some(v) if cp <= 0x10FFFF => cp = cp * 16 + v,
                                _ => ok = false,
                            }
                        }
                    } else {
                        for &d in r.iter().skip(1) {
                            if !ok {
                                break;
                            }
                            if !d.is_ascii_digit() || cp > 0x10FFFF {
                                ok = false;
                            } else {
                                cp = cp * 10 + (d - b'0') as u32;
                            }
                        }
                    }
                    if !ok || cp == 0 || cp > 0x10FFFF || (0xD800..0xE000).contains(&cp) {
                        self.decode_error = "Invalid character reference.";
                        return false;
                    }
                    append_utf8(out, cp);
                } else if r == b"amp" {
                    out.push(b'&');
                } else if r == b"lt" {
                    out.push(b'<');
                } else if r == b"gt" {
                    out.push(b'>');
                } else if r == b"quot" {
                    out.push(b'"');
                } else if r == b"apos" {
                    out.push(b'\'');
                } else {
                    match self.find_entity(r) {
                        None => out.extend_from_slice(&raw[i..=semi]), // not ours to judge: kept as written
                        Some(e) => {
                            let value = self.entities[e].value.clone();
                            self.expanded += value.len();
                            if depth >= MAX_ENTITY_DEPTH || self.expanded > MAX_EXPANSION {
                                self.decode_error = "Entity expansion is too large or recursive.";
                                return false;
                            }
                            if !self.decode(&value, attribute, out, depth + 1) {
                                return false;
                            }
                        }
                    }
                }
                i = semi + 1;
            } else if c == b'\r' {
                out.push(if attribute { b' ' } else { b'\n' });
                i += 1;
                if i < n && raw[i] == b'\n' {
                    i += 1;
                }
            } else if attribute && (c == b'\t' || c == b'\n') {
                out.push(b' ');
                i += 1;
            } else {
                let mut j = i + 1;
                while j < n && raw[j] != b'&' && raw[j] != b'\r' && !(attribute && (raw[j] == b'\t' || raw[j] == b'\n')) {
                    j += 1;
                }
                out.extend_from_slice(&raw[i..j]);
                i = j;
            }
        }
        true
    }

    // ---- helpers over whole elements ----

    /// From a StartElement: the text of the element; the reader ends up at its EndElement.
    /// See [`ElementText`] for a child element.
    pub fn read_element_text(&mut self, mode: ElementText) -> String {
        let mut result = String::new();
        if self.token != Token::StartElement {
            self.fail("read_element_text() has to be called at a start element.");
            return result;
        }
        let mut depth = 0usize;
        loop {
            match self.read_next() {
                Token::Characters => result.push_str(&self.text),
                Token::StartElement => match mode {
                    ElementText::ErrorOnUnexpectedElement => {
                        self.fail("Unexpected child element in read_element_text().");
                        return result;
                    }
                    ElementText::SkipChildElements => self.skip_current_element(),
                    ElementText::IncludeChildElements => depth += 1,
                },
                Token::EndElement => {
                    if depth == 0 {
                        return result;
                    }
                    depth -= 1;
                }
                Token::Invalid | Token::EndDocument => return result,
                _ => {}
            }
        }
    }

    /// Reads on to the end of the current element, leaving out whatever is inside it: from a
    /// StartElement (or from inside the element) the reader ends up at its EndElement.
    pub fn skip_current_element(&mut self) {
        let mut depth = 1usize;
        while depth > 0 {
            match self.read_next() {
                Token::StartElement => depth += 1,
                Token::EndElement => depth -= 1,
                _ if self.at_end() => return,
                _ => {}
            }
        }
    }
}
