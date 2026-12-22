//! CSS selectors (<https://www.w3.org/TR/selectors-4/>) over html_dom's tree (DIL's
//! dil_style_select).
//!
//! Matched: type, universal, id, class, every attribute operator, the structural
//! pseudo-classes, :not() / :is() / :where(), :root, :empty, :link, and the four
//! combinators. Valid but never matching, as nothing here is interactive or generates
//! content: :hover and its kind, and the pseudo-elements.

use crate::html_dom::{Dom, Kind, NodeId, Ns};
use crate::style_syntax::{T, Value};
use std::collections::HashMap;

/// :not(:is(:not(...)))
const MAX_NESTING: u32 = 8;
/// Bounds match_from()'s recursion.
const MAX_COMPOUNDS: usize = 256;

#[derive(Debug)]
pub enum Simple {
    /// as written, and lower-cased
    Type { name: String, lname: String },
    Universal,
    Id(String),
    Class(String),
    /// op: None presence, or '=', '~', '|', '^', '$', '*'
    Attr { name: String, op: Option<char>, value: String, ignore_case: bool },
    /// a*n+b
    Nth { a: i32, b: i32, from_end: bool, of_type: bool },
    Only { of_type: bool },
    Root,
    Empty,
    Link,
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    Never,
}

#[derive(Debug, Default)]
pub struct Selector {
    pub compounds: Vec<Vec<Simple>>,
    /// between i and i+1: ' ', '>', '+', '~'
    pub combinators: Vec<char>,
    /// ids << 16 | classes << 8 | types
    pub specificity: u32,
}

fn is_html_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn add_specificity(a: u32, b: u32) -> u32 {
    [0, 8, 16].iter().fold(0, |out, &shift| out | (((a >> shift) & 0xFF) + ((b >> shift) & 0xFF)).min(255) << shift)
}

// --- parsing ------------------------------------------------------------------------------

/// "odd", "even", "7", "-n+3", "2n - 1" (the An+B microsyntax).
fn parse_nth(args: &[Value]) -> Option<(i32, i32)> {
    let mut s = String::new();
    for v in args {
        match v.kind {
            T::Space => s.push(' '),
            T::Ident | T::Delim => s += &v.text,
            T::Number => s += &v.repr,
            T::Dimension => {
                s += &v.repr;
                s += &v.text;
            }
            _ => return None,
        }
    }
    let s = s.to_ascii_lowercase();
    let mut rest = s.trim_matches(' ');
    if rest == "odd" || rest == "even" {
        return Some((2, i32::from(rest == "odd")));
    }
    fn digits(rest: &mut &str) -> Option<i32> {
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        let v = rest[..n].bytes().fold(0i32, |v, d| (v * 10 + i32::from(d - b'0')).min(1_000_000));
        *rest = &rest[n..];
        (n > 0).then_some(v)
    }
    fn sign(rest: &mut &str) -> Option<i32> {
        let s = match rest.as_bytes().first() {
            Some(b'+') => 1,
            Some(b'-') => -1,
            _ => return None,
        };
        *rest = &rest[1..];
        Some(s)
    }

    let first_sign = sign(&mut rest).unwrap_or(1);
    let number = digits(&mut rest);
    if rest.is_empty() {
        return number.map(|b| (0, first_sign * b));
    }
    rest = rest.strip_prefix('n')?;
    let a = first_sign * number.unwrap_or(1);
    rest = rest.trim_start_matches(' ');
    if rest.is_empty() {
        return Some((a, 0));
    }
    let second_sign = sign(&mut rest)?;
    rest = rest.trim_start_matches(' ');
    let b = digits(&mut rest)?;
    rest.is_empty().then_some((a, second_sign * b))
}

