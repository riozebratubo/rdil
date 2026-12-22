//! The selector engine (dil_test_find.h / .cpp). See [`crate::screen::Screen::find`].
//!
//! A selector is one or more compound parts joined by combinators:
//!
//! ```text
//!   #id          the element with that id, from rdilc's --hooks id table (a *named*,
//!                non-repeated element only -- one inside a `for` or a Repeater has no
//!                single instance the table can name)
//!   #card/save   `save` inside the instance `card`, and so on down
//!   Button       an item of that type or of a component built on it, as `is` -- a
//!                `MyButton : Button` matches `Button`
//!   *            any item
//!   Button{text='OK', checked=true}
//!                ...whose properties read so: a component's declared ones, an element's
//!                own (rdil_ui::reflect's element tables, lengths in dp), or a Text's
//!                text. Values compare as text: 3, 0.5, true, #rrggbb, a string without
//!                its quotes
//!   :nth(n)      after a part: the n-th (0-based) of what that part matched, in tree
//!                order -- `#list > Label:nth(3)` is the fourth
//!   role:Kind    Accessible.role, spelled as Accessible.* spells it
//!   name:'text'  Accessible.name, matched exactly
//!   text:'text'  a Text whose text is this, matched exactly
//!
//!   A > B        a B that is a child of an A
//!   A B          a B anywhere under an A
//! ```
//!
//! Everything but `#id` walks the live tree, skipping what is invisible (and everything
//! under it). Type names and `{prop=}` need a build with reflection (`rdilc --hooks`): the
//! generated constructors tag each item with its type names.
//!
//! `role:` and `name:` match what an element's Accessible.* says, which rdilc keeps only in
//! a build with accessibility (`--accessibility`, the `accessibility` feature): without it
//! they match nothing.

use crate::runner::{Loc, fail};
use crate::show::quote;
use rdil_ui::reflect::{CompRef, ItemPropInfo, Reflect, Value, common_props, element_props, value_text};
use rdil_ui::{Cx, ItemId, Rect, Tree};

/// One match, or none: what `Screen::find()` returns. A missing match is not a failure by
/// itself -- it fails at the first use, so a chain like `s.find("#save").rect(&mut s)`
/// names the selector in its message rather than a check somewhere else.
#[derive(Clone, Debug)]
pub struct Found {
    item: Option<ItemId>,
    selector: String,
}

/// The component a search starts in, when there is one that reflection reaches: the
/// screen itself, which is not in the context's store.
pub type Top<'a> = Option<&'a dyn Reflect>;

#[track_caller]
fn here() -> Loc {
    let l = std::panic::Location::caller();
    Loc { file: l.file(), line: l.line() }
}

impl Found {
    pub fn new(item: Option<ItemId>, selector: &str) -> Found {
        Found { item, selector: selector.to_string() }
    }

    pub fn valid(&self) -> bool {
        self.item.is_some()
    }

    pub fn item(&self) -> Option<ItemId> {
        self.item
    }

    pub fn selector(&self) -> &str {
        &self.selector
    }

    // Every one of these is a checked failure -- not a panic -- on a Found that matched
    // nothing, naming the selector, and answers a harmless default so the rest of the
    // test does not also fault.
    #[track_caller]
    fn must(&self) -> Option<ItemId> {
        if self.item.is_none() {
            fail(&format!("no element matches {}", quote(&self.selector)), here());
        }
        self.item
    }

    #[track_caller]
    pub fn visible(&self, tree: &Tree) -> bool {
        self.must().and_then(|it| tree.get(it)).is_some_and(|n| n.visible)
    }

    #[track_caller]
    pub fn enabled(&self, tree: &Tree) -> bool {
        self.must().and_then(|it| tree.get(it)).is_some_and(|n| n.enabled)
    }

    /// Screen px, as an item's frame already is.
    #[track_caller]
    pub fn rect(&self, tree: &Tree) -> Rect {
        self.must().map_or(Rect::default(), |it| tree.frame(it))
    }

