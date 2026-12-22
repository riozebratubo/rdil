//! A Navigator's back stack, links and persisted lines (DIL's dil_navigator.h / .cpp).
//!
//! What the generated code of a .nav calls: the lowered global's native bodies read links
//! and persisted lines with [`strip_link`], [`split`], [`parse`], [`text`] and the query
//! helpers; the component that writes `Navigator { }` (rdilc's nav lowering) keeps its back
//! stack here -- [`setup`], [`opened`], [`find`], [`back`] -- and controls/nav/navigator.dil
//! hears every StackView change through [`watch`] and runs [`changed`].
//!
//! A Navigator is its control's root item (D42), the registry is the context's (D31), and
//! what DIL calls through a function pointer from inside the frame is a [`Fire`] (D59).
//! Where DIL asks which window was pressed in last, rdil asks which one is active (the
//! window a press activates).

use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::ItemId;
use crate::values::Color;
use crate::window::WindowId;

// ---- links and persisted lines ----

/// `s` starts with the link prefix `p`: ignoring case through its scheme and host, which
/// are case-blind, and exactly from the path on. A prefix that is only a scheme ("myapp:")
/// is case-blind throughout.
fn starts_link(s: &str, p: &str) -> bool {
    let (s, pb) = (s.as_bytes(), p.as_bytes());
    let mut blind = pb.len();
    if let Some(sep) = p.find("://")
        && let Some(slash) = p[sep + 3..].find('/')
    {
        blind = sep + 3 + slash;
    }
    for (i, &c) in pb.iter().enumerate() {
        if i >= s.len() {
            return false;
        }
        let same = if i < blind { s[i].eq_ignore_ascii_case(&c) } else { s[i] == c };
        if !same {
            return false;
        }
    }
    true
}