fn parse_attr(input: &[Value]) -> Option<Simple> {
    let mut i = 0;
    let n = input.len();
    let spaces = |i: &mut usize| {
        while *i < n && input[*i].kind == T::Space {
            *i += 1;
        }
    };
    spaces(&mut i);
    // name, prefix|name, *|name or |name. A prefix is kept as written, which is how HTML's
    // parser keeps "epub:type".
    let mut name = String::new();
    if i + 1 < n && input[i].delim('*') && input[i + 1].delim('|') {
        i += 2;
    } else if i < n && input[i].delim('|') {
        i += 1;
    } else if i + 2 < n && input[i].kind == T::Ident && input[i + 1].delim('|') && input[i + 2].kind == T::Ident {
        name = format!("{}:", input[i].text);
        i += 2;
    }
    name += &input.get(i).filter(|v| v.kind == T::Ident)?.text;
    i += 1;
    spaces(&mut i);
    if i >= n {
        return Some(Simple::Attr { name, op: None, value: String::new(), ignore_case: false });
    }
    if input[i].kind != T::Delim {
        return None;
    }
    let op = input[i].text.chars().next()?;
    if op == '=' {
        i += 1;
    } else if matches!(op, '~' | '|' | '^' | '$' | '*') && i + 1 < n && input[i + 1].delim('=') {
        i += 2;
    } else {
        return None;
    }
    spaces(&mut i);
    let value = input.get(i).filter(|v| matches!(v.kind, T::Ident | T::String))?.text.clone();
    i += 1;
    spaces(&mut i);
    let mut ignore_case = false;
    if let Some(flag) = input.get(i).filter(|v| v.kind == T::Ident)
        && (flag.text.eq_ignore_ascii_case("i") || flag.text.eq_ignore_ascii_case("s"))
    {
        ignore_case = flag.text.eq_ignore_ascii_case("i");
        i += 1;
        spaces(&mut i);
    }
    (i == n).then_some(Simple::Attr { name, op: Some(op), value, ignore_case })
}

/// A pseudo-class or pseudo-element, v[i] being what follows the first ':'. With it, its
/// specificity.
fn parse_pseudo(v: &[Value], i: &mut usize, depth: u32) -> Option<(Simple, u32)> {
    const A_CLASS: u32 = 1 << 8;
    let t = v.get(*i)?;
    *i += 1;
    if t.kind == T::Colon {
        // A pseudo-element: fine, and matches no element.
        v.get(*i).filter(|v| matches!(v.kind, T::Ident | T::Function))?;
        *i += 1;
        return Some((Simple::Never, 1));
    }
    let name = t.text.to_ascii_lowercase();
    let of_type = name.contains("of-type");
    if t.kind == T::Ident {
        return Some(match name.as_str() {
            "first-child" | "last-child" | "first-of-type" | "last-of-type" => {
                (Simple::Nth { a: 0, b: 1, from_end: name.starts_with('l'), of_type }, A_CLASS)
            }
            "only-child" | "only-of-type" => (Simple::Only { of_type }, A_CLASS),
            "root" => (Simple::Root, A_CLASS),
            "empty" => (Simple::Empty, A_CLASS),
            "link" | "any-link" => (Simple::Link, A_CLASS),
            "before" | "after" | "first-line" | "first-letter" => (Simple::Never, 1),
            "hover" | "active" | "focus" | "focus-visible" | "focus-within" | "visited" | "target" | "checked"
            | "disabled" | "enabled" => (Simple::Never, A_CLASS),
            _ => return None,
        });
    }
    if t.kind != T::Function {
        return None;
    }
    match name.as_str() {
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let (a, b) = parse_nth(&t.children)?;
            Some((Simple::Nth { a, b, from_end: name.contains("-last-"), of_type }, A_CLASS))
        }
        "not" | "is" | "where" => {
            if depth >= MAX_NESTING {
                return None;
            }
            let list = parse_list(&t.children, depth + 1)?;
            let specificity = list.iter().map(|s| s.specificity).max().unwrap_or(0);
            Some(match name.as_str() {
                "not" => (Simple::Not(list), specificity),
                "is" => (Simple::Is(list), specificity),
                _ => (Simple::Where(list), 0),
            })
        }
        _ => None,
    }
}

