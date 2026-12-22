//! `.nav`: the routes an app declares (dilc's dil_nav.h and
//! dil_nav_front.cpp).
//!
//! ```text
//!     // app.nav
//!     routes Nav
//!
//!     route settings()                     -> SettingsScreen
//!     route book(id: int)                  -> BookDetailPage   path "book/{id}"
//!     route logs(ids: list<int>)           -> LogsViewerScreen
//! ```
//!
//! A .nav is not compiled on its own terms the way a .req or a .qry is: it is lowered to an
//! ordinary `global` -- an enum of the routes, a typed function per route that emits a
//! signal, the matcher, the link builders -- and that text goes through the .dil front end,
//! so a route call is a global function call and `Nav.current` is a global property. The
//! global's native bodies are Rust over `rdil_ui::navigator` (DIL's are C++ over
//! dil_navigator.h); everything else is dilc's, message for message.
//!
//! The other half is the `Navigator` element a component writes: [`lower::nav_lower`]
//! rewrites it, before sema, into the generic Navigator control plus the dispatch.

pub mod lower;

use crate::ast::{File, Type, TypeKind};
use crate::diag::{Diags, Loc};
use crate::lexer::{Tok, Token};
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Debug, Default)]
pub struct NavParam {
    pub loc: Loc,
    pub name: String,
    /// Int, Real, Bool, String, Color, list<int>, list<string>, or Named: an enum or a
    /// struct a .dil the .nav imports declares
    pub ty: Type,
    /// `page: int = 1`: optional, and then in the path's query part; what a call or a link
    /// that leaves it out passes, as DIL and as Rust
    pub has_def: bool,
    pub def_dil: String,
    pub def_rs: String,
    /// a Named default as written, for nav_check_types(): `Sort.ByDate` gives "ByDate",
    /// `{}` sets def_braces
    pub def_member: String,
    pub def_braces: bool,
}

/// One `key={param}` of a path's query part ("search/{q}?page={page}").
#[derive(Clone, Debug, Default)]
pub struct NavQuery {
    pub key: String,
    pub param: i32,
}

/// One segment of a path: a literal, or a {hole} naming a parameter.
#[derive(Clone, Debug, Default)]
pub struct NavSeg {
    pub hole: bool,
    /// the literal, or the hole's name
    pub text: String,
    pub param: i32,
}

#[derive(Clone, Debug, Default)]
pub struct NavRoute {
    pub loc: Loc,
    pub name: String,
    pub params: Vec<NavParam>,
    pub target: String,
    pub target_loc: Loc,
    pub has_path: bool,
    pub path: String,
    pub path_loc: Loc,
    pub segs: Vec<NavSeg>,
    /// the path's query part
    pub query: Vec<NavQuery>,
    /// its value in the enum; `none` is 0
    pub value: i32,
    /// `-> DeleteDialog popup [over book]`: a Popup or Dialog opened over whatever page is
    /// on top; `over` is the route a link opens first, its parameters taken by name
    pub popup: bool,
    pub over: String,
    pub over_loc: Loc,
    /// `reload` / `keep`: -1 when neither is written (the Navigator's `reload:` decides)
    pub reload: i32,
    pub reload_loc: Loc,
}

#[derive(Clone, Debug, Default)]
pub struct NavFile {
    /// the .nav's path, for messages
    pub source: String,
    /// "app" for app.nav: the lowered global is app.nav.dil
    pub stem: String,
    pub loc: Loc,
    /// the table: `routes Nav`
    pub name: String,
    pub routes: Vec<NavRoute>,
    /// `import "types.dil"`: where the enums and structs the routes' parameters name are
    /// declared; copied into the lowered global
    pub imports: Vec<String>,
    /// Per import: a file that calls the table itself (a routed screen that also declares
    /// the types) is not imported by the global -- a cycle -- but its enums and structs are
    /// copied in as text (RN-7). Empty for an ordinary import.
    pub import_types: Vec<String>,
    /// 1: the file calls the table
    pub import_calls: Vec<u8>,
}

impl NavFile {
    pub fn find(&self, n: &str) -> Option<&NavRoute> {
        self.routes.iter().find(|r| r.name == n)
    }
    pub fn enum_name(&self) -> String {
        format!("{}Route", self.name)
    }
}

/// The .nav files a .dil is compiled against (--routes).
#[derive(Clone, Debug, Default)]
pub struct NavCatalog {
    pub files: Vec<Rc<NavFile>>,
}

impl NavCatalog {
    pub fn find(&self, table: &str) -> Option<&NavFile> {
        self.files.iter().find(|f| f.name == table).map(|f| &**f)
    }
}

// ---- parsing ----

struct NavParser<'a> {
    t: &'a [Token],
    d: &'a mut Diags,
    at: usize,
}