    /// A Text's own text, or the `text` property of a control built on one.
    #[track_caller]
    pub fn text(&self, cx: &mut Cx, top: Top<'_>) -> String {
        let Some(it) = self.must() else { return String::new() };
        if let Some(t) = cx.tree.text(it) {
            return t.text.clone();
        }
        if let Some(v) = read_prop(cx, top, it, "text", 1.0).filter(|v| !v.is_empty()) {
            return v;
        }
        // A control whose root holds its Text (rdil's Label; DIL's is the Text itself), and
        // whose properties reflection cannot reach (the controls are compiled without
        // hooks): the Text it is built on.
        if cx.tree.child_count(it) == 1 {
            if let Some(t) = cx.tree.child_at(it, 0).and_then(|c| cx.tree.text(c)) {
                return t.text.clone();
            }
        }
        String::new()
    }

    /// A property by name, as text (see `{prop=}` above), or "" when the item has none of
    /// that name.
    #[track_caller]
    pub fn prop(&self, cx: &mut Cx, top: Top<'_>, name: &str) -> String {
        let Some(it) = self.must() else { return String::new() };
        read_prop(cx, top, it, name, 1.0).unwrap_or_default()
    }
}

fn shown(tree: &Tree, it: ItemId) -> bool {
    tree.get(it).is_some_and(|n| n.visible) && !tree.accessible(it).is_some_and(|a| a.ignored)
}

/// Depth-first, parents before children, skipping anything invisible or
/// Accessible.ignored (and everything under it).
fn walk(tree: &Tree, it: ItemId, out: &mut Vec<ItemId>, with_self: bool) {
    if !shown(tree, it) {
        return;
    }
    if with_self {
        out.push(it);
    }
    for i in 0..tree.child_count(it) {
        if let Some(k) = tree.child_at(it, i) {
            walk(tree, k, out, true);
        }
    }
}

// ---- parsing ----

