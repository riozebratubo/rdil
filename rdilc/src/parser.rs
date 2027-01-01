//! The recursive-descent parser (dilc's dil_parser.cpp), mirrored: the same functions in
//! the same order, the same recoveries and the same messages.
//!
//! Where it differs, for Rust: elements are built into the file's arena (`File::elements`,
//! `ElemId`) rather than as owned trees; a nesting level is counted by `nested()` rather
//! than an RAII guard.

use crate::ast::*;
use crate::diag::{Diags, Loc};
use crate::lexer::{LexOptions, Tok, Token, lex};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

// How deep a file may nest, and how long one chain in it may be, before the parser
// refuses it -- in words, where there used to be a stack overflow (see dil_parser.h).
pub const NEST_DEFAULT: i32 = 200;
pub const NEST_COMPILING: i32 = 200;
pub const CHAIN_LIMIT: i32 = 5000;
pub const TERNARY_LIMIT: i32 = 400;
/// Statements inside statements.
pub const STMT_NEST: i32 = 60;

/// The check pass over Components nothing names (File::unused_components): with it set,
/// parse() makes each of them as if `.create()` were written, so sema checks what it
/// holds. dilc's main sets it for that pass alone.
pub static MAKE_UNUSED_COMPONENTS: AtomicBool = AtomicBool::new(false);

fn make_unused_components() -> bool {
    MAKE_UNUSED_COMPONENTS.load(Ordering::Relaxed)
}

// ---- types -------------------------------------------------------------------------------

impl PartialEq for Type {
    fn eq(&self, b: &Type) -> bool {
        if self.kind != b.kind {
            return false;
        }
        match self.kind {
            TypeKind::Handle => self.name == b.name && self.tmpl == b.tmpl,
            TypeKind::Native | TypeKind::Named | TypeKind::Enum | TypeKind::Struct => self.name == b.name,
            TypeKind::List | TypeKind::Model | TypeKind::Table | TypeKind::Tree => {
                matches!((&self.elem, &b.elem), (Some(x), Some(y)) if x == y)
            }
            TypeKind::Map => {
                matches!((&self.key, &b.key), (Some(x), Some(y)) if x == y) && matches!((&self.elem, &b.elem), (Some(x), Some(y)) if x == y)
            }
            _ => true,
        }
    }
}

fn elem_name(t: &Option<std::rc::Rc<Type>>) -> String {
    t.as_ref().map_or_else(|| "?".to_string(), |e| type_name(e))
}

pub fn type_name(t: &Type) -> String {
    match t.kind {
        TypeKind::Void => "void".into(),
        TypeKind::Int => "int".into(),
        TypeKind::Real => "real".into(),
        TypeKind::Bool => "bool".into(),
        TypeKind::String => "string".into(),
        TypeKind::Color => "color".into(),
        TypeKind::Element => {
            if t.name.is_empty() {
                "element".into()
            } else {
                t.name.clone()
            }
        }
        TypeKind::Named | TypeKind::Enum | TypeKind::Handle | TypeKind::Native | TypeKind::Struct => t.name.clone(),
        TypeKind::List => format!("list<{}>", elem_name(&t.elem)),
        TypeKind::Map => format!("map<{}, {}>", elem_name(&t.key), elem_name(&t.elem)),
        TypeKind::Model => format!("model<{}>", elem_name(&t.elem)),
        TypeKind::Table => format!("table<{}>", elem_name(&t.elem)),
        TypeKind::Tree => format!("tree<{}>", elem_name(&t.elem)),
        TypeKind::Unknown => "<unknown>".into(),
    }
}

pub fn type_is_number(t: &Type) -> bool {
    matches!(t.kind, TypeKind::Int | TypeKind::Real)
}

/// string, struct, list or map: taken by reference
pub fn type_is_heavy(t: &Type) -> bool {
    matches!(t.kind, TypeKind::String | TypeKind::Struct | TypeKind::List | TypeKind::Map)
}

// ---- escapes -----------------------------------------------------------------------------

fn hex_at(raw: &[u8], at: usize, n: usize) -> Option<u32> {
    if at + n > raw.len() {
        return None;
    }
    let mut v = 0u32;
    for &c in &raw[at..at + n] {
        let d = (c as char).to_digit(16)?;
        v = v * 16 + d;
    }
    Some(v)
}

