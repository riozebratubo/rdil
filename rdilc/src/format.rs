//! The formatter, `rdilc --format` (dilc's dil_format.cpp).
//!
//! Canonical, with one knob. Every token is copied out exactly as it was written -- a
//! string, a regular expression, a `native { }` block, a comment -- so the only things
//! that change are the spaces between tokens and the indentation in front of a line.
//! Line breaks are the author's: nothing is joined, split or reflowed.
//!
//! The indentation of a line is its depth in blocks: a `{`, `[` or `(` that ends its line
//! opens one, and the bracket that closes it closes it. A line that continues a statement
//! -- inside a bracket opened earlier on a line that went on, or starting with an
//! operator, or after a line that ended with one -- is moved by however far its
//! statement's first line moved, so a ternary lined up under its condition stays lined up.
//!
//! Before anything is handed back, the result is lexed again and compared with the source
//! token for token. A difference means a bug here; the source is returned unchanged and
//! the error says where. Output is byte-identical to dilc's (tools/tooling/format-diff.py).

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::diag::Diags;
use crate::lexer::{lex, LexOptions, NativeLang, Tok, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatKind {
    Dil,
    Req,
    Qry,
    Nav,
}

#[derive(Clone, Copy, Debug)]
pub struct FormatOptions {
    /// spaces per level (`.dilformat`'s `indent: N`)
    pub indent: i32,
    /// the language of `native { }` bodies, for counting their braces
    pub native: NativeLang,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions { indent: 4, native: NativeLang::Rust }
    }
}

fn is_punct(t: &Token, p: &str) -> bool {
    t.kind == Tok::Punct && t.text == p
}

fn is_opener(t: &Token) -> bool {
    t.kind == Tok::Punct && (t.text == "{" || t.text == "(" || t.text == "[")
}

fn is_closer(t: &Token) -> bool {
    t.kind == Tok::Punct && (t.text == "}" || t.text == ")" || t.text == "]")
}

/// Words after which a `-` is a sign and a `(` is not a call.
fn keyword(s: &str) -> bool {
    matches!(
        s,
        "return" | "if" | "else" | "while" | "for" | "in" | "of" | "let" | "var" | "const" | "case" | "switch"
            | "typeof" | "new" | "delete" | "throw" | "do" | "catch"
    )
}

/// The type words that take `<T>`: `list<string>`, `model<Row>`, `object<app::Tag>`.
fn generic_word(s: &str) -> bool {
    matches!(s, "list" | "model" | "object" | "map" | "table" | "tree" | "vector" | "set")
}

/// Operators that take a value on each side: a space either side of them.
fn binary_op(p: &str) -> bool {
    matches!(
        p,
        "&&" | "||" | "==" | "!=" | "<=" | ">=" | "<" | ">" | "+" | "-" | "*" | "/" | "%" | "=" | "+=" | "-="
            | "*=" | "/=" | "=>" | "<=>" | "->" | "|" | "&" | "?" | "^" | "<<" | "|=" | "&=" | "^=" | "<<="
            // JavaScript's, which the lexer reads since 2026-10-28: a line ending with one
            // carries on.
            | "??" | "**" | "**=" | "%=" | "&&=" | "||=" | "??="
    )
}

/// What a line may end with and still be one statement with the next.
fn continues_after(t: &Token) -> bool {
    t.kind == Tok::Punct && t.text != "," && t.text != ";" && t.text != ":" && (binary_op(&t.text) || t.text == ".")
}

/// What a line may start with when it carries on the one before.
fn continues_before(t: &Token) -> bool {
    if t.kind != Tok::Punct {
        return false;
    }
    matches!(
        t.text.as_str(),
        "?" | ":" | "." | "&&" | "||" | "+" | "*" | "/" | "%" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "|" | "&"
            | "->" | "=>" | "^" | "<<" | "??" | "**"
    )
}

/// Where a token sits, read back: a value has ended and an operator may follow.
fn value_end(t: &Token) -> bool {
    match t.kind {
        Tok::Ident => !keyword(&t.text),
        Tok::Number | Tok::String | Tok::Regex => true,
        Tok::Punct => t.text == ")" || t.text == "]",
        _ => false,
    }
}

fn columns(s: &[u8], from: usize, to: usize) -> i32 {
    let mut c = 0;
    for &b in &s[from..to] {
        c += if b == b'\t' { 4 - (c % 4) } else { 1 };
    }
    c
}

fn case_label(t: &Token) -> bool {
    t.kind == Tok::Ident && (t.text == "case" || t.text == "default")
}