/// One complex selector, with no surrounding white space.
fn parse_one(v: &[Value], depth: u32) -> Option<Selector> {
    let mut out = Selector::default();
    let mut i = 0;
    let end = v.len();
    loop {
        let mut compound = Vec::new();
        let mut first = true;
        while i < end {
            let t = &v[i];
            // A type or '*', alone or after a namespace prefix (which is not held against the
            // element).
            let prefix = first
                && i + 2 < end
                && (t.kind == T::Ident || t.delim('*'))
                && v[i + 1].delim('|')
                && (v[i + 2].kind == T::Ident || v[i + 2].delim('*'));
            if prefix {
                i += 2;
                continue;
            }
            let (simple, specificity) = if first && t.kind == T::Ident {
                i += 1;
                (Simple::Type { name: t.text.clone(), lname: t.text.to_ascii_lowercase() }, 1)
            } else if first && t.delim('*') {
                i += 1;
                (Simple::Universal, 0)
            } else if t.kind == T::Hash && t.id_hash {
                i += 1;
                (Simple::Id(t.text.clone()), 1 << 16)
            } else if t.delim('.') && i + 1 < end && v[i + 1].kind == T::Ident {
                i += 2;
                (Simple::Class(v[i - 1].text.clone()), 1 << 8)
            } else if t.kind == T::Square {
                i += 1;
                (parse_attr(&t.children)?, 1 << 8)
            } else if t.kind == T::Colon {
                i += 1;
                parse_pseudo(v, &mut i, depth)?
            } else {
                break;
            };
            first = false;
            out.specificity = add_specificity(out.specificity, specificity);
            compound.push(simple);
        }
        if compound.is_empty() {
            return None;
        }
        out.compounds.push(compound);
        if i >= end {
            return Some(out);
        }
        if out.compounds.len() >= MAX_COMPOUNDS {
            return None;
        }

        let mut spaced = false;
        while i < end && v[i].kind == T::Space {
            spaced = true;
            i += 1;
        }
        let mut combinator = ' ';
        if i < end && (v[i].delim('>') || v[i].delim('+') || v[i].delim('~')) {
            combinator = v[i].text.chars().next()?;
            i += 1;
            while i < end && v[i].kind == T::Space {
                i += 1;
            }
        } else if !spaced {
            return None;
        }
        out.combinators.push(combinator);
    }
}

fn parse_list(v: &[Value], depth: u32) -> Option<Vec<Selector>> {
    v.split(|v| v.kind == T::Comma)
        .map(|part| {
            let start = part.iter().position(|v| v.kind != T::Space)?;
            let end = part.iter().rposition(|v| v.kind != T::Space)? + 1;
            parse_one(&part[start..end], depth)
        })
        .collect()
}

/// A selector list. None if any selector of it is not understood: the whole rule is then
/// dropped.
pub fn parse_selector_list(prelude: &[Value]) -> Option<Vec<Selector>> {
    parse_list(prelude, 0)
}

// --- matching -----------------------------------------------------------------------------