impl<'a> NavParser<'a> {
    fn peek_at(&self, k: usize) -> &'a Token {
        let i = (self.at + k).min(self.t.len() - 1);
        &self.t[i]
    }
    fn peek(&self) -> &'a Token {
        self.peek_at(0)
    }
    fn next(&mut self) -> &'a Token {
        let tk = self.peek();
        if self.at < self.t.len() - 1 {
            self.at += 1;
        }
        tk
    }
    fn is_ident(&self, s: &str) -> bool {
        self.peek().kind == Tok::Ident && self.peek().text == s
    }
    fn is_punct(&self, s: &str) -> bool {
        self.peek().kind == Tok::Punct && self.peek().text == s
    }
    fn accept(&mut self, s: &str) -> bool {
        if !self.is_punct(s) {
            return false;
        }
        self.next();
        true
    }
    fn expect(&mut self, s: &str, what: &str) -> bool {
        if self.accept(s) {
            return true;
        }
        let loc = self.peek().loc;
        self.d.error(loc, format!("expected '{s}' {what}"));
        false
    }
    /// To the start of the next line, after an error.
    fn skip_line(&mut self) {
        let line = self.peek().loc.line;
        while self.peek().kind != Tok::End && self.peek().loc.line == line {
            self.next();
        }
    }

    fn parse(mut self) -> NavFile {
        let mut f = NavFile { loc: self.peek().loc, ..NavFile::default() };
        if self.is_ident("routes") {
            self.next();
            if self.peek().kind != Tok::Ident {
                let loc = self.peek().loc;
                self.d.error(loc, "expected the table's name after 'routes', as in `routes Nav`");
            } else {
                f.loc = self.peek().loc;
                f.name = self.next().text.clone();
            }
            self.accept(";");
        } else {
            let loc = self.peek().loc;
            self.d.error(loc, "a .nav starts with `routes <Name>`: the name every .dil calls the routes by, as in `routes Nav` and then `Nav.book(42)`");
        }
        while self.peek().kind != Tok::End {
            if self.accept(";") {
                continue;
            }
            if self.is_ident("routes") {
                let loc = self.peek().loc;
                self.d.error(loc, "one `routes` line per .nav; a second table is a second file");
                self.skip_line();
                continue;
            }
            // `import "types.dil"`: where the enums and structs a route's parameters name
            // are declared
            if self.is_ident("import") {
                self.next();
                if self.peek().kind != Tok::String {
                    let loc = self.peek().loc;
                    self.d.error(loc, "expected the file as a string: import \"types.dil\"");
                    self.skip_line();
                    continue;
                }
                let at = self.peek().loc;
                let path = crate::parser::unescape(&self.next().text, false);
                if crate::lexer::valid_utf8(path.as_bytes()) {
                    f.imports.push(path);
                } else {
                    self.d.error(at, "the import path is not valid UTF-8; save the file as UTF-8 or name the file in plain ASCII");
                }
                self.accept(";");
                continue;
            }
            if !self.is_ident("route") {
                let (loc, text) = (self.peek().loc, self.peek().text.clone());
                self.d.error(loc, format!("expected `route name(params) -> Page`, found '{text}'"));
                self.skip_line();
                continue;
            }
            self.route(&mut f);
        }
        f
    }

    fn ty(&mut self) -> Option<Type> {
        if self.peek().kind != Tok::Ident {
            let loc = self.peek().loc;
            self.d.error(loc, "expected a parameter's type");
            return None;
        }
        let at = self.peek().loc;
        let n = self.next().text.clone();
        match n.as_str() {
            "int" => return Some(Type::of(TypeKind::Int)),
            "real" => return Some(Type::of(TypeKind::Real)),
            "bool" => return Some(Type::of(TypeKind::Bool)),
            "string" => return Some(Type::of(TypeKind::String)),
            "color" => return Some(Type::of(TypeKind::Color)),
            _ => {}
        }
        if n == "list" && self.accept("<") {
            let e = if self.peek().kind == Tok::Ident { self.next().text.clone() } else { String::new() };
            self.expect(">", "after the list's element type");
            match e.as_str() {
                "int" => return Some(Type::list_of(Type::of(TypeKind::Int))),
                "string" => return Some(Type::list_of(Type::of(TypeKind::String))),
                _ => {
                    self.d.error(at, "a route's list is list<int> or list<string>");
                    return None;
                }
            }
        }
        if matches!(n.as_str(), "map" | "model" | "table" | "tree" | "element" | "var") {
            self.d.error(at, format!("a route's parameter is bool, int, real, string, color, list<int>, list<string>, an enum or a struct -- what a link and a persisted back stack can write down; '{n}' is not one"));
            return None;
        }
        // an enum or a struct a .dil declares: the lowered global imports it, and its own
        // front end says what it is
        Some(Type::named(&n))
    }

    /// What a default of this type is written as, for def()'s errors below.
    fn def_form(t: &Type) -> String {
        match t.kind {
            TypeKind::Int => "a whole number".into(),
            TypeKind::Real => "a number".into(),
            TypeKind::Bool => "true or false".into(),
            TypeKind::String => "a string in quotes".into(),
            TypeKind::Color => "a color in quotes, as in \"#336699\"".into(),
            TypeKind::List => "nothing a .nav writes; a list is passed in every call".into(),
            _ => format!("one of its values, as in {}.Calm, or {{}} for a struct", t.name),
        }
    }

    fn wrong_def(&mut self, at: Loc, p: &NavParam) -> bool {
        self.d.error(at, format!("'{}' is declared {}; its default is {}", p.name, nav_dil_type(&p.ty), Self::def_form(&p.ty)));
        false
    }

    /// `= 1`, `= "x"`, `= true`, `= Mood.Calm`, `= {}`: what a call or a link that leaves
    /// the parameter out passes, checked against the parameter's type.
    fn def(&mut self, p: &mut NavParam) -> bool {
        let at = self.peek().loc;
        let mut neg = false;
        if self.is_punct("-") {
            self.next();
            neg = true;
        }
        let tk = self.peek();
        if tk.kind == Tok::Number {
            self.next();
            let v = format!("{}{}", if neg { "-" } else { "" }, tk.text);
            if p.ty.kind != TypeKind::Int && p.ty.kind != TypeKind::Real {
                return self.wrong_def(at, p);
            }
            if p.ty.kind == TypeKind::Int {
                if !tk.is_int {
                    self.d.error(at, format!("'{}' is declared int, and {v} is not a whole number", p.name));
                    return false;
                }
                let n = if neg { -tk.num } else { tk.num };
                if !(-2147483648.0..=2147483647.0).contains(&n) {
                    self.d.error(at, format!("'{}' is declared int, and {v} does not fit one (-2147483648 to 2147483647)", p.name));
                    return false;
                }
            }
            p.def_dil = v.clone();
            p.def_rs = if p.ty.kind == TypeKind::Real {
                // (a hex whole number is written as its value)
                let d0 = usize::from(neg);
                let hex = v.len() > d0 + 1 && v.as_bytes()[d0] == b'0' && matches!(v.as_bytes()[d0 + 1], b'x' | b'X');
                if hex {
                    format!("{:?}f64", if neg { -tk.num } else { tk.num })
                } else if v.contains(['.', 'e', 'E']) {
                    format!("{v}f64")
                } else {
                    format!("{v}.0f64")
                }
            } else {
                format!("({v}i32)")
            };
            return true;
        }
        if neg {
            self.d.error(at, "a default is a literal: a number, a string, true or false, an enum's value or {} for a struct");
            return false;
        }
        if tk.kind == Tok::String {
            self.next();
            let text = crate::parser::unescape(&tk.text, false);
            if p.ty.kind != TypeKind::String && p.ty.kind != TypeKind::Color {
                return self.wrong_def(at, p);
            }
            if p.ty.kind == TypeKind::Color {
                let hex = text.strip_prefix('#').unwrap_or(&text);
                let is_color = (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|c| c.is_ascii_hexdigit());
                if !is_color {
                    self.d.error(at, format!("'{}' is declared color, and \"{text}\" is not one; a color is \"#rrggbb\" or \"#rrggbbaa\"", p.name));
                    return false;
                }
            }
            let mut lit = String::from("\"");
            for c in text.chars() {
                match c {
                    '"' | '\\' | '{' | '}' => {
                        lit.push('\\');
                        lit.push(c);
                    }
                    '\n' => lit.push_str("\\n"),
                    '\t' => lit.push_str("\\t"),
                    '\r' => lit.push_str("\\r"),
                    _ => lit.push(c),
                }
            }
            p.def_dil = lit + "\"";
            let rs = rs_str(&text);
            p.def_rs = if p.ty.kind == TypeKind::Color { format!("rdil_ui::navigator::color_of({rs})") } else { format!("String::from({rs})") };
            return true;
        }
        if tk.kind == Tok::Ident && (tk.text == "true" || tk.text == "false") {
            self.next();
            if p.ty.kind != TypeKind::Bool {
                return self.wrong_def(at, p);
            }
            p.def_dil = tk.text.clone();
            p.def_rs = tk.text.clone();
            return true;
        }
        if tk.kind == Tok::Ident && self.peek_at(1).kind == Tok::Punct && self.peek_at(1).text == "." && self.peek_at(2).kind == Tok::Ident {
            if p.ty.kind != TypeKind::Named {
                return self.wrong_def(at, p);
            }
            let en = self.next().text.clone();
            self.next();
            let v = self.next().text.clone();
            if en != p.ty.name {
                self.d.error(at, format!("the default names {en}, and '{}' is a {}; an enum's default is one of its own values", p.name, p.ty.name));
                return false;
            }
            p.def_dil = format!("{en}.{v}");
            p.def_rs = format!("{en}::{}", if crate::emit::is_rust_keyword(&v) { format!("r#{v}") } else { v.clone() });
            p.def_member = v; // checked against the enum by nav_check_types()
            return true;
        }
        if self.is_punct("{") && self.peek_at(1).kind == Tok::Punct && self.peek_at(1).text == "}" {
            if p.ty.kind != TypeKind::Named {
                return self.wrong_def(at, p);
            }
            self.next();
            self.next();
            p.def_dil = format!("{} {{}}", p.ty.name);
            p.def_rs = format!("<{} as Default>::default()", p.ty.name);
            p.def_braces = true; // a struct's; an enum's is refused by nav_check_types()
            return true;
        }
        self.d.error(at, "a default is a literal: a number, a string, true or false, an enum's value (Mood.Calm) or {} for a struct");
        false
    }

    fn route(&mut self, f: &mut NavFile) {
        let mut r = NavRoute { loc: self.peek().loc, reload: -1, ..NavRoute::default() };
        self.next(); // 'route'
        if self.peek().kind != Tok::Ident {
            let loc = self.peek().loc;
            self.d.error(loc, "expected the route's name after 'route'");
            self.skip_line();
            return;
        }
        r.loc = self.peek().loc;
        r.name = self.next().text.clone();
        if !self.expect("(", "after the route's name: `route settings()`") {
            self.skip_line();
            return;
        }
        while !self.is_punct(")") && self.peek().kind != Tok::End {
            let mut p = NavParam { loc: self.peek().loc, ..NavParam::default() };
            if self.peek().kind != Tok::Ident {
                let loc = self.peek().loc;
                self.d.error(loc, "expected a parameter, as in `id: int`");
                self.skip_line();
                return;
            }
            p.name = self.next().text.clone();
            if !self.expect(":", "between a parameter and its type: `id: int`") {
                self.skip_line();
                return;
            }
            let Some(t) = self.ty() else {
                self.skip_line();
                return;
            };
            p.ty = t;
            if self.accept("=") {
                if !self.def(&mut p) {
                    self.skip_line();
                    return;
                }
                p.has_def = true;
            } else if r.params.last().is_some_and(|l| l.has_def) {
                self.d.error(p.loc, format!("'{}' comes after a parameter with a default, so it needs one too", p.name));
            }
            r.params.push(p);
            if !self.accept(",") {
                break;
            }
        }
        if !self.expect(")", "after the parameters") {
            self.skip_line();
            return;
        }
        if !self.expect("->", "and the page it shows: `-> SettingsScreen`") {
            self.skip_line();
            return;
        }
        if self.peek().kind != Tok::Ident {
            let loc = self.peek().loc;
            self.d.error(loc, "expected the component the route shows after '->'");
            self.skip_line();
            return;
        }
        r.target_loc = self.peek().loc;
        r.target = self.next().text.clone();
        // `popup [over <route>]`, `reload` / `keep` and `path "..."`, in any order, each once
        let (mut saw_popup, mut saw_path) = (false, false);
        loop {
            if self.is_ident("popup") {
                if saw_popup {
                    let loc = self.peek().loc;
                    self.d.error(loc, "`popup` is said once per route");
                }
                saw_popup = true;
                self.next();
                r.popup = true;
                if self.is_ident("over") {
                    self.next();
                    if self.peek().kind != Tok::Ident {
                        let loc = self.peek().loc;
                        self.d.error(loc, "expected the route a link opens under the popup: `over book`");
                        self.skip_line();
                        return;
                    }
                    r.over_loc = self.peek().loc;
                    r.over = self.next().text.clone();
                }
                continue;
            }
            // `reload` / `keep`: the Navigator's `reload:`, for this route
            if self.is_ident("reload") || self.is_ident("keep") {
                if r.reload >= 0 {
                    let loc = self.peek().loc;
                    self.d.error(loc, "one of `reload` or `keep` per route");
                }
                r.reload_loc = self.peek().loc;
                r.reload = i32::from(self.next().text == "reload");
                continue;
            }
            if self.is_ident("path") {
                if saw_path {
                    let loc = self.peek().loc;
                    self.d.error(loc, "a route has one path");
                }
                saw_path = true;
                self.next();
                if self.peek().kind != Tok::String {
                    let loc = self.peek().loc;
                    self.d.error(loc, "expected the path as a string: path \"book/{id}\"");
                    self.skip_line();
                    return;
                }
                r.path_loc = self.peek().loc;
                r.path = self.next().text.clone();
                r.has_path = true;
                continue;
            }
            break;
        }
        if r.popup && r.reload >= 0 {
            self.d.error(r.reload_loc, "a popup route is opened over the top page each time; `reload` and `keep` are for pages on a stack");
        }
        self.accept(";");
        f.routes.push(r);
    }
}