/// "myapp:" or "https:" at the front: letters, digits, + - . then ':'.
fn has_scheme(s: &str) -> bool {
    for (i, c) in s.bytes().enumerate() {
        if c == b':' {
            return i > 0;
        }
        let ok = c.is_ascii_alphabetic() || (i > 0 && (c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.')));
        if !ok {
            return false;
        }
    }
    false
}

/// The path of a link the app is opened by: what follows one of `prefixes` (the app's
/// LINKS), or a bare path; None for a link of another scheme.
pub fn strip_link(url: &str, prefixes: &[&str]) -> Option<String> {
    let u = &url[..url.find(['?', '#']).unwrap_or(url.len())];
    for p in prefixes {
        if p.is_empty() || !starts_link(u, p) {
            continue;
        }
        if p.ends_with(':') {
            // a scheme of the app's own: what follows, past an optional "//"
            let r = &u[p.len()..];
            let r = r.strip_prefix("//").unwrap_or(r);
            return Some(r.trim_matches('/').to_string());
        }
        // https://host/prefix: the next character ends the prefix or is a '/'
        if u.len() > p.len() && u.as_bytes()[p.len()] != b'/' && !p.ends_with('/') {
            continue;
        }
        return Some(u[p.len()..].trim_matches('/').to_string());
    }
    if has_scheme(u) {
        return None;
    }
    Some(u.trim_matches('/').to_string())
}

/// `path` cut at every `sep`: always one piece at least.
pub fn split(path: &str, sep: char) -> Vec<String> {
    path.split(sep).map(str::to_string).collect()
}

fn hex_digit(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// A real as a link or a persisted line writes it, read strictly: an optional sign, digits
/// with an optional fraction, an optional exponent -- and finite.
fn plain_real(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && matches!(b[i], b'-' | b'+') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        i += 1;
        if i < b.len() && matches!(b[i], b'-' | b'+') {
            i += 1;
        }
        let mut exp = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            exp += 1;
        }
        if exp == 0 {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let d: f64 = s.parse().ok()?;
    d.is_finite().then_some(d)
}

/// A string as a path segment or a persisted field: unreserved characters as they are,
/// every other byte %XX.
fn encode(v: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(v.len());
    for c in v.bytes() {
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~') {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 15) as usize] as char);
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        if i + 2 >= b.len() {
            return None; // a '%' needs two hex digits after it
        }
        out.push(hex_digit(b[i + 1])? * 16 + hex_digit(b[i + 2])?);
        i += 3;
    }
    String::from_utf8(out).ok()
}

/// The query part of a link: its `key=value` items, keys decoded, values as written.
pub type QueryItems = Vec<(String, String)>;

/// A value a route passes: what a link and a persisted line write it as, and read it back
/// from. Every parameter type a .nav allows is one; rdilc writes it for a .dil's enums and
/// for structs of such values.
pub trait NavValue: Sized {
    fn nav_text(&self) -> String;
    fn nav_parse(s: &str) -> Option<Self>;
    /// As a whole path segment: an empty string travels as a bare '%'.
    fn nav_parse_segment(s: &str) -> Option<Self> {
        Self::nav_parse(s)
    }
    /// `key=text` onto a query: a struct puts each field, its name dotted onto the key.
    fn nav_query_put(&self, q: &mut String, key: &str) {
        if !q.is_empty() {
            q.push('&');
        }
        q.push_str(&query_key(key));
        q.push('=');
        q.push_str(&self.nav_text());
    }
    /// 1 read, 0 not there, -1 there and not readable.
    fn nav_query_get(q: &QueryItems, key: &str, v: &mut Self) -> i32 {
        match q.iter().find(|kv| kv.0 == key) {
            None => 0,
            Some(kv) => match Self::nav_parse(&kv.1) {
                Some(x) => {
                    *v = x;
                    1
                }
                None => -1,
            },
        }
    }
}

impl NavValue for i32 {
    fn nav_text(&self) -> String {
        self.to_string()
    }
    fn nav_parse(s: &str) -> Option<i32> {
        if s.is_empty() || s.len() > 11 {
            return None;
        }
        // a sign either way, as a real takes one
        let (neg, digits) = match s.as_bytes()[0] {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let n: i64 = digits.parse().ok()?;
        i32::try_from(if neg { -n } else { n }).ok()
    }
}

impl NavValue for f32 {
    fn nav_text(&self) -> String {
        format_g(f64::from(*self), 9)
    }
    fn nav_parse(s: &str) -> Option<f32> {
        let d = plain_real(s)?;
        (d.abs() <= f64::from(f32::MAX)).then_some(d as f32)
    }
}

impl NavValue for f64 {
    /// The fewest digits that read back as the same double.
    fn nav_text(&self) -> String {
        for digits in 15..=17 {
            let t = format_g(*self, digits);
            if t.parse::<f64>().ok() == Some(*self) {
                return t;
            }
        }
        format_g(*self, 17)
    }
    fn nav_parse(s: &str) -> Option<f64> {
        plain_real(s)
    }
}

impl NavValue for bool {
    fn nav_text(&self) -> String {
        if *self { "true" } else { "false" }.to_string()
    }
    fn nav_parse(s: &str) -> Option<bool> {
        match s {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }
}

impl NavValue for Color {
    fn nav_text(&self) -> String {
        let p = self.u32(); // 0xAABBGGRR
        format!("{:02x}{:02x}{:02x}{:02x}", p & 0xFF, (p >> 8) & 0xFF, (p >> 16) & 0xFF, p >> 24)
    }
    fn nav_parse(s: &str) -> Option<Color> {
        let h = s.strip_prefix("%23").filter(|_| s.len() > 3).or_else(|| s.strip_prefix('#')).unwrap_or(s);
        if h.len() != 6 && h.len() != 8 {
            return None;
        }
        let mut x: u32 = 0;
        for c in h.bytes() {
            x = (x << 4) | u32::from(hex_digit(c)?);
        }
        let rgba = if h.len() == 6 { (x << 8) | 0xFF } else { x };
        Some(Color::rgba((rgba >> 24) as u8, (rgba >> 16) as u8, (rgba >> 8) as u8, rgba as u8))
    }
}

impl NavValue for String {
    fn nav_text(&self) -> String {
        encode(self)
    }
    fn nav_parse(s: &str) -> Option<String> {
        decode(s)
    }
    fn nav_parse_segment(s: &str) -> Option<String> {
        if s == "%" { Some(String::new()) } else { decode(s) }
    }
}

impl NavValue for Vec<i32> {
    fn nav_text(&self) -> String {
        self.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
    }
    fn nav_parse(s: &str) -> Option<Vec<i32>> {
        if s.is_empty() {
            return Some(Vec::new());
        }
        s.split(',').map(i32::nav_parse).collect()
    }
}

impl NavValue for Vec<String> {
    fn nav_text(&self) -> String {
        // an empty element as a bare '%': "" alone is the empty list
        self.iter().map(|v| if v.is_empty() { "%".to_string() } else { encode(v) }).collect::<Vec<_>>().join(",")
    }
    fn nav_parse(s: &str) -> Option<Vec<String>> {
        if s.is_empty() {
            return Some(Vec::new());
        }
        s.split(',').map(|p| if p == "%" { Some(String::new()) } else { decode(p) }).collect()
    }
}

/// C's `%.*g`: `digits` significant digits, the shorter of fixed and exponent forms.
fn format_g(v: f64, digits: usize) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    if !v.is_finite() {
        return if v.is_nan() { "nan".into() } else if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let e = format!("{:.*e}", digits.saturating_sub(1), v);
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if exp < -4 || exp >= digits as i32 {
        format!("{}e{}{:02}", trim(mant), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        trim(&format!("{:.*}", (digits as i32 - 1 - exp).max(0) as usize, v))
    }
}

/// A .nav's color default: "#rrggbb" or "#rrggbbaa" (checked when the .nav was read).
pub fn color_of(s: &str) -> Color {
    Color::nav_parse(s).unwrap_or_default()
}

pub fn text<T: NavValue>(v: &T) -> String {
    v.nav_text()
}

/// Into `v` when `s` reads as one.
pub fn parse<T: NavValue>(s: &str, v: &mut T) -> bool {
    match T::nav_parse(s) {
        Some(x) => {
            *v = x;
            true
        }
        None => false,
    }
}

pub fn parse_segment<T: NavValue>(s: &str, v: &mut T) -> bool {
    match T::nav_parse_segment(s) {
        Some(x) => {
            *v = x;
            true
        }
        None => false,
    }
}

pub fn query_put<T: NavValue>(q: &mut String, key: &str, v: &T) {
    v.nav_query_put(q, key);
}

pub fn query_get<T: NavValue>(q: &QueryItems, key: &str, v: &mut T) -> i32 {
    T::nav_query_get(q, key, v)
}

/// A link to `path`: the app's first LINKS prefix before it.
pub fn link(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        return path.to_string();
    }
    if prefix.ends_with(':') {
        return format!("{prefix}//{path}");
    }
    if prefix.ends_with('/') {
        return format!("{prefix}{path}");
    }
    format!("{prefix}/{path}")
}

/// The query part of `url`: its items, keys decoded.
pub fn query_of(url: &str) -> QueryItems {
    let Some(q) = url.find('?') else { return Vec::new() };
    let end = url[q..].find('#').map_or(url.len(), |e| q + e);
    url[q + 1..end]
        .split('&')
        .filter(|it| !it.is_empty())
        .map(|it| {
            let (key, val) = it.split_once('=').unwrap_or((it, ""));
            (decode(key).unwrap_or_else(|| key.to_string()), val.to_string())
        })
        .collect()
}

/// A query key as a link writes it: its dots kept (a struct's fields), the rest a string's
/// encoding.
pub fn query_key(key: &str) -> String {
    key.split('.').map(encode).collect::<Vec<_>>().join(".")
}

/// A struct's fields, each under `prefix.field`: what rdilc writes for a struct a route
/// passes (DIL's dil_visit_fields over nav_query_put).
pub fn dotted(prefix: &str, field: &str) -> String {
    if prefix.is_empty() { field.to_string() } else { format!("{prefix}.{field}") }
}

/// A struct's text: its fields as a query, encoded as a string is.
pub fn struct_text(put: impl FnOnce(&mut String)) -> String {
    let mut q = String::new();
    put(&mut q);
    encode(&q)
}

/// A struct read back from its text: the fields from the query it decodes to.
pub fn struct_parse(text: &str, get: impl FnOnce(&QueryItems) -> i32) -> bool {
    let Some(q) = decode(text) else { return false };
    get(&query_of(&format!("?{q}"))) >= 0
}

// ---- the Navigator ----

#[derive(Clone, Debug, Default)]
struct Entry {
    route: i32,
    page: Option<ItemId>,
    /// which managed stack it is on (-1: a popup's)
    k: i32,
    /// the page's root when the Navigator created it
    made: Option<ItemId>,
    /// its persisted form
    line: String,
    /// a popup route's: the popup control's root, open while it is up
    popup: Option<ItemId>,
}

struct Nav {
    owner: ItemId,
    poke: Option<Fire>,
    table: String,
    stacks: Vec<ItemId>,
    persist: bool,
    ready: bool,
    publish: Option<fn(&mut Cx, i32, i32)>,
    /// oldest first
    entries: Vec<Entry>,
    current: i32,
    depth: i32,
    /// what was persisted last, to write only a change
    saved: String,
    /// where it is written: its window
    item: Option<ItemId>,
    /// the page the last route made, for the generated code to push
    made: Option<ItemId>,
    /// frames a route has waited for the stacks to be built
    held: i32,
}

/// A held route, sent again.
type Again = Box<dyn FnOnce(&mut Cx)>;

/// The context's Navigators and the window tokens `Nav.in(window)` gave out.
#[derive(Default)]
pub(crate) struct Navigators {
    navs: Vec<Nav>,
    tokens: Vec<(i32, WindowId)>,
    next_token: i32,
    /// a popup route's entry exists: each frame asks whether it closed
    popups: bool,
    /// routes held until their stacks are built, sent again at the next frame's start
    held: Vec<Again>,
}

fn find_nav(cx: &Cx, owner: ItemId) -> Option<usize> {
    cx.navigators.navs.iter().position(|n| n.owner == owner)
}

fn nav_for(cx: &mut Cx, owner: ItemId) -> usize {
    if let Some(i) = find_nav(cx, owner) {
        return i;
    }
    cx.navigators.navs.push(Nav { owner, poke: None, table: String::new(), stacks: Vec::new(), persist: false, ready: false, publish: None, entries: Vec::new(), current: -1, depth: -1, saved: String::new(), item: None, made: None, held: 0 });
    cx.navigators.navs.len() - 1
}

fn state_key(table: &str) -> String {
    format!("dil.nav.{table}")
}

/// Android keeps a persisting Navigator's text in the activity's saved state: a task the
/// system killed comes back where it was; one the user swiped away starts fresh. One block
/// per table: "@Nav\n<lines>\n".
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn save_all(cx: &Cx) -> Vec<u8> {
    let mut out = String::new();
    for n in cx.navigators.navs.iter().filter(|n| n.persist && n.ready) {
        out.push('@');
        out += &n.table;
        out.push('\n');
        out += &n.saved;
        if !n.saved.is_empty() && !n.saved.ends_with('\n') {
            out.push('\n');
        }
    }
    out.into_bytes()
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn restored_for(cx: &Cx, table: &str) -> String {
    let all = String::from_utf8_lossy(crate::settings::restored_state(cx)).into_owned();
    let head = format!("@{table}");
    let (mut out, mut inside) = (String::new(), false);
    for l in all.split('\n') {
        if l.starts_with('@') {
            inside = l == head;
            continue;
        }
        if inside && !l.is_empty() {
            out += l;
            out.push('\n');
        }
    }
    out
}

fn write_persisted(cx: &mut Cx, i: usize) {
    let n = &cx.navigators.navs[i];
    if !n.persist || !n.ready {
        return;
    }
    let text: String = n.entries.iter().map(|e| format!("{}\n", e.line)).collect();
    if text == n.saved {
        return;
    }
    let table = n.table.clone();
    cx.navigators.navs[i].saved = text.clone();
    if cfg!(target_os = "android") {
        crate::settings::set_state_saver(cx, Some(save_all));
    } else {
        crate::settings::set_string(cx, &state_key(&table), &text);
    }
}

fn shown_k(cx: &Cx, n: &Nav, k: i32) -> bool {
    k >= 0 && (k as usize) < n.stacks.len() && crate::nav::stack_shown(cx, n.stacks[k as usize])
}

/// A made instance still there: not destroyed, not on its way out.
fn alive(cx: &Cx, made: Option<ItemId>) -> bool {
    made.is_some_and(|m| cx.tree.valid_handle(Some(m)) && cx.tree.rooted.get(&m).is_some_and(|r| !r.dying))
}

/// A popup route's page is an instance the Navigator made, and the Popup lives in it: once
/// that instance is gone, the popup is not asked anything.
fn popup_alive(cx: &Cx, e: &Entry) -> bool {
    e.popup.is_some() && alive(cx, e.made)
}

fn popup_open(cx: &Cx, e: &Entry) -> bool {
    popup_alive(cx, e) && e.popup.is_some_and(|p| crate::popup::popup_open_of(cx, p))
}

fn entry_shown(cx: &Cx, n: &Nav, e: &Entry) -> bool {
    if e.popup.is_some() { popup_open(cx, e) } else { shown_k(cx, n, e.k) }
}

/// The newest entry on a stack that is shown (or a popup that is open).
fn newest_shown(cx: &Cx, n: &Nav) -> Option<usize> {
    (0..n.entries.len()).rev().find(|&i| entry_shown(cx, n, &n.entries[i]))
}

fn window_root_of(cx: &Cx, n: &Nav) -> WindowId {
    crate::window::window_of(cx, n.item).unwrap_or(WindowId::MAIN)
}

/// Whether `n` is its table's active Navigator: the only one, or the one in the active
/// window, or -- when no Navigator of the table is there -- the main window's.
fn is_active(cx: &Cx, i: usize) -> bool {
    let n = &cx.navigators.navs[i];
    let same = cx.navigators.navs.iter().filter(|o| o.ready && o.table == n.table).count();
    if same <= 1 {
        return true;
    }
    let last = cx.windows.active_id();
    let any = cx.navigators.navs.iter().any(|o| o.ready && o.table == n.table && window_root_of(cx, o) == last);
    if any {
        return window_root_of(cx, n) == last;
    }
    window_root_of(cx, n) == WindowId::MAIN
}

fn publish(cx: &mut Cx, i: usize) {
    if !is_active(cx, i) {
        return; // `current` and `depth` follow the active window's Navigator
    }
    let n = &cx.navigators.navs[i];
    let cur = newest_shown(cx, n).map_or(0, |at| n.entries[at].route);
    let dep = n.entries.len() as i32;
    if cur == n.current && dep == n.depth {
        return;
    }
    let f = n.publish;
    let n = &mut cx.navigators.navs[i];
    n.current = cur;
    n.depth = dep;
    if let Some(f) = f {
        f(cx, cur, dep);
    }
}

fn sliding_out(cx: &Cx, n: &Nav, page: Option<ItemId>) -> bool {
    page.is_some() && n.stacks.iter().any(|&s| crate::nav::stack_leaving(cx, s) == page)
}

/// The pop itself, the gates already passed: the newest shown entry goes.
fn back_pop(cx: &mut Cx, d: Dispatch<'_>, i: usize) -> bool {
    let n = &cx.navigators.navs[i];
    if !n.ready {
        return false;
    }
    let Some(at) = newest_shown(cx, n) else { return false };
    let e = n.entries[at].clone();
    if let Some(p) = e.popup {
        if !popup_alive(cx, &e) {
            return false;
        }
        crate::popup::close_popup_of(cx, d, p); // its closing drops the entry
        return true;
    }
    let stack = n.stacks[e.k as usize];
    // something the app pushed by hand is over the routed page: the stack's own Back has it
    if crate::nav::stack_top(cx, stack) != e.page {
        return false;
    }
    stack_or_page_back(cx, d, stack, e.page)
}

/// The page has the first word (an editor with unsaved changes keeps the key), then the
/// stack pops it.
fn stack_or_page_back(cx: &mut Cx, d: Dispatch<'_>, stack: ItemId, page: Option<ItemId>) -> bool {
    if let Some(p) = page
        && crate::focus::ask_screen_back_of(cx, &mut *d, p)
    {
        return true;
    }
    crate::nav::stack_back(cx, d, stack)
}

/// Back and Escape, after a popup and a swiped row and before a plain StackView: the
/// active window's Navigators first, then the newest (DIL's kBackRankNav).
pub(crate) fn back_key(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    let count = cx.navigators.navs.len();
    for active in [true, false] {
        for i in (0..count).rev() {
            if i < cx.navigators.navs.len() && is_active(cx, i) == active && back_pop(cx, &mut *d, i) {
                return true;
            }
        }
    }
    false
}

/// From navigator.dil: `poke` runs after any StackView changed (a push, a pop, a page taken
/// by another view, a slide that finished, a view gone).
pub fn watch(cx: &mut Cx, nav: ItemId, poke: Fire) {
    let i = nav_for(cx, nav);
    cx.navigators.navs[i].poke = Some(poke);
    crate::nav::stack_watch(cx, nav, poke);
}

pub fn drop_nav(cx: &mut Cx, nav: ItemId) {
    crate::nav::stack_unwatch(cx, nav);
    cx.navigators.navs.retain(|n| n.owner != nav);
}

/// Once, from the first frame or the first route: the stacks it manages, whether it
/// persists, and how `current` and `depth` reach the global. False when it was already.
pub fn setup(cx: &mut Cx, nav: ItemId, table: &str, stacks: &[ItemId], persist: bool, publish_fn: fn(&mut Cx, i32, i32)) -> bool {
    let i = nav_for(cx, nav);
    let n = &mut cx.navigators.navs[i];
    if n.ready {
        return false;
    }
    n.table = table.to_string();
    n.stacks = stacks.to_vec();
    n.persist = persist;
    n.publish = Some(publish_fn);
    n.ready = true;
    if persist && cfg!(target_os = "android") {
        crate::settings::set_state_saver(cx, Some(save_all));
    }
    publish(cx, i);
    true
}

/// Which managed stack holds `page`, and where: (k, index).
pub fn find(cx: &mut Cx, nav: ItemId, page: ItemId) -> Option<(i32, i32)> {
    let i = find_nav(cx, nav)?;
    let stacks = cx.navigators.navs[i].stacks.clone();
    for (k, s) in stacks.into_iter().enumerate() {
        let at = crate::nav::stack_index_of(cx, s, Some(page));
        if at >= 0 {
            return Some((k as i32, at));
        }
    }
    None
}

/// A route served: `page` is up on stack `k` (`made` when the Navigator created it).
pub fn opened(cx: &mut Cx, nav: ItemId, route: i32, page: ItemId, k: i32, made: Option<ItemId>, line: String) {
    let i = nav_for(cx, nav);
    let n = &mut cx.navigators.navs[i];
    if let Some(at) = n.entries.iter().position(|e| e.page == Some(page)) {
        let mut e = n.entries.remove(at);
        e.route = route;
        e.k = k;
        e.line = line;
        n.entries.push(e);
    } else {
        // a page popped back to keeps its place in the back stack, but whatever was above
        // it on its stack is gone -- changed() drops those
        n.entries.push(Entry { route, page: Some(page), k, made, line, popup: None });
    }
    write_persisted(cx, i);
    publish(cx, i);
}

/// The page the generated code just made: kept for it to push (DIL hands back a Handle).
pub fn made(cx: &mut Cx, nav: ItemId, page: ItemId) {
    let i = nav_for(cx, nav);
    cx.navigators.navs[i].made = Some(page);
}

pub fn last_made(cx: &Cx, nav: ItemId) -> Option<ItemId> {
    find_nav(cx, nav).and_then(|i| cx.navigators.navs[i].made)
}

/// Whether the managed stacks are built: a route served before they are is held and asked
/// again next frame (see [`hold`]); built, the count starts again.
pub fn built(cx: &mut Cx, nav: ItemId, all: bool) {
    if all && let Some(i) = find_nav(cx, nav) {
        cx.navigators.navs[i].held = 0;
    }
}

/// A route held until the stacks are built: `again` (the route's signal, sent again) runs
/// at the next frame's start; after 600 frames it is dropped, and said so (DIL's
/// defer_to_frame with a count of its own).
pub fn hold(cx: &mut Cx, nav: ItemId, what: &str, again: Again) {
    let i = nav_for(cx, nav);
    let n = &mut cx.navigators.navs[i];
    n.held += 1;
    if n.held > 600 {
        n.held = 0;
        rdil_core::log::warning("dil", &format!("{what}: dropped after 600 frames; a managed stack never built"));
        return;
    }
    cx.navigators.held.push(again);
    cx.tree.want_next_frame();
}

/// From navigator.dil, after any StackView changed: entries whose page left every stack go,
/// a page the Navigator made is destroyed once it has slid out, and `current` and `depth`
/// follow.
pub fn changed(cx: &mut Cx, nav: ItemId) {
    let Some(i) = find_nav(cx, nav) else { return };
    let mut waiting = false;
    let mut at = 0;
    while at < cx.navigators.navs[i].entries.len() {
        let e = cx.navigators.navs[i].entries[at].clone();
        if e.popup.is_some() {
            if popup_open(cx, &e) {
                at += 1;
                continue;
            }
            if alive(cx, e.made) {
                cx.tree.destroy_instance(e.made);
            }
            cx.navigators.navs[i].entries.remove(at);
            continue;
        }
        if let Some((k, _)) = e.page.and_then(|p| find(cx, nav, p)) {
            cx.navigators.navs[i].entries[at].k = k; // a page the app moved to another stack is still one entry
            at += 1;
            continue;
        }
        // off every stack: a page the Navigator made is destroyed, but not while it is
        // still sliding out of the picture
        if alive(cx, e.made) {
            if sliding_out(cx, &cx.navigators.navs[i], e.page) {
                waiting = true;
                at += 1;
                continue;
            }
            cx.tree.destroy_instance(e.made);
        }
        cx.navigators.navs[i].entries.remove(at);
    }
    if waiting {
        cx.tree.want_next_frame();
    }
    cx.navigators.popups = cx.navigators.navs.iter().any(|n| n.entries.iter().any(|e| e.popup.is_some()));
    write_persisted(cx, i);
    publish(cx, i);
}

/// Each frame: the routes held for their stacks are sent again, and while a popup route is
/// up, one that closed lets its Navigator drop it (DIL's popup closed() pokes the control).
pub(crate) fn frame(cx: &mut Cx) {
    for again in std::mem::take(&mut cx.navigators.held) {
        again(cx);
    }
    if !cx.navigators.popups {
        return;
    }
    let closed: Vec<ItemId> = cx.navigators.navs.iter().filter(|n| n.entries.iter().any(|e| e.popup.is_some() && !popup_open(cx, e))).map(|n| n.owner).collect();
    for nav in closed {
        changed(cx, nav);
    }
}

/// `Nav.back()`: whether the active Navigator has a routed page (or popup) to go back from.
pub fn can_back(cx: &Cx, table: &str) -> bool {
    for (i, n) in cx.navigators.navs.iter().enumerate() {
        if !n.ready || n.table != table || !is_active(cx, i) {
            continue;
        }
        if let Some(at) = newest_shown(cx, n) {
            let e = &n.entries[at];
            if e.popup.is_some() || crate::nav::stack_top(cx, n.stacks[e.k as usize]) == e.page {
                return true;
            }
        }
    }
    false
}

/// The table's back signal, heard by every Navigator serving it: only the active window's
/// answers.
pub fn back(cx: &mut Cx, d: Dispatch<'_>, nav: ItemId) -> bool {
    let Some(i) = find_nav(cx, nav) else { return false };
    if !cx.navigators.navs[i].ready || !is_active(cx, i) {
        return false;
    }
    back_pop(cx, d, i)
}

/// What a persisting Navigator wrote last time, a line a route.
pub fn saved(cx: &mut Cx, nav: ItemId) -> String {
    let Some(i) = find_nav(cx, nav) else { return String::new() };
    let n = &cx.navigators.navs[i];
    if !n.persist {
        return String::new();
    }
    let table = n.table.clone();
    if cfg!(target_os = "android") { restored_for(cx, &table) } else { crate::settings::get_string(cx, &state_key(&table), "") }
}

pub fn depth(cx: &Cx, nav: ItemId) -> i32 {
    find_nav(cx, nav).map_or(0, |i| cx.navigators.navs[i].entries.len() as i32)
}

pub fn route_at(cx: &Cx, nav: ItemId, index: i32) -> i32 {
    find_nav(cx, nav).and_then(|i| cx.navigators.navs[i].entries.get(usize::try_from(index).ok()?)).map_or(0, |e| e.route)
}

// ---- windows and popup routes ----

fn window_live(cx: &Cx, w: WindowId) -> bool {
    w == WindowId::MAIN || cx.windows.get(w).is_some()
}

/// `Nav.in(window)`: a number for the window, never given out twice; 0 for none.
pub fn window_token(cx: &mut Cx, window: Option<ItemId>) -> i32 {
    if window.is_none() {
        return 0;
    }
    let Some(w) = crate::window::window_of(cx, window) else { return 0 };
    let live: Vec<(i32, WindowId)> = cx.navigators.tokens.iter().copied().filter(|t| window_live(cx, t.1)).collect();
    cx.navigators.tokens = live;
    if let Some(t) = cx.navigators.tokens.iter().find(|t| t.1 == w) {
        return t.0;
    }
    cx.navigators.next_token += 1;
    let t = cx.navigators.next_token;
    cx.navigators.tokens.push((t, w));
    t
}

/// Where the Navigator is written: its window.
pub fn place(cx: &mut Cx, nav: ItemId, item: ItemId) {
    let i = nav_for(cx, nav);
    cx.navigators.navs[i].item = Some(item);
}

/// Whether this Navigator serves a route sent to `target` (0: the active window's).
pub fn serves(cx: &mut Cx, nav: ItemId, target: i32) -> bool {
    let Some(i) = find_nav(cx, nav) else { return true };
    if target > 0 {
        let Some(&(_, w)) = cx.navigators.tokens.iter().find(|t| t.0 == target) else { return false }; // a window that has gone
        return window_live(cx, w) && window_root_of(cx, &cx.navigators.navs[i]) == w;
    }
    if !is_active(cx, i) {
        return false;
    }
    // the window may have changed since this one last said: say now
    cx.navigators.navs[i].current = -1;
    publish(cx, i);
    true
}

/// A popup route opened: `page` is the instance made, `popup` its Popup control's root.
pub fn opened_popup(cx: &mut Cx, nav: ItemId, route: i32, page: ItemId, popup: ItemId) {
    let i = nav_for(cx, nav);
    cx.navigators.navs[i].entries.push(Entry { route, page: Some(page), k: -1, made: Some(page), line: String::new(), popup: Some(popup) });
    cx.navigators.popups = true;
    publish(cx, i);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_strip_and_split() {
        assert_eq!(strip_link("myapp://book/42?x=1", &["myapp:"]).as_deref(), Some("book/42"));
        assert_eq!(strip_link("MYAPP:book/42/", &["myapp:"]).as_deref(), Some("book/42"));
        assert_eq!(strip_link("https://Example.com/app/book/1", &["https://example.com/app"]).as_deref(), Some("book/1"));
        assert_eq!(strip_link("https://example.com/App/book/1", &["https://example.com/app"]), None);
        assert_eq!(strip_link("https://example.com/apples", &["https://example.com/app"]), None);
        assert_eq!(strip_link("/book/7", &[]).as_deref(), Some("book/7"));
        assert_eq!(strip_link("other:x", &["myapp:"]), None);
        assert_eq!(split("a//b", '/'), ["a", "", "b"]);
    }

    #[test]
    fn values_round_trip() {
        assert_eq!(i32::nav_parse("+5"), Some(5));
        assert_eq!(i32::nav_parse("2147483648"), None);
        assert_eq!(f64::nav_parse("nan"), None);
        assert_eq!(f64::nav_parse("1e3"), Some(1000.0));
        assert_eq!(0.1f64.nav_text(), "0.1");
        assert_eq!(f64::nav_parse(&(1.0f64 / 3.0).nav_text()), Some(1.0 / 3.0));
        assert_eq!(String::from("a b/%").nav_text(), "a%20b%2F%25");
        assert_eq!(String::nav_parse("a%20b%2F%25").as_deref(), Some("a b/%"));
        assert_eq!(String::nav_parse_segment("%").as_deref(), Some(""));
        assert_eq!(vec![String::new(), "x".into()].nav_text(), "%,x");
        assert_eq!(Vec::<String>::nav_parse("%,x"), Some(vec![String::new(), "x".into()]));
        let c = Color::nav_parse("#336699").expect("a colour");
        assert_eq!(c.nav_text(), "336699ff");
        assert_eq!(Color::nav_parse("%23336699"), Some(c));
        let q = query_of("x://a?page=3&f.from=7&f.tags=a%20b,c#top");
        let mut p = 0;
        assert_eq!(query_get(&q, "page", &mut p), 1);
        assert_eq!(p, 3);
        assert_eq!(query_get(&q, "nope", &mut p), 0);
        let mut s = String::new();
        query_put(&mut s, "f.tags", &vec!["a b".to_string(), "c".into()]);
        assert_eq!(s, "f.tags=a%20b,c");
        assert_eq!(link("myapp:", "book/1"), "myapp://book/1");
        assert_eq!(link("https://x/app", "book/1"), "https://x/app/book/1");
    }
}