fn push_utf8(out: &mut Vec<u8>, cp: u32) {
    // as dilc writes it, a lone surrogate included (lone_surrogate() refuses those first)
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.push((0xC0 | (cp >> 6)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else if cp < 0x10000 {
        out.push((0xE0 | (cp >> 12)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else {
        out.push((0xF0 | (cp >> 18)) as u8);
        out.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    }
}

/// Whether `title` is written on an element: what makes a Menu inside a Menu a submenu,
/// and one in a MenuBar an entry.
pub fn has_title(el: &Element) -> bool {
    el.props.iter().any(|a| a.name == "title")
}

/// A menu with a title, wrapped in the entry that opens it: a MenuBarItem in a MenuBar
/// (`bar`), else a MenuItem, a submenu's row. Gives the entry back, the menu inside it.
/// `id`: the menu's, when it was written without one.
pub fn wrap_titled_menu(arena: &mut Vec<Element>, child: ElemId, bar: bool, id: &str) -> ElemId {
    let c = &mut arena[child.idx()];
    let Some(title) = c.props.iter().position(|a| a.name == "title") else { return child };
    if c.id.is_empty() {
        // (sema exempts the dil_submenu_ prefix from the reserved-name rule)
        c.id = id.into();
    }
    let (cloc, tok_begin, cid) = (c.loc, c.tok_begin, c.id.clone());
    let t = c.props.remove(title);
    let mut props = vec![Assignment::new(t.loc, "text", t.value)];
    if !bar {
        let mut sub = Expr::new(ExprKind::BoolLit, cloc);
        sub.bval = true;
        props.push(Assignment::new(cloc, "dil_submenu", Some(Box::new(sub))));
    }
    // `visible` and `enabled` written on the menu are its entry's
    let (entrys, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut c.props).into_iter().partition(|a| a.name == "visible" || a.name == "enabled");
    c.props = kept;
    props.extend(entrys);

    let mut h = Handler::new(cloc, if bar { "onClicked" } else { "onTriggered" });
    let mut call = Expr::new(ExprKind::Call, cloc);
    call.text = if bar { "open" } else { "dil_openSubmenu" }.into();
    call.qual = cid.clone();
    let mut obj = Expr::new(ExprKind::Ident, cloc);
    obj.text = cid;
    call.object = Some(Box::new(obj));
    let mut st = Stmt::new(StmtKind::Expr, cloc);
    st.value = Some(Box::new(call));
    h.body.stmts.push(st);

    let kind = if bar { "MenuBarItem" } else { "MenuItem" };
    arena.push(Element { loc: cloc, kind: kind.into(), tok_begin, props, handlers: vec![h], children: vec![child], ..Element::default() });
    ElemId(arena.len() as u32 - 1)
}

/// A string token's raw body with its escapes decoded. `js`: an expression's string
/// literal, read as JavaScript  reads one -- \b \f \v, a line continued by a
/// backslash, any other escaped character as itself. Off for the strings that name a
/// header, a class or a path, where a backslash stays what it is.
pub fn unescape(raw: &str, js: bool) -> String {
    let raw = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] != b'\\' || i + 1 >= raw.len() {
            out.push(raw[i]);
            i += 1;
            continue;
        }
        i += 1;
        match raw[i] {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'0' => out.push(0),
            b'\\' => out.push(b'\\'),
            b'"' => out.push(b'"'),
            b'{' => out.push(b'{'),
            b'}' => out.push(b'}'),
            b'\'' => out.push(b'\''),
            kind @ (b'u' | b'x') => {
                // \uXXXX (a surrogate pair of two is one code point), \u{X...} and \xHH
                let mut cp = 0u32;
                let mut used = 0usize;
                if kind == b'x' {
                    if let Some(v) = hex_at(raw, i + 1, 2) {
                        cp = v;
                        used = 2;
                    }
                } else if i + 1 < raw.len() && raw[i + 1] == b'{' {
                    if let Some(close) = raw[i + 2..].iter().position(|&c| c == b'}').map(|p| p + i + 2)
                        && close > i + 2
                        && close - (i + 2) <= 6
                        && let Some(v) = hex_at(raw, i + 2, close - (i + 2))
                        && v <= 0x10FFFF
                    {
                        cp = v;
                        used = close - i;
                    }
                } else if let Some(v) = hex_at(raw, i + 1, 4) {
                    cp = v;
                    used = 4;
                    if (0xD800..=0xDBFF).contains(&cp)
                        && i + 10 < raw.len()
                        && raw[i + 5] == b'\\'
                        && raw[i + 6] == b'u'
                        && let Some(lo) = hex_at(raw, i + 7, 4)
                        && (0xDC00..=0xDFFF).contains(&lo)
                    {
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        used = 10;
                    }
                }
                if used == 0 {
                    out.push(b'\\');
                    out.push(kind);
                } else {
                    i += used;
                    push_utf8(&mut out, cp);
                }
            }
            c => {
                if !js {
                    out.push(b'\\');
                    out.push(c);
                } else if c == b'b' {
                    out.push(8);
                } else if c == b'f' {
                    out.push(12);
                } else if c == b'v' {
                    out.push(11);
                } else if c == b'\r' {
                    if i + 1 < raw.len() && raw[i + 1] == b'\n' {
                        i += 1;
                    }
                } else if c != b'\n' {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// A SplitView's attached properties are the Layout ones under another name.
fn split_view_attached(s: &str) -> bool {
    matches!(s, "preferredWidth" | "preferredHeight" | "minimumWidth" | "minimumHeight" | "maximumWidth" | "maximumHeight" | "fillWidth" | "fillHeight")
}

fn type_from_name(s: &str) -> Type {
    Type::of(match s {
        "int" => TypeKind::Int,
        "real" | "double" => TypeKind::Real,
        "bool" => TypeKind::Bool,
        "string" => TypeKind::String,
        "color" => TypeKind::Color,
        "element" => TypeKind::Element,
        _ => TypeKind::Unknown,
    })
}

/// font.pointSize is font.pixelSize, written and read.
fn font_point_size(name: &mut String) {
    if name == "font.pointSize" {
        *name = "font.pixelSize".into();
    }
}

fn looks_like_handler(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 2 && b[0] == b'o' && b[1] == b'n' && b[2].is_ascii_uppercase()
}

/// Where a string's body writes half of a surrogate pair on its own, or None.
fn lone_surrogate(raw: &str) -> Option<usize> {
    let raw = raw.as_bytes();
    let mut i = 0;
    while i + 1 < raw.len() {
        if raw[i] != b'\\' {
            i += 1;
            continue;
        }
        if raw[i + 1] != b'u' {
            i += 2; // some other escape: its second character is not a backslash to read
            continue;
        }
        if i + 2 < raw.len() && raw[i + 2] == b'{' {
            let Some(close) = raw[i + 3..].iter().position(|&c| c == b'}').map(|p| p + i + 3) else {
                i += 1;
                continue;
            };
            if close - (i + 3) > 6 {
                i += 1;
                continue;
            }
            let mut cp = 0u32;
            for &c in &raw[i + 3..close] {
                cp = match (c as char).to_digit(16) {
                    None => 0x110000,
                    Some(d) => cp.wrapping_mul(16).wrapping_add(d),
                };
            }
            if (0xD800..=0xDFFF).contains(&cp) {
                return Some(i);
            }
            i = close + 1;
            continue;
        }
        let Some(cp) = hex_at(raw, i + 2, 4) else {
            i += 1;
            continue;
        };
        if (0xDC00..=0xDFFF).contains(&cp) {
            return Some(i); // the low half, with no high half before it
        }
        if (0xD800..=0xDBFF).contains(&cp) {
            let ok = i + 7 < raw.len()
                && raw[i + 6] == b'\\'
                && raw[i + 7] == b'u'
                && hex_at(raw, i + 8, 4).is_some_and(|lo| (0xDC00..=0xDFFF).contains(&lo));
            if !ok {
                return Some(i);
            }
            i += 12; // both halves
            continue;
        }
        i += 6;
    }
    None
}

// ---- the parser --------------------------------------------------------------------------

pub struct Parser<'t, 'd> {
    t: &'t [Token],
    /// a control DIL ships: Expr::css_color
    css_colors: bool,
    max_nest: i32,
    nest: i32,
    /// `?:` in the else of `?:`, as deep as this one is
    ternaries: i32,
    /// statements inside statements
    stmts: i32,
    /// too deep: said, and the file abandoned
    gave_up: bool,
    /// parsing again what was parsed once
    quiet: bool,
    quiet_errors: i32,
    /// a global's property or signal is being read
    in_global: bool,
    /// ids nest_submenus() gave submenus written without one
    submenus: i32,
    /// ids stack_initial_items() gave StackViews written without one
    stacks_made: i32,
    /// lets hoist_indexes() made
    indexes: i32,
    /// Components nothing names, for File::unused_components
    unused: Vec<UnusedComponent>,
    /// ...by the token each starts at
    unused_seen: BTreeSet<i32>,
    /// Components nested past 8: said once
    deep_said: i32,
    /// arrows written as values, for the component
    lambdas: Vec<FuncDecl>,
    /// ...by the token each starts at
    lambda_names: BTreeMap<usize, String>,
    d: &'d mut Diags,
    i: usize,
    /// inside a statement header; see header_expr()
    no_struct: bool,
    /// switch statements lowered, for their temporaries
    switches: i32,
    /// parsing a hole: its strings do not interpolate
    plain_strings: bool,
    /// a let type's '>' was a `>=`: its `=` is read
    split_eq: bool,
    /// the file being built: its element arena above all
    f: File,
}

/// Parses a file. `css_colors`: the file is one of the controls DIL ships.
pub fn parse(toks: &[Token], d: &mut Diags, css_colors: bool, max_nest: i32) -> File {
    Parser::new(toks, d, css_colors, max_nest).run()
}

/// Parses a file into the compile's one element arena (the loader's): the File given back
/// holds no elements of its own, and its ids name `arena`'s. dilc's elements live on the
/// heap whichever File holds them, so merging files moves no element.
pub fn parse_into(toks: &[Token], d: &mut Diags, css_colors: bool, max_nest: i32, arena: &mut Vec<Element>) -> File {
    let mut p = Parser::new(toks, d, css_colors, max_nest);
    p.f.elements = std::mem::take(arena);
    let mut f = p.run();
    *arena = std::mem::take(&mut f.elements);
    f
}

impl<'t, 'd> Parser<'t, 'd> {
    pub fn new(toks: &'t [Token], d: &'d mut Diags, css_colors: bool, max_nest: i32) -> Self {
        Parser {
            t: toks,
            css_colors,
            max_nest,
            nest: 0,
            ternaries: 0,
            stmts: 0,
            gave_up: false,
            in_global: false,
            quiet: false,
            quiet_errors: 0,
            submenus: 0,
            stacks_made: 0,
            indexes: 0,
            unused: Vec::new(),
            unused_seen: BTreeSet::new(),
            deep_said: 0,
            lambdas: Vec::new(),
            lambda_names: BTreeMap::new(),
            d,
            i: 0,
            no_struct: false,
            switches: 0,
            plain_strings: false,
            split_eq: false,
            f: File::default(),
        }
    }

    pub fn run(mut self) -> File {
        while !self.at_end() {
            // native type ProfileViewModel class "ns::ProfileViewModel" header "pvm.h"
            if self.is_ident("native", 0) && self.is_ident("type", 1) {
                let mut t = NativeTypeDecl { loc: self.peek(0).loc, ..NativeTypeDecl::default() };
                self.next(); // 'native'
                self.next(); // 'type'
                t.name = self.expect_ident("the type's name, as in `native type Model class \"ns::Model\" header \"model.h\"`");
                for word in ["class", "header"] {
                    if !self.is_ident(word, 0) || self.peek(1).kind != Tok::String {
                        let l = self.peek(0).loc;
                        self.err(l, format!("expected `{word} \"...\"`: a native type names its C++ class and the header declaring it"));
                        break;
                    }
                    self.next();
                    let v = unescape(&self.next().text, false);
                    if word == "class" {
                        t.cls = v;
                    } else {
                        t.header = v;
                    }
                }
                self.accept_punct(";");
                self.f.native_types.push(t);
                continue;
            }

            if self.is_ident("native", 0) && (self.is_ident("element", 1) || self.is_ident("object", 1)) {
                let d = self.native_element_decl();
                self.f.native_elements.push(d);
                continue;
            }

            if self.is_ident("native", 0) && self.is_ident("struct", 1) {
                let d = self.native_struct_decl();
                self.f.structs.push(d);
                continue;
            }

            if self.is_ident("native", 0) {
                self.next();
                if self.peek(0).kind == Tok::Raw {
                    let raw = self.next();
                    if !self.f.native.is_empty() {
                        self.f.native.push('\n');
                    }
                    self.f.native += &raw.text;
                    self.f.natives.push(NativeBlock { line: raw.loc.line, text: raw.text.clone() });
                } else {
                    let l = self.peek(0).loc;
                    self.err(l, "expected '{' after 'native'");
                }
                continue;
            }

            if (self.is_ident("enum", 0) || self.is_ident("struct", 0)) && self.peek(1).kind == Tok::Ident && self.is_punct("{", 2) {
                if self.is_ident("enum", 0) {
                    let d = self.enum_decl();
                    self.f.enums.push(d);
                } else {
                    let d = self.struct_decl();
                    self.f.structs.push(d);
                }
                continue;
            }

            if self.is_ident("global", 0) && self.peek(1).kind == Tok::Ident && self.global_head_ends(2) {
                let g = self.global_decl();
                self.f.globals.push(g);
                continue;
            }

            if self.is_ident("import", 0) {
                let loc = self.next().loc;
                if self.peek(0).kind == Tok::String {
                    let at = self.peek(0).loc;
                    let path = unescape(&self.next().text, false);
                    if crate::loader::valid_utf8_text(&path) {
                        self.f.imports.push(ImportDecl { loc, path });
                    } else {
                        self.err(at, "the import path is not valid UTF-8; save the file as UTF-8 or name the file in plain ASCII");
                    }
                } else {
                    let l = self.peek(0).loc;
                    self.err(l, "expected a quoted path after 'import', as in import \"card.dil\"");
                }
                self.accept_punct(";");
                continue;
            }

            if self.accept_punct(";") {
                continue;
            }

            if self.peek(0).kind != Tok::Ident {
                let l = self.peek(0).loc;
                self.err(l, "expected a component declaration, as in `MainScreen : VerticalLayout { ... }`");
                self.next();
                continue;
            }

            // JavaScript's `class X { }`, said once and skipped whole
            if self.is_ident("class", 0) && self.peek(1).kind == Tok::Ident {
                let l = self.peek(0).loc;
                self.err(l, no_js_word("class"));
                self.skip_js_construct();
                continue;
            }

            let c = self.component();
            self.f.components.push(c);
        }
        self.f.unused_components = std::mem::take(&mut self.unused);
        self.f
    }

    // ---- token helpers ----

    fn peek(&self, k: usize) -> &'t Token {
        let i = self.i + k;
        if i < self.t.len() { &self.t[i] } else { self.t.last().expect("the End token") }
    }

    fn next(&mut self) -> &'t Token {
        let t = self.peek(0);
        if self.i < self.t.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn at_end(&self) -> bool {
        self.peek(0).kind == Tok::End
    }

    fn is_punct(&self, p: &str, k: usize) -> bool {
        let t = self.peek(k);
        t.kind == Tok::Punct && t.text == p
    }

    fn is_ident(&self, s: &str, k: usize) -> bool {
        let t = self.peek(k);
        t.kind == Tok::Ident && t.text == s
    }

    fn accept_punct(&mut self, p: &str) -> bool {
        if !self.is_punct(p, 0) {
            return false;
        }
        self.next();
        true
    }

    fn expect_punct(&mut self, p: &str) {
        if self.accept_punct(p) {
            return;
        }
        let l = self.peek(0).loc;
        self.err(l, format!("expected '{p}'"));
    }

    fn expect_ident(&mut self, what: &str) -> String {
        if self.peek(0).kind == Tok::Ident {
            return self.next().text.clone();
        }
        let l = self.peek(0).loc;
        self.err(l, format!("expected {what}"));
        String::new()
    }

    fn err(&mut self, loc: Loc, msg: impl Into<String>) {
        // past give_up() the rest of the file is unread: every level on the way out
        // finding its '}' missing is not news
        if self.gave_up {
            return;
        }
        if !self.quiet {
            self.d.error(loc, msg);
        } else {
            self.quiet_errors += 1;
        }
    }

    /// One level of whatever nests, counted for as long as `f` runs (dilc's Nest).
    fn nested<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }

    /// Whether this level is one too many. Said once, and then the rest of the file is
    /// given up.
    fn too_deep(&mut self, what: &str) -> bool {
        if self.nest <= self.max_nest {
            return false;
        }
        let m = self.max_nest;
        self.give_up(&format!("{what} nested more than {m} deep"));
        true
    }

    /// Past a limit: said once, and the rest of the file left unread.
    fn give_up(&mut self, what: &str) {
        if !self.gave_up {
            self.gave_up = true;
            let l = self.peek(0).loc;
            self.d.error(
                l,
                format!(
                    "{what}, which is more than dilc and the C++ compiler after it take; nothing further in this file is read. Split it: a function for part of an expression, a component for part of a tree, a list for a table of values"
                ),
            );
        }
        self.i = self.t.len() - 1;
    }

    /// Skips to the next member boundary so one bad line does not cascade.
    fn recover(&mut self) {
        let mut depth = 0;
        while !self.at_end() {
            if self.is_punct("{", 0) {
                depth += 1;
            }
            if self.is_punct("}", 0) {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            }
            if depth == 0 && self.is_punct(";", 0) {
                self.next();
                return;
            }
            self.next();
        }
    }

    // ---- declarations ----

    /// int, real, bool, string, color; list<T>; or a name sema resolves. `eq_ok`: the
    /// type is a let's, so an `=` may follow it, joined to the '>' (`list<int>= [1]`).
    fn parse_type(&mut self, what: &str, eq_ok: bool) -> Type {
        let n = self.expect_ident(what);
        if n.is_empty() {
            return Type::default();
        }
        if n == "list" && self.accept_punct("<") {
            let element = self.parse_type("a list's element type", false);
            self.close_angle(eq_ok);
            return Type::list_of(element);
        }
        // model<Contact>: rows app code supplies
        if n == "model" && self.accept_punct("<") {
            let row = self.parse_type("a model's row type", false);
            self.close_angle(eq_ok);
            return Type::model_of(row);
        }
        // tree<Node>
        if n == "tree" && self.accept_punct("<") {
            let node = self.parse_type("a tree's node type", false);
            self.close_angle(eq_ok);
            return Type::tree_of(node);
        }
        // table<Cell>
        if n == "table" && self.accept_punct("<") {
            let cell = self.parse_type("a table's cell type", false);
            self.close_angle(eq_ok);
            return Type::table_of(cell);
        }
        // map<K, V>: int/string/bool keys, sema checks which
        if n == "map" && self.accept_punct("<") {
            let key = self.parse_type("a map's key type", false);
            self.expect_punct(",");
            let value = self.parse_type("a map's value type", false);
            self.close_angle(eq_ok);
            return Type::map_of(key, value);
        }
        // `Nav.Route`: the enum of a .nav's routes, declared as NavRoute
        if self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident && self.peek(1).text == "Route" {
            self.next();
            self.next();
            return Type::named(&(n + "Route"));
        }
        let t = type_from_name(&n);
        if t.kind == TypeKind::Unknown { Type::named(&n) } else { t }
    }

    /// The '>' that ends list<T>; for a let's type perhaps the first half of `>=`.
    fn close_angle(&mut self, eq_ok: bool) {
        if self.accept_punct(">") {
            return;
        }
        if eq_ok && self.is_punct(">=", 0) {
            self.next();
            self.split_eq = true;
            return;
        }
        let l = self.peek(0).loc;
        self.err(l, "expected '>'");
    }

    /// Between two enum items, struct fields or struct-literal fields: ',' or ';', or a
    /// line break.
    fn item_separator(&mut self, what: &str) {
        if self.accept_punct(",") || self.accept_punct(";") || self.is_punct("}", 0) || self.at_end() {
            return;
        }
        if self.i > 0 && self.t[self.i - 1].loc.line == self.peek(0).loc.line {
            let l = self.peek(0).loc;
            self.err(l, format!("expected ',' or a new line between {what}"));
        }
    }

    /// The `=` before a let's value.
    fn accept_assign(&mut self) -> bool {
        if self.split_eq {
            self.split_eq = false;
            return true;
        }
        self.accept_punct("=")
    }

    /// enum Direction { Up, Down = 4 }
    fn enum_decl(&mut self) -> EnumDecl {
        let mut d = EnumDecl { loc: self.peek(0).loc, ..EnumDecl::default() };
        self.next(); // 'enum'
        d.name = self.next().text.clone();
        self.next(); // '{'
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.peek(0).kind != Tok::Ident {
                let l = self.peek(0).loc;
                self.err(l, "expected the name of an enum value");
                self.next();
                continue;
            }
            let mut it = EnumItem { loc: self.peek(0).loc, ..EnumItem::default() };
            it.name = self.next().text.clone();
            if self.accept_punct("=") {
                let negative = self.accept_punct("-");
                let p = self.peek(0);
                if p.kind == Tok::Number && p.is_int && p.unit == Unit::None {
                    let n = self.next();
                    it.has_value = true;
                    // range-checked before the cast
                    if n.num > if negative { 2147483648.0 } else { 2147483647.0 } {
                        self.err(
                            n.loc,
                            format!(
                                "enum value {}{} is out of range; an enum value is an int, -2147483648 to 2147483647",
                                if negative { "-" } else { "" },
                                n.text
                            ),
                        );
                        it.value = 0;
                    } else {
                        it.value = n.num as i64;
                    }
                    if negative {
                        it.value = -it.value;
                    }
                } else {
                    let l = self.peek(0).loc;
                    self.err(l, "expected a whole number after '='");
                }
            }
            d.items.push(it);
            self.item_separator("enum values");
        }
        self.expect_punct("}");
        d
    }

    /// The fields of a struct, between its braces.
    fn struct_fields(&mut self, d: &mut StructDecl) {
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.peek(0).kind != Tok::Ident || !self.is_punct(":", 1) {
                let l = self.peek(0).loc;
                self.err(l, "expected a field, as in count: int");
                self.next();
                continue;
            }
            let mut fd = FieldDecl { loc: self.peek(0).loc, ..FieldDecl::default() };
            fd.name = self.next().text.clone();
            fd.cxx = fd.name.clone();
            self.next(); // ':'
            fd.ty = self.parse_type("a field type", false);
            d.fields.push(fd);
            self.item_separator("fields");
        }
        self.expect_punct("}");
    }

    /// struct Pair { a: int, b: string }
    fn struct_decl(&mut self) -> StructDecl {
        let mut d = StructDecl { loc: self.peek(0).loc, ..StructDecl::default() };
        self.next(); // 'struct'
        d.name = self.next().text.clone();
        d.cxx = d.name.clone();
        self.next(); // '{'
        self.struct_fields(&mut d);
        d
    }

    /// native struct ParamMeta class "osy::ParamMeta" header "ble/synthprotocol.h" { ... }
    fn native_struct_decl(&mut self) -> StructDecl {
        let mut d = StructDecl { loc: self.peek(0).loc, native: true, ..StructDecl::default() };
        self.next(); // 'native'
        self.next(); // 'struct'
        d.name = self.expect_ident("the struct's name, as in `native struct Model class \"ns::Model\" header \"model.h\"`");
        for word in ["class", "header"] {
            if !self.is_ident(word, 0) || self.peek(1).kind != Tok::String {
                let l = self.peek(0).loc;
                self.err(l, format!("expected `{word} \"...\"`: a native struct names its C++ type and the header declaring it"));
                break;
            }
            self.next();
            let v = unescape(&self.next().text, false);
            if word == "class" {
                d.cxx = v;
            } else {
                d.header = v;
            }
        }
        self.expect_punct("{");
        self.struct_fields(&mut d);
        d
    }

    /// What may come between a global's name and its `{`, in any order: `reflect`,
    /// `controller`, and `native "crate::jobs"` (its body-less functions call the app's
    /// Rust functions of that module directly). How many tokens the one at `k` takes; 0
    /// for none.
    fn global_modifier(&self, k: usize) -> usize {
        let t = self.peek(k);
        if t.kind != Tok::Ident {
            return 0;
        }
        if t.text == "reflect" || t.text == "controller" {
            return 1;
        }
        if t.text == "native" && self.peek(k + 1).kind == Tok::String {
            return 2;
        }
        0
    }

    /// From token `k` on, modifiers and then the global's `{`.
    fn global_head_ends(&self, mut k: usize) -> bool {
        loop {
            let n = self.global_modifier(k);
            if n == 0 {
                break;
            }
            k += n;
        }
        self.is_punct("{", k)
    }

    /// A global's function whose Rust is one call of the app's own function with the
    /// context and its parameters, in order: `to` says which. "crate::jobs" is a module
    /// (or a type with associated functions): the function of the .dil's name in it, in
    /// snake case as Rust writes one -- `nextName` calls `crate::jobs::next_name(cx)`.
    /// With a placeholder it is a pattern: "crate::store().{snake}" a method of what
    /// `store()` answers, `{name}` the name as the .dil writes it. `whole` (a function's
    /// own `native "crate::jobs::resume_cut"`): what is called, as written. The call is the
    /// function's native body, so rustc checks it against the app's function, which takes
    /// `&mut Cx` first -- as a controller's method does, whether or not a binding calls it.
    /// What `name` is in the app's Rust, given a global's `native "..."` text (or, `whole`,
    /// the text that names it outright).
    fn native_callee(&mut self, name: &str, to: &str, at: Loc, whole: bool) -> String {
        let snake_name = crate::emit::snake_plain(name);
        let placed = to.contains("{name}") || to.contains("{snake}");
        let mut callee = to.replace("{name}", name).replace("{snake}", &snake_name);
        if !placed && !whole {
            callee = format!("{callee}::{snake_name}");
        }
        // what a callee is made of: names, ::, ., the () of a call that answers the
        // object, a turbofish. Anything else is Rust of its own: a `native { }` body.
        let mut ok = !callee.is_empty() && callee.chars().all(|c| c.is_ascii_alphanumeric() || "_:.()<>, #&".contains(c));
        // (A space is for what is inside < > and ( ), not between two names: "crate::put f"
        // is no callee.)
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let cs: Vec<char> = callee.chars().collect();
        for i in 1..cs.len().saturating_sub(1) {
            if cs[i] == ' ' {
                let before = cs[..i].iter().rev().find(|c| **c != ' ');
                let after = cs[i..].iter().find(|c| **c != ' ');
                if before.is_some_and(|c| word(*c)) && after.is_some_and(|c| word(*c)) {
                    ok = false;
                }
            }
        }
        if !ok {
            self.err(
                at,
                format!(
                    "native \"{to}\" names what is called -- a module (\"crate::jobs\"), a function (\"crate::jobs::cancel\") or a pattern with {{snake}} or {{name}} (\"crate::store().{{snake}}\"); for other Rust write a native {{ }} body"
                ),
            );
            callee = "dil_bad_native_".to_string();
        }
        callee
    }

    /// `property int total read`, in a `global Jobs native "crate::jobs"`: the property is
    /// what `crate::jobs::total(cx)` answers, taken again by the global's `refresh(cx)`.
    /// `read getTotal` names the getter (the pattern is applied to it); `read
    /// "crate::state().total"` is the Rust expression read, a call or a field, as written
    /// (`cx` is the context in it). `write` adds a setter -- `set_total` unless named --
    /// called with the context and the value when a .dil assigns the property; without it
    /// nothing in a .dil may.
    fn native_prop(&mut self, g: &GlobalDecl, p: &mut PropDecl) {
        // `readonly` says no .dil assigns it, `write` how one does.
        if p.readonly && p.has_write {
            self.err(p.loc, format!("'{}' is readonly and has 'write': leave one of them out (a 'read' property with no 'write' is readonly already)", p.name));
        }
        if !p.has_read {
            self.err(p.loc, format!("'write' goes with 'read': a property the app's Rust holds is read from it too, as in property int {} read write", p.name));
            return;
        }
        if g.native_to.is_none() && (!p.read_whole || (p.has_write && !p.write_whole)) {
            self.err(
                p.read_loc,
                format!("'read' with no quoted expression needs the global to say where its Rust is: global {} native \"crate::{}\" {{ ... }}", g.name, crate::emit::snake_plain(&g.name)),
            );
            return;
        }
        if p.init.is_some() || p.twoway.is_some() || !p.bind_native.is_empty() || p.persist {
            self.err(p.read_loc, format!("'{}' is read from the app's Rust, so it takes no value, link, bind or persist of its own", p.name));
        }
        if matches!(p.ty.kind, TypeKind::Model | TypeKind::Table) {
            self.err(p.read_loc, "a model is given with bind \"...\": 'read' is for a value");
        }
        let to = g.native_to.clone().unwrap_or_default();
        p.native_get = if p.read_whole {
            p.read_word.clone()
        } else {
            let name = if p.read_word.is_empty() { p.name.clone() } else { p.read_word.clone() };
            format!("{}(cx)", self.native_callee(&name, &to, p.read_loc, false))
        };
        if p.has_write {
            p.native_set = if p.write_whole {
                let w = p.write_word.clone();
                self.native_callee(&w, &w, p.read_loc, true)
            } else {
                let mut setter = p.write_word.clone();
                if setter.is_empty() {
                    let mut cs = p.name.chars();
                    setter = cs.next().map_or(String::from("set"), |c| format!("set{}{}", c.to_ascii_uppercase(), cs.as_str()));
                }
                self.native_callee(&setter, &to, p.read_loc, false)
            };
        } else {
            p.readonly = true;
        }
    }

    fn bind_native(&mut self, f: &mut FuncDecl, to: &str, at: Loc, whole: bool) {
        let callee = self.native_callee(&f.name, to, at, whole);
        let args: String = f.params.iter().map(|p| format!(", {}", crate::emit::snake(&p.name))).collect();
        let void = matches!(f.ret.kind, TypeKind::Void | TypeKind::Unknown);
        f.is_native = true;
        f.bound = true;
        f.native = format!("        {callee}(cx{args}){}", if void { ";" } else { "" });
        f.native_line = at.line;
    }

    /// global Theme { property color accent: "#7a5af0" }
    fn global_decl(&mut self) -> GlobalDecl {
        let mut g = GlobalDecl { loc: self.peek(0).loc, ..GlobalDecl::default() };
        self.next(); // 'global'
        g.name = self.next().text.clone();
        let mut native_at = g.loc;
        while self.global_modifier(0) != 0 {
            let t = self.next();
            if t.text == "native" {
                if g.native_to.is_some() {
                    self.err(t.loc, "'native' is written twice");
                }
                native_at = t.loc;
                let text = self.next().text.clone();
                g.native_to = Some(unescape(&text, false));
                continue;
            }
            let flag = if t.text == "reflect" { &mut g.reflect } else { &mut g.controller };
            let twice = *flag;
            *flag = true;
            if twice {
                self.err(t.loc, format!("'{}' is written twice", t.text));
            }
        }
        if g.controller && g.native_to.is_some() {
            self.err(native_at, "a global is 'controller' or 'native \"...\"', not both: each says where its body-less functions go");
        }
        self.next(); // '{'
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.accept_punct(";") {
                continue;
            }
            // `readonly property`, as a singleton writes one
            if (self.is_ident("property", 0) && self.peek(1).kind == Tok::Ident)
                || (self.is_ident("readonly", 0) && self.peek(1).kind == Tok::Ident && self.peek(1).text == "property")
            {
                self.in_global = true;
                let mut p = self.property_decl();
                self.in_global = false;
                if p.has_read || p.has_write {
                    self.native_prop(&g, &mut p);
                }
                g.props.push(p);
                continue;
            }
            if self.is_ident("function", 0) && self.peek(1).kind == Tok::Ident {
                let to = g.native_to.clone();
                let f = self.func_decl(g.controller, Some(to.as_deref()));
                g.funcs.push(f);
                continue;
            }
            if (self.is_ident("signal", 0) || self.is_ident("callback", 0)) && self.peek(1).kind == Tok::Ident {
                self.in_global = true;
                let c = self.callback_decl();
                self.in_global = false;
                g.signals.push(c);
                continue;
            }
            let l = self.peek(0).loc;
            self.err(l, "a global holds only properties, functions and signals");
            self.recover();
        }
        self.expect_punct("}");
        self.take_lambdas_into(&mut g.funcs);
        if g.controller {
            self.check_controller(&g);
        }
        g
    }

    /// A controller global's body-less functions become methods of the interface named
    /// as the .dil names them: names the generated code cannot take are said here.
    fn check_controller(&mut self, g: &GlobalDecl) {
        // (the one list every front end shares, cxx_names.rs: this had a copy of its own)
        let keyword = |n: &str| crate::cxx_names::is_keyword(n);
        for p in &g.props {
            if p.name == "controller" {
                self.err(p.loc, format!("a controller global's property cannot be named 'controller': {}::controller() is its controller", g.name));
            }
        }
        for f in &g.funcs {
            if !f.dispatched {
                continue;
            }
            if keyword(&f.name) {
                self.err(f.loc, format!("'{}' is a C++ word, and this function becomes a method of {}Controller: name it otherwise", f.name, g.name));
            }
            for pm in &f.params {
                if keyword(&pm.name) {
                    self.err(
                        f.loc,
                        format!(
                            "the parameter '{}' of {} is a C++ word, and {}Controller's method takes it by that name: name it otherwise",
                            pm.name, f.name, g.name
                        ),
                    );
                }
            }
        }
    }

    /// The arrows written as values since the last call, as functions of the component or
    /// global that holds them.
    fn take_lambdas_into(&mut self, into: &mut Vec<FuncDecl>) {
        into.append(&mut self.lambdas);
    }

    /// native element LogDrawer : PaintedItem class "LogDrawer" header "logdrawer.h" { ... }
    fn native_element_decl(&mut self) -> NativeElementDecl {
        let mut d = NativeElementDecl { loc: self.peek(0).loc, ..NativeElementDecl::default() };
        self.next(); // 'native'
        d.object = self.next().text == "object";
        if d.object {
            d.name = self.expect_ident("the object's name, as in `native object Model class \"ns::Model\" header \"model.h\"`");
            if self.accept_punct(":") {
                d.base = self.expect_ident("the native type or native object it derives from");
            }
        } else {
            d.name = self.expect_ident("the element's name, as in `native element Graph : PaintedItem ...`");
            if self.accept_punct(":") {
                d.base = self.expect_ident("what it is, PaintedItem");
            } else {
                let l = self.peek(0).loc;
                self.err(l, "expected ': PaintedItem' after the element's name");
            }
        }

        for word in ["class", "header"] {
            if !self.is_ident(word, 0) {
                let l = self.peek(0).loc;
                self.err(
                    l,
                    format!(
                        "expected `{word} \"...\"`: a native element names its C++ class and the header declaring it, as in `class \"Graph\" header \"graph.h\"`"
                    ),
                );
                continue;
            }
            self.next();
            if self.peek(0).kind == Tok::String {
                let v = unescape(&self.next().text, false);
                if word == "class" {
                    d.cls = v;
                } else {
                    d.header = v;
                }
            } else {
                let l = self.peek(0).loc;
                self.err(l, format!("expected a quoted name after '{word}'"));
            }
        }

        self.expect_punct("{");
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.accept_punct(";") {
                continue;
            }
            if (self.is_ident("property", 0) && self.peek(1).kind == Tok::Ident)
                || (self.is_ident("readonly", 0) && self.peek(1).kind == Tok::Ident && self.peek(1).text == "property")
            {
                let p = self.property_decl();
                d.props.push(p);
                // `property int crackTime read getCrackTime write setCrackTime`
                let mut acc = NativeAccess::default();
                while self.is_ident("read", 0) || self.is_ident("write", 0) {
                    let rd = self.next().text == "read";
                    let n = self.expect_ident("a C++ member function's name");
                    if rd {
                        acc.getter = n;
                    } else {
                        acc.setter = n;
                    }
                }
                self.accept_punct(";");
                if !d.object && (!acc.getter.is_empty() || !acc.setter.is_empty()) {
                    let l = d.props.last().map_or(d.loc, |p| p.loc);
                    self.err(l, "`read`/`write` belong to a native object's property; a native element's is storage its base class keeps");
                }
                d.access.push(acc);
                continue;
            }
            if (self.is_ident("signal", 0) || self.is_ident("callback", 0)) && self.peek(1).kind == Tok::Ident {
                let c = self.callback_decl();
                d.signals.push(c);
                continue;
            }
            // the class's enum, restated: its values are the class's own
            if self.is_ident("enum", 0) && self.peek(1).kind == Tok::Ident && self.is_punct("{", 2) {
                let ed = self.enum_decl();
                let mut nextv = 0i64;
                for mut it in ed.items {
                    if !it.has_value {
                        it.value = nextv;
                    }
                    nextv = it.value + 1;
                    d.consts.push(it);
                }
                continue;
            }
            if self.is_ident("function", 0) && self.peek(1).kind == Tok::Ident {
                // a declaration: the app's class defines it
                let mut func = FuncDecl::new();
                func.loc = self.peek(0).loc;
                self.next(); // 'function'
                func.name = self.expect_ident("a function name");
                self.expect_punct("(");
                while !self.at_end() && !self.is_punct(")", 0) {
                    let mut pm = Param { name: self.expect_ident("a parameter name"), ..Param::default() };
                    self.expect_punct(":");
                    pm.ty = self.parse_type("a parameter type", false);
                    func.params.push(pm);
                    if !self.accept_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")");
                if self.accept_punct("->") {
                    func.ret = self.parse_type("a return type", false);
                }
                // `reads()`: a native object's function a binding may call
                if self.is_ident("reads", 0) && self.peek(1).kind == Tok::Punct && self.peek(1).text == "(" {
                    self.next();
                    self.next();
                    if !self.accept_punct(")") {
                        let l = self.peek(0).loc;
                        self.err(l, "a native function's reads list is empty: `reads()` says a binding may call it, and it reads nothing DIL can see");
                        while !self.at_end() && !self.accept_punct(")") {
                            self.next();
                        }
                    }
                    func.has_reads = true;
                }
                if self.is_punct("{", 0) || self.is_ident("native", 0) {
                    let l = self.peek(0).loc;
                    self.err(l, format!("a native element's function has no body here: the class '{}' defines it", d.cls));
                    self.recover();
                }
                self.accept_punct(";");
                d.funcs.push(func);
                continue;
            }
            let l = self.peek(0).loc;
            self.err(l, "a native element declares only properties, signals and functions");
            self.recover();
        }
        self.expect_punct("}");
        d
    }

    fn component(&mut self) -> Component {
        let mut c = Component { loc: self.peek(0).loc, ..Component::default() };
        c.name = self.expect_ident("a component name");
        // `Card { }` is `Card : Item { }`, as a file whose root is an Item
        c.base = if self.accept_punct(":") { self.expect_ident("a base element type, such as VerticalLayout") } else { "Item".into() };
        let root = self.f.add_element(Element { loc: c.loc, kind: c.base.clone(), ..Element::default() });
        c.root = Some(root);
        self.expect_punct("{");
        self.body(root, Some(&mut c));
        self.expect_punct("}");
        self.expand_components(root, 0);
        self.split_packages(root);
        self.take_lambdas_into(&mut c.funcs);
        c
    }

    // ---- walks over the element arena ----

    /// `e` and everything under it, depth first, in the order written.
    fn subtree(&self, e: ElemId) -> Vec<ElemId> {
        let mut out = Vec::new();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            out.push(x);
            stack.extend(self.f.elem(x).children.iter().rev());
        }
        out
    }

    /// The first model declaration inside a part that sema would hoist to the component --
    /// a DelegateModel, or a ListModel with an id. Two copies of one part holding one would
    /// both declare its id.
    fn hoisted_model_in(&self, e: ElemId) -> Option<ElemId> {
        self.subtree(e).into_iter().find(|&x| {
            let el = self.f.elem(x);
            (el.kind == "DelegateModel" || el.kind == "ListModel") && !el.id.is_empty()
        })
    }

    /// `a.b.parts.<part>`: is `v` the model `dm.parts.<x>`? The part's name when it is.
    fn parts_model(v: &Expr, dm_id: &str) -> Option<String> {
        (v.kind == ExprKind::Member
            && v.a.len() == 1
            && v.a[0].kind == ExprKind::Member
            && v.a[0].text == "parts"
            && v.a[0].a.len() == 1
            && v.a[0].a[0].kind == ExprKind::Ident
            && v.a[0].a[0].text == dm_id)
            .then(|| v.text.clone())
    }

    /// `delegate: Package { Item { Package.name: "list" } ... }` on a DelegateModel, and
    /// views whose model is `dm.parts.list`: each such view gets the Package's part of that
    /// name as its own delegate, parsed again from its tokens, and the DelegateModel itself
    /// as its model. The parts share one delegate object; here each view has its own copy.
    fn split_packages(&mut self, root: ElemId) {
        // one DelegateModel at a time, found fresh each round; the budget starts from how
        // many there are
        let budget = 256 + self.subtree(root).iter().filter(|&&x| self.f.elem(x).kind == "DelegateModel").count() as i32;
        let mut gave_up = false;
        let mut rounds = 0;
        loop {
            if rounds > budget {
                let l = self.f.elem(root).loc;
                self.err(l, "DelegateModel Packages nest without end");
                gave_up = true;
                break;
            }
            rounds += 1;
            // the first DelegateModel with an id holding a Package as its delegate
            let mut found: Option<(ElemId, usize)> = None;
            for x in self.subtree(root) {
                let e = self.f.elem(x);
                if e.kind == "DelegateModel" && !e.id.is_empty()
                    && let Some(i) = e.children.iter().position(|&c| {
                        let c = self.f.elem(c);
                        c.attached_as == "delegate" && c.kind == "Package"
                    }) {
                        found = Some((x, i));
                        break;
                    }
            }
            let Some((dm, at)) = found else { break };
            let pkg = self.f.elem(dm).children[at];
            let dm_id = self.f.elem(dm).id.clone();

            // two parts under one name: the first should win; neither silence serves
            {
                let mut named: BTreeMap<String, Loc> = BTreeMap::new();
                let mut errs = Vec::new();
                for &ch in &self.f.elem(pkg).children {
                    for pa in &self.f.elem(ch).props {
                        if let Some(v) = &pa.value
                            && pa.name == "Package.name"
                            && v.kind == ExprKind::StringLit
                        {
                            match named.get(&v.text) {
                                Some(first) => errs.push((
                                    pa.loc,
                                    format!(
                                        "two of '{dm_id}'s Package's elements are named '{}' (the other is on line {}); give each part its own Package.name",
                                        v.text, first.line
                                    ),
                                )),
                                None => {
                                    named.insert(v.text.clone(), pa.loc);
                                }
                            }
                        }
                    }
                }
                for (l, m) in errs {
                    self.err(l, m);
                }
            }

            // a part that is itself a view of this DelegateModel's parts would receive a
            // copy of itself without end: refused, and the Package dropped
            let mut self_ref = false;
            for x in self.subtree(pkg) {
                let errs: Vec<Loc> = self
                    .f
                    .elem(x)
                    .props
                    .iter()
                    .filter(|a| a.name == "model" && a.value.as_deref().and_then(|v| Self::parts_model(v, &dm_id)).is_some())
                    .map(|a| a.loc)
                    .collect();
                for l in errs {
                    self.err(l, format!("a Package part of '{dm_id}' cannot be a view of '{dm_id}.parts': each copy of the part would hold another"));
                    self_ref = true;
                }
            }
            if self_ref {
                self.f.elem_mut(dm).children.remove(at);
                continue;
            }
            let mut reads = 0; // views whose model is dm.parts.<anything>
            let mut direct = 0; // ...and whose model is the DelegateModel itself
            let mut served: BTreeMap<String, i32> = BTreeMap::new();
            // depth first, the children list re-read as copies are added to it
            let mut stack = vec![root];
            while let Some(u) = stack.pop() {
                for ai in 0..self.f.elem(u).props.len() {
                    let (aloc, part) = {
                        let a = &self.f.elem(u).props[ai];
                        let Some(v) = a.value.as_deref() else { continue };
                        if a.name == "model" && v.kind == ExprKind::Ident && v.text == dm_id {
                            direct += 1;
                        }
                        if a.name != "model" {
                            continue;
                        }
                        let Some(part) = Self::parts_model(v, &dm_id) else { continue };
                        (a.loc, part)
                    };
                    reads += 1;
                    let mut src: Option<ElemId> = None;
                    for &ch in &self.f.elem(pkg).children {
                        for pa in &self.f.elem(ch).props {
                            if pa.name == "Package.name" && pa.value.as_deref().is_some_and(|v| v.kind == ExprKind::StringLit && v.text == part) {
                                src = Some(ch);
                            }
                        }
                    }
                    let Some(src) = src.filter(|&s| self.f.elem(s).tok_begin >= 0) else {
                        self.err(aloc, format!("'{dm_id}' has no part '{part}': its Package's elements name theirs with Package.name"));
                        continue;
                    };
                    // a model or DelegateModel the part holds would be declared once per view
                    let n = {
                        let s = served.entry(part.clone()).or_insert(0);
                        *s += 1;
                        *s
                    };
                    if n == 2 {
                        if let Some(held) = self.hoisted_model_in(src) {
                            let hid = self.f.elem(held).id.clone();
                            self.err(aloc, format!("part '{part}' of '{dm_id}' serves two views, and it holds '{hid}': give each view its own part"));
                            continue;
                        }
                    } else if n > 2 && self.hoisted_model_in(src).is_some() {
                        continue; // said once, on the second view
                    }
                    let tb = self.f.elem(src).tok_begin;
                    let copy = self.reparse(tb);
                    {
                        let c = self.f.elem_mut(copy);
                        c.props.retain(|x| x.name != "Package.name");
                        c.attached_as = "delegate".into();
                    }
                    self.f.elem_mut(u).children.push(copy);
                    let mut id = self.make(ExprKind::Ident, aloc);
                    id.text = dm_id.clone();
                    self.f.elem_mut(u).props[ai].value = Some(Box::new(id));
                }
                stack.extend(self.f.elem(u).children.iter().rev());
            }
            // a Package nothing asks for would vanish with the erase below
            if reads == 0 && direct > 0 {
                let l = self.f.elem(pkg).loc;
                self.err(
                    l,
                    format!("nothing uses the Package delegate of '{dm_id}': a view takes a part of it as its model, as in `model: {dm_id}.parts.list`"),
                );
            }
            self.f.elem_mut(dm).children.remove(at);
        }

        // whatever Package the rounds did not retire, said here where the word means
        // something
        if !gave_up {
            for x in self.subtree(root) {
                if self.f.elem(x).kind == "Package" {
                    let l = self.f.elem(x).loc;
                    self.err(
                        l,
                        "a Package goes on the delegate of a DelegateModel with an id; each view then takes a part of it as its model, as in `model: dm.parts.list`",
                    );
                }
            }
        }
    }

    // ---- inline Components ----

    /// The element a Component holds, parsed again from its tokens: a tree of its own for
    /// each place that uses it. Anything wrong in it was said the first time.
    fn reparse(&mut self, at: i32) -> ElemId {
        let saved = self.i;
        let was = self.quiet;
        self.i = at as usize;
        self.quiet = true;
        let mut e = Element { loc: self.peek(0).loc, tok_begin: at, ..Element::default() };
        e.kind = self.next().text.clone();
        let id = self.f.add_element(e);
        self.next(); // '{'
        self.body(id, None);
        self.expect_punct("}");
        self.quiet = was;
        self.i = saved;
        id
    }

    fn collect_components(&self, e: ElemId, out: &mut BTreeMap<String, ElemId>) {
        for x in self.subtree(e) {
            let el = self.f.elem(x);
            if el.kind == "Component" && !el.id.is_empty() {
                out.entry(el.id.clone()).or_insert(x);
            }
        }
    }

    /// The element a Component is a template for, or None.
    fn component_content(&self, comp: ElemId) -> Option<ElemId> {
        self.f.elem(comp).children.iter().copied().find(|&c| {
            let c = self.f.elem(c);
            c.kind != "Component" && c.attached_as.is_empty() && c.tok_begin >= 0
        })
    }

    /// The names a choice between Components can end in: `a`, and each side of
    /// `c ? a : b`, once.
    fn leaf_names(e: &Expr, out: &mut Vec<String>) {
        if e.kind == ExprKind::Ident {
            if !out.contains(&e.text) {
                out.push(e.text.clone());
            }
            return;
        }
        if e.kind == ExprKind::Ternary && e.a.len() == 3 {
            Self::leaf_names(&e.a[1], out);
            Self::leaf_names(&e.a[2], out);
        }
    }

    /// Whether `name.create(` (or what makes a page of it) is written anywhere in the file.
    fn created_anywhere(&self, name: &str) -> bool {
        let t = self.t;
        let p = |i: usize, s: &str| t[i].kind == Tok::Punct && t[i].text == s;
        let id = |i: usize, s: &str| t[i].kind == Tok::Ident && t[i].text == s;
        for i in 0..t.len().saturating_sub(3) {
            // `name.create(`, and `name.createObject(`
            if id(i, name) && p(i + 1, ".") && (id(i + 2, "create") || id(i + 2, "createObject")) && p(i + 3, "(") {
                return true;
            }
            // `.push(name`, `.replace(name`, `.pushImmediate(name`: a page a StackView makes
            if p(i, ".") && (id(i + 1, "push") || id(i + 1, "replace") || id(i + 1, "pushImmediate")) && p(i + 2, "(") && id(i + 3, name) {
                return true;
            }
            // `initialItem: name`: the page a StackView starts on
            if id(i, "initialItem") && p(i + 1, ":") && id(i + 2, name) && !(p(i + 3, ".") || p(i + 3, "(")) {
                return true;
            }
        }
        false
    }

    /// Whether a Component's id is named anywhere but where it is declared.
    fn named_anywhere(&self, comp: ElemId) -> bool {
        let t = self.t;
        let cid = &self.f.elem(comp).id;
        (0..t.len()).any(|i| {
            t[i].kind == Tok::Ident
                && t[i].text == *cid
                && !(i >= 2 && t[i - 1].kind == Tok::Punct && t[i - 1].text == ":" && t[i - 2].kind == Tok::Ident && t[i - 2].text == "id")
        })
    }

    /// Records a Component nothing names, once however many copies hold it: from its kind
    /// to its '}'.
    fn note_unused(&mut self, comp: ElemId) {
        let (tb, cid) = {
            let c = self.f.elem(comp);
            (c.tok_begin, c.id.clone())
        };
        if tb < 0 || !self.unused_seen.insert(tb) {
            return;
        }
        let begin = self.t[tb as usize].loc;
        let mut u = UnusedComponent { id: cid, begin, end: begin };
        let mut depth = 0;
        for tk in &self.t[tb as usize..] {
            if tk.kind != Tok::Punct {
                continue;
            }
            if tk.text == "{" {
                depth += 1;
            } else if tk.text == "}" {
                depth -= 1;
                if depth == 0 {
                    u.end = tk.loc;
                    break;
                }
            }
        }
        self.unused.push(u);
    }

    /// `StackView { initialItem: comp }`, comp a Component: lowered to
    /// `Component.onCompleted: stack.pushImmediate(comp)` on the StackView, ahead of a
    /// handler it has already.
    fn stack_initial_items(&mut self, root: ElemId, comps: &BTreeMap<String, ElemId>) {
        // depth first, not into a template (its own are rewritten in each copy)
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if self.f.elem(e).kind == "Component" {
                continue;
            }
            let mut i = 0;
            while i < self.f.elem(e).props.len() {
                let (aloc, vloc, vtext) = {
                    let a = &self.f.elem(e).props[i];
                    match a.value.as_deref() {
                        Some(v) if a.name == "initialItem" && v.kind == ExprKind::Ident && comps.contains_key(&v.text) => (a.loc, v.loc, v.text.clone()),
                        _ => {
                            i += 1;
                            continue;
                        }
                    }
                };
                if self.f.elem(e).id.is_empty() {
                    let n = self.stacks_made;
                    self.stacks_made += 1;
                    let el = self.f.elem_mut(e);
                    el.id = format!("dilStack{n}_");
                    el.made_id = true;
                }
                let eid = self.f.elem(e).id.clone();
                let mut call = self.make(ExprKind::Call, aloc);
                call.text = "pushImmediate".into();
                call.qual = eid.clone();
                let mut obj = self.make(ExprKind::Ident, aloc);
                obj.text = eid;
                call.object = Some(Box::new(obj));
                let mut arg = self.make(ExprKind::Ident, vloc);
                arg.text = vtext;
                call.a.push(arg);
                let mut st = Stmt::new(StmtKind::Expr, aloc);
                st.value = Some(Box::new(call));

                let el = self.f.elem_mut(e);
                let done = match el.handlers.iter().rposition(|h| h.name == "Component.onCompleted" && !h.is_native) {
                    Some(k) => k,
                    None => {
                        el.handlers.push(Handler::new(aloc, "Component.onCompleted"));
                        el.handlers.len() - 1
                    }
                };
                el.handlers[done].initial_item = true;
                el.handlers[done].body.stmts.insert(0, st);
                el.props.remove(i);
            }
            stack.extend(self.f.elem(e).children.iter().rev());
        }
    }

    /// The Components under `e` that are created while running (or nothing names), with
    /// where each is written, in the order written.
    fn find_made(&mut self, e: ElemId, made: &mut Vec<(ElemId, ElemId)>) {
        let children = self.f.elem(e).children.clone();
        for ch in children {
            if self.f.elem(ch).kind == "Component" {
                let cid = self.f.elem(ch).id.clone();
                if !cid.is_empty() && self.created_anywhere(&cid) {
                    made.push((e, ch));
                } else if !cid.is_empty() && !self.named_anywhere(ch) {
                    self.note_unused(ch);
                    if make_unused_components() {
                        made.push((e, ch));
                    }
                }
                continue; // what is inside a template is the template's
            }
            self.find_made(ch, made);
        }
    }

    fn expand_components(&mut self, root: ElemId, depth: i32) {
        self.expand_components_in(root, depth, None)
    }

    fn expand_components_in(&mut self, root: ElemId, depth: i32, around: Option<&BTreeMap<String, ElemId>>) {
        let mut comps: BTreeMap<String, ElemId> = around.cloned().unwrap_or_default(); // a copy can use a Component written outside it
        self.collect_components(root, &mut comps);
        if comps.is_empty() {
            return;
        }
        self.stack_initial_items(root, &comps);

        // a Component created while running is compiled once, where it is written, as a
        // block beside it that never has copies of its own
        if depth <= 8 {
            let mut made: Vec<(ElemId, ElemId)> = Vec::new(); // (where, Component)
            self.find_made(root, &mut made);
            for (at, comp) in made {
                let Some(content) = self.component_content(comp) else { continue };
                let (cloc, cid) = {
                    let c = self.f.elem(comp);
                    (c.loc, c.id.clone())
                };
                let mut from = self.make(ExprKind::Number, cloc);
                from.is_int = true;
                let mut to = self.make(ExprKind::Number, cloc);
                to.is_int = true;
                let blk = Element {
                    loc: cloc,
                    repeat: true,
                    kind: "for".into(),
                    detached: true,
                    creatable: cid.clone(),
                    repeat_model_loc: cloc,
                    repeat_from: Some(Box::new(from)),
                    repeat_to: Some(Box::new(to)),
                    ..Element::default()
                };
                let tb = self.f.elem(content).tok_begin;
                let copy = self.reparse(tb);
                self.f.elem_mut(copy).from_component = cid;
                self.expand_components_in(copy, depth + 1, Some(&comps));
                let blk = self.f.add_element(blk);
                self.f.elem_mut(blk).children.push(copy);
                self.f.elem_mut(at).children.push(blk);
            }
        }
        // everything, not into a template (it is used where it is named)
        let mut all = Vec::new();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            all.push(e);
            if self.f.elem(e).kind == "Component" {
                continue;
            }
            stack.extend(self.f.elem(e).children.iter().rev());
        }
        for e in all {
            // a Loader's sourceComponent can name several: each is made ready
            let sources: Vec<(Loc, Vec<String>)> = self
                .f
                .elem(e)
                .props
                .iter()
                .filter(|a| a.name == "sourceComponent")
                .filter_map(|a| {
                    let v = a.value.as_deref()?;
                    let mut named = Vec::new();
                    Self::leaf_names(v, &mut named);
                    Some((a.loc, named))
                })
                .collect();
            for (aloc, named) in sources {
                for n in named {
                    let Some(&comp) = comps.get(&n) else { continue };
                    if depth > 8 {
                        let said = self.deep_said;
                        self.deep_said += 1;
                        if said == 0 {
                            self.err(aloc, format!("'{n}' is used inside Components nested more than 8 deep; make the innermost a component of its own"));
                        }
                        continue;
                    }
                    let Some(content) = self.component_content(comp) else { continue };
                    let tb = self.f.elem(content).tok_begin;
                    let copy = self.reparse(tb);
                    {
                        let c = self.f.elem_mut(copy);
                        c.attached_as = "choice".into();
                        c.from_component = n.clone();
                    }
                    self.expand_components_in(copy, depth + 1, Some(&comps));
                    self.f.elem_mut(e).children.push(copy);
                }
            }
            let mut i = 0;
            while i < self.f.elem(e).props.len() {
                let (aloc, aname, vtext) = {
                    let a = &self.f.elem(e).props[i];
                    let element_valued = matches!(a.name.as_str(), "delegate" | "highlight" | "header" | "footer" | "section.delegate");
                    match a.value.as_deref() {
                        Some(v) if element_valued && v.kind == ExprKind::Ident => (a.loc, a.name.clone(), v.text.clone()),
                        _ => {
                            i += 1;
                            continue;
                        }
                    }
                };
                let Some(&comp) = comps.get(&vtext) else {
                    i += 1;
                    continue;
                };
                let Some(content) = self.component_content(comp) else {
                    i += 1;
                    continue;
                };
                if depth > 8 {
                    let said = self.deep_said;
                    self.deep_said += 1;
                    if said == 0 {
                        self.err(aloc, format!("'{vtext}' is used inside Components nested more than 8 deep; make the innermost a component of its own"));
                    }
                    i += 1;
                    continue;
                }
                let tb = self.f.elem(content).tok_begin;
                let copy = self.reparse(tb);
                {
                    let c = self.f.elem_mut(copy);
                    c.attached_as = aname;
                    c.from_component = vtext;
                }
                self.expand_components_in(copy, depth + 1, Some(&comps));
                let el = self.f.elem_mut(e);
                el.children.push(copy);
                el.props.remove(i);
            }
        }
    }

    /// A child element at the cursor (its kind, then '{'), parsed and given back: `loc` is
    /// where it is written, `tok_begin` whether to keep its start for reparse().
    fn child_element(&mut self, loc: Loc, keep_start: bool) -> ElemId {
        let tok_begin = if keep_start { self.i as i32 } else { -1 };
        let kind = self.next().text.clone();
        let child = self.f.add_element(Element { loc, tok_begin, kind, ..Element::default() });
        self.next(); // '{'
        self.body(child, None);
        self.expect_punct("}");
        child
    }

    /// Members common to a component and a plain element. `comp` is None inside a child
    /// element, where declarations are not allowed.
    fn body(&mut self, el: ElemId, comp: Option<&mut Component>) {
        self.nested(|p| p.body_members(el, comp))
    }

    fn body_members(&mut self, el: ElemId, mut comp: Option<&mut Component>) {
        if self.too_deep("elements are") {
            return;
        }
        while !self.at_end() && !self.is_punct("}", 0) {
            // a `;` after a handler's `{ }` or a child element separates members as it does
            // after a value
            if self.accept_punct(";") {
                continue;
            }
            let t = self.peek(0);
            if t.kind != Tok::Ident {
                self.err(t.loc, "expected a property, a handler, or a child element");
                self.recover();
                continue;
            }

            if t.text == "id" && self.is_punct(":", 1) {
                self.next();
                self.next();
                let (kind, old) = {
                    let e = self.f.elem(el);
                    (e.kind.clone(), e.id.clone())
                };
                if !old.is_empty() {
                    self.err(t.loc, format!("this {kind} already has the id '{old}'; an element has one id"));
                }
                let id = self.expect_ident("an id");
                self.f.elem_mut(el).id = id;
                self.accept_punct(";");
                continue;
            }

            // `fragment { ... }`: a ShaderEffect's GLSL, recorded as its `fragmentShader`;
            // `vertex { }` is its vertexShader the same way
            if (t.text == "fragment" || t.text == "vertex") && self.peek(1).kind == Tok::Raw {
                let name = if t.text == "vertex" { "vertexShader" } else { "fragmentShader" };
                self.next();
                let raw = self.next();
                let mut v = self.make(ExprKind::StringLit, raw.loc);
                v.text = raw.text.clone();
                self.f.elem_mut(el).props.push(Assignment::new(t.loc, name, Some(Box::new(v))));
                self.accept_punct(";");
                continue;
            }

            // a repeated block: `for i in 0..count { ... }`, `for c[i] in contacts { ... }`
            if t.text == "for"
                && self.peek(1).kind == Tok::Ident
                && (self.is_ident("in", 2)
                    || (self.is_punct("[", 2) && self.peek(3).kind == Tok::Ident && self.is_punct("]", 4) && self.is_ident("in", 5)))
            {
                let b = self.repeat_block();
                self.f.elem_mut(el).children.push(b);
                continue;
            }

            // `if cond { Elem { } } else { Elem { } }`
            if t.text == "if" && !self.is_punct(":", 1) && !self.is_punct("{", 1) && !self.is_punct(".", 1) {
                self.if_blocks(el);
                continue;
            }

            // `readonly property`, `required property`, `default property`,
            // `persist property`, and `persist(key: expr) property`
            let modified = (matches!(t.text.as_str(), "readonly" | "required" | "default" | "persist") && self.is_ident("property", 1))
                || (t.text == "persist" && self.is_punct("(", 1));

            // `property function name(p: T) -> R { ... }`: a function an instance may replace
            if t.text == "property" && self.is_ident("function", 1) {
                self.next(); // 'property'
                let mut f = self.func_decl(false, None);
                f.replaceable = true;
                match comp.as_deref_mut() {
                    Some(c) => c.funcs.push(f),
                    None => self.err(
                        t.loc,
                        format!("a property function belongs to the component, on its root element; '{}' is written on a child element", f.name),
                    ),
                }
                continue;
            }

            // `property var f: (x) => x * 2`, `property var g: function(a) { ... }`: 
            // function held in a property, which is DIL's property function
            if t.text == "property"
                && self.peek(1).kind == Tok::Ident
                && self.peek(1).text != "alias"
                && self.peek(2).kind == Tok::Ident
                && self.is_punct(":", 3)
                && (self.arrow_at(4) || (self.is_ident("function", 4) && self.is_punct("(", 5)))
            {
                self.next(); // 'property'
                self.next(); // the type: var, or whatever was written
                let mut f = FuncDecl::new();
                f.loc = self.peek(0).loc;
                f.name = self.next().text.clone();
                f.replaceable = true;
                self.next(); // ':'
                let mut ret = f.ret.clone();
                let mut ret_declared = f.ret_declared;
                f.body.stmts = self.arrow_value(&mut f.params, Some(&mut ret), Some(&mut ret_declared));
                f.ret = ret;
                f.ret_declared = ret_declared;
                match comp.as_deref_mut() {
                    Some(c) => c.funcs.push(f),
                    None => self.err(
                        t.loc,
                        format!("a function held in a property belongs to the component, on its root element; '{}' is written on a child element", f.name),
                    ),
                }
                continue;
            }

            if (t.text == "property" && self.peek(1).kind == Tok::Ident) || modified {
                // on a child, sema decides: the element a repeated block makes may declare its own
                let p = self.property_decl();
                match comp.as_deref_mut() {
                    Some(c) => c.props.push(p),
                    None => self.f.elem_mut(el).block_props.push(p),
                }
                continue;
            }

            // `slot background: bgHolder`, a part an instance may replace
            if t.text == "slot"
                && self.peek(1).kind == Tok::Ident
                && (self.is_punct(":", 2) || (self.is_punct(".", 2) && self.peek(3).kind == Tok::Ident && self.is_punct(":", 4)))
            {
                let mut s = SlotDecl { loc: t.loc, ..SlotDecl::default() };
                self.next(); // 'slot'
                s.name = self.next().text.clone();
                // `slot swipe.left: leftHolder`, a slot of a group
                if self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
                    self.next();
                    s.name = format!("{}.{}", s.name, self.next().text);
                }
                s.cxx = s.name.replace('.', "_");
                self.next(); // ':'
                s.holder = self.expect_ident("the id of the element holding the slot");
                // `slot delegate: rowHolder clicked pick`
                if self.peek(0).kind == Tok::Ident && self.peek(0).text == "clicked" && self.peek(1).kind == Tok::Ident {
                    s.click_loc = self.next().loc;
                    s.click_fn = self.next().text.clone();
                }
                self.accept_punct(";");
                match comp.as_deref_mut() {
                    Some(c) => c.slots.push(s),
                    None => self.err(t.loc, "slots may only be declared on a component"),
                }
                continue;
            }

            // `enum ClosePolicy { NoAutoClose = 0, CloseOnEscape = 16 }` inside a component:
            // the values become the component's whole-number constants
            if t.text == "enum" && self.peek(1).kind == Tok::Ident && self.is_punct("{", 2) {
                let Some(c) = comp.as_deref_mut() else {
                    self.err(t.loc, "an enum may only be declared on a component");
                    self.recover();
                    continue;
                };
                let d = self.enum_decl();
                let mut nextv = 0i64;
                for mut it in d.items {
                    if !it.has_value {
                        it.value = nextv;
                    }
                    nextv = it.value + 1;
                    c.consts.push(it);
                }
                continue;
            }

            // `signal` and `callback` are one thing under two names
            if (t.text == "callback" || t.text == "signal") && self.peek(1).kind == Tok::Ident {
                if comp.is_some() {
                    let cb = self.callback_decl();
                    if let Some(c) = comp.as_deref_mut() {
                        c.callbacks.push(cb);
                    }
                } else {
                    self.err(t.loc, "signals may only be declared on a component");
                    self.recover();
                }
                continue;
            }

            // `Component.onCompleted: { ... }` is a handler, and so are `Keys.onPressed`
            // and the like; `Keys.enabled: false` is not
            if (t.text == "Component"
                || (matches!(t.text.as_str(), "Keys" | "ListView" | "GridView" | "TableView" | "TreeView" | "StackView" | "Drag")
                    && looks_like_handler(&self.peek(2).text)))
                && self.is_punct(".", 1)
                && self.peek(2).kind == Tok::Ident
                && self.is_punct(":", 3)
            {
                let group = self.next().text.clone();
                self.next(); // '.'
                let mut h = Handler::new(t.loc, &format!("{group}.{}", self.next().text));
                self.next(); // ':'
                self.handler_body(&mut h);
                self.f.elem_mut(el).handlers.push(h);
                continue;
            }

            // `animate width, color { duration: 200ms; easing: ease-out }`
            if t.text == "animate" && self.peek(1).kind == Tok::Ident {
                let a = self.animate_decl();
                self.f.elem_mut(el).animates.push(a);
                continue;
            }

            // `states [ open when root.expanded : { band.width: 240 } ]`
            if t.text == "states" && self.is_punct("[", 1) {
                self.states_block(el);
                continue;
            }

            // A handler in a Connections: `function onPicked(index, text) { ... }`
            if t.text == "function" && self.peek(1).kind == Tok::Ident && looks_like_handler(&self.peek(1).text) && self.f.elem(el).kind == "Connections" {
                self.next(); // 'function'
                let mut h = Handler::new(t.loc, &self.next().text.clone());
                h.has_param_list = true;
                self.expect_punct("(");
                while !self.at_end() && !self.is_punct(")", 0) {
                    let n = self.expect_ident("a parameter name");
                    h.param_names.push(n);
                    if self.accept_punct(":") {
                        let _ = self.parse_type("a parameter type", false); // checked against the signal's
                    }
                    if !self.accept_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")");
                self.handler_body(&mut h);
                self.f.elem_mut(el).handlers.push(h);
                continue;
            }

            // `override function name(...) { }`: on the root of a derived component
            if t.text == "override" && self.is_ident("function", 1) && self.peek(2).kind == Tok::Ident {
                let at = t.loc;
                self.next(); // 'override'
                let mut f = self.func_decl(false, None);
                f.is_override = true;
                match comp.as_deref_mut() {
                    Some(c) => c.funcs.push(f),
                    None => self.err(at, "'override function' belongs on a component's root, not on an element inside it"),
                }
                continue;
            }

            if t.text == "function" && self.peek(1).kind == Tok::Ident {
                // on a child, : sema lowers it onto the component
                let f = self.func_decl(false, None);
                match comp.as_deref_mut() {
                    Some(c) => c.funcs.push(f),
                    None => self.f.elem_mut(el).local_func_decls.push(f),
                }
                continue;
            }

            // `rows test_add { ... }`: component-level only
            if t.text == "rows" && self.peek(1).kind == Tok::Ident && self.is_punct("{", 2) {
                if comp.is_some() {
                    let r = self.rows_decl();
                    if let Some(c) = comp.as_deref_mut() {
                        c.rows.push(r);
                    }
                } else {
                    let l = self.peek(0).loc;
                    self.err(l, "rows may only be declared on a component");
                    self.recover();
                }
                continue;
            }

            if looks_like_handler(&t.text) && self.is_punct(":", 1) {
                let h = self.handler();
                self.f.elem_mut(el).handlers.push(h);
                continue;
            }

            // a grouped property in block form: `border { color: ...; width: 1 }`; a
            // lower-case name before a '{' is always a group
            if self.is_punct("{", 1) && t.text.as_bytes()[0].is_ascii_lowercase() {
                let group = self.next().text.clone();
                self.next(); // '{'
                while !self.at_end() && !self.is_punct("}", 0) {
                    if self.peek(0).kind != Tok::Ident || !self.is_punct(":", 1) {
                        let l = self.peek(0).loc;
                        self.err(l, format!("expected a property, as in {group} {{ color: \"#444\" }}"));
                        self.recover();
                        continue;
                    }
                    let loc = self.peek(0).loc;
                    let mut name = format!("{group}.{}", self.next().text);
                    font_point_size(&mut name);
                    self.next(); // ':'
                    let v = self.expr();
                    self.accept_punct(";");
                    self.f.elem_mut(el).props.push(Assignment::new(loc, &name, Some(v)));
                }
                self.expect_punct("}");
                continue;
            }

            if self.is_punct("{", 1) {
                let child = self.child_element(t.loc, true);
                self.f.elem_mut(el).children.push(child);
                continue;
            }

            // `NumberAnimation on x { ... }`, `Behavior on x { ... }`
            if self.is_ident("on", 1) && self.peek(2).kind == Tok::Ident && t.text.as_bytes()[0].is_ascii_uppercase() {
                let mut k = 3;
                while self.is_punct(".", k) && self.peek(k + 1).kind == Tok::Ident {
                    k += 2;
                }
                if self.is_punct("{", k) {
                    let kind = self.next().text.clone();
                    self.next(); // 'on'
                    let on_loc = self.peek(0).loc;
                    let mut on_prop = self.next().text.clone();
                    while self.is_punct(".", 0) {
                        self.next();
                        on_prop = format!("{on_prop}.{}", self.next().text);
                    }
                    let child = self.f.add_element(Element { loc: t.loc, kind, on_loc, on_prop, ..Element::default() });
                    self.next(); // '{'
                    self.body(child, None);
                    self.expect_punct("}");
                    self.f.elem_mut(el).children.push(child);
                    continue;
                }
            }

            // a ScriptAction's `script`: statements, written as a handler's are
            if t.text == "script" && self.is_punct(":", 1) && matches!(self.f.elem(el).kind.as_str(), "ScriptAction" | "StateChangeScript") {
                let mut h = Handler::new(t.loc, &self.next().text.clone());
                self.next(); // ':'
                self.handler_body(&mut h);
                self.f.elem_mut(el).handlers.push(h);
                continue;
            }

            // `transform: [ Rotation { }, Translate { } ]`, `states: [ State { } ]`,
            // `transitions: [ Transition { } ]`, `groups: [ ... ]`
            if matches!(t.text.as_str(), "transform" | "states" | "transitions" | "groups") && self.is_punct(":", 1) && self.is_punct("[", 2) {
                let name = self.next().text.clone();
                self.next(); // ':'
                self.next(); // '['
                while !self.is_punct("]", 0) {
                    if self.peek(0).kind != Tok::Ident || !self.is_punct("{", 1) {
                        let l = self.peek(0).loc;
                        let m = match name.as_str() {
                            "transform" => "'transform' takes a list of Rotation, Scale and Translate blocks",
                            "states" => "'states' takes a list of State blocks",
                            "groups" => "'groups' takes a list of DelegateModelGroup blocks",
                            _ => "'transitions' takes a list of Transition blocks",
                        };
                        self.err(l, m);
                        break;
                    }
                    let l = self.peek(0).loc;
                    let step = self.child_element(l, false);
                    self.f.elem_mut(step).attached_as = name.clone();
                    self.f.elem_mut(el).children.push(step);
                    if !self.accept_punct(",") {
                        break;
                    }
                }
                self.expect_punct("]");
                self.accept_punct(";");
                continue;
            }

            // an element as a property's value: `validator: IntValidator { bottom: 0 }`, a
            // single `transform:`, a delegate...
            let p2 = &self.peek(2).text;
            if self.is_punct(":", 1)
                && self.peek(2).kind == Tok::Ident
                && self.is_punct("{", 3)
                && (matches!(
                    t.text.as_str(),
                    "transform"
                        | "gradient"
                        | "fillGradient"
                        | "mesh"
                        | "states"
                        | "transitions"
                        | "add"
                        | "move"
                        | "populate"
                        | "remove"
                        | "displaced"
                        | "addDisplaced"
                        | "removeDisplaced"
                        | "moveDisplaced"
                        | "delegate"
                        | "sourceComponent"
                        | "groups"
                        | "path"
                        | "highlight"
                        | "header"
                        | "footer"
                ) || matches!(p2.as_str(), "ListModel" | "DelegateModel" | "ObjectModel" | "IntValidator" | "DoubleValidator" | "RegularExpressionValidator"))
            {
                let name = self.next().text.clone();
                self.next(); // ':'
                let child = self.child_element(t.loc, true);
                self.f.elem_mut(child).attached_as = name;
                self.f.elem_mut(el).children.push(child);
                continue;
            }

            // `contentItem: Text { ... }`, an element as the value of a slot: what reads as
            // a struct literal is left as one (sema makes it an element when the name is a
            // slot); anything a struct literal cannot hold is an element
            if self.is_punct(":", 1)
                && self.peek(2).kind == Tok::Ident
                && self.is_punct("{", 3)
                && t.text.as_bytes().first().is_some_and(|c| c.is_ascii_lowercase())
                && self.peek(2).text.as_bytes()[0].is_ascii_uppercase()
            {
                let at = self.i;
                let was = self.quiet;
                let before = self.quiet_errors;
                self.quiet = true;
                self.next(); // the name
                self.next(); // ':'
                let kind = self.peek(0);
                self.next(); // the kind, leaving us on its '{'
                let _ = self.struct_lit(kind);
                self.quiet = was;
                // a Transition is an element whatever it holds
                let clean = self.quiet_errors == before && kind.text != "Transition";
                self.quiet_errors = before;
                self.i = at;
                if !clean {
                    let name = self.next().text.clone();
                    self.next(); // ':'
                    let child = self.child_element(t.loc, true);
                    self.accept_punct(";");
                    self.f.elem_mut(child).slot_name = name;
                    self.f.elem_mut(el).children.push(child);
                    continue;
                }
            }

            // A function-valued property: `textFromValue: function(v, l) { }` or an
            // arrow; the body is a handler's, given to the function
            if self.is_punct(":", 1) && ((self.is_ident("function", 2) && self.is_punct("(", 3)) || self.arrow_at(2)) {
                let mut h = Handler::new(t.loc, &self.next().text.clone());
                self.next(); // ':'
                h.function_value = true;
                self.handler_body(&mut h);
                self.f.elem_mut(el).handlers.push(h);
                continue;
            }

            if self.is_punct(":", 1) {
                let name = self.next().text.clone();
                self.next(); // ':'
                let v = self.expr();
                self.accept_punct(";");
                self.f.elem_mut(el).props.push(Assignment::new(t.loc, &name, Some(v)));
                continue;
            }

            // `currentIndex <=> root.page`: a two-way binding
            if self.is_punct("<=>", 1) {
                let name = self.next().text.clone();
                self.next(); // '<=>'
                let v = self.expr();
                self.accept_punct(";");
                let mut a = Assignment::new(t.loc, &name, Some(v));
                a.twoway = true;
                self.f.elem_mut(el).props.push(a);
                continue;
            }

            // an attached property whose value is an element: `ScrollBar.vertical: ScrollBar { ... }`
            if self.is_punct(".", 1) && self.peek(2).kind == Tok::Ident && self.is_punct(":", 3) && self.peek(4).kind == Tok::Ident && self.is_punct("{", 5) {
                let mut name = self.next().text.clone(); // the attaching type
                self.next(); // '.'
                name = format!("{name}.{}", self.next().text);
                self.next(); // ':'
                let child = self.child_element(t.loc, false);
                self.f.elem_mut(child).attached_as = name;
                self.f.elem_mut(el).children.push(child);
                continue;
            }

            // a grouped or attached property in dot form: `border.color: ...`,
            // `Layout.columnSpan: 2`, `Drag.hotSpot.x: 30`
            if self.is_punct(".", 1)
                && self.peek(2).kind == Tok::Ident
                && (self.is_punct(":", 3) || (self.is_punct(".", 3) && self.peek(4).kind == Tok::Ident && self.is_punct(":", 5)))
            {
                let mut name = self.next().text.clone(); // the group or the attaching type
                self.next(); // '.'
                if name == "SplitView" && split_view_attached(&self.peek(0).text) {
                    name = "Layout".into();
                }
                name = format!("{name}.{}", self.next().text);
                if self.is_punct(".", 0) {
                    self.next(); // '.'
                    name = format!("{name}.{}", self.next().text);
                }
                self.next(); // ':'
                font_point_size(&mut name);
                let v = self.expr();
                self.accept_punct(";");
                self.f.elem_mut(el).props.push(Assignment::new(t.loc, &name, Some(v)));
                continue;
            }

            self.err(t.loc, format!("expected ':' or '{{' after '{}'", t.text));
            self.recover();
        }

        // a property given twice, or a signal handled twice, in one element body: both refuse
        // refuses both, and so does DIL
        let mut errs: Vec<(Loc, String)> = Vec::new();
        {
            let e = self.f.elem(el);
            for i in 0..e.props.len() {
                if let Some(k) = (0..i).find(|&k| e.props[k].name == e.props[i].name) {
                    errs.push((
                        e.props[i].loc,
                        format!("'{}' is given twice on this {} (the other is on line {}); write it once", e.props[i].name, e.kind, e.props[k].loc.line),
                    ));
                }
            }
            // ...and a slot given two elements, or a literal and an element
            for i in 0..e.children.len() {
                let ci = self.f.elem(e.children[i]);
                if ci.slot_name.is_empty() {
                    continue;
                }
                let mut other = (0..i).map(|k| self.f.elem(e.children[k])).find(|c| c.slot_name == ci.slot_name).map(|c| c.loc);
                if other.is_none() {
                    other = e.props.iter().find(|pa| pa.name == ci.slot_name).map(|pa| pa.loc);
                }
                if let Some(o) = other {
                    errs.push((ci.loc, format!("'{}' is given twice on this {} (the other is on line {}); write it once", ci.slot_name, e.kind, o.line)));
                }
            }
            for i in 0..e.handlers.len() {
                if let Some(k) = (0..i).find(|&k| e.handlers[k].name == e.handlers[i].name) {
                    errs.push((
                        e.handlers[i].loc,
                        format!(
                            "'{}' is written twice on this {} (the other is on line {}); put both in one handler",
                            e.handlers[i].name, e.kind, e.handlers[k].loc.line
                        ),
                    ));
                }
            }
        }
        for (l, m) in errs {
            self.err(l, m);
        }

        match self.f.elem(el).kind.as_str() {
            "Menu" => self.nest_submenus(el),
            "MenuBar" => self.nest_bar_menus(el),
            _ => {}
        }
    }

    /// The Menus with a title written straight in `el`, each wrapped in the entry that opens
    /// it (wrap_titled_menu). Only what is written `Menu` is known here, one file being
    /// read: a component based on Menu, on either side, is the loader's
    /// (nest_derived_menus). One body for dilc's nest_bar_menus() and nest_submenus().
    fn nest_menus(&mut self, el: ElemId, bar: bool) {
        for ci in 0..self.f.elem(el).children.len() {
            let child = self.f.elem(el).children[ci];
            if self.f.elem(child).kind != "Menu" || !has_title(self.f.elem(child)) {
                continue;
            }
            let mut id = String::new();
            if self.f.elem(child).id.is_empty() {
                id = format!("dil_submenu_{}", self.submenus);
                self.submenus += 1;
            }
            let entry = wrap_titled_menu(&mut self.f.elements, child, bar, &id);
            self.f.elem_mut(el).children[ci] = entry;
        }
    }

    /// MenuBar takes Menus: `MenuBar { Menu { title: "&File" ... } }` becomes
    /// `MenuBarItem { text: "&File"; onClicked: m.open(); Menu { id: m ... } }`.
    fn nest_bar_menus(&mut self, el: ElemId) {
        self.nest_menus(el, true)
    }

    /// A submenu, `Menu { title: "Save" ... }` inside a Menu, becomes
    /// `MenuItem { text: "Save"; dil_submenu: true; onTriggered: sub.dil_openSubmenu()
    /// Menu { id: sub ... } }`.
    fn nest_submenus(&mut self, el: ElemId) {
        self.nest_menus(el, false)
    }

    /// The one-element body of a repeated or `if` block: its elements, each a child.
    fn block_elements(&mut self, rep: ElemId, what: &str) {
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.accept_punct(";") {
                continue;
            }
            if self.peek(0).kind != Tok::Ident || !self.is_punct("{", 1) {
                let l = self.peek(0).loc;
                self.err(l, format!("{what} holds one element"));
                self.recover();
                continue;
            }
            let l = self.peek(0).loc;
            let child = self.child_element(l, true);
            self.f.elem_mut(rep).children.push(child);
        }
        self.expect_punct("}");
    }

    /// `for i in 0..count { <one element> }`: the block stands for however many copies of
    /// its child exist at run time.
    fn repeat_block(&mut self) -> ElemId {
        let mut rep = Element { loc: self.peek(0).loc, repeat: true, kind: "for".into(), ..Element::default() };
        self.next(); // 'for'
        let first = self.expect_ident("a loop variable");
        let mut index = String::new();
        if self.accept_punct("[") {
            index = self.expect_ident("the name of the index");
            self.expect_punct("]");
        }
        self.next(); // 'in'
        rep.repeat_model_loc = self.peek(0).loc;
        let from = self.header_expr();
        if self.accept_punct("..") {
            // a range: the one name is the index
            if !index.is_empty() {
                self.err(rep.loc, format!("a range gives each copy its number, as in for i in 0..n; `{first}[{index}]` is for a model"));
            }
            rep.repeat_var = first;
            rep.repeat_from = Some(from);
            rep.repeat_to = Some(self.header_expr());
        } else {
            // a model: the first name is the row, the one in brackets the index
            rep.repeat_row = first;
            rep.repeat_var = index;
            rep.repeat_model = Some(from);
        }
        let rep = self.f.add_element(rep);
        if !self.is_punct("{", 0) {
            let l = self.peek(0).loc;
            self.err(l, "expected '{' after the for header");
            return rep;
        }
        self.next();
        self.block_elements(rep, "a repeated block");
        rep
    }

    /// `if a { A { } } else if b { B { } } else { C { } }`: a block per branch, each with a
    /// condition that holds only when the ones before it do not.
    fn if_blocks(&mut self, el: ElemId) {
        let mut made: Vec<ElemId> = Vec::new(); // the branches, in order
        let mut conds: Vec<Option<Box<Expr>>> = Vec::new(); // each one's own; None for `else`
        self.if_branches(el, &mut made, &mut conds);

        // two branches carry their whole condition; a longer chain keeps each branch's own
        if made.len() >= 3 {
            for (i, &m) in made.iter().enumerate() {
                let e = self.f.elem_mut(m);
                e.if_chain = true;
                e.repeat_cond = conds[i].take();
            }
            return;
        }
        for i in 0..made.len() {
            // !a && !b && c
            let mut all: Option<Box<Expr>> = conds[i].as_deref().map(|c| Box::new(clone_expr(c)));
            for k in (0..i).rev() {
                let ck = conds[k].as_deref().expect("only the last branch has no condition");
                let mut no = self.make(ExprKind::Unary, ck.loc);
                no.op = "!".into();
                no.a.push(clone_expr(ck));
                all = Some(match all {
                    None => Box::new(no),
                    Some(rest) => {
                        let mut both = self.make(ExprKind::Binary, ck.loc);
                        both.op = "&&".into();
                        both.a.push(no);
                        both.a.push(*rest);
                        Box::new(both)
                    }
                });
            }
            self.f.elem_mut(made[i]).repeat_cond = all;
        }
    }

    fn if_branches(&mut self, el: ElemId, made: &mut Vec<ElemId>, conds: &mut Vec<Option<Box<Expr>>>) {
        let mut branch = 0;
        loop {
            let mut rep = Element { loc: self.peek(0).loc, repeat: true, kind: "if".into(), branch, ..Element::default() };
            branch += 1;
            let mut cond = None;
            if self.is_ident("if", 0) {
                self.next(); // 'if'
                rep.repeat_model_loc = self.peek(0).loc;
                cond = Some(self.header_expr());
            } else {
                rep.repeat_model_loc = rep.loc;
            }
            if !self.is_punct("{", 0) {
                let l = self.peek(0).loc;
                self.err(l, "expected '{' after the if condition");
                return;
            }
            self.next();
            let rep = self.f.add_element(rep);
            self.block_elements(rep, "an if block");
            made.push(rep);
            let last = cond.is_none(); // `else { }` ends it
            conds.push(cond);
            self.f.elem_mut(el).children.push(rep);
            if last {
                return;
            }
            if !self.is_ident("else", 0) {
                return;
            }
            self.next(); // 'else'
            if !self.is_ident("if", 0) && !self.is_punct("{", 0) {
                let l = self.peek(0).loc;
                self.err(l, "expected 'if' or '{' after 'else'");
                return;
            }
        }
    }

    // ---- expressions ----

    fn header_expr(&mut self) -> Box<Expr> {
        let saved = self.no_struct;
        self.no_struct = true;
        let e = self.expr();
        self.no_struct = saved;
        e
    }

    /// Pair { a: 1, b: "x" }, positioned on its `{`.
    fn struct_lit(&mut self, name: &Token) -> Box<Expr> {
        let saved = self.no_struct;
        self.no_struct = false;
        let mut e = self.make(ExprKind::StructLit, name.loc);
        e.text = name.text.clone();
        self.next(); // '{'
        while !self.at_end() && !self.is_punct("}", 0) {
            // a key may be quoted, as JavaScript's may: { "a": 1 }
            if (self.peek(0).kind != Tok::Ident && self.peek(0).kind != Tok::String) || !self.is_punct(":", 1) {
                let l = self.peek(0).loc;
                self.err(l, format!("expected a field, as in {} {{ a: 1 }}", name.text));
                self.next();
                continue;
            }
            e.fields.push(self.next().text.clone());
            self.next(); // ':'
            // `onTextChanged: () => { }` inside `contentItem: Text { }`: a handler, so
            // what holds it is an element (the quiet probe in body() hears this)
            let field = e.fields.last().cloned().unwrap_or_default();
            if looks_like_handler(&field) && (self.arrow_at(0) || (self.is_ident("function", 0) && self.is_punct("(", 1))) {
                let l = self.peek(0).loc;
                self.err(l, format!("a struct literal's field takes a value; '{field}' is a handler, written in an element"));
            }
            e.a.push(*self.expr());
            self.item_separator("fields");
        }
        self.expect_punct("}");
        self.no_struct = saved;
        Box::new(e)
    }

    fn make(&self, k: ExprKind, loc: Loc) -> Expr {
        let mut e = Expr::new(k, loc);
        e.css_color = self.css_colors;
        e
    }

    pub fn expr(&mut self) -> Box<Expr> {
        self.nested(|p| {
            if p.too_deep("an expression is") {
                let l = p.peek(0).loc;
                return Box::new(p.make(ExprKind::Number, l));
            }
            p.ternary()
        })
    }

    fn ternary(&mut self) -> Box<Expr> {
        let cond = self.binary(0);
        if !self.is_punct("?", 0) {
            return cond;
        }
        let loc = self.peek(0).loc;
        self.next();
        let a = self.expr();
        self.expect_punct(":");
        // c ? a : d ? b : ... -- the else side is the rest of a chain, not a level of
        // nesting: read by this function again rather than through expr()
        self.ternaries += 1;
        let b = if self.ternaries > TERNARY_LIMIT {
            self.give_up(&format!("one expression chains more than {TERNARY_LIMIT} `?:` together"));
            let l = self.peek(0).loc;
            Box::new(self.make(ExprKind::Number, l))
        } else {
            self.ternary()
        };
        self.ternaries -= 1;
        let mut e = self.make(ExprKind::Ternary, loc);
        e.a.push(*cond);
        e.a.push(*a);
        e.a.push(*b);
        Box::new(e)
    }

    /// Precedence, loosest first.
    fn prec_of(op: &str) -> i32 {
        match op {
            "||" | "??" => 1,
            "&&" => 2,
            "|" => 3,
            "^" => 4,
            "&" => 5,
            "==" | "!=" => 6,
            "<" | ">" | "<=" | ">=" => 7,
            "<<" | ">>" | ">>>" => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            "**" => 11, // right to left
            _ => 0,
        }
    }

    /// `a op b`. JavaScript's `a ** b` is Math.pow(a, b), written as that call.
    fn binary_of(&self, op: &str, a: Box<Expr>, b: Box<Expr>, loc: Loc) -> Box<Expr> {
        if op == "**" {
            let mut call = self.make(ExprKind::Call, loc);
            call.text = "pow".into();
            call.qual = "Math".into();
            let mut obj = self.make(ExprKind::Ident, loc);
            obj.text = "Math".into();
            call.object = Some(Box::new(obj));
            call.a.push(*a);
            call.a.push(*b);
            return Box::new(call);
        }
        let mut e = self.make(ExprKind::Binary, loc);
        e.op = op.into();
        e.a.push(*a);
        e.a.push(*b);
        Box::new(e)
    }

    /// `>>`, `>>>`, `>>=` and `>>>=` at the cursor: the '>'s written tight together are one
    /// operator. Its text and how many tokens it took; "" if the cursor is not at one.
    fn shift_op(&self) -> (String, usize) {
        let a = self.peek(0);
        if a.kind != Tok::Punct || a.text != ">" {
            return (String::new(), 1);
        }
        let mut op = String::from(">");
        let mut n = 1;
        while n < 4 {
            let prev = self.peek(n - 1);
            let t = self.peek(n);
            if t.kind != Tok::Punct || prev.end == 0 || t.begin != prev.end || (t.text != ">" && t.text != ">=") {
                break;
            }
            op += &t.text;
            n += 1;
            if t.text == ">=" {
                break;
            }
        }
        if !matches!(op.as_str(), ">>" | ">>>" | ">>=" | ">>>=") {
            return (String::new(), 1);
        }
        (op, n)
    }

    fn binary(&mut self, min_prec: i32) -> Box<Expr> {
        let mut lhs = self.unary();
        let mut chain = 0;
        loop {
            // a + b + c + ...: each operator is one more level of the tree
            if chain > CHAIN_LIMIT {
                self.give_up(&format!("one expression strings more than {CHAIN_LIMIT} operators together"));
                return lhs;
            }
            chain += 1;
            // `h as Card`, a handle typed; the type is a name
            if self.peek(0).kind == Tok::Ident && self.peek(0).text == "as" && min_prec <= 11 {
                let loc = self.peek(0).loc;
                self.next();
                let mut ty = self.make(ExprKind::Ident, self.peek(0).loc);
                ty.text = self.expect_ident("a type after 'as'");
                let mut e = self.make(ExprKind::Binary, loc);
                e.op = "as".into();
                e.a.push(*lhs);
                e.a.push(ty);
                lhs = Box::new(e);
                continue;
            }
            // `a instanceof B`, `"k" in m`: JavaScript's, which DIL has not; on the value's
            // own line and before a value, so a state's `in {` stays the state's
            let p0 = self.peek(0);
            if p0.kind == Tok::Ident
                && (p0.text == "instanceof" || p0.text == "in")
                && self.i > 0
                && self.t[self.i - 1].loc.line == p0.loc.line
                && !self.is_punct("{", 1)
                && (matches!(self.peek(1).kind, Tok::Ident | Tok::String | Tok::Number) || self.is_punct("(", 1) || self.is_punct("[", 1))
            {
                self.err(p0.loc, no_js_word(&p0.text));
                self.next();
                let _skipped = self.unary();
                continue;
            }
            if self.peek(0).kind != Tok::Punct {
                return lhs;
            }
            let (shift, ntok) = self.shift_op();
            // `x >>= 2` is an assignment, which the statement reads
            if shift.ends_with('=') {
                return lhs;
            }
            let p = Self::prec_of(if shift.is_empty() { &self.peek(0).text } else { &shift });
            if p == 0 || p < min_prec {
                return lhs;
            }
            let loc = self.peek(0).loc;
            let mut op = self.next().text.clone();
            if !shift.is_empty() {
                for _ in 1..ntok {
                    self.next();
                }
                op = shift;
            }
            let rhs = self.binary(if op == "**" { p } else { p + 1 });
            lhs = self.binary_of(&op, lhs, rhs, loc);
        }
    }

    fn unary(&mut self) -> Box<Expr> {
        self.nested(|p| {
            if p.too_deep("an expression is") {
                let l = p.peek(0).loc;
                return Box::new(p.make(ExprKind::Number, l));
            }
            // `+x`: JavaScript's unary plus
            if p.is_punct("!", 0) || p.is_punct("-", 0) || p.is_punct("~", 0) || p.is_punct("+", 0) {
                let loc = p.peek(0).loc;
                let op = p.next().text.clone();
                let mut e = p.make(ExprKind::Unary, loc);
                e.op = op;
                e.a.push(*p.unary());
                return Box::new(e);
            }
            p.postfix()
        })
    }

    fn postfix(&mut self) -> Box<Expr> {
        let mut e = self.primary();
        let mut optional_index = false; // `a?.[i]`: the '[' next is optional
        let mut chain = 0;
        loop {
            // a.b.c.d..., s.trim().trim()...: each link is one more level of the tree
            if chain > CHAIN_LIMIT {
                self.give_up(&format!("one expression strings more than {CHAIN_LIMIT} members, calls and indexes together"));
                return e;
            }
            chain += 1;
            // `a?.b`, `a?.f()`, `a?.[i]`: JavaScript's optional chaining
            if self.is_punct("?.", 0) && self.is_punct("[", 1) {
                self.next();
                optional_index = true;
                continue; // the '[' below
            }
            if self.is_punct(".", 0) || (self.is_punct("?.", 0) && self.peek(1).kind == Tok::Ident) {
                let loc = self.peek(0).loc;
                let optional = self.next().text == "?.";
                let mut m = self.make(ExprKind::Member, loc);
                m.optional_chain = optional;
                m.text = self.expect_ident("a member name");
                if m.text == "SplitView" && self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident && split_view_attached(&self.peek(1).text) {
                    m.text = "Layout".into();
                }
                // `x.font.pointSize` reads font.pixelSize
                if m.text == "pointSize" && e.kind == ExprKind::Member && e.text == "font" {
                    m.text = "pixelSize".into();
                }
                m.a.push(*e);
                e = Box::new(m);
                continue;
            }
            if self.is_punct("(", 0) {
                let loc = self.peek(0).loc;
                self.next();
                let mut call = self.make(ExprKind::Call, loc);
                // the callee is a name, or `<something>.<name>`; sema decides which
                if e.kind == ExprKind::Ident {
                    call.text = e.text.clone();
                } else if e.kind == ExprKind::Member {
                    call.text = e.text.clone();
                    if e.a[0].kind == ExprKind::Ident {
                        call.qual = e.a[0].text.clone();
                    }
                    call.optional_chain = e.optional_chain; // `a?.f()`
                    call.object = Some(Box::new(e.a.swap_remove(0)));
                }
                if call.text.is_empty() {
                    self.err(loc, "only a named function may be called");
                }
                let saved = self.no_struct;
                self.no_struct = false;
                while !self.at_end() && !self.is_punct(")", 0) {
                    call.a.push(*self.expr());
                    if !self.accept_punct(",") {
                        break;
                    }
                }
                self.no_struct = saved;
                self.expect_punct(")");
                e = Box::new(call);
                continue;
            }
            if self.is_punct("[", 0) {
                let loc = self.peek(0).loc;
                self.next();
                let saved = self.no_struct;
                self.no_struct = false;
                let mut ix = self.make(ExprKind::Index, loc);
                ix.optional_chain = optional_index;
                optional_index = false;
                ix.a.push(*e);
                ix.a.push(*self.expr());
                self.no_struct = saved;
                self.expect_punct("]");
                e = Box::new(ix);
                continue;
            }
            return e;
        }
    }

    /// What starts a statement, rather than a value, after a `{`.
    fn stmt_start(&self, k: usize) -> bool {
        let t = self.peek(k);
        t.kind == Tok::Ident && matches!(t.text.as_str(), "return" | "if" | "var" | "let" | "const" | "for" | "while" | "switch")
    }

    fn primary(&mut self) -> Box<Expr> {
        let t = self.peek(0);

        // `(a, b) => a + b` and `function(a) { }` as a value
        if self.arrow_at(0) || (self.is_ident("function", 0) && self.is_punct("(", 1)) {
            return self.arrow_expr();
        }

        // a binding written as a block: `{ if (x) return 1; return 2 }`. An object literal
        // is `{}` or starts `name:`; anything else is a block.
        if self.is_punct("{", 0)
            && (self.stmt_start(1) || (!self.is_punct("}", 1) && !(matches!(self.peek(1).kind, Tok::Ident | Tok::String) && self.is_punct(":", 2))))
        {
            let mut e = self.make(ExprKind::Stmts, t.loc);
            self.next(); // '{'
            let saved = self.no_struct;
            self.no_struct = false;
            let mut stmts = Block::new();
            self.block_items(&mut stmts);
            self.no_struct = saved;
            self.expect_punct("}");
            e.block = Some(std::rc::Rc::new(std::cell::RefCell::new(Body { stmts, locals: Vec::new() })));
            return Box::new(e);
        }

        if t.kind == Tok::Number {
            self.next();
            let mut e = self.make(ExprKind::Number, t.loc);
            e.num = t.num;
            e.unit = t.unit;
            e.is_int = t.is_int && t.unit == Unit::None;
            return Box::new(e);
        }

        if t.kind == Tok::String {
            self.next();
            return self.string_expr(t);
        }

        // `/[0-9]+/i`: kept verbatim; `op` says it was one, and carries its flags
        if t.kind == Tok::Regex {
            self.next();
            let mut e = self.make(ExprKind::StringLit, t.loc);
            e.text = t.text.clone();
            e.op = format!("/{}", t.flags);
            return Box::new(e);
        }

        // JavaScript's words DIL has no rule for, before a value: one message, and the
        // operand read on
        if t.kind == Tok::Ident
            && matches!(t.text.as_str(), "typeof" | "void" | "new" | "delete" | "await" | "yield")
            && (matches!(self.peek(1).kind, Tok::Ident | Tok::Number | Tok::String) || self.is_punct("(", 1) || self.is_punct("[", 1))
            && self.peek(1).loc.line == t.loc.line
        {
            self.err(t.loc, no_js_word(&t.text));
            self.next();
            return self.unary();
        }

        if t.kind == Tok::Ident {
            self.next();
            if t.text == "true" || t.text == "false" {
                let mut e = self.make(ExprKind::BoolLit, t.loc);
                e.bval = t.text == "true";
                return Box::new(e);
            }
            // Pair { a: 1 }. In a statement header the `{` is the statement's, unless what
            // follows it can only be a field.
            if self.is_punct("{", 0) && (!self.no_struct || (self.peek(1).kind == Tok::Ident && self.is_punct(":", 2))) {
                if self.no_struct {
                    self.err(t.loc, format!("a struct literal in an if, while or for header needs parentheses, as in ({} {{ ... }})", t.text));
                }
                return self.struct_lit(t);
            }
            let mut e = self.make(ExprKind::Ident, t.loc);
            e.text = t.text.clone();
            return Box::new(e);
        }

        if self.is_punct("(", 0) {
            self.next();
            let saved = self.no_struct;
            self.no_struct = false;
            let e = self.expr();
            // `(a, b)`: JavaScript's comma operator, said once and read past
            if self.is_punct(",", 0) {
                // `(a, b = 5) => ...`, `(f, ...xs) => ...`: an arrow whose parameters are
                // more than names is no arrow DIL reads, and was told about the comma
                // operator (dilc review 2027-01-01).
                let arrow = {
                    let (mut depth, mut k) = (1, 0usize);
                    while self.peek(k).kind != Tok::End && depth > 0 {
                        if self.is_punct("(", k) || self.is_punct("[", k) || self.is_punct("{", k) {
                            depth += 1;
                        } else if self.is_punct(")", k) || self.is_punct("]", k) || self.is_punct("}", k) {
                            depth -= 1;
                        }
                        k += 1;
                    }
                    depth == 0 && self.is_punct("=>", k)
                };
                let l = self.peek(0).loc;
                if arrow {
                    self.err(l, "an arrow's parameters are names, as in (a, b) => a + b: DIL has no default values and no rest parameters there");
                } else {
                    self.err(l, "DIL has no comma operator; write each expression as a statement of its own");
                }
                while self.accept_punct(",") {
                    while self.is_punct(".", 0) || self.is_punct("..", 0) {
                        self.next(); // a rest parameter's dots
                    }
                    let _skipped = self.expr();
                    if arrow && self.accept_punct("=") {
                        let _value = self.expr(); // ...and a default's value
                    }
                }
                self.no_struct = saved;
                self.expect_punct(")");
                // ...and its body is read past, so the one mistake is said once.
                if arrow && self.accept_punct("=>") {
                    if self.is_punct("{", 0) {
                        let mut depth = 0;
                        loop {
                            if self.is_punct("{", 0) {
                                depth += 1;
                            } else if self.is_punct("}", 0) {
                                depth -= 1;
                            }
                            self.next();
                            if self.at_end() || depth <= 0 {
                                break;
                            }
                        }
                    } else {
                        let _skipped = self.expr();
                    }
                }
                return e;
            }
            self.no_struct = saved;
            self.expect_punct(")");
            return e;
        }

        // `{ name: "Fig", cost: 3 }`: a struct literal whose type comes from where it goes
        if self.is_punct("{", 0) && !self.no_struct && (self.is_punct("}", 1) || (matches!(self.peek(1).kind, Tok::Ident | Tok::String) && self.is_punct(":", 2))) {
            let anon = Token { text: String::new(), ..t.clone() };
            return self.struct_lit(&anon);
        }

        if self.is_punct("[", 0) {
            self.next();
            let saved = self.no_struct;
            self.no_struct = false;
            let mut e = self.make(ExprKind::ListLit, t.loc);
            while !self.at_end() && !self.is_punct("]", 0) {
                e.a.push(*self.expr());
                if !self.accept_punct(",") {
                    break;
                }
            }
            self.expect_punct("]");
            self.no_struct = saved;
            return Box::new(e);
        }

        self.err(t.loc, "expected a value");
        // a closing bracket is the caller's: `n = }` and `width: }` would otherwise take the
        // body's '}' and re-parent everything after it
        if !self.is_punct("}", 0) && !self.is_punct(")", 0) && !self.is_punct("]", 0) {
            self.next();
        }
        Box::new(self.make(ExprKind::Number, t.loc))
    }

    /// Past a JavaScript construct DIL does not take -- `try { } catch (e) { } finally { }`,
    /// `with (o) { }`, `class X { }` -- whole: its keyword, a header up to its '{', the
    /// braces, and a try's catch and finally. Stops at a '}' or ';' of the enclosing code,
    /// or at a line break before any '{'.
    fn skip_js_construct(&mut self) {
        self.next(); // the keyword
        loop {
            let mut paren = 0;
            let mut line = if self.i > 0 { self.t[self.i - 1].loc.line } else { self.peek(0).loc.line };
            while !self.at_end() && !(paren == 0 && self.is_punct("{", 0)) {
                if paren == 0 && (self.is_punct("}", 0) || self.is_punct(";", 0) || self.peek(0).loc.line > line) {
                    return;
                }
                if self.is_punct("(", 0) {
                    paren += 1;
                } else if self.is_punct(")", 0) {
                    paren -= 1;
                }
                line = self.peek(0).loc.line;
                self.next();
            }
            if self.at_end() {
                return;
            }
            let mut depth = 0;
            loop {
                if self.is_punct("{", 0) {
                    depth += 1;
                } else if self.is_punct("}", 0) {
                    depth -= 1;
                }
                self.next();
                if self.at_end() || depth <= 0 {
                    break;
                }
            }
            if !self.is_ident("catch", 0) && !self.is_ident("finally", 0) {
                return;
            }
            self.next(); // and on to its `(e)` and braces
        }
    }

    /// Splits a string body on unescaped `{ ... }` holes: a plain literal with none, else an
    /// Interp whose parts alternate between literal runs and sub-parsed expressions.
    fn string_expr(&mut self, t: &Token) -> Box<Expr> {
        let raw = t.text.as_bytes();
        if let Some(bad) = lone_surrogate(&t.text) {
            let len = if t.text[bad..].starts_with("\\u{") { t.text[bad..].find('}').map_or(raw.len() - bad, |c| c + 1) } else { 6 };
            let piece = &t.text[bad..(bad + len).min(raw.len())];
            self.err(
                in_string(t, bad),
                format!("'{piece}' is half of a surrogate pair on its own, which is no character; write both halves, or the character as \\u{{1F600}}"),
            );
        }

        // inside a hole, a string is plain, as JavaScript's are; a template literal is not
        if self.plain_strings && t.quote != b'`' {
            let mut e = self.make(ExprKind::StringLit, t.loc);
            e.text = unescape(&t.text, true);
            return Box::new(e);
        }

        let mut parts: Vec<InterpPart> = Vec::new();
        let mut lit: Vec<u8> = Vec::new();
        let lit_text = |lit: &mut Vec<u8>| unescape(&String::from_utf8_lossy(&std::mem::take(lit)), true);
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'\\' && i + 1 < raw.len() {
                lit.push(raw[i]);
                lit.push(raw[i + 1]);
                i += 1;
                // the braces of a \u{1F600} escape belong to it
                if raw[i] == b'u' && i + 1 < raw.len() && raw[i + 1] == b'{'
                    && let Some(close) = raw[i + 2..].iter().position(|&c| c == b'}').map(|p| p + i + 2)
                        && close > i + 2
                        && close - (i + 2) <= 6
                        && raw[i + 2..close].iter().all(|c| c.is_ascii_hexdigit())
                    {
                        lit.extend_from_slice(&raw[i + 1..=close]);
                        i = close;
                    }
                i += 1;
                continue;
            }
            if raw[i] != b'{' {
                lit.push(raw[i]);
                i += 1;
                continue;
            }

            // The hole, up to the brace that closes it. A brace inside a string nested in
            // the hole is text; the nested string's quotes and backslashes, written escaped
            // for the outer string, are undone. Every character keeps its column.
            let own = if t.quote == b'\'' { b'\'' } else { b'"' };
            let other = if own == b'"' { b'\'' } else { b'"' };
            let mut inner: Vec<u8> = Vec::new();
            let mut cols: Vec<Loc> = Vec::new();
            let mut j = i + 1;
            let mut depth = 1;
            let mut quote = 0u8;
            let mut closed = false;
            // inside a nested string, whether its own backslash escapes the next character
            let mut esc = false;
            let take = |c: u8, at: usize, inner: &mut Vec<u8>, cols: &mut Vec<Loc>| {
                inner.push(c);
                cols.push(in_string(t, at));
            };
            while j < raw.len() {
                let c = raw[j];
                if c == b'\\' && j + 1 < raw.len() {
                    let n = raw[j + 1];
                    if n == own {
                        if quote != 0 && esc {
                            esc = false; // the nested string's escaped quote
                        } else if quote == 0 {
                            quote = own;
                        } else if quote == own {
                            quote = 0;
                        }
                        take(own, j, &mut inner, &mut cols);
                    } else if n == b'\\' {
                        if quote != 0 {
                            esc = !esc;
                        }
                        take(b'\\', j, &mut inner, &mut cols);
                    } else {
                        // a backslash of the nested string's and the character after it --
                        // or, after an escaped backslash, the quote that closes it
                        if quote != 0 && esc && n == quote {
                            quote = 0;
                        }
                        esc = false;
                        take(c, j, &mut inner, &mut cols);
                        take(n, j + 1, &mut inner, &mut cols);
                    }
                    j += 2;
                    continue;
                }
                if quote != 0 {
                    if esc {
                        esc = false;
                    } else if c == quote {
                        quote = 0;
                    }
                } else if c == other || c == b'`' {
                    quote = c;
                } else if c == b'{' {
                    depth += 1;
                } else if c == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        closed = true;
                        break;
                    }
                }
                take(c, j, &mut inner, &mut cols);
                j += 1;
            }
            if !closed {
                self.err(in_string(t, i), "unterminated '{' in an interpolated string");
                lit.push(b'{');
                i += 1;
                continue;
            }
            if !lit.is_empty() {
                parts.push(InterpPart { literal: lit_text(&mut lit), ..InterpPart::default() });
            }
            let inner = String::from_utf8_lossy(&inner).into_owned();
            let e = self.sub_expr(&inner, t.loc, &cols);
            parts.push(InterpPart { is_expr: true, expr: Some(e), ..InterpPart::default() });
            i = j + 1;
        }

        if parts.is_empty() {
            let mut e = self.make(ExprKind::StringLit, t.loc);
            e.text = lit_text(&mut lit);
            return Box::new(e);
        }
        if !lit.is_empty() {
            parts.push(InterpPart { literal: lit_text(&mut lit), ..InterpPart::default() });
        }
        let mut e = self.make(ExprKind::Interp, t.loc);
        e.parts = parts;
        Box::new(e)
    }

    /// Parses the contents of one `{ }` hole. `cols` gives, for each byte of `src`, where it
    /// is in the file, so every token it produces has the place it really has.
    fn sub_expr(&mut self, src: &str, at: Loc, cols: &[Loc]) -> Box<Expr> {
        // a hole is one line, so a token's column in `src` says which byte it starts at
        let loc_at = |col: i32| -> Loc {
            let k = if col > 0 { col as usize - 1 } else { 0 };
            if k < cols.len() {
                return Loc { line: cols[k].line, col: cols[k].col, file: at.file };
            }
            match cols.last() {
                None => Loc { line: at.line, col: at.col + 1, file: at.file },
                Some(l) => Loc { line: l.line, col: l.col + 1, file: at.file },
            }
        };
        // lexical errors come out of lex() with columns counted from the hole
        let mut sub = Diags::new(self.d.file());
        let mut toks = lex(src, &mut sub, LexOptions::default());
        for tk in &mut toks {
            tk.loc = loc_at(tk.loc.col);
            for l in &mut tk.src_locs {
                *l = loc_at(l.col);
            }
        }
        if !self.quiet {
            for dg in sub.items() {
                self.d.error(loc_at(dg.loc.col), dg.msg.clone());
            }
        }
        let (e, lambdas, trailing) = {
            let mut p = Parser::new(&toks, &mut *self.d, self.css_colors, self.max_nest);
            p.nest = self.nest; // a string in a hole in a string in a hole: still nesting
            p.quiet = self.quiet;
            p.plain_strings = true;
            let e = p.expr();
            let trailing = (!p.at_end()).then(|| p.t[p.i].loc);
            (e, std::mem::take(&mut p.lambdas), trailing)
        };
        self.lambdas.extend(lambdas); // an arrow in a hole is the component's too
        if let Some(l) = trailing {
            self.err(l, "trailing tokens in an interpolated expression");
        }
        e
    }

    // ---- animation and states ----

    /// `animate width, border.color { duration: 200ms; easing: ease-out }`: the names are
    /// only dotted paths here; what they mean is sema's business.
    fn animate_decl(&mut self) -> AnimateDecl {
        let mut a = AnimateDecl { loc: self.next().loc, ..AnimateDecl::default() }; // 'animate'
        loop {
            let mut t = AnimTarget { loc: self.peek(0).loc, ..AnimTarget::default() };
            t.path.push(self.expect_ident("a property to animate"));
            while self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
                self.next();
                t.path.push(self.next().text.clone());
            }
            a.targets.push(t);
            if !self.accept_punct(",") {
                break;
            }
        }
        if !self.is_punct("{", 0) {
            let l = self.peek(0).loc;
            self.err(l, "expected '{' after what to animate, as in animate width { duration: 200ms }");
            return a;
        }
        self.next();

        while !self.at_end() && !self.is_punct("}", 0) {
            if self.peek(0).kind != Tok::Ident {
                let l = self.peek(0).loc;
                self.err(l, "an animation takes `duration`, `easing`, `delay`, `iteration-count` and `direction`, as in { duration: 200ms; easing: ease-out }");
                self.recover();
                continue;
            }
            let key = self.next();
            let mut name = key.text.clone(); // Slint's names have dashes: iteration-count
            while self.is_punct("-", 0) && self.peek(1).kind == Tok::Ident {
                self.next();
                name = format!("{name}-{}", self.next().text);
            }
            if !self.accept_punct(":") {
                let l = self.peek(0).loc;
                self.err(l, format!("expected ':' after '{name}'"));
                self.recover();
                continue;
            }

            if name == "duration" || name == "delay" {
                let mut ms = 0.0;
                let p = self.peek(0);
                if p.kind == Tok::Number && (p.unit == Unit::Ms || p.unit == Unit::Sec) {
                    let n = self.next();
                    ms = if n.unit == Unit::Sec { n.num * 1000.0 } else { n.num };
                } else if p.kind == Tok::Number {
                    self.err(p.loc, "a duration needs a unit, ms or s, as in 200ms or 0.3s; a bare number could mean either");
                    self.next();
                } else {
                    self.err(p.loc, "a duration is written as a number with a unit, as in 200ms or 0.3s");
                    let _skipped = self.expr();
                }
                if name == "duration" {
                    a.has_duration = true;
                    a.ms = ms;
                } else {
                    a.delay = ms;
                }
            } else if name == "easing" {
                self.easing_value(&mut a);
            } else if name == "iteration-count" {
                let negative = self.accept_punct("-");
                let p = self.peek(0);
                if p.kind == Tok::Number && p.is_int && p.unit == Unit::None {
                    // range-checked before the cast
                    let nt = self.next();
                    if nt.num > 2147483647.0 {
                        self.err(nt.loc, format!("'iteration-count' {} is out of range; -1 runs for ever", nt.text));
                    }
                    let n = if nt.num > 2147483647.0 { 1 } else { nt.num as i32 };
                    a.iterations = if negative { -n } else { n };
                } else {
                    self.err(p.loc, "'iteration-count' is a whole number, or -1 for ever");
                    let _skipped = self.expr();
                }
            } else if name == "direction" {
                let at = self.peek(0).loc;
                let mut dir = self.expect_ident("a direction");
                while self.is_punct("-", 0) && self.peek(1).kind == Tok::Ident {
                    self.next();
                    dir = format!("{dir}-{}", self.next().text);
                }
                match dir.as_str() {
                    "normal" => a.direction = 0,
                    "reverse" => a.direction = 1,
                    "alternate" => a.direction = 2,
                    "alternate-reverse" => a.direction = 3,
                    "" => {}
                    _ => self.err(at, format!("'direction' is normal, reverse, alternate or alternate-reverse, not '{dir}'")),
                }
            } else {
                self.err(key.loc, format!("an animation takes `duration`, `easing`, `delay`, `iteration-count` and `direction`, not '{name}'"));
                let _skipped = self.expr();
            }
            self.accept_punct(";");
        }
        self.expect_punct("}");
        if !a.has_duration {
            self.err(a.loc, "an animation needs a duration, as in animate width { duration: 200ms }");
        }
        a
    }

    /// An `animate`'s easing: Slint's names (linear, ease, ease-in-out, ease-out-bounce...),
    /// `cubic-bezier(x1, y1, x2, y2)`, or `Easing.OutBack`.
    fn easing_value(&mut self, a: &mut AnimateDecl) {
        let at = self.peek(0).loc;
        let mut name = self.expect_ident("an easing curve");
        if name.is_empty() {
            return;
        }
        if name == "Easing" && self.accept_punct(".") {
            let q = self.expect_ident("an easing curve's name, as in Easing.OutBack");
            if easing_name_known(&q) && q != "Bezier" {
                a.easing = q;
            } else if !q.is_empty() {
                self.err(at, format!("'Easing.{q}' is not an easing curve; for a bezier write cubic-bezier(x1, y1, x2, y2)"));
            }
            return;
        }
        while self.is_punct("-", 0) && self.peek(1).kind == Tok::Ident {
            self.next();
            name = format!("{name}-{}", self.next().text);
        }
        if name == "cubic-bezier" {
            self.expect_punct("(");
            let mut nums = Vec::new();
            while !self.at_end() && !self.is_punct(")", 0) {
                let negative = self.accept_punct("-");
                if self.peek(0).kind != Tok::Number || self.peek(0).unit != Unit::None {
                    let l = self.peek(0).loc;
                    self.err(l, "cubic-bezier takes four numbers, as in cubic-bezier(0.4, 0, 0.2, 1)");
                    break;
                }
                let n = self.next().num;
                nums.push(if negative { -n } else { n });
                if !self.accept_punct(",") {
                    break;
                }
            }
            self.expect_punct(")");
            if nums.len() != 4 {
                self.err(at, "cubic-bezier takes four numbers: x1, y1, x2, y2");
            } else if !(0.0..=1.0).contains(&nums[0]) || !(0.0..=1.0).contains(&nums[2]) {
                self.err(at, "a cubic-bezier's x values, its first and third numbers, are between 0 and 1");
            }
            a.easing = "CubicBezier".into();
            a.points = nums;
            return;
        }
        for (slint, dil) in [("linear", "Linear"), ("ease", "Ease"), ("ease-in", "EaseIn"), ("ease-out", "EaseOut"), ("ease-in-out", "EaseInOut")] {
            if name == slint {
                a.easing = dil.into();
                return;
            }
        }
        // ease-in-quad, ease-out-bounce, ease-in-out-elastic, ...
        const FAMILIES: [&str; 10] = ["quad", "cubic", "quart", "quint", "expo", "sine", "back", "elastic", "bounce", "circ"];
        for (prefix, dil) in [("ease-in-out-", "InOut"), ("ease-in-", "In"), ("ease-out-", "Out")] {
            let Some(fam) = name.strip_prefix(prefix) else { continue };
            if FAMILIES.contains(&fam) {
                let mut cap = fam.to_string();
                cap[..1].make_ascii_uppercase();
                a.easing = format!("{dil}{cap}");
                return;
            }
            break;
        }
        self.err(
            at,
            format!(
                "unknown easing '{name}'; DIL has linear, ease, ease-in, ease-out, ease-in-out, ease-in-quad to ease-in-out-circ for quad, cubic, quart, quint, expo, sine, back, elastic, bounce and circ, cubic-bezier(x1, y1, x2, y2), and Easing.OutBack and the rest"
            ),
        );
    }

    /// `states [ open when root.expanded : { band.width: 240; in { ... } } ... ]`
    fn states_block(&mut self, el: ElemId) {
        if self.f.elem(el).has_states {
            let l = self.peek(0).loc;
            self.err(l, "one `states [ ]` per component; put every state in it");
        }
        let states_loc = self.next().loc; // 'states'
        {
            let e = self.f.elem_mut(el);
            e.has_states = true;
            e.states_loc = states_loc;
        }
        self.next(); // '['

        while !self.at_end() && !self.is_punct("]", 0) {
            let mut st = StateDecl { loc: self.peek(0).loc, ..StateDecl::default() };
            if self.peek(0).kind != Tok::Ident {
                let l = self.peek(0).loc;
                self.err(l, "expected a state, as in open when root.expanded : { band.width: 240 }");
                // a '}' here is almost always the states' missing ']': given back to the body
                if self.is_punct("}", 0) {
                    break;
                }
                self.recover();
                continue;
            }
            st.name = self.next().text.clone();
            if self.is_ident("extends", 0) {
                st.extends_loc = self.next().loc;
                st.extends = self.expect_ident("the state this one extends");
            }
            if self.is_ident("when", 0) {
                self.next();
                st.when = Some(self.expr());
                st.has_when = true;
            }
            self.expect_punct(":");
            self.expect_punct("{");

            while !self.at_end() && !self.is_punct("}", 0) {
                // `in { animate ... }` and `out { animate ... }`
                if (self.is_ident("in", 0) || self.is_ident("out", 0)) && self.is_punct("{", 1) {
                    let entering = self.next().text == "in";
                    self.next(); // '{'
                    while !self.at_end() && !self.is_punct("}", 0) {
                        if !self.is_ident("animate", 0) || self.peek(1).kind != Tok::Ident {
                            let l = self.peek(0).loc;
                            self.err(
                                l,
                                format!("a transition holds animations, as in {} {{ animate band.width {{ duration: 200ms }} }}", if entering { "in" } else { "out" }),
                            );
                            self.recover();
                            continue;
                        }
                        let a = self.animate_decl();
                        if entering {
                            st.r#in.push(a);
                        } else {
                            st.out.push(a);
                        }
                        self.accept_punct(";");
                    }
                    self.expect_punct("}");
                    continue;
                }
                if self.peek(0).kind != Tok::Ident {
                    let l = self.peek(0).loc;
                    self.err(l, "expected a property this state changes, as in band.color: \"#7a5af0\"");
                    self.recover();
                    continue;
                }
                let mut ch = StateChange::new(self.peek(0).loc);
                ch.path.push(self.next().text.clone());
                while self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
                    self.next();
                    ch.path.push(self.next().text.clone());
                }
                if !self.accept_punct(":") {
                    let l = self.peek(0).loc;
                    self.err(l, "expected ':' after the property, as in band.width: 240");
                    self.recover();
                    continue;
                }
                ch.value = Some(self.expr());
                self.accept_punct(";");
                st.changes.push(ch);
            }
            self.expect_punct("}");
            self.accept_punct(",");
            self.accept_punct(";");
            self.f.elem_mut(el).states.push(st);
        }
        self.expect_punct("]");
    }

    // ---- members ----

    fn property_decl(&mut self) -> PropDecl {
        let mut p = PropDecl::new();
        p.loc = self.peek(0).loc;
        while self.is_ident("readonly", 0) || self.is_ident("required", 0) || self.is_ident("default", 0) || self.is_ident("persist", 0) {
            let m = self.next().text.as_str();
            match m {
                "readonly" => p.readonly = true,
                "required" => p.required = true,
                "persist" => {
                    p.persist = true;
                    // `persist(key: expr)`: what tells a repeated block's copies apart
                    if self.accept_punct("(") {
                        if !self.is_ident("key", 0) {
                            let l = self.peek(0).loc;
                            self.err(l, "persist(...) takes key: the value that tells the copies apart, as in persist(key: model.id)");
                        } else {
                            self.next();
                        }
                        self.expect_punct(":");
                        p.persist_by = Some(self.expr());
                        self.expect_punct(")");
                    }
                }
                _ => p.is_default = true,
            }
        }
        let line = self.next().loc.line; // 'property'

        // a declaration's pieces are on its own line
        if self.peek(0).kind != Tok::Ident || self.peek(0).loc.line != line {
            self.err(p.loc, "expected a type and a name after 'property', as in property int count: 0");
            return p;
        }

        // `property alias name: target.prop`
        if self.is_ident("alias", 0) && self.peek(1).kind == Tok::Ident && self.peek(1).loc.line == line {
            self.next();
            p.is_alias = true;
            p.name = self.expect_ident("an alias name");
            // `property alias icon.source: b.icon.source`
            if self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
                self.next();
                p.dotted = format!("{}.{}", p.name, self.next().text);
                p.name = p.dotted.replace('.', "_");
            }
            self.expect_punct(":");
            if self.peek(0).kind != Tok::Ident || self.peek(0).loc.line != line || !self.is_punct(".", 1) || self.peek(2).kind != Tok::Ident {
                let n = if p.name.is_empty() { "a".to_string() } else { p.name.clone() };
                self.err(p.loc, format!("an alias names an element and its property, as in property alias {n}: box.width"));
                if self.peek(0).kind == Tok::Ident && self.peek(0).loc.line == line {
                    self.next();
                }
                self.accept_punct(";");
                return p;
            }
            p.alias_obj = self.next().text.clone();
            self.next(); // '.'
            p.alias_prop = self.next().text.clone();
            // `property alias iconSource: b.icon.source`
            if self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
                self.next();
                p.alias_prop = format!("{}.{}", p.alias_prop, self.next().text);
            }
            self.accept_punct(";");
            return p;
        }

        p.ty = self.parse_type("a type: int, real, bool, string, color, list<T>, or an enum's or a struct's name", false);

        if self.peek(0).kind != Tok::Ident || self.peek(0).loc.line != line {
            let tn = if p.ty.kind == TypeKind::Unknown { "int".to_string() } else { type_name(&p.ty) };
            self.err(p.loc, format!("expected a name after the property's type, as in property {tn} count: 0"));
            return p;
        }
        p.name = self.next().text.clone();

        // `property string icon.source`, a property of a group
        if self.is_punct(".", 0) && self.peek(1).kind == Tok::Ident {
            self.next();
            p.dotted = format!("{}.{}", p.name, self.next().text);
            p.name = p.dotted.replace('.', "_");
        }

        if self.accept_punct(":") {
            p.init = Some(self.expr());
        }

        // `property int page <=> bar.currentIndex`
        if self.is_punct("<=>", 0) {
            let at = self.peek(0).loc;
            self.next();
            if p.init.is_some() {
                self.err(
                    at,
                    format!("a two-way property starts as what it is linked to is, so it takes no value of its own: write `property T {} <=> ...` alone", p.name),
                );
            }
            p.twoway = Some(self.expr());
        }

        if self.is_ident("bind", 0) {
            self.next();
            if self.peek(0).kind == Tok::String {
                p.bind_native = unescape(&self.next().text, false);
            } else {
                let l = self.peek(0).loc;
                self.err(l, "expected a quoted C++ lvalue after 'bind', as in bind \"app::state.counter\"");
            }
        }
        // `read`, `read getTotal`, `read "crate::jobs::state().total"`, and `write` the same
        // way: a global's property that the app's Rust holds (native_prop). On the
        // declaration's own line. (A native object's are read by its own declaration.)
        let line = p.loc.line;
        while self.in_global && (self.is_ident("read", 0) || self.is_ident("write", 0)) && self.peek(0).loc.line == line {
            let at = self.peek(0).loc;
            let rd = self.next().text == "read";
            if if rd { p.has_read } else { p.has_write } {
                self.err(at, format!("'{}' is written twice", if rd { "read" } else { "write" }));
            }
            let same = self.peek(0).loc.line == line;
            let mut word = String::new();
            let mut whole = false;
            if same && self.peek(0).kind == Tok::String {
                word = unescape(&self.next().text, false);
                whole = true;
            } else if same && self.peek(0).kind == Tok::Ident && !self.is_ident("read", 0) && !self.is_ident("write", 0) {
                word = self.next().text.clone();
            }
            if rd {
                (p.has_read, p.read_loc, p.read_word, p.read_whole) = (true, at, word, whole);
            } else {
                (p.has_write, p.write_word, p.write_whole) = (true, word, whole);
            }
        }
        self.accept_punct(";");
        p
    }

    fn callback_decl(&mut self) -> CallbackDecl {
        let mut c = CallbackDecl { loc: self.peek(0).loc, ..CallbackDecl::default() };
        self.next(); // 'callback'
        // a declaration's pieces are on its own line
        if self.peek(0).kind != Tok::Ident || self.peek(0).loc.line != c.loc.line {
            self.err(c.loc, "expected the signal's name after 'signal', as in signal picked(index: int)");
            return c;
        }
        c.name = self.next().text.clone();
        // `signal changed`, with no parameters, needs no parentheses
        if !self.is_punct("(", 0) || self.peek(0).loc.line != c.loc.line {
            self.signal_native(&c);
            self.accept_punct(";");
            return c;
        }
        self.expect_punct("(");
        while !self.at_end() && !self.is_punct(")", 0) {
            let mut pm = Param::default();
            // `int x`, or `x: int`
            if self.peek(0).kind == Tok::Ident && self.is_punct(":", 1) {
                pm.name = self.next().text.clone();
                self.next(); // ':'
                pm.ty = self.parse_type("a parameter type", false);
            } else {
                pm.ty = self.parse_type("a parameter type", false);
                if self.peek(0).kind == Tok::Ident {
                    pm.name = self.next().text.clone();
                }
            }
            c.params.push(pm);
            if !self.accept_punct(",") {
                break;
            }
        }
        self.expect_punct(")");
        self.signal_native(&c);
        self.accept_punct(";");
        c
    }

    /// DIL's `signal finished(ok: bool) native` connects a global's signal to the app's own
    /// `dil::Signal`, a static the C++ emits. Rust has no such static to connect to: the
    /// app emits the global's signal itself, with one call. Said here, where it is written.
    fn signal_native(&mut self, c: &CallbackDecl) {
        if !self.in_global || !self.is_ident("native", 0) || self.peek(0).loc.line != c.loc.line {
            return;
        }
        let at = self.next().loc;
        if self.peek(0).kind == Tok::String && self.peek(0).loc.line == c.loc.line {
            self.next();
        }
        self.err(
            at,
            format!(
                "a global's signal takes no 'native' here: the app's Rust emits it with one call, {}(cx, ...) on the global (from another thread, in a posted closure)",
                crate::emit::snake_plain(&c.name)
            ),
        );
    }

    /// `bodyless`: in a `global X controller`, a function may end after its signature (and
    /// reads list): its body is the controller's method. `global`: a global's function
    /// (`Some`), and what the global's `native "crate::jobs"` named, if it has one: such
    /// a function with no body calls the app's Rust function it names (bind_native).
    fn func_decl(&mut self, bodyless: bool, global: Option<Option<&str>>) -> FuncDecl {
        let mut f = FuncDecl::new();
        f.loc = self.peek(0).loc;
        self.next(); // 'function'
        f.name = self.expect_ident("a function name");

        self.expect_punct("(");
        while !self.at_end() && !self.is_punct(")", 0) {
            let mut pm = Param { name: self.expect_ident("a parameter name"), ..Param::default() };
            // `a: int`, or bare `a`: sema then takes the type from the first call
            if self.accept_punct(":") {
                pm.ty = self.parse_type("a parameter type", false);
            } else {
                pm.inferred = true;
            }
            // `= literal`: the value a call that leaves it out passes
            if self.accept_punct("=") {
                let at = self.peek(0).loc;
                let d = self.expr();
                let mut lit: &Expr = &d;
                if lit.kind == ExprKind::Unary && lit.op == "-" && !lit.a.is_empty() {
                    lit = &lit.a[0];
                }
                // an enum's value (`Mood.Calm`) and an empty struct (`Filter {}`) too
                let enum_value = lit.kind == ExprKind::Member && lit.a.len() == 1 && lit.a[0].kind == ExprKind::Ident;
                let empty_struct = lit.kind == ExprKind::StructLit && lit.a.is_empty();
                if !matches!(lit.kind, ExprKind::Number | ExprKind::StringLit | ExprKind::BoolLit) && !enum_value && !empty_struct {
                    self.err(
                        at,
                        "a parameter's default is a literal -- a number, a string, a bool, a colour, an enum's value or an empty struct -- so it means the same at every call",
                    );
                }
                pm.def = Some(std::rc::Rc::new(*d));
            } else if f.params.last().is_some_and(|q| q.def.is_some()) {
                let l = self.peek(0).loc;
                self.err(l, format!("'{}' comes after a parameter with a default, so it needs one too", pm.name));
            }
            f.params.push(pm);
            if !self.accept_punct(",") {
                break;
            }
        }
        self.expect_punct(")");

        // without `-> type` a function returns what its body returns
        if self.accept_punct("->") {
            f.ret_declared = true;
            f.ret = self.parse_type("a return type", false);
        }

        // `property function f(): null`: no body until an instance gives one
        if self.is_punct(":", 0) && self.is_ident("null", 1) {
            self.next();
            self.next();
            self.accept_punct(";");
            f.nullable = true;
            return f;
        }

        // reads(title, list.offset): what a native body reads besides its parameters;
        // reads(key id) notify paramChanged: a global's function only
        if self.is_ident("reads", 0) && self.is_punct("(", 1) && self.is_ident("key", 2) {
            self.next(); // 'reads'
            self.next(); // '('
            self.next(); // 'key'
            f.key_reads = true;
            f.key_param_name = self.expect_ident("the parameter reads(key ...) names");
            self.expect_punct(")");
            if self.is_ident("notify", 0) {
                self.next();
                f.notify_name = self.expect_ident("the signal notify names");
            } else {
                let l = self.peek(0).loc;
                self.err(l, "expected 'notify <signal>' after reads(key ...)");
            }
        } else if self.is_ident("reads", 0) && self.is_punct("(", 1) {
            self.next();
            self.next();
            f.has_reads = true;
            while !self.at_end() && !self.is_punct(")", 0) {
                f.reads.push(*self.postfix());
                if !self.accept_punct(",") {
                    break;
                }
            }
            self.expect_punct(")");
        }

        if self.is_ident("native", 0) && self.peek(1).kind == Tok::Raw {
            self.next();
            let raw = self.next();
            f.is_native = true;
            f.native = raw.text.clone();
            f.native_line = raw.loc.line;
            return f;
        }

        // `function resume(id: int) native "crate::jobs::resume_cut"`: its Rust is that
        // function, called with the context and its parameters
        if self.is_ident("native", 0) && self.peek(1).kind == Tok::String {
            self.next();
            let to = self.next();
            let (text, at) = (to.text.clone(), to.loc);
            self.accept_punct(";");
            if global.is_some() {
                self.bind_native(&mut f, &text, at, true);
            } else {
                // (a component's native body is a method of its view, with `self` for the
                // context: one call of a free function says too little there)
                self.err(at, "native \"...\" names the Rust function a global's function calls; a component's function takes a native { } body");
                f.is_native = true;
                f.native_line = at.line;
            }
            return f;
        }

        // in a `global X native "crate::jobs"`, a function with no body: the app's
        // function of its name there
        if let Some(Some(to)) = global
            && !self.is_punct("{", 0)
        {
            self.accept_punct(";");
            let at = f.loc;
            self.bind_native(&mut f, to, at, false);
            return f;
        }

        // a controller global's function with no body: the controller's
        if bodyless && !self.is_punct("{", 0) {
            self.accept_punct(";");
            f.is_native = true;
            f.dispatched = true;
            f.native_line = f.loc.line;
            return f;
        }

        // `function f(a: int): int { }`, as TypeScript writes a result: said, and read as
        // the `-> int` it stands for.
        if self.is_punct(":", 0) && self.peek(1).kind == Tok::Ident {
            let l = self.peek(0).loc;
            let ty = self.peek(1).text.clone();
            self.err(l, format!("a function's result is written with ->, as in function {}(...) -> {ty} {{ ... }}", f.name));
            self.next();
            f.ret = self.parse_type("a return type", false);
            f.ret_declared = true;
        }
        // No body where one is owed: said as that, once. "expected '{'" went on to read
        // the next declaration as the body, and to two more errors (dilc review 2027-01-01).
        if !self.is_punct("{", 0) {
            let l = self.peek(0).loc;
            if global.is_some() {
                self.err(l, format!("function '{}' has no body: a global's function with none belongs to a global that is 'controller' or 'native \"...\"'; here write native {{ ... }} after it", f.name));
                f.is_native = true; // what it was meant to be: sema says nothing more of it
            } else {
                self.err(l, format!("function '{}' has no body: write {{ ... }} after it", f.name));
            }
            self.accept_punct(";");
            return f;
        }
        self.expect_punct("{");
        self.block_items(&mut f.body.stmts);
        self.expect_punct("}");

        // `{ on ? a : b }`: a body that is one expression is shorthand for returning it
        if f.ret != Type::of(TypeKind::Void) && f.body.stmts.len() == 1 && f.body.stmts[0].kind == StmtKind::Expr && f.body.stmts[0].value.is_some() {
            f.body.stmts[0].kind = StmtKind::Return;
        }
        f
    }

    /// `rows test_add { row "zero" { a: 0; want: 1 } row "neg" { a: -2; want: -1 } }`
    fn rows_decl(&mut self) -> RowsDecl {
        let mut r = RowsDecl { loc: self.peek(0).loc, ..RowsDecl::default() };
        self.next(); // 'rows'
        r.func = self.expect_ident("the test function these rows belong to");
        self.expect_punct("{");
        while !self.at_end() && !self.is_punct("}", 0) {
            if !self.is_ident("row", 0) || self.peek(1).kind != Tok::String || !self.is_punct("{", 2) {
                let l = self.peek(0).loc;
                self.err(l, "expected 'row \"tag\" { ... }' inside a rows block");
                self.recover();
                continue;
            }
            let mut row = RowEntry { loc: self.peek(0).loc, ..RowEntry::default() };
            self.next(); // 'row'
            row.tag = unescape(&self.next().text, false); // the tag, as the string says it
            self.next(); // '{'
            while !self.at_end() && !self.is_punct("}", 0) {
                if self.peek(0).kind != Tok::Ident || !self.is_punct(":", 1) {
                    let l = self.peek(0).loc;
                    self.err(l, "expected a field, as in a: 0");
                    self.recover();
                    continue;
                }
                let mut f = RowField { loc: self.peek(0).loc, ..RowField::default() };
                f.name = self.next().text.clone();
                self.next(); // ':'
                f.value = Some(self.expr());
                self.accept_punct(";");
                self.accept_punct(",");
                row.fields.push(f);
            }
            self.expect_punct("}");
            self.accept_punct(",");
            r.rows.push(row);
        }
        self.expect_punct("}");
        r
    }

    fn handler(&mut self) -> Handler {
        let loc = self.peek(0).loc;
        let mut h = Handler::new(loc, &self.next().text.clone());
        self.next(); // ':'
        self.handler_body(&mut h);
        h
    }

    /// Whether `( names ) =>` (or `name =>`) starts `k` tokens ahead.
    fn arrow_at(&self, k: usize) -> bool {
        if self.peek(k).kind == Tok::Ident && self.is_punct("=>", k + 1) {
            return true; // `value => ...`
        }
        if !self.is_punct("(", k) {
            return false;
        }
        let mut j = k + 1;
        if self.is_punct(")", j) {
            return self.is_punct("=>", j + 1);
        }
        while self.peek(j).kind == Tok::Ident && (self.is_punct(",", j + 1) || self.is_punct(")", j + 1)) {
            if self.is_punct(")", j + 1) {
                return self.is_punct("=>", j + 2);
            }
            j += 2;
        }
        false
    }

    /// A handler written as a function naming the signal's parameters:
    /// `(link) => { ... }`, `(x, y) => expr`, `function(link) { ... }`.
    fn arrow_params(&mut self, h: &mut Handler) -> bool {
        if self.is_ident("function", 0) && self.is_punct("(", 1) {
            self.next(); // 'function'
            self.next(); // '('
            h.has_param_list = true;
            while !self.at_end() && !self.is_punct(")", 0) {
                let n = self.expect_ident("a parameter name");
                h.param_names.push(n);
                if self.accept_punct(":") {
                    let _ = self.parse_type("a parameter type", false);
                }
                if !self.accept_punct(",") {
                    break;
                }
            }
            self.expect_punct(")");
            return true;
        }
        // `value => ...`: one parameter, unparenthesised
        if self.peek(0).kind == Tok::Ident && self.is_punct("=>", 1) {
            h.has_param_list = true;
            h.param_names.push(self.next().text.clone());
            self.next(); // '=>'
            return true;
        }
        if !self.is_punct("(", 0) {
            return false;
        }
        // `(` names `)` `=>`, and nothing else
        let mut k = 1;
        while self.peek(k).kind == Tok::Ident && (self.is_punct(",", k + 1) || self.is_punct(")", k + 1)) {
            if self.is_punct(")", k + 1) {
                k += 2;
                break;
            }
            k += 2;
        }
        if k == 1 {
            if !(self.is_punct(")", 1) && self.is_punct("=>", 2)) {
                return false;
            }
            k = 2;
        }
        if !self.is_punct("=>", k) {
            return false;
        }
        self.next(); // '('
        h.has_param_list = true;
        while !self.at_end() && !self.is_punct(")", 0) {
            let n = self.expect_ident("a parameter name");
            h.param_names.push(n);
            if !self.accept_punct(",") {
                break;
            }
        }
        self.expect_punct(")");
        self.expect_punct("=>");
        true
    }

    /// A function written as a value -- `(a, b) => a + b`, `x => { ... }`,
    /// `function(a) { ... }` -- at the cursor: its parameters into `params`, and its body.
    /// An arrow's body that is one expression returns it.
    fn arrow_value(&mut self, params: &mut Vec<Param>, ret: Option<&mut Type>, ret_declared: Option<&mut bool>) -> Block {
        // `function(who: string) { }` may type its parameters; an arrow's are typed by the
        // first call
        if self.is_ident("function", 0) && self.is_punct("(", 1) {
            self.next(); // 'function'
            self.next(); // '('
            while !self.at_end() && !self.is_punct(")", 0) {
                let mut pm = Param { name: self.expect_ident("a parameter name"), ..Param::default() };
                if self.accept_punct(":") {
                    pm.ty = self.parse_type("a parameter type", false);
                } else {
                    pm.inferred = true;
                }
                params.push(pm);
                if !self.accept_punct(",") {
                    break;
                }
            }
            self.expect_punct(")");
            if self.accept_punct("->")
                && let Some(ret) = ret
            {
                *ret = self.parse_type("a return type", false);
                if let Some(rd) = ret_declared {
                    *rd = true;
                }
            }
        } else {
            let mut h = Handler::default();
            self.arrow_params(&mut h);
            for n in h.param_names {
                params.push(Param { name: n, inferred: true, ..Param::default() });
            }
        }
        let mut body = Block::new();
        if self.accept_punct("{") {
            self.block_items(&mut body);
            self.expect_punct("}");
            return body;
        }
        let mut back = Stmt::new(StmtKind::Return, self.peek(0).loc);
        back.name = "=>".into(); // an arrow's: a call returning nothing returns nothing
        back.value = Some(self.expr());
        body.push(back);
        body
    }

    /// An arrow or `function(...) { }` where a value goes: a function of the component,
    /// named here, and the value is its name.
    fn arrow_expr(&mut self) -> Box<Expr> {
        let at = self.peek(0).loc;
        let tok = self.i;
        let mut f = FuncDecl::new();
        f.loc = at;
        let mut ret = f.ret.clone();
        let mut ret_declared = false;
        f.body.stmts = self.arrow_value(&mut f.params, Some(&mut ret), Some(&mut ret_declared));
        f.ret = ret;
        f.ret_declared = ret_declared;
        // a Component's template is parsed again for every copy: one function for the arrow
        let known = self.lambda_names.get(&tok).cloned();
        // a quiet probe may be thrown away: what it reads becomes no function
        if known.is_none() && self.quiet {
            let mut e = self.make(ExprKind::Ident, at);
            e.text = "dil_arrow".into();
            return Box::new(e);
        }
        let name = match known {
            Some(n) => n,
            None => {
                f.name = format!("dil_arrow{}_{}_{}", at.file, at.line, at.col);
                let n = f.name.clone();
                self.lambda_names.insert(tok, n.clone());
                self.lambdas.push(f);
                n
            }
        };
        let mut e = self.make(ExprKind::Ident, at);
        e.text = name;
        Box::new(e)
    }

    fn handler_body(&mut self, h: &mut Handler) {
        self.arrow_params(h);

        // `function onAsked(pane, text) when (pane == win.pane) { ... }`, and
        // `onAsked: when (pane == win.pane) { ... }`: the handler runs only when the test
        // holds -- how one of many listeners of a global's signal takes the events meant
        // for it. It is the body inside an `if`, no more. Only `when (...)` followed by a
        // `{` is one: a statement that calls a function named `when` stays a statement.
        let mut guard: Option<Box<Expr>> = None;
        let guard_at = self.peek(0).loc;
        if self.is_ident("when", 0) && self.is_punct("(", 1) {
            let back = self.i;
            self.next(); // 'when'
            self.next(); // '('
            let test = self.expr();
            if self.is_punct(")", 0) && (self.is_punct("{", 1) || (self.is_ident("native", 1) && self.peek(2).kind == Tok::Raw)) {
                self.next(); // ')'
                guard = Some(test);
            } else {
                self.i = back;
            }
        }

        if self.is_ident("native", 0) && self.peek(1).kind == Tok::Raw {
            if guard.is_some() {
                self.err(guard_at, "a native handler makes its test in its own Rust: 'when (...)' goes with a handler written in DIL");
            }
            self.next();
            let raw = self.next();
            h.is_native = true;
            h.native = raw.text.clone();
            h.native_line = raw.loc.line;
            return;
        }
        if self.accept_punct("{") {
            self.block_items(&mut h.body.stmts);
            self.expect_punct("}");
        } else {
            let s = self.stmt(None);
            h.body.stmts.push(s);
            self.accept_punct(";");
        }

        if let Some(test) = guard {
            let mut s = Stmt::new(StmtKind::If, guard_at);
            s.value = Some(test);
            s.body = std::mem::take(&mut h.body.stmts);
            h.body.stmts.push(s);
        }
    }

    // ---- statements ----

    /// One statement into `out` -- or several, for `let a = 1, b = 2`.
    fn stmt_into(&mut self, out: &mut Block) {
        let mut extra = Block::new();
        let s = self.stmt(Some(&mut extra));
        out.push(s);
        out.append(&mut extra);
    }

    /// Statements up to, not including, the closing '}'.
    fn block_items(&mut self, out: &mut Block) {
        while !self.at_end() && !self.is_punct("}", 0) {
            let before = self.i;
            self.stmt_into(out);
            self.accept_punct(";");
            if self.i == before {
                self.next(); // nothing was consumed: skip it rather than spin
            }
        }
    }

    /// The `{ ... }` a keyword requires after it.
    fn braced(&mut self, out: &mut Block, after: &str) {
        if !self.is_punct("{", 0) {
            let l = self.peek(0).loc;
            self.err(l, format!("expected '{{' after {after}"));
            return;
        }
        self.next();
        self.block_items(out);
        self.expect_punct("}");
    }

    fn has_call(e: &Expr) -> bool {
        e.kind == ExprKind::Call
            || e.object.as_deref().is_some_and(Self::has_call)
            || e.a.iter().any(Self::has_call)
            || e.parts.iter().any(|p| p.expr.as_deref().is_some_and(Self::has_call))
    }

    /// `xs[f()] += 1`: each index with a call in it is evaluated once, first, into a `let`
    /// of its own, outermost object first; the target then names the `let`.
    fn hoist_indexes(&mut self, target: &mut Expr, lets: &mut Block) {
        let mut e = target;
        loop {
            if e.kind == ExprKind::Index && e.a.len() == 2 {
                if Self::has_call(&e.a[1]) {
                    self.indexes += 1;
                    let mut let_ = Stmt::new(StmtKind::Let, e.a[1].loc);
                    let_.name = format!("dil_ix{}", self.indexes);
                    let mut id = self.make(ExprKind::Ident, e.a[1].loc);
                    id.text = let_.name.clone();
                    let_.value = Some(Box::new(std::mem::replace(&mut e.a[1], id)));
                    lets.insert(0, let_);
                }
                e = &mut e.a[0];
            } else if e.kind == ExprKind::Member && !e.a.is_empty() {
                e = &mut e.a[0];
            } else {
                break;
            }
        }
    }

    /// `s` after the lets hoist_indexes() made for it, in a block of their own.
    fn after_lets(lets: Block, s: Stmt) -> Stmt {
        if lets.is_empty() {
            return s;
        }
        let mut blk = Stmt::new(StmtKind::Block, s.loc);
        blk.body = lets;
        blk.body.push(s);
        blk
    }

    /// `t++` or `t--` as the assignment `t = t + 1`.
    fn incr_stmt(&self, s: &mut Stmt, t: Box<Expr>, op: char) {
        s.kind = StmtKind::Assign;
        s.op = "=".into();
        let mut b = self.make(ExprKind::Binary, s.loc);
        b.op = op.to_string();
        b.a.push(clone_expr(&t));
        let mut one = self.make(ExprKind::Number, s.loc);
        one.num = 1.0;
        one.is_int = true;
        b.a.push(one);
        s.target = Some(t);
        s.value = Some(Box::new(b));
    }

    /// What `continue` does in a three-part for: the step, then on.
    fn continue_steps(b: &mut Block, step: &Stmt) {
        for s in b.iter_mut() {
            if s.kind == StmtKind::Continue {
                // the whole step: one whose index calls a function is a block of lets
                let mut blk = Stmt::new(StmtKind::Block, s.loc);
                blk.body.push(clone_stmt(step));
                blk.body.push(std::mem::take(s));
                *s = blk;
                continue;
            }
            if matches!(s.kind, StmtKind::For | StmtKind::While | StmtKind::DoWhile) {
                continue; // its continue is its own
            }
            Self::continue_steps(&mut s.body, step);
            Self::continue_steps(&mut s.else_body, step);
        }
    }

    fn c_for(&mut self) -> Stmt {
        let at = self.next().loc; // for
        self.next(); // (
        let mut outer = Stmt::new(StmtKind::Block, at);
        if !self.is_punct(";", 0) {
            self.stmt_into(&mut outer.body); // `var i = 0, n = xs.length` declares two
        }
        self.expect_punct(";");
        let cond = if !self.is_punct(";", 0) {
            self.expr()
        } else {
            let mut c = self.make(ExprKind::BoolLit, at);
            c.bval = true;
            Box::new(c)
        };
        self.expect_punct(";");
        let step = if !self.is_punct(")", 0) { Some(self.stmt(None)) } else { None };
        self.expect_punct(")");

        let mut lp = Stmt::new(StmtKind::While, at);
        lp.value = Some(cond);
        if self.is_punct("{", 0) {
            self.next();
            self.block_items(&mut lp.body);
            self.expect_punct("}");
        } else {
            let s = self.stmt(None);
            lp.body.push(s);
            self.accept_punct(";");
        }
        if let Some(step) = step {
            Self::continue_steps(&mut lp.body, &step);
            // not after a body that always leaves: there it could never run
            if !Self::ends_leaving(&lp.body) {
                lp.body.push(step);
            }
        }
        outer.body.push(lp);
        outer
    }

    fn prev_is_punct(&self, p: &str) -> bool {
        self.i > 0 && self.t[self.i - 1].kind == Tok::Punct && self.t[self.i - 1].text == p
    }

    /// A block, or -- JavaScript's way, after a parenthesized condition or an `else` -- one
    /// statement on its own.
    fn body_or_one(&mut self, out: &mut Block, after: &str, one_allowed: bool) {
        if self.is_punct("{", 0) || !one_allowed {
            self.braced(out, after);
            return;
        }
        let s = self.stmt(None);
        out.push(s);
        if self.is_punct(";", 0) && self.is_ident("else", 1) {
            return; // the if's own `else` takes the ';'
        }
        self.accept_punct(";");
    }

    /// switch (v) { case a: ... }, lowered to a `let` and a chain of ifs.
    fn switch_stmt(&mut self) -> Stmt {
        struct Group {
            loc: Loc,
            /// none: default
            labels: Vec<Expr>,
            is_default: bool,
            body: Block,
        }
        let at = self.next().loc; // switch
        let v = self.header_expr();
        let mut groups: Vec<Group> = Vec::new();
        if !self.accept_punct("{") {
            let l = self.peek(0).loc;
            self.err(l, "expected '{' after a switch value");
            return Stmt::new(StmtKind::Expr, Loc::default());
        }
        while !self.at_end() && !self.is_punct("}", 0) {
            if self.is_ident("case", 0) || self.is_ident("default", 0) {
                if groups.len() as i32 > CHAIN_LIMIT {
                    self.give_up(&format!("a switch has more than {CHAIN_LIMIT} cases"));
                    break;
                }
                // labels with nothing between them share a group
                if groups.last().is_none_or(|g| !g.body.is_empty()) {
                    groups.push(Group { loc: self.peek(0).loc, labels: Vec::new(), is_default: false, body: Block::new() });
                }
                if self.next().text == "case" {
                    let l = self.expr();
                    groups.last_mut().expect("pushed").labels.push(*l);
                } else {
                    groups.last_mut().expect("pushed").is_default = true;
                }
                self.expect_punct(":");
                continue;
            }
            if groups.is_empty() {
                let l = self.peek(0).loc;
                self.err(l, "expected 'case' or 'default' in a switch");
                self.next();
                continue;
            }
            let before = self.i;
            let mut body = std::mem::take(&mut groups.last_mut().expect("not empty").body);
            self.stmt_into(&mut body);
            groups.last_mut().expect("not empty").body = body;
            self.accept_punct(";");
            if self.i == before {
                self.next();
            }
        }
        self.expect_punct("}");

        self.switches += 1;
        let tmp = format!("dil_switch{}", self.switches);
        let mut block = Stmt::new(StmtKind::Block, at);
        let mut let_ = Stmt::new(StmtKind::Let, at);
        let_.name = tmp.clone();
        let_.value = Some(v);
        block.body.push(let_);

        let mut default_body: Option<Block> = None;
        let mut ifs: Vec<Stmt> = Vec::new(); // the chain, each in the else of the one before
        let n = groups.len();
        for (gi, mut g) in groups.into_iter().enumerate() {
            // a trailing break ends the group; a return, a continue or the last group needs none
            let mut ends = gi + 1 == n;
            if g.body.last().is_some_and(|s| s.kind == StmtKind::Break) {
                g.body.pop();
                ends = true;
            } else if Self::always_leaves(&g.body) {
                ends = true;
            }
            if !ends {
                self.err(g.loc, "this switch case goes on into the next one; end it with 'break'");
            }
            self.check_no_break(&g.body);
            if g.is_default {
                // its labels, if it has any, change nothing: it runs for any value
                default_body = Some(g.body);
                continue;
            }
            let mut cond: Option<Box<Expr>> = None;
            for l in g.labels {
                let mut eq = self.make(ExprKind::Binary, l.loc);
                eq.op = "==".into();
                let mut id = self.make(ExprKind::Ident, l.loc);
                id.text = tmp.clone();
                eq.a.push(id);
                eq.a.push(l);
                cond = Some(match cond {
                    None => Box::new(eq),
                    Some(c) => {
                        let mut o = self.make(ExprKind::Binary, g.loc);
                        o.op = "||".into();
                        o.a.push(*c);
                        o.a.push(eq);
                        Box::new(o)
                    }
                });
            }
            let mut s = Stmt::new(StmtKind::If, g.loc);
            s.value = cond;
            s.body = g.body;
            ifs.push(s);
        }
        // fold the chain from its end: the default is the last else
        let mut tail: Option<Block> = default_body;
        while let Some(mut s) = ifs.pop() {
            if let Some(t) = tail.take() {
                s.else_body = t;
            }
            tail = Some(vec![s]);
        }
        if let Some(t) = tail {
            block.body.extend(t);
        }
        block
    }

    /// Whether running `b` always leaves it by a return or a continue.
    fn always_leaves(b: &Block) -> bool {
        let Some(last) = b.last() else { return false };
        match last.kind {
            StmtKind::Return | StmtKind::Continue => true,
            StmtKind::If => Self::always_leaves(&last.body) && Self::always_leaves(&last.else_body),
            StmtKind::Block => last.name != "benchmark" && Self::always_leaves(&last.body),
            _ => false,
        }
    }

    /// Whether a loop's body always leaves its pass: always_leaves(), or by a break.
    fn ends_leaving(b: &Block) -> bool {
        let Some(last) = b.last() else { return false };
        match last.kind {
            StmtKind::Break => true,
            StmtKind::If => Self::ends_leaving(&last.body) && Self::ends_leaving(&last.else_body),
            StmtKind::Block => last.name != "benchmark" && Self::ends_leaving(&last.body),
            _ => Self::always_leaves(b),
        }
    }

    /// A break the lowered switch would hand to an enclosing loop.
    fn check_no_break(&mut self, b: &Block) {
        for s in b {
            if s.kind == StmtKind::Break {
                self.err(s.loc, "a switch case breaks before its end; DIL's switch has only a trailing 'break'");
            }
            if matches!(s.kind, StmtKind::For | StmtKind::While | StmtKind::DoWhile) {
                continue; // a break there is the loop's
            }
            self.check_no_break(&s.body);
            self.check_no_break(&s.else_body);
        }
    }

    /// One statement. `more`, when given, takes the statements after the first that one
    /// piece of syntax stands for: `let a = 1, b = 2` is two.
    fn stmt(&mut self, more: Option<&mut Block>) -> Stmt {
        let s = Stmt::new(StmtKind::Expr, self.peek(0).loc);
        self.nest += 1;
        let r = if self.too_deep("statements are") {
            s // an Expr with no value, which sema skips
        } else {
            self.stmts += 1;
            let r = if self.stmts > STMT_NEST {
                self.give_up(&format!("statements are nested more than {STMT_NEST} deep"));
                s
            } else {
                self.stmt_inner(s, more)
            };
            self.stmts -= 1;
            r
        };
        self.nest -= 1;
        r
    }

    fn stmt_inner(&mut self, mut s: Stmt, more: Option<&mut Block>) -> Stmt {
        // `++i` and `--i`: JavaScript's increment, as a statement
        if self.is_punct("++", 0) || self.is_punct("--", 0) {
            let op = self.next().text.as_bytes()[0] as char;
            let mut t = self.postfix();
            let mut lets = Block::new();
            self.hoist_indexes(&mut t, &mut lets);
            self.incr_stmt(&mut s, t, op);
            return Self::after_lets(lets, s);
        }

        if self.accept_punct("{") {
            s.kind = StmtKind::Block;
            self.block_items(&mut s.body);
            self.expect_punct("}");
            return s;
        }

        // `do { ... } while (c)`
        if self.is_ident("do", 0) && self.is_punct("{", 1) {
            self.next(); // 'do'
            s.kind = StmtKind::DoWhile;
            self.braced(&mut s.body, "do");
            self.accept_punct(";");
            if !self.is_ident("while", 0) {
                let l = self.peek(0).loc;
                self.err(l, "expected 'while (condition)' after a do block's '}'");
                return s;
            }
            self.next(); // 'while'
            s.value = Some(self.header_expr());
            return s;
        }

        // JavaScript's statements DIL has no rule for: one "DIL has no X" each, and the
        // construct skipped whole
        let p0 = self.peek(0);
        if (self.is_ident("try", 0) && self.is_punct("{", 1))
            || ((self.is_ident("throw", 0) || self.is_ident("delete", 0))
                && self.peek(1).loc.line == p0.loc.line
                && !self.is_punct("}", 1)
                && !self.is_punct(";", 1)
                && !self.is_punct("=", 1)
                && !self.is_punct(".", 1))
            || (self.is_ident("with", 0) && self.is_punct("(", 1))
            || (self.is_ident("class", 0) && self.peek(1).kind == Tok::Ident && self.peek(1).loc.line == p0.loc.line)
        {
            self.err(p0.loc, no_js_word(&p0.text));
            if self.is_ident("throw", 0) || self.is_ident("delete", 0) {
                let was = self.quiet;
                self.quiet = true;
                self.next();
                let _skipped = self.expr();
                self.quiet = was;
                return s; // an Expr with no value, which sema skips
            }
            self.skip_js_construct();
            return s;
        }

        // `for (const x of xs) { }`: DIL's `for x in xs { }`; `for (k in o)` walks keys
        if self.is_ident("for", 0) && self.is_punct("(", 1) {
            let mut k = 2;
            if self.is_ident("var", k) || self.is_ident("let", k) || self.is_ident("const", k) {
                k += 1;
            }
            if self.peek(k).kind == Tok::Ident && (self.is_ident("of", k + 1) || self.is_ident("in", k + 1)) {
                let of = self.is_ident("of", k + 1);
                if !of {
                    let l = self.peek(k + 1).loc;
                    self.err(
                        l,
                        "JavaScript's for-in walks an object's keys, which DIL has no loop for; over a list's values write for (x of xs) or for x in xs { }, over a map's keys for k in m.keys() { }",
                    );
                }
                self.next(); // 'for'
                self.next(); // '('
                if k == 3 {
                    self.next(); // var / let / const
                }
                s.kind = StmtKind::For;
                s.name = self.next().text.clone();
                self.next(); // 'of' / 'in'
                s.value = Some(self.expr());
                self.expect_punct(")");
                let mut body = Block::new();
                self.body_or_one(&mut body, "the for header", true);
                s.body = body;
                return s;
            }
        }

        // `var` and `const` are `let`; `var x;` declares with no value; `let a = 1, b = 2`
        // declares two
        if self.is_ident("let", 0) || ((self.is_ident("var", 0) || self.is_ident("const", 0)) && self.peek(1).kind == Tok::Ident) {
            s.is_const = self.is_ident("const", 0);
            self.next();
            s.kind = StmtKind::Let;
            s.name = self.expect_ident("a variable name");
            if self.accept_punct(":") {
                s.decl = self.parse_type("a type", true);
            }
            if self.accept_assign() {
                s.value = Some(self.expr());
            }
            let mut more = more;
            while self.is_punct(",", 0) && self.peek(1).kind == Tok::Ident {
                self.next(); // ','
                let mut d = Stmt::new(StmtKind::Let, self.peek(0).loc);
                d.is_const = s.is_const;
                d.name = self.next().text.clone();
                if self.accept_punct(":") {
                    d.decl = self.parse_type("a type", true);
                }
                if self.accept_assign() {
                    d.value = Some(self.expr());
                }
                match more.as_deref_mut() {
                    Some(m) => m.push(d),
                    None => self.err(d.loc, format!("one variable per let here; declare '{}' on a line of its own", d.name)),
                }
            }
            return s;
        }

        if self.is_ident("if", 0) {
            // if ... else if ...: read in a row, each `else if` hung in the else of the one
            // before; counted against CHAIN_LIMIT, not the nesting limit
            let mut chain_ifs: Vec<Stmt> = Vec::new();
            let mut cur = s;
            let mut chain = 0;
            loop {
                self.next(); // 'if'
                cur.kind = StmtKind::If;
                let paren = self.is_punct("(", 0);
                cur.value = Some(self.header_expr());
                let one = paren && self.prev_is_punct(")");
                let mut body = Block::new();
                self.body_or_one(&mut body, "an if condition", one);
                cur.body = body;
                if !(self.is_ident("else", 0) || (self.is_punct(";", 0) && self.is_ident("else", 1))) {
                    break;
                }
                self.accept_punct(";");
                self.next(); // 'else'
                if !self.is_ident("if", 0) {
                    let mut eb = Block::new();
                    self.body_or_one(&mut eb, "else", true);
                    cur.else_body = eb;
                    break;
                }
                if chain >= CHAIN_LIMIT {
                    self.give_up(&format!("an if has more than {CHAIN_LIMIT} `else if`s"));
                    break;
                }
                chain += 1;
                let next_if = Stmt::new(StmtKind::Expr, self.peek(0).loc);
                chain_ifs.push(std::mem::replace(&mut cur, next_if));
            }
            // hang each in the else of the one before
            while let Some(mut prev) = chain_ifs.pop() {
                prev.else_body.push(cur);
                cur = prev;
            }
            return cur;
        }

        if self.is_ident("switch", 0) && self.is_punct("(", 1) {
            return self.switch_stmt();
        }

        // JavaScript's three-part for
        if self.is_ident("for", 0) && self.is_punct("(", 1) {
            return self.c_for();
        }

        if self.is_ident("for", 0) {
            self.next();
            s.kind = StmtKind::For;
            s.name = self.expect_ident("a loop variable");
            if self.is_ident("in", 0) {
                self.next();
            } else {
                let l = self.peek(0).loc;
                self.err(l, "expected 'in', as in for i in 0..n");
            }
            s.value = Some(self.header_expr());
            if self.accept_punct("..") {
                s.end = Some(self.header_expr());
            }
            let mut body = Block::new();
            self.braced(&mut body, "the for header");
            s.body = body;
            return s;
        }

        // `benchmark { ... }` (a TestCase's): a Block named "benchmark"
        if self.is_ident("benchmark", 0) && self.is_punct("{", 1) {
            self.next();
            s.kind = StmtKind::Block;
            s.name = "benchmark".into();
            let mut body = Block::new();
            self.braced(&mut body, "benchmark");
            s.body = body;
            return s;
        }

        if self.is_ident("while", 0) {
            self.next();
            s.kind = StmtKind::While;
            let paren = self.is_punct("(", 0);
            s.value = Some(self.header_expr());
            let one = paren && self.prev_is_punct(")");
            let mut body = Block::new();
            self.body_or_one(&mut body, "a while condition", one);
            s.body = body;
            return s;
        }

        if self.is_ident("return", 0) {
            let line = self.next().loc.line;
            s.kind = StmtKind::Return;
            // a value only on the same line
            if !self.at_end() && self.peek(0).loc.line == line && !self.is_punct("}", 0) && !self.is_punct(";", 0) {
                s.value = Some(self.expr());
            }
            return s;
        }

        if self.is_ident("break", 0) || self.is_ident("continue", 0) {
            s.kind = if self.next().text == "break" { StmtKind::Break } else { StmtKind::Continue };
            return s;
        }

        if self.is_ident("else", 0) {
            self.err(s.loc, "'else' without an 'if'");
            self.next();
            return s; // an Expr with no value, which sema skips
        }

        let mut e = self.expr();

        // `i++`, `a.b--`, `xs[i]++`: on the same line as what it increments
        if (self.is_punct("++", 0) || self.is_punct("--", 0)) && self.i > 0 && self.t[self.i - 1].loc.line == self.peek(0).loc.line {
            let op = self.next().text.as_bytes()[0] as char;
            let mut lets = Block::new();
            self.hoist_indexes(&mut e, &mut lets);
            self.incr_stmt(&mut s, e, op);
            return Self::after_lets(lets, s);
        }

        const ASSIGN: [&str; 14] = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "|=", "&=", "^=", "<<=", "&&=", "||=", "??="];
        let (shift, shift_n) = self.shift_op();
        for op in ASSIGN {
            let by_shift = shift == ">>=" || shift == ">>>=";
            let op = if by_shift {
                for _ in 0..shift_n {
                    self.next();
                }
                shift.as_str()
            } else if !self.is_punct(op, 0) {
                continue;
            } else {
                self.next();
                op
            };
            s.kind = StmtKind::Assign;
            s.op = op.to_string();
            let mut lets = Block::new();
            if s.op != "=" {
                self.hoist_indexes(&mut e, &mut lets);
            }
            let mut v = self.expr();
            if s.op != "=" {
                // `x += e` is `x = x + e`; `x &&= e` is `x = x && e`, and so on
                let bin = &s.op[..s.op.len() - 1];
                v = self.binary_of(bin, Box::new(clone_expr(&e)), v, s.loc);
            }
            s.target = Some(e);
            s.value = Some(v);
            return Self::after_lets(lets, s);
        }

        s.kind = StmtKind::Expr;
        s.value = Some(e);
        s
    }

}