fn path_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~')
}

/// What a path segment looks like to the matcher: literals as they are, a hole by what it
/// parses (an int hole only matches an int). Two routes with one shape could never both be
/// reached.
fn shape(r: &NavRoute) -> String {
    let mut s = String::new();
    for g in &r.segs {
        if !g.hole {
            s += &g.text;
        } else if g.param >= 0 {
            s += &format!("{{{}}}", nav_dil_type(&r.params[g.param as usize].ty));
        } else {
            s += "{}";
        }
        s.push('/');
    }
    s
}

pub fn nav_parse(toks: &[Token], d: &mut Diags) -> NavFile {
    NavParser { t: toks, d, at: 0 }.parse()
}

// ---- checking ----

/// Counts a use of parameter `p` in a path: whether it was used already.
fn take(used: &mut [u8], p: i32) -> bool {
    let u = used[p as usize];
    used[p as usize] += 1;
    u > 0
}

/// Everything about the file alone: names, types, paths.
pub fn nav_check(f: &mut NavFile, d: &mut Diags) -> bool {
    if f.name.is_empty() {
        return false;
    }
    if crate::cxx_names::is_keyword(&f.name) || f.name.starts_with("dil_") || f.name.starts_with("dilnav") {
        d.error(f.loc, format!("'{}' cannot be a table's name", f.name));
    }
    let mut names = BTreeSet::new();
    let mut shapes = BTreeSet::new();
    let table = f.name.clone();
    for (value, r) in (1..).zip(f.routes.iter_mut()) {
        r.value = value;
        const TAKEN: &[&str] = &["current", "depth", "canGoBack", "back", "open", "Route", "none", "in", "replay"];
        if TAKEN.contains(&r.name.as_str()) {
            d.error(r.loc, format!("'{}' is what the table itself has ({table}.current, .depth, .canGoBack, .back(), .open(url), .in(window), .Route, Route.none); call the route something else", r.name));
        } else if crate::cxx_names::is_keyword(&r.name) || r.name.starts_with("dil_") || r.name.starts_with("dilnav") {
            d.error(r.loc, format!("'{}' cannot be a route's name", r.name));
        } else if r.name.len() > 3 && r.name.ends_with("Url") {
            d.error(r.loc, format!("'{}' ends in Url, which is what the link builder of a route with a path is called ({table}.bookUrl(42)); call it something else", r.name));
        } else if r.name.len() > 5 && r.name.ends_with("_push") {
            d.error(r.loc, format!("'{}' ends in _push, which is how {table}.route.push() is compiled; call it something else", r.name));
        } else if r.name.len() > 3 && r.name.ends_with("_in") {
            d.error(r.loc, format!("'{}' ends in _in, which is how {table}.in(window).route() is compiled; call it something else", r.name));
        }
        if !names.insert(r.name.clone()) {
            d.error(r.loc, format!("two routes are called '{}'", r.name));
        }
        let mut pnames = BTreeSet::new();
        for p in &r.params {
            if !pnames.insert(p.name.clone()) {
                d.error(p.loc, format!("route '{}' has two parameters called '{}'", r.name, p.name));
            }
            if crate::cxx_names::is_keyword(&p.name) || matches!(p.name.as_str(), "mode" | "url" | "line" | "c" | "self" | "target" | "win") || p.name.starts_with("dil_") || p.name.ends_with('_') {
                d.error(p.loc, format!("'{}' cannot be a parameter's name", p.name));
            }
        }
        if !r.has_path {
            continue;
        }
        // the path: segments split on '/', each a literal or a whole {hole}; then, after a
        // '?', `key={param}` items joined by '&'
        let (mut body, query) = match r.path.find('?') {
            Some(q) => (r.path[..q].to_string(), r.path[q + 1..].to_string()),
            None => (r.path.clone(), String::new()),
        };
        body = body.trim_matches('/').to_string();
        if body.is_empty() {
            d.error(r.path_loc, format!("route '{}' has an empty path", r.name));
            continue;
        }
        let mut used = vec![0u8; r.params.len()];
        let mut bad = false;
        for seg in body.split('/') {
            let mut g = NavSeg { param: -1, ..NavSeg::default() };
            if seg.is_empty() {
                d.error(r.path_loc, format!("route '{}': a path has no empty segment ('//')", r.name));
                bad = true;
            } else if seg.starts_with('{') {
                if seg.len() < 3 || !seg.ends_with('}') {
                    d.error(r.path_loc, format!("route '{}': a hole is a whole segment, `{{name}}`", r.name));
                    bad = true;
                } else {
                    g.hole = true;
                    g.text = seg[1..seg.len() - 1].to_string();
                    if let Some(i) = r.params.iter().rposition(|p| p.name == g.text) {
                        g.param = i as i32;
                    }
                    if g.param < 0 {
                        d.error(r.path_loc, format!("route '{}': the path's {{{}}} names no parameter of the route", r.name, g.text));
                        bad = true;
                    } else if take(&mut used, g.param) {
                        d.error(r.path_loc, format!("route '{}': {{{}}} is in the path twice", r.name, g.text));
                        bad = true;
                    } else if r.params[g.param as usize].ty.kind == TypeKind::List {
                        d.error(r.path_loc, format!("route '{}': {{{t}}} is a list, and a list has no place in a path's segments; put it in the query part: ?{t}={{{t}}}", r.name, t = g.text));
                        bad = true;
                    } else if r.params[g.param as usize].has_def {
                        d.error(r.path_loc, format!("route '{}': {{{t}}} has a default, so a link may leave it out; it goes in the query part: ?{t}={{{t}}}", r.name, t = g.text));
                        bad = true;
                    }
                }
            } else {
                if !seg.bytes().all(path_char) {
                    d.error(r.path_loc, format!("route '{}': the path's '{seg}' has a character a path segment cannot carry as it is; literals are letters, digits and - . _ ~", r.name));
                    bad = true;
                }
                g.text = seg.to_string();
            }
            r.segs.push(g);
        }
        // the query part
        let mut keys = BTreeSet::new();
        if !query.is_empty() && !bad {
            for item in query.split('&') {
                let (key, val) = match item.find('=') {
                    Some(eq) => (&item[..eq], &item[eq + 1..]),
                    None => ("", ""),
                };
                if key.is_empty() || val.len() < 3 || !val.starts_with('{') || !val.ends_with('}') {
                    d.error(r.path_loc, format!("route '{}': a query item is `key={{param}}`, not '{item}'", r.name));
                    bad = true;
                    break;
                }
                if key.bytes().any(|c| !path_char(c) || c == b'.') {
                    d.error(r.path_loc, format!("route '{}': the query key '{key}' is letters, digits and - _ ~ (a struct's fields are dotted onto it)", r.name));
                    bad = true;
                }
                if !keys.insert(key.to_string()) {
                    d.error(r.path_loc, format!("route '{}': the query key '{key}' is there twice", r.name));
                    bad = true;
                }
                let mut q = NavQuery { key: key.to_string(), param: -1 };
                let pn = &val[1..val.len() - 1];
                if let Some(i) = r.params.iter().rposition(|p| p.name == pn) {
                    q.param = i as i32;
                }
                if q.param < 0 {
                    d.error(r.path_loc, format!("route '{}': the query's {{{pn}}} names no parameter", r.name));
                    bad = true;
                } else if take(&mut used, q.param) {
                    d.error(r.path_loc, format!("route '{}': {{{pn}}} is in the path twice", r.name));
                    bad = true;
                }
                r.query.push(q);
            }
        }
        if !bad && let Some(i) = used.iter().position(|&u| u == 0) {
            d.error(r.path_loc, format!("route '{}': parameter '{p}' is not in the path; a link opens the route whole, so every parameter is a {{hole}} in it, or a `key={{{p}}}` in its query part", r.name, p = r.params[i].name));
            bad = true;
        }
        // a route with a required query key is fallible -- a link without the key falls
        // through -- so only a route that matches on its segments alone claims the shape
        let r_sure = !bad && r.query.iter().all(|q| q.param >= 0 && r.params[q.param as usize].has_def);
        if !bad && shapes.contains(&shape(r)) {
            d.error(r.path_loc, format!("route '{}' has the same path shape as an earlier route, which would always be matched first", r.name));
        } else if r_sure {
            shapes.insert(shape(r));
        }
    }

    // A route whose every segment swallows what a later route's would match makes that one
    // unreachable: only the provable case is refused.
    for a in 0..f.routes.len() {
        let ra = &f.routes[a];
        if !ra.has_path || ra.segs.is_empty() {
            continue;
        }
        if !ra.query.iter().all(|q| q.param >= 0 && ra.params[q.param as usize].has_def) {
            continue;
        }
        for rb in &f.routes[a + 1..] {
            if !rb.has_path || rb.segs.len() != ra.segs.len() {
                continue;
            }
            let all = ra.segs.iter().zip(&rb.segs).all(|(sa, sb)| {
                if sa.hole {
                    sa.param >= 0 && (ra.params[sa.param as usize].ty.kind == TypeKind::String || (ra.params[sa.param as usize].ty.kind == TypeKind::Real && sb.hole && sb.param >= 0 && rb.params[sb.param as usize].ty.kind == TypeKind::Int))
                } else {
                    !sb.hole && sa.text == sb.text
                }
            });
            if all {
                d.error(rb.path_loc, format!("route '{}' can never be reached: '{}' is matched first, and its path takes everything this one's would", rb.name, ra.name));
            }
        }
    }

    // a popup's `over`: a route of this table, with no popup of its own, whose parameters
    // this one has by name
    for r in &f.routes {
        if r.over.is_empty() {
            continue;
        }
        let Some(o) = f.find(&r.over) else {
            d.error(r.over_loc, format!("route '{}' opens over '{}', which is no route of {}", r.name, r.over, f.name));
            continue;
        };
        if o.popup {
            d.error(r.over_loc, format!("route '{}' opens over '{}', which is a popup too; `over` names the page underneath", r.name, r.over));
        }
        for op in &o.params {
            let same = r.params.iter().rfind(|p| p.name == op.name);
            match same {
                Some(s) if s.ty != op.ty => {
                    d.error(r.over_loc, format!("route '{}' opens over '{}', and both take '{}' but of different types; a link passes it on by name, so the types have to agree", r.name, r.over, op.name));
                }
                None if !op.has_def => {
                    d.error(r.over_loc, format!("route '{}' opens over '{}', which takes '{}'; give '{}' a parameter of that name and type, which a link passes on", r.name, r.over, op.name, r.name));
                }
                _ => {}
            }
        }
    }
    !d.failed()
}