#[derive(Clone, Debug, Default)]
struct Pred {
    name: String,
    value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PartKind {
    #[default]
    Any,
    Type,
    Id,
    Role,
    Name,
    TextIs,
}

#[derive(Clone, Debug, Default)]
struct Part {
    /// 0 first, '>' child, ' ' descendant
    comb: u8,
    kind: PartKind,
    /// the type, id path, role, name or text
    word: String,
    preds: Vec<Pred>,
    nth: Option<usize>,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.'
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    err: String,
}

impl Parser<'_> {
    fn at_end(&self) -> bool {
        self.i >= self.s.len()
    }

    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), b' ' | b'\t') {
            self.i += 1;
        }
    }

    fn fail(&mut self, m: &str) -> bool {
        if self.err.is_empty() {
            self.err = format!("{m} at column {}", self.i + 1);
        }
        false
    }

    fn slice(&self, from: usize, to: usize) -> String {
        String::from_utf8_lossy(&self.s[from..to]).into_owned()
    }

    fn quoted(&mut self, out: &mut String) -> bool {
        if self.at_end() || !matches!(self.peek(), b'\'' | b'"') {
            return self.fail("expected a quoted string");
        }
        let q = self.peek();
        self.i += 1;
        let mut bytes = Vec::new();
        while !self.at_end() && self.peek() != q {
            if self.peek() == b'\\' && self.i + 1 < self.s.len() {
                self.i += 1;
            }
            bytes.push(self.peek());
            self.i += 1;
        }
        if self.at_end() {
            return self.fail("unterminated string");
        }
        self.i += 1;
        *out = String::from_utf8_lossy(&bytes).into_owned();
        true
    }

    fn word(&mut self) -> String {
        let b = self.i;
        while !self.at_end() && (is_word(self.peek()) || matches!(self.peek(), b'/' | b'-')) {
            self.i += 1;
        }
        self.slice(b, self.i)
    }

    fn value(&mut self, out: &mut String) -> bool {
        self.skip_ws();
        if matches!(self.peek(), b'\'' | b'"') {
            return self.quoted(out);
        }
        let b = self.i;
        while !self.at_end() && !matches!(self.peek(), b',' | b'}' | b' ') {
            self.i += 1;
        }
        *out = self.slice(b, self.i);
        if out.is_empty() {
            return self.fail("expected a value");
        }
        true
    }

    /// `{...}` and `:nth(n)`, in either order.
    fn tail(&mut self, p: &mut Part) -> bool {
        self.tail_one(p) && self.tail_one(p)
    }

    fn tail_one(&mut self, p: &mut Part) -> bool {
        if self.peek() == b'{' {
            self.i += 1;
            loop {
                self.skip_ws();
                let mut pr = Pred { name: self.word(), value: String::new() };
                if pr.name.is_empty() {
                    return self.fail("expected a property name");
                }
                self.skip_ws();
                if self.peek() != b'=' {
                    return self.fail(&format!("expected '=' after '{}'", pr.name));
                }
                self.i += 1;
                if !self.value(&mut pr.value) {
                    return false;
                }
                p.preds.push(pr);
                self.skip_ws();
                match self.peek() {
                    b',' => self.i += 1,
                    b'}' => {
                        self.i += 1;
                        break;
                    }
                    _ => return self.fail("expected ',' or '}'"),
                }
            }
        }
        if self.s[self.i.min(self.s.len())..].starts_with(b":nth(") {
            self.i += 5;
            let b = self.i;
            while self.peek().is_ascii_digit() {
                self.i += 1;
            }
            if b == self.i || self.peek() != b')' {
                return self.fail("expected ':nth(<number>)'");
            }
            p.nth = self.slice(b, self.i).parse().ok();
            self.i += 1;
        }
        true
    }

    fn prefix(&mut self, w: &[u8]) -> bool {
        if self.s[self.i..].starts_with(w) {
            self.i += w.len();
            return true;
        }
        false
    }

    fn part(&mut self, p: &mut Part) -> bool {
        if self.at_end() {
            return self.fail("expected a selector part");
        }
        if self.peek() == b'#' {
            self.i += 1;
            p.kind = PartKind::Id;
            p.word = self.word();
            if p.word.is_empty() {
                return self.fail("expected an id after '#'");
            }
        } else if self.peek() == b'*' {
            self.i += 1;
            p.kind = PartKind::Any;
        } else if self.prefix(b"role:") {
            p.kind = PartKind::Role;
            p.word = self.word();
            if p.word.is_empty() {
                return self.fail("expected a role after 'role:'");
            }
        } else if self.prefix(b"name:") {
            p.kind = PartKind::Name;
            if !self.quoted(&mut p.word) {
                return false;
            }
        } else if self.prefix(b"text:") {
            p.kind = PartKind::TextIs;
            if !self.quoted(&mut p.word) {
                return false;
            }
        } else {
            p.kind = PartKind::Type;
            p.word = self.word();
            if p.word.is_empty() {
                let c = self.peek() as char;
                return self.fail(&format!("unexpected '{c}'"));
            }
        }
        self.tail(p)
    }

    fn parse(&mut self, out: &mut Vec<Part>) -> bool {
        self.skip_ws();
        let mut first = Part::default();
        if !self.part(&mut first) {
            return false;
        }
        out.push(first);
        loop {
            let before = self.i;
            self.skip_ws();
            if self.at_end() {
                return true;
            }
            let mut p = Part::default();
            if self.peek() == b'>' {
                self.i += 1;
                self.skip_ws();
                p.comb = b'>';
            } else if self.i > before {
                p.comb = b' ';
            } else {
                let c = self.peek() as char;
                return self.fail(&format!("unexpected '{c}'"));
            }
            if !self.part(&mut p) {
                return false;
            }
            out.push(p);
        }
    }
}

fn parse(selector: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut ps = Parser { s: selector.as_bytes(), i: 0, err: String::new() };
    if ps.parse(&mut parts) { Ok(parts) } else { Err(ps.err) }
}

/// Whether `selector` parses; the error says what is wrong when it does not.
pub fn selector_ok(selector: &str) -> Result<(), String> {
    parse(selector).map(|_| ())
}

// ---- properties ----

