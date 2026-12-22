//! The model of a document: the blocks of text and the tables it flows in, in order, made
//! from the parsed nodes and their styles (DIL's dil_flow.h). It holds no geometry; the
//! layout works from this.
//!
//! Positions are what a reader saves to come back to, so they are fixed here. They count
//! UTF-16 units. A block takes its text and one more for the break that ends it. A line
//! break is U+2028 in the text and a picture U+FFFC. A table is preceded and followed by a
//! block, its cells follow one another, row by row as written, and a short row is made up
//! with empty cells.

use crate::html_dom::{Dom, Kind, Node, NodeId, Ns};
use crate::style::{Display, ListType, Style, WhiteSpace};
use std::collections::HashMap;

pub const LINE_BREAK: char = '\u{2028}';
pub const PICTURE: char = '\u{FFFC}';

/// The text from `at` (an index into [`Block::text`]) to the next run.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub at: usize,
    /// The element whose style it has.
    pub node: NodeId,
    /// The `<a href>` it is in.
    pub link: Option<NodeId>,
}

#[derive(Debug, Default)]
pub struct Block {
    pub pos: usize,
    /// UTF-16 units, the block's own break included.
    pub len: usize,
    /// The element it belongs to: its margins, background, breaks.
    pub node: NodeId,
    pub text: Vec<char>,
    pub runs: Vec<Run>,
    /// The `<img>` of each [`PICTURE`], in order.
    pub pictures: Vec<NodeId>,
    /// An `<hr>`: a line across, no text.
    pub rule: bool,
    /// The list marker it carries, and what a numbered one says.
    pub marker: Option<(ListType, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Block(usize),
    Table(usize),
}

#[derive(Debug)]
pub struct Cell {
    /// None: made up, for a short row.
    pub node: Option<NodeId>,
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    pub items: Vec<Item>,
}

#[derive(Debug, Default)]
pub struct Table {
    pub node: NodeId,
    pub rows: usize,
    pub columns: usize,
    /// In position order.
    pub cells: Vec<Cell>,
}

#[derive(Debug, Default)]
pub struct Flow {
    /// In position order.
    pub blocks: Vec<Block>,
    pub tables: Vec<Table>,
    pub body: Vec<Item>,
    /// An id, or an `<a>`'s name, to its position.
    pub anchors: HashMap<String, usize>,
    pub title: String,
    pub length: usize,
}

pub fn build(dom: &Dom, styles: &[Style]) -> Flow {
    if dom.nodes.is_empty() {
        return Flow::default();
    }
    let mut b = Builder {
        dom,
        styles,
        flow: Flow::default(),
        column: Column::default(),
        owners: vec![0],
        link: None,
        lists: vec![List { next: 1, step: 1 }],
        pending: Vec::new(),
        anchors: Vec::new(),
        has_title: false,
        depth: 0,
    };
    b.new_block(0);
    b.node(0, None);
    b.flow.body = std::mem::take(&mut b.column.items);
    b.finish()
}

/// Elements deeper than this give only their text, as browsers flatten them.
const DEPTH: usize = 512;

// --- characters ---------------------------------------------------------------

/// HTML's white space, which CSS collapses.
fn collapsible(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// White space of any width, but not a no-break space: none of it is shown at the start of a
/// line and, unless kept, a run of it is one space. (CSS collapses only HTML's; positions
/// have always been counted this way.)
fn space(c: char) -> bool {
    collapsible(c)
        || matches!(c, '\x0B' | '\u{85}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}'
            | '\u{205F}' | '\u{3000}')
}

fn units(s: &[char]) -> usize {
    s.iter().map(|c| c.len_utf16()).sum()
}

/// A whole number at the start of an attribute, as HTML reads one.
fn integer(s: Option<&str>) -> Option<i64> {
    let s = s?.trim_start_matches(collapsible);
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut n = 0i64;
    let mut any = false;
    for d in digits.bytes().take_while(u8::is_ascii_digit) {
        n = (n * 10 + i64::from(d - b'0')).min(1_000_000_000);
        any = true;
    }
    any.then_some(if negative { -n } else { n })
}

// --- the builder ----------------------------------------------------------------

#[derive(Clone, Copy)]
struct List {
    next: i64,
    step: i64,
}

/// Where the walk is inside one column of blocks: the body, or a cell.
#[derive(Default)]
struct Column {
    items: Vec<Item>,
    /// The block being filled.
    block: usize,
    /// A block element ended: what comes next starts another.
    closed: bool,
    /// An empty block a following block element may not take.
    held: bool,
    /// The text ends in a space that further ones collapse into.
    spaced: bool,
}

struct Builder<'a> {
    dom: &'a Dom,
    styles: &'a [Style],
    flow: Flow,
    column: Column,
    /// The open block elements, innermost last.
    owners: Vec<NodeId>,
    link: Option<NodeId>,
    lists: Vec<List>,
    /// Anchors waiting for something to stand before.
    pending: Vec<String>,
    /// Name, block, index into its text.
    anchors: Vec<(String, usize, usize)>,
    has_title: bool,
    depth: usize,
}

impl<'a> Builder<'a> {
    fn current(&mut self) -> &mut Block {
        &mut self.flow.blocks[self.column.block]
    }