#[derive(Default)]
struct Line {
    toks: Vec<usize>,
    blank: bool,
    orig: i32,
}

#[derive(Clone, Default)]
struct Piece {
    text: Vec<u8>,
    pad: i32,
    orig_col: i32,
    orig_gap: i32,
}

#[derive(Default)]
struct OutLine {
    blank: bool,
    indent: i32,
    orig: i32,
    pieces: Vec<Piece>,
    comment: Vec<u8>,
    gap: i32,
    column: i32,
    multi: bool,
}

impl OutLine {
    /// Where piece k starts once laid out, counting the pads given so far.
    fn start_of(&self, k: usize) -> i32 {
        let mut c = self.indent;
        for (j, p) in self.pieces.iter().enumerate() {
            if j > k {
                break;
            }
            c += p.pad;
            if j < k {
                c += p.text.len() as i32;
            }
        }
        c
    }

    fn code(&self) -> Vec<u8> {
        let mut s = vec![b' '; self.indent.max(0) as usize];
        for p in &self.pieces {
            s.resize(s.len() + p.pad.max(0) as usize, b' ');
            s.extend_from_slice(&p.text);
        }
        s
    }
}

#[derive(Clone, Copy)]
struct Open {
    open: u8,
    /// it ended its line: what follows is indented a level
    block: bool,
    /// the `[` of `states [ ... ]`
    states: bool,
    /// the `{` of `switch (x) { ... }`
    sw: bool,
    /// where the line it opened on starts, laid out
    line_indent: i32,
}

struct Formatter<'a> {
    s: &'a [u8],
    t: &'a [Token],
    w: i32,
    lines: Vec<Line>,
    stack: Vec<Open>,
    /// ternaries waiting for their ':', per depth
    pending: Vec<i32>,
    unary: BTreeSet<usize>,
    scope: BTreeSet<usize>,
    angle: BTreeSet<usize>,
    hyphen: BTreeSet<usize>,
    generic: i32,
    line_first: usize,
    cur_indent: i32,
    prev_reads: bool,
    prev_head: bool,
    head_indent: i32,
    have_prev: bool,
    /// the last code token of the line before
    prev_end: Option<usize>,
    after_op: bool,
    have_anchor: bool,
    anchor_orig: i32,
    anchor_new: i32,
}

impl<'a> Formatter<'a> {
    fn new(src: &'a str, t: &'a [Token], opt: &FormatOptions) -> Self {
        Formatter {
            s: src.as_bytes(),
            t,
            w: opt.indent.max(0),
            lines: Vec::new(),
            stack: Vec::new(),
            pending: Vec::new(),
            unary: BTreeSet::new(),
            scope: BTreeSet::new(),
            angle: BTreeSet::new(),
            hyphen: BTreeSet::new(),
            generic: 0,
            line_first: 0,
            cur_indent: 0,
            prev_reads: false,
            prev_head: false,
            head_indent: 0,
            have_prev: false,
            prev_end: None,
            after_op: false,
            have_anchor: false,
            anchor_orig: 0,
            anchor_new: 0,
        }
    }

    fn run(mut self) -> Vec<u8> {
        self.split_lines();
        let lines = std::mem::take(&mut self.lines);
        let mut out: Vec<OutLine> = Vec::with_capacity(lines.len());
        for l in &lines {
            out.push(self.lay_out(l));
        }
        align_columns(&mut out);
        align_comments(&mut out);

        let mut r = Vec::new();
        for o in &out {
            if o.blank {
                r.push(b'\n');
            }
            r.extend_from_slice(&o.code());
            if !o.comment.is_empty() {
                if !o.pieces.is_empty() {
                    r.resize(r.len() + o.gap.max(1) as usize, b' ');
                }
                r.extend_from_slice(&o.comment);
            }
            r.push(b'\n');
        }
        r
    }