// ---- lowering ----

/// The DIL spelling of a parameter's type.
pub fn nav_dil_type(t: &Type) -> String {
    match t.kind {
        TypeKind::Int => "int".into(),
        TypeKind::Real => "real".into(),
        TypeKind::Bool => "bool".into(),
        TypeKind::Color => "color".into(),
        TypeKind::String => "string".into(),
        TypeKind::List => {
            if t.elem.as_ref().is_some_and(|e| e.kind == TypeKind::Int) { "list<int>".into() } else { "list<string>".into() }
        }
        TypeKind::Named | TypeKind::Enum | TypeKind::Struct => t.name.clone(),
        _ => "int".into(),
    }
}

/// The Rust type a parameter is held in (DIL's nav_cxx_value).
pub fn nav_rust_value(t: &Type) -> String {
    match t.kind {
        TypeKind::Int => "i32".into(),
        TypeKind::Real => "f64".into(),
        TypeKind::Bool => "bool".into(),
        TypeKind::Color => "Color".into(),
        TypeKind::String => "String".into(),
        TypeKind::List => {
            if t.elem.as_ref().is_some_and(|e| e.kind == TypeKind::Int) { "Vec<i32>".into() } else { "Vec<String>".into() }
        }
        TypeKind::Named | TypeKind::Enum | TypeKind::Struct => t.name.clone(),
        _ => "i32".into(),
    }
}

