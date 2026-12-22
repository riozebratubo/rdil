//! HTML parsing: the tokenizer and tree construction of the HTML standard
//! (<https://html.spec.whatwg.org/>, section 13.2), for documents that are read and never
//! scripted (DIL's dil_html.h).
//!
//! One departure from the standard, for the XHTML that e-books are made of: in a document
//! that says it is XHTML (an XML declaration, or `<html xmlns=...>` naming the XHTML
//! namespace) a self-closing tag closes its element. Without this an `<a id="p1"/>` or a
//! `<title/>` would swallow what follows it.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    Document,
    Doctype,
    #[default]
    Element,
    Text,
    Comment,
    Fragment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ns {
    #[default]
    Html,
    Svg,
    MathMl,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attr {
    /// As written, lower-cased, with foreign content's case adjustments ("viewBox"); a
    /// namespaced one keeps its colon ("xlink:href").
    pub name: String,
    pub value: String,
}

/// A node's place in [`Dom::nodes`].
pub type NodeId = usize;

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub kind: Kind,
    pub ns: Ns,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev: Option<NodeId>,
    pub next: Option<NodeId>,
    /// Element or doctype name.
    pub name: String,
    /// Text or comment.
    pub data: String,
    pub attrs: Vec<Attr>,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).map(|a| a.value.as_str())
    }
}

/// Node 0 is the document. A `<template>`'s contents are under a Fragment node that is its
/// only child.
#[derive(Debug, Default)]
pub struct Dom {
    pub nodes: Vec<Node>,
    pub quirks: bool,
    pub xhtml: bool,
}

impl Dom {
    /// The children of a node, first to last.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.nodes[id].first_child, |&c| self.nodes[c].next)
    }
}

/// UTF-8 with CR and CRLF made LF, a leading byte order mark dropped, and malformed
/// sequences replaced by U+FFFD.
pub fn preprocess(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    if !text.contains('\r') {
        return text.into_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = &*text;
    while let Some(at) = rest.find('\r') {
        out.push_str(&rest[..at]);
        out.push('\n');
        rest = &rest[at + 1..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    out.push_str(rest);
    out
}