    fn empty(&self) -> bool {
        let b = &self.flow.blocks[self.column.block];
        b.text.is_empty() && !b.rule
    }

    fn owner(&self) -> NodeId {
        self.owners.last().copied().unwrap_or(0)
    }

    fn new_block(&mut self, owner: NodeId) {
        self.column.block = self.flow.blocks.len();
        self.column.items.push(Item::Block(self.column.block));
        self.flow.blocks.push(Block { node: owner, ..Block::default() });
        (self.column.closed, self.column.held, self.column.spaced) = (false, false, false);
    }

    /// A block element begins. An empty block is taken over rather than left.
    fn open_block(&mut self, owner: NodeId) {
        if !self.empty() || self.column.held {
            self.new_block(owner);
        } else {
            self.current().node = owner;
            self.column.closed = false;
        }
    }

    /// Something is about to be put in the flow.
    fn ready(&mut self) {
        if !self.column.closed {
            return;
        }
        let owner = self.owner();
        if self.empty() {
            self.current().node = owner;
            (self.column.closed, self.column.held) = (false, false);
        } else {
            self.new_block(owner);
        }
    }

    fn resolve_anchors(&mut self) {
        let block = self.column.block;
        let at = self.flow.blocks[block].text.len();
        self.anchors.extend(self.pending.drain(..).map(|name| (name, block, at)));
    }

    fn put(&mut self, c: char, style: NodeId, spaced: bool) {
        self.ready();
        self.resolve_anchors();
        let link = self.link;
        let b = self.current();
        if b.runs.last().is_none_or(|r| r.node != style || r.link != link) {
            b.runs.push(Run { at: b.text.len(), node: style, link });
        }
        b.text.push(c);
        self.column.spaced = spaced;
    }

    fn at_line_start(&self) -> bool {
        self.column.closed || self.flow.blocks[self.column.block].text.last().is_none_or(|&c| c == LINE_BREAK)
    }

    /// A newline that is kept ends its block, whether or not anything was in it.
    fn hard_break(&mut self) {
        self.ready();
        self.resolve_anchors();
        let owner = self.owner();
        self.new_block(owner);
    }

    /// Is this the last thing inside a `<pre>`?
    fn ends_pre(&self, mut i: NodeId) -> bool {
        loop {
            let n = &self.dom.nodes[i];
            if n.kind == Kind::Element && n.name == "pre" {
                return true;
            }
            match (n.next, n.parent) {
                (None, Some(parent)) => i = parent,
                _ => return false,
            }
        }
    }