/// A Rust string literal.
pub(crate) fn rs_str(s: &str) -> String {
    format!("{s:?}")
}

fn params_decl(r: &NavRoute) -> String {
    r.params.iter().map(|p| if p.has_def { format!("{}: {} = {}", p.name, nav_dil_type(&p.ty), p.def_dil) } else { format!("{}: {}", p.name, nav_dil_type(&p.ty)) }).collect::<Vec<_>>().join(", ")
}

/// A parameter's name in a native body (the emitter's for a global's function).
fn pn(name: &str) -> String {
    crate::emit::snake(name)
}

/// The arguments a route's signal takes from the function's own parameters, cloned.
fn params_args(r: &NavRoute) -> String {
    r.params.iter().map(|p| format!("{}.clone(), ", pn(&p.name))).collect()
}

/// The locals a matched link or a persisted line is read into, a defaulted one starting
/// at its default.
fn locals(o: &mut String, r: &NavRoute, pad: &str) {
    for (i, p) in r.params.iter().enumerate() {
        let start = if p.has_def { p.def_rs.clone() } else { "Default::default()".to_string() };
        o.push_str(&format!("{pad}let mut a{i}: {} = {start};\n", nav_rust_value(&p.ty)));
    }
}

fn line_count(s: &str) -> i32 {
    1 + s.bytes().filter(|&b| b == b'\n').count() as i32
}