/// Where a byte of a string literal's body is in the file: the opening quote's column,
/// plus one for the quote, plus how far in; a template literal kept where each byte came
/// from.
fn in_string(t: &Token, off: usize) -> Loc {
    if off < t.src_locs.len() {
        return Loc { line: t.src_locs[off].line, col: t.src_locs[off].col, file: t.loc.file };
    }
    Loc { line: t.loc.line, col: t.loc.col + 1 + off as i32, file: t.loc.file }
}

/// "DIL has no X; write ..." for the JavaScript keywords DIL does not take.
fn no_js_word(w: &str) -> String {
    match w {
        "typeof" => "DIL has no typeof: every value's type is known when compiling; compare the value itself (a string with \"\", a handle with .valid)".into(),
        "void" => "DIL has no void; write the value, or `undefined` where an anchor is cleared".into(),
        "new" => "DIL has no new; a struct is written Pair { a: 1 }, a list [1, 2], a date Date.ymd(y, m, d), and a component is made with Card.create(container, { ... })".into(),
        "delete" => "DIL has no delete; a list drops an element with removeAt(i), a map with remove(k), and a created instance goes with h.destroy()".into(),
        "instanceof" => "DIL has no instanceof; cast a handle with `h as Card`, which names nothing (h.valid is false) when it is another type".into(),
        "in" => "DIL has no 'in' operator; a map asks m.contains(k), a list xs.includes(v), a string s.includes(t)".into(),
        "try" | "catch" | "finally" => {
            "DIL has no try/catch/finally: nothing in DIL throws; write the statements without it, and test what can fail (re.exec(s) != null, x.valid)".into()
        }
        "throw" => "DIL has no throw; return early, or report the problem with console.error(...)".into(),
        "with" => "DIL has no with; name the object each time, as in box.width".into(),
        "class" => "DIL has no class; declare a struct for data, a component for an element, or a global for shared state".into(),
        "await" | "yield" | "async" => {
            format!("DIL has no {w}; work that finishes later reports through a signal handler (a Request's onFinished, a Timer's onTriggered)")
        }
        _ => format!("DIL has no {w}"),
    }
}