fn find_prop_in(props: &[ItemPropInfo], tree: &Tree, it: ItemId, name: &str, scale: f32) -> Option<String> {
    let node = tree.get(it)?;
    for p in props {
        if p.name != name {
            continue;
        }
        let Some(mut v) = (p.get)(tree, node) else { continue };
        if p.length && scale > 0.0 {
            v = match v {
                Value::Real(r) => Value::Real(r / scale as f64),
                Value::Int(i) => Value::Real((i as f32 / scale) as f64),
                other => other,
            };
        }
        return Some(value_text(&v));
    }
    None
}

/// A property of `it` by name, as text; None when it has none. `scale` turns an element's
/// length properties from px into dp.
pub fn read_prop(cx: &mut Cx, top: Top<'_>, it: ItemId, name: &str, scale: f32) -> Option<String> {
    cx.tree.get(it)?;
    // a component's declared property: the screen's own, or one in the store
    if let Some(top) = top
        && top.element_at(0) == Some(it)
        && top.type_info().find_prop(name).is_some()
        && let Some(v) = top.prop(name)
    {
        return Some(value_text(&v));
    }
    if let Some(comp) = cx.tree.component_of(it)
        && let Some(Some(v)) = comp.with(cx, |k, _| if k.type_info().find_prop(name).is_some() { k.prop(name) } else { None })
    {
        return Some(value_text(&v));
    }
    let kinds: Vec<&'static str> = cx.tree.kinds_of(it).to_vec();
    for k in kinds {
        if let Some(v) = find_prop_in(element_props(k), &cx.tree, it, name, scale) {
            return Some(v);
        }
    }
    if let Some(v) = find_prop_in(common_props(), &cx.tree, it, name, scale) {
        return Some(v);
    }
    if name == "text" {
        return cx.tree.text(it).map(|t| t.text.clone());
    }
    None
}

fn matches(cx: &mut Cx, top: Top<'_>, p: &Part, it: ItemId, by_id: Option<ItemId>, scale: f32) -> bool {
    let kind_ok = match p.kind {
        PartKind::Any => true,
        PartKind::Type => cx.tree.has_kind(it, &p.word),
        PartKind::Id => Some(it) == by_id,
        // the item's own Accessible, as DIL's role_matches / name_matches: not ignored
        PartKind::Role => cx.tree.accessible(it).is_some_and(|a| !a.ignored && a.role.name() == p.word),
        PartKind::Name => cx.tree.accessible(it).is_some_and(|a| !a.ignored && a.name == p.word),
        PartKind::TextIs => cx.tree.text(it).is_some_and(|t| t.text == p.word),
    };
    if !kind_ok {
        return false;
    }
    for pr in &p.preds {
        if read_prop(cx, top, it, &pr.name, scale).as_deref() != Some(pr.value.as_str()) {
            return false;
        }
    }
    true
}

// ---- ids ----

/// The component an id path names (`card`, `card/inner`): an instance's, or None when the
/// path names no instance.
pub fn find_component(cx: &mut Cx, top: &dyn Reflect, id_path: &str) -> Option<CompRef> {
    let mut steps = id_path.split('/');
    let first = steps.next()?;
    let mut at = top.instance_at(top.type_info().find_element(first)?)?;
    for id in steps {
        at = at.with(cx, |k, _| k.type_info().find_element(id).and_then(|i| k.instance_at(i)))??;
    }
    Some(at)
}

/// The element `id` names in the component's id table, or None when it names nothing
/// live. `card/save` goes through the instance `card`.
pub fn find_by_id(cx: &mut Cx, top: &dyn Reflect, id: &str) -> Option<ItemId> {
    if let Some((path, leaf)) = id.rsplit_once('/') {
        let inner = find_component(cx, top, path)?;
        return inner.with(cx, |k, _| k.type_info().find_element(leaf).and_then(|i| k.element_at(i)))?;
    }
    top.element_at(top.type_info().find_element(id)?)
}