    fn text(&self, i: usize) -> &'a [u8] {
        &self.s[self.t[i].begin..self.t[i].end]
    }

    fn end_line(&self, i: usize) -> i32 {
        let t = &self.t[i];
        t.loc.line + self.s[t.begin..t.end].iter().filter(|&&b| b == b'\n').count() as i32
    }

    fn line_start(&self, mut b: usize) -> usize {
        while b > 0 && self.s[b - 1] != b'\n' {
            b -= 1;
        }
        b
    }

    fn split_lines(&mut self) {
        let mut last = 0;
        for i in 0..self.t.len() {
            if self.t[i].kind == Tok::End {
                break;
            }
            let first = self.t[i].loc.line;
            if self.lines.is_empty() || first > last {
                let b = self.line_start(self.t[i].begin);
                let l = Line { toks: Vec::new(), blank: !self.lines.is_empty() && first - last > 1, orig: columns(self.s, b, self.t[i].begin) };
                self.lines.push(l);
            }
            self.lines.last_mut().unwrap().toks.push(i);
            last = last.max(self.end_line(i));
        }
    }

    /// The tokens of a line that are code: all but a comment at its end.
    fn code_count(&self, l: &Line) -> usize {
        let mut n = l.toks.len();
        while n > 0 && self.t[l.toks[n - 1]].kind == Tok::Comment {
            n -= 1;
        }
        n
    }

    fn lay_out(&mut self, l: &Line) -> OutLine {
        let t = self.t;
        let mut o = OutLine { blank: l.blank, gap: 1, column: -1, ..OutLine::default() };

        let ncode = self.code_count(l);
        let first = &t[l.toks[0]];

        // How deep this line sits: a level inside the innermost block still open once
        // the line's leading closers have shut theirs, counted from the line that block
        // opened on.
        let mut open_now = self.stack.len();
        let mut k = 0;
        while k < ncode && is_closer(&t[l.toks[k]]) && open_now > 0 {
            open_now -= 1;
            k += 1;
        }
        let blk = (0..open_now).rev().find(|&q| self.stack[q].block);
        let mut base = blk.map_or(0, |q| self.stack[q].line_indent + self.w);
        // A `case` sits a level inside its `switch`, and what follows it a level further.
        if let Some(q) = blk
            && q + 1 == self.stack.len() && self.stack[q].sw && !(ncode > 0 && (case_label(first) || is_closer(first))) {
                base += self.w;
            }

        // Whether it carries on the statement before it.
        let in_inline = self.stack.last().is_some_and(|e| !e.block);
        let mut cont = in_inline || self.after_op;
        if !cont && ncode > 0 && continues_before(first) {
            cont = true;
        }
        if ncode > 0 && is_closer(first) && !in_inline {
            cont = false;
        }
        // A brace on a line of its own opens its block level with the line it belongs to.
        if ncode > 0 && is_punct(first, "{") && !in_inline {
            cont = false;
        }
        // `function f() -> int` / `reads(a, b)` / `native { ... }`.
        if ncode > 0 && first.kind == Tok::Ident && first.text == "reads" {
            cont = true;
        }
        if ncode > 0 && first.kind == Tok::Ident && first.text == "native" && self.prev_reads {
            cont = true;
        }
        // `height: a - b` / `- c`: a sign starting a line carries the sum on, unless the
        // line before ended where a value starts.
        if ncode > 0 && first.kind == Tok::Punct && (first.text == "-" || first.text == "+") && self.have_prev {
            let pe = &t[self.prev_end.unwrap()];
            if !(pe.kind == Tok::Punct && matches!(pe.text.as_str(), "," | "[" | "(" | "{" | ";" | ":")) {
                cont = true;
            }
        }

        let mut indent = base;
        // A line that starts by closing brackets is level with the line the outermost of
        // them opened on.
        if ncode > 0 && is_closer(first) && open_now < self.stack.len() {
            cont = false;
            indent = self.stack[open_now].line_indent;
        } else if cont && self.have_anchor {
            if l.orig > self.anchor_orig {
                indent = (l.orig + (self.anchor_new - self.anchor_orig)).max(0);
            } else {
                indent = self.anchor_new + self.w;
            }
        }
        // The body of a braceless `if (x)` / `else` / `for (...)`.
        if self.prev_head && ncode > 0 && !in_inline && !is_punct(first, "{") && !is_closer(first) {
            indent = self.head_indent + self.w;
            cont = false;
        }
        if !(cont && self.have_anchor) && ncode > 0 {
            self.have_anchor = true;
            self.anchor_orig = l.orig;
            self.anchor_new = indent;
            self.pending.clear();
        }

        let member_line = in_inline && self.stack.last().unwrap().open == b'{';
        self.cur_indent = if cont && self.have_anchor && !member_line { self.anchor_new } else { indent };
        self.generic = 0;
        self.line_first = l.toks[0];
        o.indent = indent;
        o.orig = l.orig;
        for k in 0..ncode {
            let i = l.toks[k];
            // A line that starts with a sign starts with a value -- unless it carries on
            // the line before, where the sign is the operator.
            if k == 0
                && first.kind == Tok::Punct
                && (first.text == "!" || (matches!(first.text.as_str(), "-" | "+" | "++" | "--") && !cont))
            {
                self.unary.insert(i);
            }
            // A ternary broken before its `?` or its `:`.
            if k == 0 && first.kind == Tok::Punct && first.text == "?" {
                *self.pending_here() += 1;
            }
            if k == 0 && first.kind == Tok::Punct && first.text == ":" && *self.pending_here() > 0 {
                *self.pending_here() -= 1;
            }
            let mut p = Piece { text: self.text(i).to_vec(), pad: 0, orig_col: -1, orig_gap: -1 };
            if k > 0 {
                let next = if k + 1 < ncode { Some(l.toks[k + 1]) } else { None };
                let prev = l.toks[k - 1];
                if self.space_between(prev, i, next) || self.would_merge(prev, i) {
                    p.pad = 1;
                }
            }
            if p.text.contains(&b'\n') {
                o.multi = true;
            }
            let b = self.line_start(t[i].begin);
            p.orig_col = columns(self.s, b, t[i].begin);
            if k > 0 {
                let mut gap = 0;
                let mut q = t[l.toks[k - 1]].end;
                while q < t[i].begin && self.s[q] != b'\n' {
                    gap += if self.s[q] == b'\t' { 4 } else { 1 };
                    q += 1;
                }
                p.orig_gap = if q < t[i].begin { -1 } else { gap };
            }
            o.pieces.push(p);
            self.track(i, k + 1 == ncode);
        }

        // A comment at the end of the line (or the whole line) is kept apart.
        if ncode < l.toks.len() {
            let mut c: Vec<u8> = Vec::new();
            for &tk in &l.toks[ncode..] {
                if !c.is_empty() {
                    c.push(b' ');
                }
                c.extend_from_slice(self.text(tk));
            }
            if c.contains(&b'\n') {
                o.multi = true;
            }
            if ncode == 0 {
                o.indent = if cont && self.have_anchor { indent } else { base };
                o.pieces.push(Piece { text: c, pad: 0, orig_col: -1, orig_gap: -1 });
            } else {
                o.comment = c;
                let prev = l.toks[ncode - 1];
                let cmt = l.toks[ncode];
                let mut gap = 0;
                let mut b = t[prev].end;
                while b < t[cmt].begin && self.s[b] != b'\n' {
                    gap += if self.s[b] == b'\t' { 4 } else { 1 };
                    b += 1;
                }
                o.gap = gap.max(1);
                let b = self.line_start(t[cmt].begin);
                o.column = columns(self.s, b, t[cmt].begin);
            }
        }

        if ncode > 0 {
            self.prev_reads = first.kind == Tok::Ident && first.text == "reads";
            self.prev_end = Some(l.toks[ncode - 1]);
            self.have_prev = true;
            let last = l.toks[ncode - 1];
            self.after_op = (continues_after(&t[last]) && !self.angle.contains(&last)) || (is_punct(&t[last], ":") && !case_label(first));
            self.prev_head = self.braceless_head(l, ncode);
            self.head_indent = o.indent;
        }
        o
    }

    /// The bracket stack and the ternaries in flight, as a token goes by.
    fn track(&mut self, i: usize, last_on_line: bool) {
        let t = &self.t[i];
        if is_opener(t) {
            let states = t.text == "["
                && i > 0
                && self.t[i - 1].kind == Tok::Ident
                && (self.t[i - 1].text == "states" || self.t[i - 1].text == "transitions");
            let sw = t.text == "{" && self.opens_switch(i);
            self.stack.push(Open { open: t.text.as_bytes()[0], block: last_on_line, states, sw, line_indent: self.cur_indent });
            return;
        }
        if is_closer(t) {
            self.stack.pop();
            if self.pending.len() > self.stack.len() + 1 {
                self.pending.truncate(self.stack.len() + 1);
            }
            return;
        }
        if t.kind == Tok::Punct && (t.text == ";" || t.text == ",") && self.pending.len() > self.stack.len() {
            let n = self.stack.len();
            self.pending[n] = 0;
        }
    }

    fn pending_here(&mut self) -> &mut i32 {
        let n = self.stack.len();
        if self.pending.len() <= n {
            self.pending.resize(n + 1, 0);
        }
        &mut self.pending[n]
    }

    fn adjacent(&self, a: usize, b: usize) -> bool {
        self.t[a].end == self.t[b].begin
    }

    /// Two tokens written with nothing between them that the lexer would read as
    /// something else. Unless they were written that way already, a space keeps them apart.
    fn would_merge(&self, a: usize, b: usize) -> bool {
        let (ta, tb) = (&self.t[a], &self.t[b]);
        if ta.kind != Tok::Punct || tb.kind != Tok::Punct || self.adjacent(a, b) {
            return false;
        }
        let j = format!("{}{}", ta.text, tb.text);
        let jb = j.as_bytes();
        const GLUE: [&str; 30] = [
            "<=>", "===", "!==", "&&", "||", "==", "!=", "<=", ">=", "->", "..", "+=", "-=", "*=", "/=", "=>", "++",
            "--", "//", "/*", "*/", "<<", "|=", "&=", "^=", ">>", "**", "??", "?.", "%=",
        ];
        let an = ta.text.len();
        for g in GLUE {
            let n = g.len();
            let from = if an > n { an - n + 1 } else { 0 };
            for at in from..an {
                // std::string::compare(at, n, g): the substring may be shorter than n
                let end = (at + n).min(jb.len());
                if &jb[at..end] == g.as_bytes() {
                    return true;
                }
            }
        }
        false
    }

    /// Whether a space goes between tokens a and b, which are next to each other on one
    /// line; n is the token after b.
    fn space_between(&mut self, a: usize, b: usize, n: Option<usize>) -> bool {
        let t = self.t;
        let (ta, tb) = (&t[a], &t[b]);
        let (pa, pb) = (ta.kind == Tok::Punct, tb.kind == Tok::Punct);
        let (x, y) = (ta.text.as_str(), tb.text.as_str());

        if ta.kind == Tok::Comment || tb.kind == Tok::Comment {
            return true;
        }

        // `ease-in-out`: a word with hyphens.
        if pb && y == "-" && ta.kind == Tok::Ident && self.adjacent(a, b)
            && let Some(n) = n
                && t[n].kind == Tok::Ident && self.adjacent(b, n) {
                    self.hyphen.insert(b);
                    return false;
                }
        if pa && x == "-" && self.hyphen.contains(&a) {
            return false;
        }

        // A sign, a `!` or a prefix `++`: tight against what it applies to.
        let mut postfix = false;
        if pb && matches!(y, "!" | "~" | "-" | "+" | "++" | "--") {
            postfix = (y == "++" || y == "--") && value_end(ta);
            if !postfix && (y == "!" || y == "~" || !value_end(ta)) {
                self.unary.insert(b);
            }
        }

        // `a >> b`, `x >>= 1`: the lexer's separate '>'s, written tight.
        if pa && pb && x == ">" && (y == ">" || y == ">=") && self.adjacent(a, b) && self.generic == 0 {
            return false;
        }

        // `app::Tag`: C++'s scope, two colons the lexer reads apart.
        if pa && pb && x == ":" && y == ":" && self.adjacent(a, b) {
            self.scope.insert(a);
            self.scope.insert(b);
            return false;
        }
        if pa && pb && x == ":" && y == ":" {
            return true;
        }
        if pa && x == ":" && self.scope.contains(&a) {
            return false;
        }
        if pb && y == ":"
            && let Some(n) = n
                && is_punct(&t[n], ":") && self.adjacent(b, n) {
                    return false;
                }

        // `list<string>`: a type's angle brackets.
        if pb && y == "<" && ta.kind == Tok::Ident && generic_word(x) && self.adjacent(a, b) {
            self.generic += 1;
            self.angle.insert(b);
            return false;
        }
        if pa && x == "<" && self.angle.contains(&a) {
            return false;
        }
        if pb && y == ">" && self.generic > 0 {
            self.generic -= 1;
            self.angle.insert(b);
            return false;
        }

        if self.unary.contains(&a) {
            return false;
        }

        if pb && matches!(y, ")" | "]" | "," | ";" | "." | "..") {
            return false;
        }
        if pa && matches!(x, "(" | "[" | "." | "..") {
            return false;
        }
        if (pb && y == "?.") || (pa && x == "?.") {
            return false;
        }
        if pb && y == "?"
            && let Some(n) = n
                && is_punct(&t[n], ".") && self.adjacent(b, n) {
                    return false;
                }
        if pa && pb && x == "?" && y == "?" && self.adjacent(a, b) {
            return false;
        }
        if pa && x == "?" && pb && y == "." && self.adjacent(a, b) {
            return false;
        }

        if pb && y == ":" {
            // The second half of a ternary, or a binding's colon.
            let p = self.pending_here();
            if *p > 0 {
                *p -= 1;
                return true;
            }
            // `Card : Rectangle {`, a component's own line, at the top.
            if self.stack.is_empty() && a == self.line_first && ta.kind == Tok::Ident {
                return true;
            }
            // ...and a state's.
            if self.stack.last().is_some_and(|e| e.states) {
                return true;
            }
            return false;
        }
        if pb && y == "?" {
            *self.pending_here() += 1;
            return true;
        }

        if postfix {
            return false;
        }
        if pa && pb && x == "{" && y == "}" {
            return false;
        }

        if pb && y == "(" {
            return !(value_end(ta) || (ta.kind == Tok::Ident && !keyword(x)));
        }
        if pb && y == "[" {
            return !value_end(ta) || (ta.kind == Tok::Ident && (x == "states" || x == "transitions"));
        }
        true
    }

    /// `if (x)`, `for (...)`, `while (x)` or `else` with no brace: the next line is its body.
    fn braceless_head(&self, l: &Line, ncode: usize) -> bool {
        let t = self.t;
        let mut k = 0;
        while k < ncode && is_closer(&t[l.toks[k]]) {
            k += 1;
        }
        if k >= ncode {
            return false;
        }
        let head = &t[l.toks[k]];
        let last = &t[l.toks[ncode - 1]];
        if head.kind != Tok::Ident {
            return false;
        }
        if head.text == "else" && last.kind == Tok::Ident && last.text == "else" {
            return true;
        }
        let mut cond = k + 1;
        if head.text == "else" {
            if ncode - k < 2 || t[l.toks[k + 1]].text != "if" {
                return false;
            }
            cond = k + 2;
        } else if head.text != "if" && head.text != "for" && head.text != "while" {
            return false;
        }
        if !is_punct(last, ")") || cond >= ncode || !is_punct(&t[l.toks[cond]], "(") {
            return false;
        }
        let mut depth = 0;
        for q in cond..ncode {
            let tq = &t[l.toks[q]];
            if is_opener(tq) {
                depth += 1;
            } else if is_closer(tq) {
                depth -= 1;
                if depth == 0 {
                    return q == ncode - 1;
                }
            }
        }
        false
    }

    /// Whether the `{` at i is a switch's.
    fn opens_switch(&self, i: usize) -> bool {
        let t = self.t;
        let mut depth = 0;
        for k in (0..i).rev() {
            let tk = &t[k];
            if tk.kind == Tok::Punct && (tk.text == ")" || tk.text == "]") {
                depth += 1;
            } else if tk.kind == Tok::Punct && (tk.text == "(" || tk.text == "[") {
                depth -= 1;
            } else if depth == 0 && tk.kind == Tok::Punct && (tk.text == "{" || tk.text == "}" || tk.text == ";") {
                return false;
            }
            if depth == 0 && tk.kind == Tok::Ident && tk.text == "switch" {
                return true;
            }
            if depth < 0 || tk.loc.line < t[i].loc.line - 2 {
                return false;
            }
        }
        false
    }
}