/// The global the file stands for, as .dil text. `links` are the app's LINKS words
/// ("myapp:", "https://example.com/app"); the first is what <route>Url() builds. `map`,
/// when given, collects (overlay line, .nav route line) pairs so a diagnostic over the
/// generated text can point at the route it derives from (0: no route).
pub fn nav_global_text(f: &NavFile, links: &[String], mut map: Option<&mut Vec<(i32, i32)>>) -> String {
    let g = &f.name;
    let e = f.enum_name();
    let mut o = String::new();
    let mut mark = |o: &String, line: i32| {
        if let Some(m) = map.as_deref_mut() {
            m.push((line_count(o), line));
        }
    };
    o.push_str(&format!("// Generated by rdilc from {}. Do not edit.\n", f.source));
    mark(&o, 0);
    for (i, imp) in f.imports.iter().enumerate() {
        if f.import_calls.get(i).copied().unwrap_or(0) != 0 {
            o.push_str(&format!("// {imp} calls {} itself (a routed screen), so it\n// is not imported here -- that would be a cycle -- and its enums and structs\n// are copied in instead: this unit declares them for both.\n{}\n", f.name, f.import_types.get(i).cloned().unwrap_or_default()));
        } else {
            o.push_str(&format!("import {}\n", rs_str(imp)));
        }
    }
    o.push('\n');

    // the enum and the global are the `routes` line's
    mark(&o, f.loc.line);
    o.push_str(&format!("enum {e} {{ none"));
    for r in &f.routes {
        o.push_str(&format!(", {}", r.name));
    }
    o.push_str(" }\n\n");
    o.push_str(&format!(
        "global {g} {{\n    // The newest routed page on a shown stack, `none` while only the stacks'\n    // own first pages show; how many routed pages are up, across every stack.\n    readonly property {e} current: {e}.none\n    readonly property int depth: 0\n    readonly property bool canGoBack: depth > 0\n\n"
    ));

    // A signal per route: what the Navigator's component listens to. mode is 0 open, 1 a
    // fresh instance (`.push()`), 2 replayed (no transition), 3 a fresh copy replayed;
    // target is 0 for the active window's Navigator, else the token of the window
    // `Nav.in(window)` named.
    for r in &f.routes {
        mark(&o, r.loc.line);
        o.push_str(&format!("    signal dilnav_{}(", r.name));
        for (i, p) in r.params.iter().enumerate() {
            o.push_str(&format!("a{i}: {}, ", nav_dil_type(&p.ty)));
        }
        o.push_str("mode: int, target: int)\n");
    }
    mark(&o, 0);
    o.push_str("    signal dilnav_back()\n\n");

    // (a native emit is heard at the top of the next frame: rdil has no statics to call
    // the listeners from, D41)
    for r in &f.routes {
        mark(&o, r.loc.line);
        let args = params_args(r);
        let n = &r.name;
        // the signal's emitter, by the snake_case name rdilc gives every signal
        let emit = crate::emit::snake(&format!("dilnav_{n}"));
        o.push_str(&format!("    function {n}({}) native {{ {g}::{emit}(cx, {args}0, 0); }}\n", params_decl(r)));
        o.push_str(&format!("    function {n}_push({}) native {{ {g}::{emit}(cx, {args}1, 0); }}\n", params_decl(r)));
        // Nav.in(window).book(42): the Navigator in that window, whichever is active
        o.push_str(&format!(
            "    function {n}_in(win: element{}{}) native {{ let dil_t = rdil_ui::navigator::window_token(cx, win); {g}::{emit}(cx, {args}0, dil_t); }}\n",
            if r.params.is_empty() { "" } else { ", " },
            params_decl(r)
        ));
    }

    mark(&o, 0);
    o.push_str(&format!("\n    function back() -> bool native {{\n        let dil_can = rdil_ui::navigator::can_back(cx, {});\n        if dil_can {{\n            {g}::dilnav_back(cx);\n        }}\n        return dil_can;\n    }}\n", rs_str(g)));

    // the prefixes the app links by (LINKS)
    let table: String = links.iter().map(|l| rs_str(l)).collect::<Vec<_>>().join(", ");
    let first = links.first().map_or("\"\"".to_string(), |l| rs_str(l));

    // open(url): straight-line, one block per route with a path, in the order declared
    mark(&o, 0);
    o.push_str(&format!(
        "\n    function open(url: string) -> bool native {{\n        let dil_links: &[&str] = &[{table}];\n        let Some(dil_rest) = rdil_ui::navigator::strip_link(&url, dil_links) else {{\n            return false;\n        }};\n        let mut dil_seg = rdil_ui::navigator::split(&dil_rest, '/');\n        if dil_rest.is_empty() {{\n            dil_seg.clear();\n        }}\n        let dil_q = rdil_ui::navigator::query_of(&url);\n        let _ = &dil_q;\n"
    ));
    for r in &f.routes {
        if !r.has_path || r.segs.is_empty() {
            continue;
        }
        mark(&o, r.loc.line);
        o.push_str(&format!("        // {}: \"{}\"\n        if dil_seg.len() == {}", r.name, r.path, r.segs.len()));
        for (i, s) in r.segs.iter().enumerate() {
            if !s.hole {
                o.push_str(&format!(" && dil_seg[{i}] == {}", rs_str(&s.text)));
            }
        }
        o.push_str(" {\n");
        locals(&mut o, r, "            ");
        o.push_str("            let mut dil_ok = true;\n");
        for (i, s) in r.segs.iter().enumerate() {
            if s.hole {
                o.push_str(&format!("            dil_ok = dil_ok && rdil_ui::navigator::parse_segment(&dil_seg[{i}], &mut a{});\n", s.param));
            }
        }
        for q in &r.query {
            let opt = r.params[q.param as usize].has_def;
            o.push_str(&format!("            {{\n                let dil_got = rdil_ui::navigator::query_get(&dil_q, {}, &mut a{});\n                dil_ok = dil_ok && dil_got >= {};\n            }}\n", rs_str(&q.key), q.param, i32::from(!opt)));
        }
        o.push_str("            if dil_ok {\n");
        // a popup over a page: the page first, its parameters taken by name
        if let Some(over) = (!r.over.is_empty()).then(|| f.find(&r.over)).flatten() {
            o.push_str(&format!("                {g}::{}(cx, ", crate::emit::snake(&format!("dilnav_{}", over.name))));
            for op in &over.params {
                let at = r.params.iter().rposition(|p| p.name == op.name && p.ty == op.ty);
                o.push_str(&match at {
                    Some(at) => format!("a{at}.clone(), "),
                    None => format!("{}, ", op.def_rs),
                });
            }
            o.push_str("0, 0);\n");
        }
        o.push_str(&format!("                {g}::{}(cx, ", crate::emit::snake(&format!("dilnav_{}", r.name))));
        for i in 0..r.params.len() {
            o.push_str(&format!("a{i}, "));
        }
        o.push_str("0, 0);\n                return true;\n            }\n        }\n");
    }
    mark(&o, 0);
    o.push_str("        return false;\n    }\n");

    // <route>Url(...): the first LINKS form of a route's path
    for r in &f.routes {
        if !r.has_path || r.segs.is_empty() {
            continue;
        }
        mark(&o, r.loc.line);
        // pure: a binding may build a link (`text: Nav.bookUrl(id)`)
        o.push_str(&format!("\n    function {}Url({}) -> string reads() native {{\n        let mut dil_p = String::new();\n", r.name, params_decl(r)));
        for (i, s) in r.segs.iter().enumerate() {
            if i > 0 {
                o.push_str("        dil_p.push('/');\n");
            }
            if s.hole {
                // an empty value is a bare '%', the way a persisted list writes an empty
                // element: parse_segment reads '%' back as "", and a real "%" is "%25"
                o.push_str(&format!(
                    "        {{\n            let dil_s = rdil_ui::navigator::text(&{});\n            dil_p += if dil_s.is_empty() {{ \"%\" }} else {{ &dil_s }};\n        }}\n",
                    pn(&r.params[s.param as usize].name)
                ));
            } else {
                o.push_str(&format!("        dil_p += {};\n", rs_str(&s.text)));
            }
        }
        if !r.query.is_empty() {
            o.push_str("        let mut dil_q = String::new();\n");
            for q in &r.query {
                o.push_str(&format!("        rdil_ui::navigator::query_put(&mut dil_q, {}, &{});\n", rs_str(&q.key), pn(&r.params[q.param as usize].name)));
            }
            o.push_str("        if !dil_q.is_empty() {\n            dil_p.push('?');\n            dil_p += &dil_q;\n        }\n");
        }
        o.push_str(&format!("        return rdil_ui::navigator::link({first}, &dil_p);\n    }}\n"));
    }

    // one persisted line back into its route, replayed: what a Navigator with `persist`
    // does with each line it wrote, at start
    mark(&o, 0);
    o.push_str("\n    function dilnav_replay(line: string) -> bool native {\n        let dil_f = rdil_ui::navigator::split(&line, '\\t');\n");
    for r in &f.routes {
        mark(&o, r.loc.line);
        if r.popup {
            continue; // a popup is not persisted: a dialog does not come back after a kill
        }
        // `name+` is a fresh copy (`.push()`) of a held page: replayed as one, mode 3
        o.push_str(&format!("        if (dil_f[0] == {} || dil_f[0] == {}) && dil_f.len() == {} {{\n", rs_str(&r.name), rs_str(&format!("{}+", r.name)), r.params.len() + 1));
        locals(&mut o, r, "            ");
        o.push_str("            if true");
        for i in 0..r.params.len() {
            o.push_str(&format!(" && rdil_ui::navigator::parse(&dil_f[{}], &mut a{i})", i + 1));
        }
        o.push_str(&format!(" {{\n                {g}::{}(cx, ", crate::emit::snake(&format!("dilnav_{}", r.name))));
        for i in 0..r.params.len() {
            o.push_str(&format!("a{i}, "));
        }
        o.push_str(&format!("if dil_f[0].len() > {} {{ 3 }} else {{ 2 }}, 0);\n                return true;\n            }}\n            return false;\n        }}\n", r.name.len()));
    }
    mark(&o, 0);
    o.push_str("        return false;\n    }\n}\n");
    o
}