    /// `before` is the element ahead of it among its siblings.
    fn text(&mut self, i: NodeId, parent: NodeId, before: Option<NodeId>) {
        let ws = self.styles[parent].white_space;
        let mut s: Vec<char> = self.dom.nodes[i].data.chars().collect();

        if matches!(ws, WhiteSpace::Pre | WhiteSpace::PreWrap) {
            if s.last() == Some(&'\n') && self.ends_pre(i) {
                s.pop();
            }
            for c in s {
                if c == '\n' {
                    self.hard_break();
                } else {
                    self.put(c, parent, false);
                }
            }
            return;
        }

        // Blank text between blocks. One character after a block element is only the
        // markup's layout; more of it is a space at the end of the block before.
        if self.column.closed && s.iter().all(|&c| space(c) || c == '\u{A0}') {
            let after_block = before.is_some_and(|p| self.styles[p].display != Display::Inline);
            if s.len() == 1 && after_block {
                return;
            }
            if s.iter().all(|&c| collapsible(c)) {
                let spaced = self.column.spaced;
                let last = self.current().text.last().copied();
                if last.is_some_and(|c| c != LINE_BREAK) && !spaced {
                    self.column.closed = false;
                    self.put(' ', parent, true);
                    self.column.closed = true;
                }
                return;
            }
        }

        let pre_line = ws == WhiteSpace::PreLine;
        for c in s {
            if pre_line && c == '\n' {
                if !self.at_line_start() && self.column.spaced {
                    self.current().text.pop();
                }
                self.hard_break();
            } else if !space(c) {
                self.put(c, parent, false);
            } else if !self.at_line_start() && !self.column.spaced {
                self.put(if collapsible(c) { ' ' } else { c }, parent, true);
            }
        }
    }

    fn children(&mut self, i: NodeId) {
        let dom = self.dom;
        let mut before = None;
        for c in dom.children(i) {
            if self.depth < DEPTH {
                self.node(c, before);
            } else {
                self.flatten(c);
            }
            if dom.nodes[c].kind == Kind::Element {
                before = Some(c);
            }
        }
    }

    /// The text under a node, without walking into it by recursion.
    fn flatten(&mut self, root: NodeId) {
        let dom = self.dom;
        let mut at = Some(root);
        while let Some(mut i) = at {
            let n = &dom.nodes[i];
            if n.kind == Kind::Text
                && let Some(parent) = n.parent
            {
                self.text(i, parent, None);
            }
            if n.kind == Kind::Element && n.first_child.is_some() && self.styles[i].display != Display::None {
                at = n.first_child;
                continue;
            }
            while i != root && dom.nodes[i].next.is_none() {
                let Some(parent) = dom.nodes[i].parent else { break };
                i = parent;
            }
            at = if i == root { None } else { dom.nodes[i].next };
        }
    }

    /// The children of a block element, which owns what they make.
    fn inside(&mut self, i: NodeId) {
        self.owners.push(i);
        self.children(i);
        self.owners.pop();
    }

    fn node(&mut self, i: NodeId, before: Option<NodeId>) {
        let n: &'a Node = &self.dom.nodes[i];
        match n.kind {
            Kind::Text => {
                if let Some(parent) = n.parent.filter(|&p| p > 0) {
                    self.text(i, parent, before);
                }
                return;
            }
            Kind::Document => return self.children(i),
            Kind::Element => {}
            _ => return,
        }

        let is_html = n.ns == Ns::Html;
        let tag = if is_html { n.name.as_str() } else { "" };
        if tag == "title" && !self.has_title {
            self.title(i);
        }
        let display = self.styles[i].display;
        if display == Display::None {
            // <head> shows nothing, but the document's title is in it.
            if tag == "head" && !self.has_title {
                let title = self.dom.children(i).find(|&c| {
                    let child = &self.dom.nodes[c];
                    child.kind == Kind::Element && child.ns == Ns::Html && child.name == "title"
                });
                if let Some(c) = title {
                    self.title(c);
                }
            }
            return;
        }

        if let Some(id) = n.attr("id") {
            self.pending.push(id.to_string());
        }
        if tag == "a"
            && let Some(name) = n.attr("name")
        {
            self.pending.push(name.to_string());
        }

        match tag {
            "br" => return self.put(LINE_BREAK, i, false),
            "img" => {
                let block = display != Display::Inline;
                if block {
                    self.open_block(i);
                }
                self.put(PICTURE, i, false);
                self.current().pictures.push(i);
                if block {
                    self.column.closed = true;
                }
                return;
            }
            "hr" => {
                self.open_block(i);
                self.resolve_anchors();
                self.current().rule = true;
                self.column.closed = true;
                return;
            }
            _ => {}
        }

        self.depth += 1;
        self.element(i, display);
        self.depth -= 1;
    }