/// Alignment the author wrote: consecutive lines, at one indentation, that each have a
/// token in the same source column, at least one of them with more than one space before
/// it, stay lined up at the tightest column that lines them up.
fn align_columns(out: &mut [OutLine]) {
    let mut cols = BTreeSet::new();
    for o in out.iter() {
        if !o.multi {
            for p in o.pieces.iter().skip(1) {
                if p.pad == 1 && p.orig_gap >= 2 {
                    cols.insert(p.orig_col);
                }
            }
        }
    }
    let at_column = |o: &OutLine, col: i32| -> Option<usize> {
        (1..o.pieces.len()).find(|&k| {
            let p = &o.pieces[k];
            p.orig_col == col && p.orig_gap >= 1 && p.pad >= 1
        })
    };
    for col in cols {
        let mut i = 0;
        while i < out.len() {
            let ki = if out[i].multi { None } else { at_column(&out[i], col) };
            if ki.is_none() {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < out.len()
                && !out[j].blank
                && !out[j].multi
                && out[j].orig == out[i].orig
                && out[j].indent == out[i].indent
                && at_column(&out[j], col).is_some()
            {
                j += 1;
            }
            let mut wide = false;
            let mut target = 0;
            for o in &out[i..j] {
                let kk = at_column(o, col).unwrap();
                let p = &o.pieces[kk];
                wide = wide || p.orig_gap >= 2;
                target = target.max(o.start_of(kk) - p.pad + 1);
                target = target.max(col + (o.indent - o.orig));
            }
            if wide && j - i > 1 {
                for o in &mut out[i..j] {
                    let kk = at_column(o, col).unwrap();
                    let before = o.start_of(kk) - o.pieces[kk].pad;
                    o.pieces[kk].pad = target - before;
                }
            }
            i = j;
        }
    }
}

/// A comment run: consecutive lines whose comments started in one column keep starting in
/// one column, the narrowest gap of the run after the longest code.
fn align_comments(out: &mut [OutLine]) {
    let mut i = 0;
    while i < out.len() {
        if out[i].comment.is_empty() || out[i].multi || out[i].pieces.is_empty() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < out.len()
            && !out[j].blank
            && !out[j].comment.is_empty()
            && !out[j].multi
            && !out[j].pieces.is_empty()
            && out[j].column == out[i].column
        {
            j += 1;
        }
        if j - i > 1 {
            let mut longest = 0usize;
            let mut gap = 1 << 20;
            for o in &out[i..j] {
                longest = longest.max(o.code().len());
                gap = gap.min(o.gap);
            }
            for o in &mut out[i..j] {
                o.gap = (longest - o.code().len()) as i32 + gap.max(1);
            }
        }
        i = j;
    }
}

fn same_tokens(a: &[Token], b: &[Token], where_: &mut String) -> bool {
    let (mut i, mut j) = (0, 0);
    loop {
        let ea = i >= a.len() || a[i].kind == Tok::End;
        let eb = j >= b.len() || b[j].kind == Tok::End;
        if ea || eb {
            if ea != eb {
                *where_ = "the token count changed".into();
            }
            return ea == eb;
        }
        if a[i].kind != b[j].kind || a[i].text != b[j].text || a[i].unit != b[j].unit || a[i].flags != b[j].flags {
            *where_ = format!("line {}: '{}' became '{}'", a[i].loc.line, a[i].text, b[j].text);
            return false;
        }
        i += 1;
        j += 1;
    }
}

pub fn format_kind_of(path: &str) -> FormatKind {
    let slash = path.rfind(['/', '\\']);
    let ext = match path.rfind('.') {
        Some(d) if slash.is_none_or(|s| d > s) => path[d..].to_ascii_lowercase(),
        _ => String::new(),
    };
    match ext.as_str() {
        ".req" => FormatKind::Req,
        ".qry" => FormatKind::Qry,
        ".nav" => FormatKind::Nav,
        _ => FormatKind::Dil,
    }
}

/// Formats one file's text. On a problem the source comes back unchanged and `error` says
/// why.
pub fn format_text(src: &[u8], kind: FormatKind, opt: &FormatOptions, error: &mut String) -> Vec<u8> {
    let bom = src.len() >= 3 && src[0] == 0xEF && src[1] == 0xBB && src[2] == 0xBF;
    let start = if bom { 3 } else { 0 };
    let (mut has_crlf, mut has_bare_lf, mut has_lone_cr) = (false, false, false);
    for k in start..src.len() {
        if src[k] == b'\r' {
            if k + 1 < src.len() && src[k + 1] == b'\n' {
                has_crlf = true;
            } else {
                has_lone_cr = true;
            }
        } else if src[k] == b'\n' && (k == start || src[k - 1] != b'\r') {
            has_bare_lf = true;
        }
    }
    if has_lone_cr || (has_crlf && has_bare_lf) {
        *error = "it mixes line endings, or holds a carriage return outside one; \
                  formatting would rewrite string contents, so it is left as it is"
            .into();
        return src.to_vec();
    }
    let crlf = has_crlf;
    let bytes: Vec<u8> = src[start..].iter().copied().filter(|&c| c != b'\r').collect();
    // A byte that is not UTF-8 is lexed as the loader's stand-in and written back as it was.
    let s = crate::loader::source_text(&bytes);

    let lo = LexOptions { multiline_strings: kind == FormatKind::Qry, keep_comments: true, native: opt.native };
    let mut d = Diags::new("<format>");
    let toks = lex(&s, &mut d, lo);
    if d.failed() {
        *error = "it does not lex cleanly, so it is left as it is".into();
        return src.to_vec();
    }
    if toks.is_empty() || toks[0].kind == Tok::End {
        return src.to_vec();
    }

    let out = Formatter::new(&s, &toks, opt).run();

    let mut d2 = Diags::new("<format>");
    let out = String::from_utf8(out).expect("copied from a str");
    let again = lex(&out, &mut d2, lo);
    let mut where_ = String::new();
    if d2.failed() || !same_tokens(&toks, &again, &mut where_) {
        *error = format!(
            "the formatter would have changed what the file says ({}); left as it is",
            if where_.is_empty() { "a lexical error" } else { &where_ }
        );
        return src.to_vec();
    }

    let mut r = Vec::with_capacity(out.len() + out.len() / 16 + 3);
    if bom {
        r.extend_from_slice(b"\xEF\xBB\xBF");
    }
    for c in crate::loader::source_bytes(&out) {
        if c == b'\n' && crlf {
            r.push(b'\r');
        }
        r.push(c);
    }
    r
}

/// The `.dilformat` nearest above `path` (its `indent: N`), or the defaults.
pub fn format_options_for(path: &str, native: NativeLang) -> FormatOptions {
    let mut o = FormatOptions { native, ..FormatOptions::default() };
    let abs = std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
    let mut dir = abs.parent().map(Path::to_path_buf);
    let mut depth = 0;
    while let Some(d) = dir {
        if depth >= 32 || d.as_os_str().is_empty() {
            break;
        }
        let cfg = d.join(".dilformat");
        if cfg.exists()
            && let Ok(text) = std::fs::read(&cfg) {
                let text = String::from_utf8_lossy(&text);
                for line in text.split('\n') {
                    let Some(c) = line.find(':') else { continue };
                    let key = line[..c].trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t', '\r']);
                    if key == "indent" {
                        let n = atoi(&line[c + 1..]);
                        if (0..=16).contains(&n) {
                            o.indent = n;
                        }
                    }
                }
                return o;
            }
        dir = d.parent().map(Path::to_path_buf);
        depth += 1;
    }
    o
}

/// C's atoi: leading spaces, a sign, digits; 0 when there are none.
pub fn atoi(s: &str) -> i32 {
    let s = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut n: i64 = 0;
    for c in rest.bytes() {
        if !c.is_ascii_digit() {
            break;
        }
        n = (n * 10 + (c - b'0') as i64).min(i32::MAX as i64 + 1);
    }
    (if neg { -n } else { n }) as i32
}

/// `rdilc --format [--write|-i] [--check] [--kind <ext>|--path <file>] [--native-cxx] [file...]`
pub fn format_main(args: &[String]) -> i32 {
    let (mut write, mut check) = (false, false);
    let mut stdin_kind = FormatKind::Dil;
    let mut stdin_path = "./x".to_string();
    let mut native = NativeLang::Rust;
    let mut files = Vec::new();
    let mut k = 0;
    while k < args.len() {
        let a = &args[k];
        if a == "--write" || a == "-i" {
            write = true;
        } else if a == "--check" {
            check = true;
        } else if a == "--native-cxx" {
            native = NativeLang::Cxx;
        } else if a == "--kind" && k + 1 < args.len() {
            k += 1;
            stdin_kind = format_kind_of(&format!("x.{}", args[k]));
        } else if a == "--path" && k + 1 < args.len() {
            k += 1;
            stdin_path = args[k].clone();
            stdin_kind = format_kind_of(&stdin_path);
        } else if a.len() > 1 && a.starts_with('-') {
            eprintln!("rdilc: --format: unknown option {a} (it takes --write, --check, --kind <ext>, --path <file>, --native-cxx)");
            return 2;
        } else {
            files.push(a.clone());
        }
        k += 1;
    }
    if check {
        write = false;
    }
    let mut stdout = std::io::stdout().lock();
    if files.is_empty() {
        let mut buf = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut buf);
        let mut err = String::new();
        let out = format_text(&buf, stdin_kind, &format_options_for(&stdin_path, native), &mut err);
        if !err.is_empty() {
            eprintln!("rdilc: <stdin>: {err}");
        }
        let _ = stdout.write_all(&out);
        return if err.is_empty() { 0 } else { 2 };
    }

    let (mut changed, mut failed) = (0, 0);
    for f in &files {
        let Ok(text) = std::fs::read(f) else {
            eprintln!("rdilc: cannot read {f}");
            failed += 1;
            continue;
        };
        let mut err = String::new();
        let out = format_text(&text, format_kind_of(f), &format_options_for(f, native), &mut err);
        if !err.is_empty() {
            eprintln!("{f}: {err}");
            failed += 1;
        }
        if out == text {
            if !write && !check {
                let _ = stdout.write_all(&out);
            }
            continue;
        }
        changed += 1;
        if write {
            // Through a sibling temp file and a rename.
            let tmp = format!("{f}.dilformat-tmp");
            let ok = std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, f).is_ok();
            if !ok {
                let _ = std::fs::remove_file(&tmp);
                eprintln!("rdilc: cannot write {f}");
                failed += 1;
            }
        } else if check {
            let _ = writeln!(stdout, "{f}: would be reformatted");
        } else {
            let _ = stdout.write_all(&out);
        }
    }
    if failed > 0 {
        return 2;
    }
    if check && changed > 0 { 1 } else { 0 }
}