/// An imported .dil, looked at for the types-only overlay (RN-7): whether it calls the
/// table (`Nav.` anywhere), and the source text of its top-level enums and structs
/// (`native struct` too), each copied whole.
fn scan_import(path: &Path, table: &str) -> (u8, String) {
    let Some(src) = crate::loader::read_file(path) else { return (0, String::new()) };
    let mut d = Diags::new(&path.to_string_lossy());
    let t = crate::lexer::lex(&src, &mut d, Default::default());
    let punct = |k: &Token, s: &str| k.kind == Tok::Punct && k.text == s;
    let calls = (0..t.len().saturating_sub(1)).any(|i| t[i].kind == Tok::Ident && t[i].text == table && punct(&t[i + 1], ".") && !(i > 0 && punct(&t[i - 1], ".")));
    if !calls {
        return (0, String::new());
    }
    let mut text = String::new();
    let mut depth = 0;
    let mut i = 0;
    while i < t.len() {
        let k = &t[i];
        if punct(k, "{") {
            depth += 1;
        } else if punct(k, "}") {
            depth -= 1;
        }
        if depth != 0 || k.kind != Tok::Ident {
            i += 1;
            continue;
        }
        let native = k.text == "native" && i + 1 < t.len() && t[i + 1].kind == Tok::Ident && t[i + 1].text == "struct";
        if !native && k.text != "enum" && k.text != "struct" {
            i += 1;
            continue;
        }
        if !native && (i + 2 >= t.len() || t[i + 1].kind != Tok::Ident || !punct(&t[i + 2], "{")) {
            i += 1;
            continue;
        }
        // to the brace that closes the declaration's first one
        let (mut j, mut open, mut dd) = (i, 0usize, 0);
        while j < t.len() {
            if punct(&t[j], "{") {
                if dd == 0 {
                    open = j;
                }
                dd += 1;
            } else if punct(&t[j], "}") && dd > 0 {
                dd -= 1;
                if dd == 0 {
                    break;
                }
            }
            j += 1;
        }
        if j >= t.len() || open == 0 {
            break;
        }
        text += &src[k.begin..t[j].end];
        text.push('\n');
        i = j + 1; // depth is back to 0 after the closing brace
    }
    (1, text)
}