/// A copy of an expression as parsed, before sema has filled anything in (dilc's clone):
/// a block binding's statements are copied too, not shared.
pub fn clone_expr(e: &Expr) -> Expr {
    let mut c = Expr::new(e.kind, e.loc);
    c.num = e.num;
    c.unit = e.unit;
    c.is_int = e.is_int;
    c.bval = e.bval;
    c.text = e.text.clone();
    c.qual = e.qual.clone();
    c.op = e.op.clone();
    c.fields = e.fields.clone();
    if let Some(b) = &e.block {
        let stmts = b.borrow().stmts.iter().map(clone_stmt).collect();
        c.block = Some(std::rc::Rc::new(std::cell::RefCell::new(Body { stmts, locals: Vec::new() })));
    }
    c.inline_fn = e.inline_fn;
    c.optional_chain = e.optional_chain;
    c.css_color = e.css_color;
    c.object = e.object.as_deref().map(|o| Box::new(clone_expr(o)));
    c.a = e.a.iter().map(clone_expr).collect();
    c.parts = e
        .parts
        .iter()
        .map(|p| InterpPart { is_expr: p.is_expr, literal: p.literal.clone(), expr: p.expr.as_deref().map(|x| Box::new(clone_expr(x))) })
        .collect();
    c
}

/// A copy of a statement as parsed, for clone_expr().
pub fn clone_stmt(s: &Stmt) -> Stmt {
    let mut c = Stmt::new(s.kind, s.loc);
    c.name = s.name.clone();
    c.decl = s.decl.clone();
    c.op = s.op.clone();
    c.is_const = s.is_const;
    c.target = s.target.as_deref().map(|x| Box::new(clone_expr(x)));
    c.value = s.value.as_deref().map(|x| Box::new(clone_expr(x)));
    c.end = s.end.as_deref().map(|x| Box::new(clone_expr(x)));
    c.body = s.body.iter().map(clone_stmt).collect();
    c.else_body = s.else_body.iter().map(clone_stmt).collect();
    c
}