fn equal(a: &[u8], b: &[u8], ignore_case: bool) -> bool {
    if ignore_case { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// Whether `word` is one of the white-space separated words of `list`.
fn has_word(list: &str, word: &str, ignore_case: bool) -> bool {
    list.split(is_html_space).any(|w| !w.is_empty() && equal(w.as_bytes(), word.as_bytes(), ignore_case))
}

fn attr_matches(op: Option<char>, want: &str, ic: bool, have: &str) -> bool {
    let Some(op) = op else { return true };
    let (h, w) = (have.as_bytes(), want.as_bytes());
    let long_enough = !w.is_empty() && h.len() >= w.len();
    match op {
        '=' => equal(h, w, ic),
        '~' => has_word(have, want, ic),
        '|' => equal(h, w, ic) || (h.len() > w.len() && h[w.len()] == b'-' && equal(&h[..w.len()], w, ic)),
        '^' => long_enough && equal(&h[..w.len()], w, ic),
        '$' => long_enough && equal(&h[h.len() - w.len()..], w, ic),
        '*' => long_enough && h.windows(w.len()).any(|part| equal(part, w, ic)),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum R {
    Yes,
    No,
    NoSiblings,
    Never,
}

/// The structural questions, answered once per node however many rules ask.
pub struct Matcher<'a> {
    dom: &'a Dom,
    /// by from_end + 2 * of_type; 0: not known yet
    index: [Vec<u32>; 4],
}

impl<'a> Matcher<'a> {
    pub fn new(dom: &'a Dom) -> Self {
        Matcher { dom, index: Default::default() }
    }

    pub fn matches(&mut self, s: &Selector, node: NodeId) -> bool {
        !s.compounds.is_empty() && self.match_from(s, s.compounds.len() - 1, node) == R::Yes
    }

    fn is_element(&self, i: NodeId) -> bool {
        self.dom.nodes[i].kind == Kind::Element
    }

    fn parent_element(&self, node: NodeId) -> Option<NodeId> {
        self.dom.nodes[node].parent.filter(|&p| self.is_element(p))
    }

    fn prev_element(&self, node: NodeId) -> Option<NodeId> {
        std::iter::successors(self.dom.nodes[node].prev, |&i| self.dom.nodes[i].prev).find(|&i| self.is_element(i))
    }

    /// 1-based place among the element siblings, from the front or the back, counting all of
    /// them or those of its type.
    fn index_of(&mut self, node: NodeId, from_end: bool, of_type: bool) -> u32 {
        let dom = self.dom;
        let index = &mut self.index[usize::from(from_end) + 2 * usize::from(of_type)];
        if index.is_empty() {
            index.resize(dom.nodes.len(), 0);
        }
        if index[node] == 0 {
            // All of the parent's children at once.
            let first = match dom.nodes[node].parent {
                None => Some(node),
                Some(p) if from_end => dom.nodes[p].last_child,
                Some(p) => dom.nodes[p].first_child,
            };
            let step = |&i: &NodeId| if from_end { dom.nodes[i].prev } else { dom.nodes[i].next };
            let mut per_type: HashMap<&str, u32> = HashMap::new();
            let mut all = 0;
            for i in std::iter::successors(first, step) {
                if dom.nodes[i].kind != Kind::Element {
                    continue;
                }
                let count = if of_type { per_type.entry(&dom.nodes[i].name).or_insert(0) } else { &mut all };
                *count += 1;
                index[i] = *count;
            }
        }
        index[node]
    }

    fn simple(&mut self, s: &Simple, node: NodeId) -> bool {
        let e = &self.dom.nodes[node];
        match s {
            Simple::Universal => true,
            Simple::Type { name, lname } => e.name == *if e.ns == Ns::Html { lname } else { name },
            Simple::Id(id) => e.attr("id") == Some(id.as_str()),
            Simple::Class(class) => e.attr("class").is_some_and(|c| has_word(c, class, false)),
            Simple::Attr { name, op, value, ignore_case } => e
                .attrs
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(name))
                .is_some_and(|a| attr_matches(*op, value, *ignore_case, &a.value)),
            Simple::Nth { a, b, from_end, of_type } => {
                let rest = self.index_of(node, *from_end, *of_type) as i32 - b;
                if *a == 0 { rest == 0 } else { rest % a == 0 && rest / a >= 0 }
            }
            Simple::Only { of_type } => {
                self.index_of(node, false, *of_type) == 1 && self.index_of(node, true, *of_type) == 1
            }
            Simple::Root => e.parent.is_some_and(|p| self.dom.nodes[p].kind == Kind::Document),
            Simple::Empty => self.dom.children(node).all(|i| self.dom.nodes[i].kind == Kind::Comment),
            Simple::Link => e.ns == Ns::Html && (e.name == "a" || e.name == "area") && e.attr("href").is_some(),
            Simple::Not(list) => !list.iter().any(|inner| self.matches(inner, node)),
            Simple::Is(list) | Simple::Where(list) => list.iter().any(|inner| self.matches(inner, node)),
            Simple::Never => false,
        }
    }

    /// Right to left. The failure says how far back a caller has to go, which keeps long
    /// descendant and sibling chains from being tried in every combination.
    fn match_from(&mut self, s: &Selector, i: usize, node: NodeId) -> R {
        if !s.compounds[i].iter().all(|simple| self.simple(simple, node)) {
            return R::No;
        }
        if i == 0 {
            return R::Yes;
        }
        let combinator = s.combinators[i - 1];
        match combinator {
            '+' | '~' => {
                let mut p = self.prev_element(node);
                while let Some(sibling) = p {
                    let r = self.match_from(s, i - 1, sibling);
                    if combinator == '+' || matches!(r, R::Yes | R::Never | R::NoSiblings) {
                        return r;
                    }
                    p = self.prev_element(sibling);
                }
                R::NoSiblings
            }
            _ => {
                let mut p = self.parent_element(node);
                while let Some(parent) = p {
                    let r = self.match_from(s, i - 1, parent);
                    if matches!(r, R::Yes | R::Never) {
                        return r;
                    }
                    if combinator == '>' {
                        return R::NoSiblings;
                    }
                    p = self.parent_element(parent);
                }
                R::Never
            }
        }
    }
}