#[track_caller]
fn run(cx: &mut Cx, top: Top<'_>, root: ItemId, selector: &str, scale: f32) -> Vec<ItemId> {
    let parts = match parse(selector) {
        Ok(p) => p,
        Err(why) => {
            fail(&format!("bad selector {}: {why}", quote(selector)), here());
            return Vec::new();
        }
    };
    let mut cur: Vec<ItemId> = Vec::new();
    for (k, p) in parts.iter().enumerate() {
        let mut by_id = None;
        if p.kind == PartKind::Id {
            by_id = top.and_then(|t| find_by_id(cx, t, &p.word));
            if by_id.is_none() {
                return Vec::new();
            }
        }
        let mut scope: Vec<ItemId> = Vec::new();
        if k == 0 {
            match by_id {
                Some(it) => scope.push(it), // named directly, shown or not
                None => walk(&cx.tree, root, &mut scope, true),
            }
        } else {
            let mut seen = std::collections::HashSet::new();
            for &at in &cur {
                let mut under = Vec::new();
                if p.comb == b'>' {
                    for i in 0..cx.tree.child_count(at) {
                        if let Some(c) = cx.tree.child_at(at, i)
                            && shown(&cx.tree, c)
                        {
                            under.push(c);
                        }
                    }
                } else {
                    walk(&cx.tree, at, &mut under, false);
                }
                for u in under {
                    if seen.insert(u) {
                        scope.push(u);
                    }
                }
            }
        }
        let mut next: Vec<ItemId> = Vec::new();
        for it in scope {
            if matches(cx, top, p, it, by_id, scale) {
                next.push(it);
            }
        }
        if let Some(n) = p.nth {
            next = next.get(n).map(|&it| vec![it]).unwrap_or_default();
        }
        cur = next;
        if cur.is_empty() {
            break;
        }
    }
    cur
}

/// The component's whole live tree, walked for `selector` (see the grammar above): the
/// first match.
#[track_caller]
pub fn find_one(cx: &mut Cx, top: Top<'_>, root: ItemId, selector: &str, scale: f32) -> Option<ItemId> {
    // the common case, kept as cheap as it was: one plain #id
    if let Some(id) = selector.strip_prefix('#')
        && !id.contains([' ', '>', '{', ':', '*'])
    {
        return top.and_then(|t| find_by_id(cx, t, id));
    }
    run(cx, top, root, selector, scale).first().copied()
}

/// ...and every match, in tree order.
#[track_caller]
pub fn find_all(cx: &mut Cx, top: Top<'_>, root: ItemId, selector: &str, scale: f32) -> Vec<ItemId> {
    run(cx, top, root, selector, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_parse() {
        let p = parse("#card/save").unwrap();
        assert_eq!((p.len(), p[0].kind, p[0].word.as_str()), (1, PartKind::Id, "card/save"));
        let p = parse("Button{text='OK', checked=true}:nth(2) > Label  *").unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].kind, p[0].word.as_str(), p[0].nth), (PartKind::Type, "Button", Some(2)));
        assert_eq!(p[0].preds.len(), 2);
        assert_eq!((p[0].preds[0].name.as_str(), p[0].preds[0].value.as_str()), ("text", "OK"));
        assert_eq!((p[0].preds[1].name.as_str(), p[0].preds[1].value.as_str()), ("checked", "true"));
        assert_eq!((p[1].comb, p[1].kind), (b'>', PartKind::Type));
        assert_eq!((p[2].comb, p[2].kind), (b' ', PartKind::Any));
        let p = parse("text:'it\\'s' role:Button name:\"Save\"").unwrap();
        assert_eq!((p[0].kind, p[0].word.as_str()), (PartKind::TextIs, "it's"));
        assert_eq!((p[1].kind, p[2].kind), (PartKind::Role, PartKind::Name));
    }

    #[test]
    fn bad_selectors_say_where() {
        assert_eq!(selector_ok("#").unwrap_err(), "expected an id after '#' at column 2");
        assert_eq!(selector_ok("Button{text}").unwrap_err(), "expected '=' after 'text' at column 12");
        assert_eq!(selector_ok("Button{text='a'").unwrap_err(), "expected ',' or '}' at column 16");
        assert_eq!(selector_ok("A:nth(x)").unwrap_err(), "expected ':nth(<number>)' at column 7");
        assert_eq!(selector_ok("text:'open").unwrap_err(), "unterminated string at column 11");
        assert!(selector_ok("A > B C").is_ok());
    }
}