/// What only the loaded types can say: each enum or struct parameter names one the
/// imports declare, an enum default is one of its values, a struct default is `{}`, and a
/// struct is not a path segment.
pub fn nav_check_types(f: &NavFile, file: &File, d: &mut Diags) -> bool {
    for r in &f.routes {
        for (pi, p) in r.params.iter().enumerate() {
            if p.ty.kind != TypeKind::Named {
                continue;
            }
            let en = file.enums.iter().rfind(|e| e.name == p.ty.name);
            let st = file.structs.iter().rfind(|s| s.name == p.ty.name);
            if en.is_none() && st.is_none() {
                d.error(p.loc, format!("'{}' is declared {}, which is no enum or struct the .nav's imports declare; `import` the .dil that declares it", p.name, p.ty.name));
                continue;
            }
            if let Some(en) = en {
                if p.has_def && p.def_braces {
                    d.error(p.loc, format!("'{}' is the enum {}, whose default is one of its values, as in {}.{}; {{}} is a struct's", p.name, en.name, en.name, en.items.first().map_or("X", |i| i.name.as_str())));
                } else if p.has_def && !p.def_member.is_empty() && !en.items.iter().any(|i| i.name == p.def_member) {
                    let all = en.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ");
                    d.error(p.loc, format!("{} has no value '{}' (it has {all}), so '{}' cannot default to it", en.name, p.def_member, p.name));
                }
                continue;
            }
            let st = st.expect("one of the two");
            if p.has_def && !p.def_braces {
                d.error(p.loc, format!("'{}' is the struct {}, and a struct's default is {{}}", p.name, st.name));
            }
            for g in &r.segs {
                if g.hole && g.param == pi as i32 {
                    d.error(r.path_loc, format!("route '{}': {{{p}}} is the struct {}, and a route's struct parameter goes in the query part of its path: ?{p}={{{p}}} (its fields are dotted onto the key)", r.name, st.name, p = p.name));
                }
            }
        }
    }
    !d.failed()
}

/// Reads, parses and checks one .nav. What is wrong is the returned text, one line a
/// message, with the file's name.
pub fn nav_load(path: &str) -> Result<Rc<NavFile>, String> {
    let Some(src) = crate::loader::read_file(Path::new(path)) else { return Err(format!("rdilc: cannot read {path}\n")) };
    let mut d = Diags::new(path);
    let toks = crate::lexer::lex(&src, &mut d, Default::default());
    let mut f = nav_parse(&toks, &mut d);
    let p = Path::new(path);
    f.source = path.replace('\\', "/");
    f.stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if !d.failed() {
        nav_check(&mut f, &mut d);
    }
    if !d.failed() {
        let dir = p.parent().unwrap_or(Path::new(""));
        let scans: Vec<(u8, String)> = f.imports.iter().map(|i| scan_import(&dir.join(i), &f.name)).collect();
        f.import_calls = scans.iter().map(|s| s.0).collect();
        f.import_types = scans.into_iter().map(|s| s.1).collect();
    }
    if d.failed() {
        return Err(d.items().iter().map(|it| format!("{path}:{}:{}: error: {}\n", it.loc.line, it.loc.col, it.msg)).collect());
    }
    Ok(Rc::new(f))
}

/// Where the lowered global is read from: <dir>/<stem>.nav.dil, an overlay.
pub fn nav_virtual_path(f: &NavFile) -> String {
    let dir = Path::new(&f.source).parent().unwrap_or(Path::new(""));
    dir.join(format!("{}.nav.dil", f.stem)).to_string_lossy().replace('\\', "/")
}