    fn element(&mut self, i: NodeId, display: Display) {
        let n: &'a Node = &self.dom.nodes[i];
        let tag = if n.ns == Ns::Html { n.name.as_str() } else { "" };
        if tag == "table" && display == Display::Table {
            return self.table(i);
        }

        let outer_link = self.link;
        if tag == "a" && n.attr("href").is_some() {
            self.link = Some(i);
        }
        let list = matches!(tag, "ol" | "ul" | "menu");
        if list {
            let l = self.list_of(i);
            self.lists.push(l);
        }

        if display == Display::Inline {
            self.children(i);
        } else {
            self.open_block(i);
            if display == Display::ListItem {
                self.list_item(i);
            } else {
                self.inside(i);
            }
            self.column.closed = true;
        }

        if list {
            self.lists.pop();
        }
        self.link = outer_link;
    }

    fn list_of(&self, i: NodeId) -> List {
        let n = &self.dom.nodes[i];
        if n.name != "ol" {
            return List { next: 1, step: 1 };
        }
        let reversed = n.attr("reversed").is_some();
        let items = || {
            self.dom
                .children(i)
                .filter(|&c| self.dom.nodes[c].kind == Kind::Element && self.styles[c].display == Display::ListItem)
                .count() as i64
        };
        let next = integer(n.attr("start")).unwrap_or_else(|| if reversed { items() } else { 1 });
        List { next, step: if reversed { -1 } else { 1 } }
    }

    fn list_item(&mut self, i: NodeId) {
        let value = integer(self.dom.nodes[i].attr("value"));
        let Some(list) = self.lists.last_mut() else { return };
        let number = value.unwrap_or(list.next);
        list.next = number + list.step;

        let kind = self.styles[i].list_type;
        self.current().marker = (kind != ListType::None).then_some((kind, number));
        let block = self.column.block;
        self.inside(i);
        // An item with nothing in it leaves no marker for what takes its block.
        if self.column.block == block && self.empty() {
            self.current().marker = None;
        }
    }

    fn title(&mut self, i: NodeId) {
        self.has_title = true;
        let text: String =
            self.dom.children(i).map(|c| &self.dom.nodes[c]).filter(|n| n.kind == Kind::Text).map(|n| n.data.as_str()).collect();
        let words: Vec<&str> = text.split(collapsible).filter(|w| !w.is_empty()).collect();
        self.flow.title = words.join(" ");
    }

    // --- tables -----------------------------------------------------------------

    /// The captions, and the cells of each row as written.
    fn parts(&self, i: NodeId, captions: &mut Vec<NodeId>, rows: &mut Vec<Vec<NodeId>>) {
        for c in self.dom.children(i) {
            if self.dom.nodes[c].kind != Kind::Element {
                continue;
            }
            match self.styles[c].display {
                Display::Caption => captions.push(c),
                Display::RowGroup => self.parts(c, captions, rows),
                Display::Row => rows.push(
                    self.dom
                        .children(c)
                        .filter(|&cell| {
                            self.dom.nodes[cell].kind == Kind::Element && self.styles[cell].display == Display::Cell
                        })
                        .collect(),
                ),
                _ => {}
            }
        }
    }

    /// colspan and rowspan, within HTML's limits.
    fn span(&self, cell: NodeId, name: &str, most: i64) -> usize {
        let n = match integer(self.dom.nodes[cell].attr(name)) {
            Some(0) if most != 1000 => most,
            Some(n) if n > 0 => n.min(most),
            _ => 1,
        };
        n as usize
    }

    /// Which slots each cell takes: the first free ones of its row.
    fn grid(&self, node: NodeId, rows: &[Vec<NodeId>]) -> Table {
        let mut t = Table { node, rows: rows.len(), ..Table::default() };
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); rows.len()];
        let is_taken = |taken: &[Vec<bool>], row: usize, column: usize| taken[row].get(column) == Some(&true);
        // A hostile table cannot ask for more slots than this.
        let mut budget = 100_000usize;
        for (row, cells) in rows.iter().enumerate() {
            let mut column = 0;
            for &cell in cells {
                while is_taken(&taken, row, column) {
                    column += 1;
                }
                let mut columns = self.span(cell, "colspan", 1000);
                let mut height = self.span(cell, "rowspan", 65534).min(rows.len() - row);
                if columns * height > budget {
                    (columns, height) = (1, 1);
                }
                budget = budget.saturating_sub(columns * height);
                for r in &mut taken[row..row + height] {
                    if r.len() < column + columns {
                        r.resize(column + columns, false);
                    }
                    r[column..column + columns].fill(true);
                }
                t.columns = t.columns.max(column + columns);
                t.cells.push(Cell { node: Some(cell), row, column, rows: height, columns, items: Vec::new() });
                column += columns;
            }
        }
        // Short rows are made up, each after its own cells.
        let mut all = Vec::with_capacity(t.cells.len());
        let mut cells = std::mem::take(&mut t.cells).into_iter().peekable();
        for row in 0..rows.len() {
            while let Some(c) = cells.next_if(|c| c.row == row) {
                all.push(c);
            }
            for column in 0..t.columns {
                if budget == 0 {
                    break;
                }
                if !is_taken(&taken, row, column) {
                    all.push(Cell { node: None, row, column, rows: 1, columns: 1, items: Vec::new() });
                    budget -= 1;
                }
            }
        }
        t.cells = all;
        t
    }

    fn table(&mut self, i: NodeId) {
        let (mut captions, mut rows) = (Vec::new(), Vec::new());
        self.parts(i, &mut captions, &mut rows);
        let owner = self.owner();
        for caption in captions {
            self.open_block(caption);
            self.inside(caption);
            self.column.closed = true;
        }
        if rows.iter().all(Vec::is_empty) {
            return;
        }

        let mut t = self.grid(i, &rows);
        // The block before the table is the one being filled, empty or not.
        let index = self.flow.tables.len();
        self.flow.tables.push(Table::default());
        self.column.items.push(Item::Table(index));

        let outer = std::mem::take(&mut self.column);
        let mut last_empty = false;
        for c in &mut t.cells {
            self.column = Column::default();
            self.new_block(c.node.unwrap_or(i));
            if let Some(node) = c.node {
                if let Some(id) = self.dom.nodes[node].attr("id") {
                    self.pending.push(id.to_string());
                }
                self.inside(node);
            }
            last_empty = self.empty();
            c.items = std::mem::take(&mut self.column.items);
        }
        self.column = outer;
        self.flow.tables[index] = t;

        // The block after it takes text that follows. A block element starts its own
        // instead, unless the last cell was empty.
        self.new_block(owner);
        self.column.held = !last_empty;
    }

    fn finish(mut self) -> Flow {
        let mut pos = 0;
        for b in &mut self.flow.blocks {
            b.pos = pos;
            b.len = units(&b.text) + 1;
            pos += b.len;
        }
        self.flow.length = pos;
        for (name, block, at) in self.anchors {
            let b = &self.flow.blocks[block];
            let position = b.pos + units(&b.text[..at.min(b.text.len())]);
            self.flow.anchors.entry(name).or_insert(position);
        }
        self.flow
    }
}
