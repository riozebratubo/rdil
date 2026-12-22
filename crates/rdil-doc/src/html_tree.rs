//! HTML tree construction: HTML standard 13.2.6, scripting disabled (DIL's
//! dil_html_tree.cpp). A mode's function answers false when the token is to be handled
//! again, in the mode it has just chosen.

use crate::html_dom::{Attr, Dom, Kind, Node, NodeId, Ns, preprocess};
use crate::html_token::{Content, Tok, Token, Tokenizer};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
}

/// Whether `name` is one of the space-separated names of `list`.
fn among(name: &str, list: &str) -> bool {
    list.split(' ').any(|n| n == name)
}

const HEADINGS: &str = "h1 h2 h3 h4 h5 h6";
const VOID: &str = "area base basefont bgsound br col embed frame hr img input keygen link meta param source track wbr";
const SPECIAL: &str =
    "address applet area article aside base basefont bgsound blockquote body br button caption center \
     col colgroup dd details dir div dl dt embed fieldset figcaption figure footer form frame frameset \
     h1 h2 h3 h4 h5 h6 head header hgroup hr html iframe img input keygen li link listing main marquee \
     menu meta nav noembed noframes noscript object ol p param plaintext pre script search section \
     select source style summary table tbody td template textarea tfoot th thead title tr track ul wbr xmp";
const IMPLIED: &str = "dd dt li optgroup option p rb rp rt rtc";

/// The public identifiers that put a document in quirks mode.
fn quirks_public(id: &str, has_system: bool) -> bool {
    const PREFIXES: &[&str] = &[
        "+//silmaril//dtd html pro v0r11 19970101//", "-//as//dtd html 3.0 aswedit + extensions//",
        "-//advasoft ltd//dtd html 3.0 aswedit + extensions//", "-//ietf//dtd html 2.0 level 1//",
        "-//ietf//dtd html 2.0 level 2//", "-//ietf//dtd html 2.0 strict level 1//",
        "-//ietf//dtd html 2.0 strict level 2//", "-//ietf//dtd html 2.0 strict//", "-//ietf//dtd html 2.0//",
        "-//ietf//dtd html 2.1e//", "-//ietf//dtd html 3.0//", "-//ietf//dtd html 3.2 final//",
        "-//ietf//dtd html 3.2//", "-//ietf//dtd html 3//", "-//ietf//dtd html level 0//",
        "-//ietf//dtd html level 1//", "-//ietf//dtd html level 2//", "-//ietf//dtd html level 3//",
        "-//ietf//dtd html strict level 0//", "-//ietf//dtd html strict level 1//",
        "-//ietf//dtd html strict level 2//", "-//ietf//dtd html strict level 3//",
        "-//ietf//dtd html strict//", "-//ietf//dtd html//", "-//metrius//dtd metrius presentational//",
        "-//microsoft//dtd internet explorer 2.0 html strict//", "-//microsoft//dtd internet explorer 2.0 html//",
        "-//microsoft//dtd internet explorer 2.0 tables//", "-//microsoft//dtd internet explorer 3.0 html strict//",
        "-//microsoft//dtd internet explorer 3.0 html//", "-//microsoft//dtd internet explorer 3.0 tables//",
        "-//netscape comm. corp.//dtd html//", "-//netscape comm. corp.//dtd strict html//",
        "-//o'reilly and associates//dtd html 2.0//", "-//o'reilly and associates//dtd html extended 1.0//",
        "-//o'reilly and associates//dtd html extended relaxed 1.0//", "-//sq//dtd html 2.0 hotmetal + extensions//",
        "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
        "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
        "-//spyglass//dtd html 2.0 extended//", "-//sun microsystems corp.//dtd hotjava html//",
        "-//sun microsystems corp.//dtd hotjava strict html//", "-//w3c//dtd html 3 1995-03-24//",
        "-//w3c//dtd html 3.2 draft//", "-//w3c//dtd html 3.2 final//", "-//w3c//dtd html 3.2//",
        "-//w3c//dtd html 3.2s draft//", "-//w3c//dtd html 4.0 frameset//", "-//w3c//dtd html 4.0 transitional//",
        "-//w3c//dtd html experimental 19960712//", "-//w3c//dtd html experimental 970421//",
        "-//w3c//dtd w3 html//", "-//w3o//dtd w3 html 3.0//", "-//webtechs//dtd mozilla html 2.0//",
        "-//webtechs//dtd mozilla html//",
    ];
    matches!(id, "-//w3o//dtd w3 html strict 3.0//en//" | "-/w3c/dtd html 4.0 transitional/en" | "html")
        || PREFIXES.iter().any(|p| id.starts_with(p))
        || !has_system
            && (id.starts_with("-//w3c//dtd html 4.01 frameset//")
                || id.starts_with("-//w3c//dtd html 4.01 transitional//"))
}

/// Foreign content's case adjustments: the tokenizer lower-cased the names.
fn adjust_case(ns: Ns, name: &mut String, attrs: &mut [Attr]) {
    const ELEMENTS: &str = "altGlyph altGlyphDef altGlyphItem animateColor animateMotion animateTransform clipPath \
        feBlend feColorMatrix feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting \
        feDisplacementMap feDistantLight feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR \
        feGaussianBlur feImage feMerge feMergeNode feMorphology feOffset fePointLight \
        feSpecularLighting feSpotLight feTile feTurbulence foreignObject glyphRef linearGradient \
        radialGradient textPath";
    const ATTRIBUTES: &str = "attributeName attributeType baseFrequency baseProfile calcMode clipPathUnits \
        diffuseConstant edgeMode filterUnits glyphRef gradientTransform gradientUnits kernelMatrix \
        kernelUnitLength keyPoints keySplines keyTimes lengthAdjust limitingConeAngle markerHeight markerUnits \
        markerWidth maskContentUnits maskUnits numOctaves pathLength patternContentUnits \
        patternTransform patternUnits pointsAtX pointsAtY pointsAtZ preserveAlpha \
        preserveAspectRatio primitiveUnits refX refY repeatCount repeatDur requiredExtensions \
        requiredFeatures specularConstant specularExponent spreadMethod startOffset stdDeviation \
        stitchTiles surfaceScale systemLanguage tableValues targetX targetY textLength viewBox \
        viewTarget xChannelSelector yChannelSelector zoomAndPan";
    let recase = |s: &mut String, list: &str| {
        if let Some(found) = list.split(' ').find(|n| n.eq_ignore_ascii_case(s)) {
            found.clone_into(s);
        }
    };
    match ns {
        Ns::Svg => {
            recase(name, ELEMENTS);
            for a in attrs {
                recase(&mut a.name, ATTRIBUTES);
            }
        }
        Ns::MathMl => {
            for a in attrs.iter_mut().filter(|a| a.name == "definitionurl") {
                "definitionURL".clone_into(&mut a.name);
            }
        }
        Ns::Html => {}
    }
}

struct Builder<'a> {
    dom: Dom,
    tok: Tokenizer<'a>,
    open: Vec<NodeId>,
    /// The active formatting elements; None is a marker.
    formatting: Vec<Option<NodeId>>,
    template_modes: Vec<Mode>,
    table_text: String,
    /// Not all white space.
    table_text_solid: bool,
    mode: Mode,
    original: Mode,
    head: Option<NodeId>,
    form: Option<NodeId>,
    fragment_context: Option<NodeId>,
    frameset_ok: bool,
    foster: bool,
    skip_lf: bool,
    stopped: bool,
}

pub fn parse(bytes: &[u8]) -> Dom {
    let input = preprocess(bytes);
    let mut b = Builder::new(&input);
    b.run();
    b.dom
}

/// The same, for a fragment in the context of an element (the standard's fragment case). The
/// parsed nodes are the children of the root `<html>` element.
pub fn parse_fragment(bytes: &[u8], context_ns: Ns, context_name: &str) -> Dom {
    let input = preprocess(bytes);
    let mut b = Builder::new(&input);
    b.context(context_ns, context_name);
    b.run();
    b.dom
}

impl<'a> Builder<'a> {
    fn new(input: &'a str) -> Self {
        let mut dom = Dom::default();
        dom.nodes.reserve(input.len() / 24 + 16);
        dom.nodes.push(Node { kind: Kind::Document, ..Node::default() });
        dom.xhtml = input.trim_start_matches([' ', '\t', '\n', '\x0C']).starts_with("<?xml");
        Builder {
            dom,
            tok: Tokenizer::new(input),
            open: Vec::new(),
            formatting: Vec::new(),
            template_modes: Vec::new(),
            table_text: String::new(),
            table_text_solid: false,
            mode: Mode::Initial,
            original: Mode::Initial,
            head: None,
            form: None,
            fragment_context: None,
            frameset_ok: true,
            foster: false,
            skip_lf: false,
            stopped: false,
        }
    }

    fn context(&mut self, ns: Ns, name: &str) {
        let context = self.create(name, Vec::new(), ns);
        self.fragment_context = Some(context);
        let root = self.create("html", Vec::new(), Ns::Html);
        self.insert(0, None, root);
        self.open.push(root);
        if ns == Ns::Html {
            match name {
                "title" | "textarea" => self.tok.set_content(Content::Rcdata, ""),
                "style" | "xmp" | "iframe" | "noembed" | "noframes" => self.tok.set_content(Content::Rawtext, ""),
                "script" => self.tok.set_content(Content::ScriptData, ""),
                "plaintext" => self.tok.set_content(Content::Plaintext, ""),
                "template" => self.template_modes.push(Mode::InTemplate),
                "form" => self.form = Some(context),
                _ => {}
            }
        }
        self.reset_mode();
    }

    fn run(&mut self) {
        while !self.stopped {
            self.tok.cdata = !self.open.is_empty() && self.node(self.adjusted_current()).ns != Ns::Html;
            let mut t = self.tok.next_token();
            if std::mem::take(&mut self.skip_lf)
                && matches!(t.ty, Tok::Space | Tok::Text)
                && t.data.starts_with('\n')
            {
                t.data.remove(0);
                if t.data.is_empty() {
                    continue;
                }
            }
            // XHTML: <x/> closes x. (A void element needs no help, and </br> would add a
            // second one.)
            let mut close = None;
            if t.ty == Tok::StartTag {
                if t.name == "html"
                    && t.attrs.iter().any(|a| a.name == "xmlns" && a.value == "http://www.w3.org/1999/xhtml")
                {
                    self.dom.xhtml = true;
                }
                let foreign_tag = among(&t.name, "svg math")
                    || !self.open.is_empty() && self.node(self.adjusted_current()).ns != Ns::Html;
                if t.self_closing
                    && self.dom.xhtml
                    && !foreign_tag
                    && !among(&t.name, VOID)
                    && !among(&t.name, "html body image")
                {
                    close = Some(t.name.clone());
                }
            }
            while !self.dispatch(&mut t) {}
            if let Some(name) = close.filter(|_| !self.stopped) {
                self.tok.set_content(Content::Data, "");
                self.skip_lf = false;
                let mut end = Token::end_tag(&name);
                while !self.dispatch(&mut end) {}
            }
        }
    }

    // ---- the stack ----------------------------------------------------------

    fn node(&self, id: NodeId) -> &Node {
        &self.dom.nodes[id]
    }

    fn current(&self) -> NodeId {
        self.open[self.open.len() - 1]
    }

    fn is(&self, id: NodeId, names: &str) -> bool {
        let n = self.node(id);
        n.ns == Ns::Html && n.kind == Kind::Element && among(&n.name, names)
    }

    fn current_is(&self, names: &str) -> bool {
        !self.open.is_empty() && self.is(self.current(), names)
    }

    fn in_stack(&self, names: &str) -> Option<NodeId> {
        self.open.iter().rev().copied().find(|&n| self.is(n, names))
    }

    // ---- the tree -----------------------------------------------------------

    fn new_node(&mut self, node: Node) -> NodeId {
        self.dom.nodes.push(node);
        self.dom.nodes.len() - 1
    }

    fn detach(&mut self, child: NodeId) {
        let n = &mut self.dom.nodes[child];
        let Some(parent) = n.parent.take() else { return };
        let (prev, next) = (n.prev.take(), n.next.take());
        match prev {
            Some(p) => self.dom.nodes[p].next = next,
            None => self.dom.nodes[parent].first_child = next,
        }
        match next {
            Some(x) => self.dom.nodes[x].prev = prev,
            None => self.dom.nodes[parent].last_child = prev,
        }
    }

    fn insert(&mut self, parent: NodeId, before: Option<NodeId>, child: NodeId) {
        self.detach(child);
        let prev = match before {
            Some(b) => self.node(b).prev,
            None => self.node(parent).last_child,
        };
        let n = &mut self.dom.nodes[child];
        (n.parent, n.prev, n.next) = (Some(parent), prev, before);
        match prev {
            Some(p) => self.dom.nodes[p].next = Some(child),
            None => self.dom.nodes[parent].first_child = Some(child),
        }
        match before {
            Some(b) => self.dom.nodes[b].prev = Some(child),
            None => self.dom.nodes[parent].last_child = Some(child),
        }
    }

    /// The standard's "appropriate place for inserting a node": (parent, before).
    fn place(&self, target: NodeId) -> (NodeId, Option<NodeId>) {
        let mut parent = target;
        if self.foster && self.is(target, "table tbody tfoot thead tr") {
            parent = match self.open.iter().rposition(|&n| self.is(n, "template table")) {
                None => self.open[0],
                Some(i) if self.is(self.open[i], "template") => self.open[i],
                Some(i) => match self.node(self.open[i]).parent {
                    Some(p) => return (p, Some(self.open[i])),
                    None => self.open[i - 1],
                },
            };
        }
        match self.node(parent).first_child {
            Some(content) if self.is(parent, "template") => (content, None),
            _ => (parent, None),
        }
    }

    fn add_text(&mut self, parent: NodeId, before: Option<NodeId>, text: &str) {
        let prev = match before {
            Some(b) => self.node(b).prev,
            None => self.node(parent).last_child,
        };
        if let Some(p) = prev.filter(|&p| self.node(p).kind == Kind::Text) {
            self.dom.nodes[p].data.push_str(text);
            return;
        }
        let n = self.new_node(Node { kind: Kind::Text, data: text.to_owned(), ..Node::default() });
        self.insert(parent, before, n);
    }

    fn insert_text(&mut self, text: &str) {
        let (parent, before) = self.place(self.current());
        if self.node(parent).kind != Kind::Document && !text.is_empty() {
            self.add_text(parent, before, text);
        }
    }

    fn add_comment(&mut self, t: &Token, parent: Option<NodeId>) {
        let (parent, before) = match parent {
            Some(p) => (p, None),
            None => self.place(self.current()),
        };
        let n = self.new_node(Node { kind: Kind::Comment, data: t.data.clone(), ..Node::default() });
        self.insert(parent, before, n);
    }

    fn create(&mut self, name: &str, attrs: Vec<Attr>, ns: Ns) -> NodeId {
        let n = self.new_node(Node { ns, name: name.to_owned(), attrs, ..Node::default() });
        if ns == Ns::Html && name == "template" {
            let content = self.new_node(Node { kind: Kind::Fragment, ..Node::default() });
            self.insert(n, None, content);
        }
        n
    }

    fn insert_element(&mut self, name: &str, attrs: Vec<Attr>, ns: Ns) -> NodeId {
        let n = self.create(name, attrs, ns);
        let (parent, before) = self.place(self.current());
        self.insert(parent, before, n);
        self.open.push(n);
        n
    }

    fn insert_for(&mut self, t: &Token) -> NodeId {
        self.insert_element(&t.name, t.attrs.clone(), Ns::Html)
    }

    fn insert_named(&mut self, name: &str) -> NodeId {
        self.insert_element(name, Vec::new(), Ns::Html)
    }

    /// A copy of an element, without its children.
    fn clone_of(&mut self, id: NodeId) -> NodeId {
        let (name, attrs) = (self.node(id).name.clone(), self.node(id).attrs.clone());
        self.create(&name, attrs, Ns::Html)
    }

    fn pop(&mut self) {
        self.open.pop();
    }

    fn pop_until(&mut self, names: &str) {
        while let Some(top) = self.open.pop() {
            if self.is(top, names) {
                return;
            }
        }
    }

    fn pop_until_node(&mut self, node: NodeId) {
        while let Some(top) = self.open.pop() {
            if top == node {
                return;
            }
        }
    }

    fn remove_open(&mut self, node: NodeId) {
        self.open.retain(|&n| n != node);
    }

    fn clear_to(&mut self, names: &str) {
        while !self.open.is_empty() && !self.current_is(names) {
            self.pop();
        }
    }

    // ---- the stack's scopes -------------------------------------------------

    fn scope_boundary(&self, id: NodeId, scope: Scope) -> bool {
        let n = self.node(id);
        if scope == Scope::Table {
            return self.is(id, "html table template");
        }
        match n.ns {
            Ns::MathMl => among(&n.name, "mi mo mn ms mtext annotation-xml"),
            Ns::Svg => among(&n.name, "foreignObject desc title"),
            Ns::Html => {
                scope == Scope::ListItem && among(&n.name, "ol ul")
                    || scope == Scope::Button && n.name == "button"
                    || among(&n.name, "applet caption html table td th marquee object select template")
            }
        }
    }

    fn has_in_scope_of(&self, names: &str, scope: Scope) -> bool {
        for &n in self.open.iter().rev() {
            if self.is(n, names) {
                return true;
            }
            if self.scope_boundary(n, scope) {
                return false;
            }
        }
        false
    }

    fn has_in_scope(&self, names: &str) -> bool {
        self.has_in_scope_of(names, Scope::Default)
    }

    fn has_in_table_scope(&self, names: &str) -> bool {
        self.has_in_scope_of(names, Scope::Table)
    }

    fn node_in_scope(&self, target: NodeId) -> bool {
        for &n in self.open.iter().rev() {
            if n == target {
                return true;
            }
            if self.scope_boundary(n, Scope::Default) {
                return false;
            }
        }
        false
    }

    fn implied(&mut self, except: &str) {
        while self.current_is(IMPLIED) && !self.current_is(except) {
            self.pop();
        }
    }

    fn close_p(&mut self) {
        if self.has_in_scope_of("p", Scope::Button) {
            self.implied("p");
            self.pop_until("p");
        }
    }

    // ---- active formatting elements -----------------------------------------

    fn marker(&mut self) {
        self.formatting.push(None);
    }

    fn clear_to_marker(&mut self) {
        while let Some(Some(_)) = self.formatting.pop() {}
    }

    fn formatting_named(&self, name: &str) -> Option<NodeId> {
        self.formatting.iter().rev().map_while(|&e| e).find(|&e| self.node(e).name == name)
    }

    fn listed_at(&self, node: NodeId) -> Option<usize> {
        self.formatting.iter().position(|&e| e == Some(node))
    }

    fn forget(&mut self, node: NodeId) {
        self.formatting.retain(|&e| e != Some(node));
    }

    fn push_formatting(&mut self, node: NodeId) {
        // No more than three alike since the last marker.
        let b = self.node(node);
        let alike: Vec<NodeId> = self
            .formatting
            .iter()
            .rev()
            .map_while(|&e| e)
            .filter(|&e| {
                let a = self.node(e);
                a.name == b.name
                    && a.ns == b.ns
                    && a.attrs.len() == b.attrs.len()
                    && a.attrs.iter().all(|x| b.attr(&x.name) == Some(x.value.as_str()))
            })
            .collect();
        if let [.., _, _, earliest] = alike[..] {
            self.forget(earliest);
        }
        self.formatting.push(Some(node));
    }

    fn reconstruct(&mut self) {
        let open = |b: &Self, e: Option<NodeId>| e.is_none_or(|n| b.open.contains(&n));
        match self.formatting.last() {
            Some(&e) if !open(self, e) => {}
            _ => return,
        }
        let mut i = self.formatting.len() - 1;
        while i > 0 && !open(self, self.formatting[i - 1]) {
            i -= 1;
        }
        for at in i..self.formatting.len() {
            let Some(e) = self.formatting[at] else { continue };
            let (name, attrs) = (self.node(e).name.clone(), self.node(e).attrs.clone());
            self.formatting[at] = Some(self.insert_element(&name, attrs, Ns::Html));
        }
    }

    /// The standard's "adoption agency algorithm", for misnested formatting tags.
    fn adoption(&mut self, t: &Token) {
        if self.current_is(&t.name) && self.listed_at(self.current()).is_none() {
            self.pop();
            return;
        }
        for _ in 0..8 {
            let Some(element) = self.formatting_named(&t.name) else {
                self.any_other_end_tag(t);
                return;
            };
            let Some(at) = self.open.iter().position(|&n| n == element) else {
                self.forget(element);
                return;
            };
            if !self.node_in_scope(element) {
                return;
            }
            let block = self.open[at + 1..].iter().copied().find(|&n| {
                let e = self.node(n);
                match e.ns {
                    Ns::Html => among(&e.name, SPECIAL),
                    _ => {
                        self.mathml_text_point(n)
                            || e.name == "annotation-xml"
                            || e.ns == Ns::Svg && among(&e.name, "foreignObject desc title")
                    }
                }
            });
            let Some(block) = block else {
                self.pop_until_node(element);
                self.forget(element);
                return;
            };
            let ancestor = self.open[at - 1];
            let mut bookmark = self.listed_at(element).unwrap_or(0);
            let mut last = block;
            let mut walk = self.open.iter().position(|&n| n == block).unwrap_or(0);
            for inner in 1.. {
                walk -= 1;
                let n = self.open[walk];
                if n == element {
                    break;
                }
                let mut listed = self.listed_at(n);
                if let Some(i) = listed.filter(|_| inner > 3) {
                    self.formatting.remove(i);
                    if i < bookmark {
                        bookmark -= 1;
                    }
                    listed = None;
                }
                let Some(i) = listed else {
                    self.open.remove(walk);
                    continue;
                };
                let clone = self.clone_of(n);
                self.formatting[i] = Some(clone);
                self.open[walk] = clone;
                if last == block {
                    bookmark = i + 1;
                }
                self.insert(clone, None, last);
                last = clone;
            }
            let was = self.foster;
            self.foster = self.is(ancestor, "table tbody tfoot thead tr");
            let (parent, before) = self.place(ancestor);
            self.foster = was;
            self.insert(parent, before, last);

            let clone = self.clone_of(element);
            while let Some(child) = self.node(block).first_child {
                self.insert(clone, None, child);
            }
            self.insert(block, None, clone);

            if let Some(old) = self.listed_at(element) {
                self.formatting.remove(old);
                if old < bookmark {
                    bookmark -= 1;
                }
            }
            self.formatting.insert(bookmark.min(self.formatting.len()), Some(clone));
            self.remove_open(element);
            let after = self.open.iter().position(|&n| n == block).map_or(self.open.len(), |i| i + 1);
            self.open.insert(after, clone);
        }
    }

    fn any_other_end_tag(&mut self, t: &Token) {
        for i in (0..self.open.len()).rev() {
            let n = self.open[i];
            let e = self.node(n);
            if e.ns == Ns::Html && e.name == t.name {
                self.implied(&t.name);
                self.pop_until_node(n);
                return;
            }
            let special = match e.ns {
                Ns::Html => among(&e.name, SPECIAL),
                _ => self.mathml_text_point(n) || self.html_point(n) || e.name == "annotation-xml",
            };
            if special {
                return;
            }
        }
    }

    fn reset_mode(&mut self) {
        for i in (0..self.open.len()).rev() {
            let last = i == 0;
            let n = self.fragment_context.filter(|_| last).unwrap_or(self.open[i]);
            let node = self.node(n);
            if node.ns != Ns::Html {
                continue;
            }
            self.mode = match node.name.as_str() {
                "td" | "th" if !last => Mode::InCell,
                "tr" => Mode::InRow,
                "tbody" | "thead" | "tfoot" => Mode::InTableBody,
                "caption" => Mode::InCaption,
                "colgroup" => Mode::InColumnGroup,
                "table" => Mode::InTable,
                "template" => self.template_modes.last().copied().unwrap_or(Mode::InBody),
                "head" if !last => Mode::InHead,
                "body" => Mode::InBody,
                "frameset" => Mode::InFrameset,
                "html" if self.head.is_none() => Mode::BeforeHead,
                "html" => Mode::AfterHead,
                _ => continue,
            };
            return;
        }
        self.mode = Mode::InBody;
    }

    fn raw_element(&mut self, t: &Token, content: Content) {
        self.insert_for(t);
        self.tok.set_content(content, &t.name);
        self.original = self.mode;
        self.mode = Mode::Text;
    }

    fn adjusted_current(&self) -> NodeId {
        self.fragment_context.filter(|_| self.open.len() == 1).unwrap_or_else(|| self.current())
    }

    fn mathml_text_point(&self, id: NodeId) -> bool {
        let n = self.node(id);
        n.ns == Ns::MathMl && among(&n.name, "mi mo mn ms mtext")
    }

    fn html_point(&self, id: NodeId) -> bool {
        let e = self.node(id);
        match e.ns {
            Ns::Svg => among(&e.name, "foreignObject desc title"),
            Ns::MathMl if e.name == "annotation-xml" => e.attr("encoding").is_some_and(|v| {
                v.eq_ignore_ascii_case("text/html") || v.eq_ignore_ascii_case("application/xhtml+xml")
            }),
            _ => false,
        }
    }

    // ---- modes --------------------------------------------------------------

    fn dispatch(&mut self, t: &mut Token) -> bool {
        if self.open.is_empty() || t.ty == Tok::Eof {
            return self.run_mode(t);
        }
        let n = self.adjusted_current();
        let e = self.node(n);
        if e.ns == Ns::Html {
            return self.run_mode(t);
        }
        let chars = matches!(t.ty, Tok::Space | Tok::Text | Tok::Null);
        let start = t.ty == Tok::StartTag;
        let as_html = self.mathml_text_point(n) && (chars || start && !among(&t.name, "mglyph malignmark"))
            || e.ns == Ns::MathMl && e.name == "annotation-xml" && start && t.name == "svg"
            || self.html_point(n) && (start || chars);
        if as_html { self.run_mode(t) } else { self.foreign(t) }
    }

    fn run_mode(&mut self, t: &mut Token) -> bool {
        match self.mode {
            Mode::Initial => self.initial(t),
            Mode::BeforeHtml => self.before_html(t),
            Mode::BeforeHead => self.before_head(t),
            Mode::InHead => self.in_head(t),
            Mode::InHeadNoscript => self.in_head_noscript(t),
            Mode::AfterHead => self.after_head(t),
            Mode::InBody => self.in_body(t),
            Mode::Text => self.text_mode(t),
            Mode::InTable => self.in_table(t),
            Mode::InTableText => self.in_table_text(t),
            Mode::InCaption => self.in_caption(t),
            Mode::InColumnGroup => self.in_column_group(t),
            Mode::InTableBody => self.in_table_body(t),
            Mode::InRow => self.in_row(t),
            Mode::InCell => self.in_cell(t),
            Mode::InTemplate => self.in_template(t),
            Mode::AfterBody => self.after_body(t),
            Mode::InFrameset => self.in_frameset(t),
            Mode::AfterFrameset => self.after_frameset(t),
            Mode::AfterAfterBody | Mode::AfterAfterFrameset => self.after_after(t),
        }
    }

    fn foreign(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Null => self.insert_text("\u{FFFD}"),
            Tok::Space => self.insert_text(&t.data),
            Tok::Text => {
                self.insert_text(&t.data);
                self.frameset_ok = false;
            }
            Tok::Comment => self.add_comment(t, None),
            Tok::Doctype | Tok::Eof => {}
            Tok::StartTag | Tok::EndTag => return self.foreign_tag(t),
        }
        true
    }

    fn foreign_tag(&mut self, t: &mut Token) -> bool {
        let breaks_out = if t.ty == Tok::StartTag {
            among(
                &t.name,
                "b big blockquote body br center code dd div dl dt em embed h1 h2 h3 h4 h5 h6 head hr i img li \
                 listing menu meta nobr ol p pre ruby s small span strong strike sub sup table tt u ul var",
            ) || t.name == "font" && t.attrs.iter().any(|a| among(&a.name, "color face size"))
        } else {
            among(&t.name, "br p")
        };
        if breaks_out {
            while !self.open.is_empty()
                && self.node(self.current()).ns != Ns::Html
                && !self.mathml_text_point(self.current())
                && !self.html_point(self.current())
            {
                self.pop();
            }
            return self.run_mode(t);
        }
        if t.ty == Tok::StartTag {
            let ns = self.node(self.adjusted_current()).ns;
            let mut name = t.name.clone();
            adjust_case(ns, &mut name, &mut t.attrs);
            self.insert_element(&name, t.attrs.clone(), ns);
            if t.self_closing {
                self.pop();
            }
            return true;
        }
        let mut i = self.open.len() - 1;
        while i > 0 {
            if self.node(self.open[i]).name.eq_ignore_ascii_case(&t.name) {
                self.pop_until_node(self.open[i]);
                return true;
            }
            i -= 1;
            if self.node(self.open[i]).ns == Ns::Html {
                return self.run_mode(t);
            }
        }
        true
    }

    fn initial(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => return true,
            Tok::Comment => {
                self.add_comment(t, Some(0));
                return true;
            }
            _ => {}
        }
        self.mode = Mode::BeforeHtml;
        if t.ty != Tok::Doctype {
            self.dom.quirks = true;
            return false;
        }
        let mut attrs = Vec::new();
        for (name, value) in [("public", &t.public_id), ("system", &t.system_id)] {
            if let Some(value) = value {
                attrs.push(Attr { name: name.to_owned(), value: value.clone() });
            }
        }
        let n = self.new_node(Node { kind: Kind::Doctype, name: t.name.clone(), attrs, ..Node::default() });
        self.insert(0, None, n);
        self.dom.quirks = t.force_quirks
            || t.name != "html"
            || t.public_id.as_ref().is_some_and(|p| quirks_public(&p.to_ascii_lowercase(), t.system_id.is_some()))
            || t.system_id
                .as_ref()
                .is_some_and(|s| s.eq_ignore_ascii_case("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd"));
        true
    }

    fn start_root(&mut self, attrs: Vec<Attr>) {
        let n = self.create("html", attrs, Ns::Html);
        self.insert(0, None, n);
        self.open.push(n);
        self.mode = Mode::BeforeHead;
    }

    fn before_html(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Doctype | Tok::Space => return true,
            Tok::Comment => {
                self.add_comment(t, Some(0));
                return true;
            }
            Tok::StartTag if t.name == "html" => {
                self.start_root(t.attrs.clone());
                return true;
            }
            Tok::EndTag if !among(&t.name, "head body html br") => return true,
            _ => {}
        }
        self.start_root(Vec::new());
        false
    }

    fn before_head(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Doctype | Tok::Space => return true,
            Tok::Comment => {
                self.add_comment(t, None);
                return true;
            }
            Tok::StartTag if t.name == "html" => return self.in_body(t),
            Tok::StartTag if t.name == "head" => {
                self.head = Some(self.insert_for(t));
                self.mode = Mode::InHead;
                return true;
            }
            Tok::EndTag if !among(&t.name, "head body html br") => return true,
            _ => {}
        }
        self.head = Some(self.insert_named("head"));
        self.mode = Mode::InHead;
        false
    }

    fn in_head(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => {
                self.insert_text(&t.data);
                return true;
            }
            Tok::Comment => {
                self.add_comment(t, None);
                return true;
            }
            Tok::Doctype => return true,
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "base" | "basefont" | "bgsound" | "link" | "meta" => {
                    self.insert_for(t);
                    self.pop();
                    return true;
                }
                "title" => {
                    self.raw_element(t, Content::Rcdata);
                    return true;
                }
                "noframes" | "style" => {
                    self.raw_element(t, Content::Rawtext);
                    return true;
                }
                "noscript" => {
                    self.insert_for(t);
                    self.mode = Mode::InHeadNoscript;
                    return true;
                }
                "script" => {
                    self.raw_element(t, Content::ScriptData);
                    return true;
                }
                "template" => {
                    self.insert_for(t);
                    self.marker();
                    self.frameset_ok = false;
                    self.mode = Mode::InTemplate;
                    self.template_modes.push(Mode::InTemplate);
                    return true;
                }
                "head" => return true,
                _ => {}
            },
            Tok::EndTag => match t.name.as_str() {
                "head" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    return true;
                }
                "template" => {
                    if self.in_stack("template").is_some() {
                        while self.current_is(
                            "caption colgroup dd dt li optgroup option p rb rp rt rtc tbody td tfoot th thead tr",
                        ) {
                            self.pop();
                        }
                        self.pop_until("template");
                        self.clear_to_marker();
                        self.template_modes.pop();
                        self.reset_mode();
                    }
                    return true;
                }
                "body" | "html" | "br" => {}
                _ => return true,
            },
            _ => {}
        }
        self.pop();
        self.mode = Mode::AfterHead;
        false
    }

    fn in_head_noscript(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Doctype => return true,
            Tok::Space | Tok::Comment => return self.in_head(t),
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style" => return self.in_head(t),
                "head" | "noscript" => return true,
                _ => {}
            },
            Tok::EndTag => match t.name.as_str() {
                "noscript" => {
                    self.pop();
                    self.mode = Mode::InHead;
                    return true;
                }
                "br" => {}
                _ => return true,
            },
            _ => {}
        }
        self.pop();
        self.mode = Mode::InHead;
        false
    }

    fn after_head(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => {
                self.insert_text(&t.data);
                return true;
            }
            Tok::Comment => {
                self.add_comment(t, None);
                return true;
            }
            Tok::Doctype => return true,
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "body" => {
                    self.insert_for(t);
                    self.frameset_ok = false;
                    self.mode = Mode::InBody;
                    return true;
                }
                "frameset" => {
                    self.insert_for(t);
                    self.mode = Mode::InFrameset;
                    return true;
                }
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template"
                | "title" => {
                    let Some(head) = self.head else { return self.in_head(t) };
                    self.open.push(head);
                    let done = self.in_head(t);
                    self.remove_open(head);
                    return done;
                }
                "head" => return true,
                _ => {}
            },
            Tok::EndTag => match t.name.as_str() {
                "template" => return self.in_head(t),
                "body" | "html" | "br" => {}
                _ => return true,
            },
            _ => {}
        }
        self.insert_named("body");
        self.mode = Mode::InBody;
        false
    }

    fn in_body(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Null | Tok::Doctype => {}
            Tok::Space => {
                self.reconstruct();
                self.insert_text(&t.data);
            }
            Tok::Text => {
                self.reconstruct();
                self.insert_text(&t.data);
                self.frameset_ok = false;
            }
            Tok::Comment => self.add_comment(t, None),
            Tok::StartTag => return self.in_body_start(t),
            Tok::EndTag => return self.in_body_end(t),
            Tok::Eof => {
                if !self.template_modes.is_empty() {
                    return self.in_template(t);
                }
                self.stopped = true;
            }
        }
        true
    }

    fn merge_attrs(&mut self, into: NodeId, attrs: &[Attr]) {
        for a in attrs {
            if self.node(into).attr(&a.name).is_none() {
                self.dom.nodes[into].attrs.push(a.clone());
            }
        }
    }

    fn in_body_start(&mut self, t: &mut Token) -> bool {
        let name = t.name.clone();
        let n = name.as_str();
        match n {
            "html" => {
                if self.in_stack("template").is_none()
                    && let Some(&root) = self.open.first()
                {
                    self.merge_attrs(root, &t.attrs);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template"
            | "title" => return self.in_head(t),
            "body" => {
                if self.open.len() >= 2 && self.is(self.open[1], "body") && self.in_stack("template").is_none() {
                    self.frameset_ok = false;
                    self.merge_attrs(self.open[1], &t.attrs);
                }
            }
            "frameset" => {
                if self.open.len() >= 2 && self.is(self.open[1], "body") && self.frameset_ok {
                    self.detach(self.open[1]);
                    self.open.truncate(1);
                    self.insert_for(t);
                    self.mode = Mode::InFrameset;
                }
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog" | "dir" | "div" | "dl"
            | "fieldset" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "main" | "menu" | "nav"
            | "ol" | "p" | "search" | "section" | "summary" | "ul" => {
                self.close_p();
                self.insert_for(t);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if self.current_is(HEADINGS) {
                    self.pop();
                }
                self.insert_for(t);
            }
            "pre" | "listing" => {
                self.close_p();
                self.insert_for(t);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "form" => {
                let templated = self.in_stack("template").is_some();
                if self.form.is_none() || templated {
                    self.close_p();
                    let form = self.insert_for(t);
                    if !templated {
                        self.form = Some(form);
                    }
                }
            }
            "li" | "dd" | "dt" => {
                self.frameset_ok = false;
                let closes = if n == "li" { "li" } else { "dd dt" };
                for i in (0..self.open.len()).rev() {
                    let e = self.open[i];
                    if self.is(e, closes) {
                        let found = self.node(e).name.clone();
                        self.implied(&found);
                        self.pop_until(&found);
                        break;
                    }
                    let special = match self.node(e).ns {
                        Ns::Html => among(&self.node(e).name, SPECIAL) && !self.is(e, "address div p"),
                        _ => self.mathml_text_point(e) || self.html_point(e),
                    };
                    if special {
                        break;
                    }
                }
                self.close_p();
                self.insert_for(t);
            }
            "plaintext" => {
                self.close_p();
                self.insert_for(t);
                self.tok.set_content(Content::Plaintext, "");
            }
            "button" => {
                if self.has_in_scope("button") {
                    self.implied("");
                    self.pop_until("button");
                }
                self.reconstruct();
                self.insert_for(t);
                self.frameset_ok = false;
            }
            "a" => {
                if let Some(open) = self.formatting_named("a") {
                    self.adoption(&Token::end_tag("a"));
                    self.forget(open);
                    self.remove_open(open);
                }
                self.reconstruct();
                let e = self.insert_for(t);
                self.push_formatting(e);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong" | "tt" | "u" => {
                self.reconstruct();
                let e = self.insert_for(t);
                self.push_formatting(e);
            }
            "nobr" => {
                self.reconstruct();
                if self.has_in_scope("nobr") {
                    self.adoption(&Token::end_tag("nobr"));
                    self.reconstruct();
                }
                let e = self.insert_for(t);
                self.push_formatting(e);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct();
                self.insert_for(t);
                self.marker();
                self.frameset_ok = false;
            }
            "table" => {
                if !self.dom.quirks {
                    self.close_p();
                }
                self.insert_for(t);
                self.frameset_ok = false;
                self.mode = Mode::InTable;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                self.reconstruct();
                self.insert_for(t);
                self.pop();
                self.frameset_ok = false;
            }
            "input" => {
                if !self.fragment_context.is_some_and(|c| self.is(c, "select")) {
                    if self.has_in_scope("select") {
                        self.pop_until("select");
                    }
                    self.reconstruct();
                    self.insert_for(t);
                    self.pop();
                    if !is_hidden_input(t) {
                        self.frameset_ok = false;
                    }
                }
            }
            "param" | "source" | "track" => {
                self.insert_for(t);
                self.pop();
            }
            "hr" => {
                self.close_p();
                if self.has_in_scope("select") {
                    self.implied("");
                }
                self.insert_for(t);
                self.pop();
                self.frameset_ok = false;
            }
            "image" => {
                "img".clone_into(&mut t.name);
                return false;
            }
            "textarea" => {
                self.raw_element(t, Content::Rcdata);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "xmp" => {
                self.close_p();
                self.reconstruct();
                self.frameset_ok = false;
                self.raw_element(t, Content::Rawtext);
            }
            "iframe" | "noembed" => {
                if n == "iframe" {
                    self.frameset_ok = false;
                }
                self.raw_element(t, Content::Rawtext);
            }
            "select" => {
                if !self.fragment_context.is_some_and(|c| self.is(c, "select")) {
                    if self.has_in_scope("select") {
                        self.pop_until("select");
                    } else {
                        self.reconstruct();
                        self.insert_for(t);
                        self.frameset_ok = false;
                    }
                }
            }
            "optgroup" | "option" => {
                if self.has_in_scope("select") {
                    self.implied(if n == "option" { "optgroup" } else { "" });
                } else if self.current_is("option") {
                    self.pop();
                }
                self.reconstruct();
                self.insert_for(t);
            }
            "rb" | "rtc" | "rp" | "rt" => {
                if self.has_in_scope("ruby") {
                    self.implied(if among(n, "rp rt") { "rtc" } else { "" });
                }
                self.insert_for(t);
            }
            "math" | "svg" => {
                self.reconstruct();
                let ns = if n == "svg" { Ns::Svg } else { Ns::MathMl };
                let mut name = name.clone();
                adjust_case(ns, &mut name, &mut t.attrs);
                self.insert_element(&name, t.attrs.clone(), ns);
                if t.self_closing {
                    self.pop();
                }
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {}
            _ => {
                self.reconstruct();
                self.insert_for(t);
            }
        }
        true
    }

    fn in_body_end(&mut self, t: &mut Token) -> bool {
        let n = t.name.as_str();
        match n {
            "template" => return self.in_head(t),
            "body" | "html" => {
                if !self.has_in_scope("body") {
                    return true;
                }
                self.mode = Mode::AfterBody;
                return n == "body";
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details" | "dialog" | "dir"
            | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "listing"
            | "main" | "menu" | "nav" | "ol" | "pre" | "search" | "section" | "select" | "summary" | "ul" => {
                if self.has_in_scope(n) {
                    self.implied("");
                    self.pop_until(n);
                }
            }
            "form" => {
                if self.in_stack("template").is_none() {
                    if let Some(form) = self.form.take().filter(|&f| self.node_in_scope(f)) {
                        self.implied("");
                        self.remove_open(form);
                    }
                } else if self.has_in_scope("form") {
                    self.implied("");
                    self.pop_until("form");
                }
            }
            "p" => {
                if !self.has_in_scope_of("p", Scope::Button) {
                    self.insert_named("p");
                }
                self.close_p();
            }
            "li" | "dd" | "dt" => {
                let scope = if n == "li" { Scope::ListItem } else { Scope::Default };
                if self.has_in_scope_of(n, scope) {
                    self.implied(n);
                    self.pop_until(n);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if self.has_in_scope(HEADINGS) {
                    self.implied("");
                    self.pop_until(HEADINGS);
                }
            }
            "a" | "b" | "big" | "code" | "em" | "font" | "i" | "nobr" | "s" | "small" | "strike" | "strong" | "tt"
            | "u" => self.adoption(t),
            "applet" | "marquee" | "object" => {
                if self.has_in_scope(n) {
                    self.implied("");
                    self.pop_until(n);
                    self.clear_to_marker();
                }
            }
            "br" => {
                self.reconstruct();
                self.insert_named("br");
                self.pop();
                self.frameset_ok = false;
            }
            _ => self.any_other_end_tag(t),
        }
        true
    }

    fn text_mode(&mut self, t: &mut Token) -> bool {
        if matches!(t.ty, Tok::Text | Tok::Space) {
            self.insert_text(&t.data);
            return true;
        }
        self.pop();
        self.mode = self.original;
        t.ty != Tok::Eof
    }

    fn in_table_anything(&mut self, t: &mut Token) -> bool {
        self.foster = true;
        let done = self.in_body(t);
        self.foster = false;
        done
    }

    fn start_in_table(&mut self, t: &Token, mode: Mode) {
        self.clear_to("table template html");
        if mode == Mode::InCaption {
            self.marker();
        }
        self.insert_for(t);
        self.mode = mode;
    }

    fn imply_in_table(&mut self, name: &str, mode: Mode) {
        self.clear_to("table template html");
        self.insert_named(name);
        self.mode = mode;
    }

    fn in_table(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space | Tok::Text | Tok::Null => {
                if self.current_is("table tbody template tfoot thead tr") {
                    self.table_text.clear();
                    self.table_text_solid = false;
                    self.original = self.mode;
                    self.mode = Mode::InTableText;
                    return false;
                }
            }
            Tok::Comment => {
                self.add_comment(t, None);
                return true;
            }
            Tok::Doctype => return true,
            Tok::StartTag => match t.name.as_str() {
                "caption" => {
                    self.start_in_table(t, Mode::InCaption);
                    return true;
                }
                "colgroup" => {
                    self.start_in_table(t, Mode::InColumnGroup);
                    return true;
                }
                "col" => {
                    self.imply_in_table("colgroup", Mode::InColumnGroup);
                    return false;
                }
                "tbody" | "tfoot" | "thead" => {
                    self.start_in_table(t, Mode::InTableBody);
                    return true;
                }
                "td" | "th" | "tr" => {
                    self.imply_in_table("tbody", Mode::InTableBody);
                    return false;
                }
                "table" => {
                    if !self.has_in_table_scope("table") {
                        return true;
                    }
                    self.pop_until("table");
                    self.reset_mode();
                    return false;
                }
                "style" | "script" | "template" => return self.in_head(t),
                "input" => {
                    if is_hidden_input(t) {
                        self.insert_for(t);
                        self.pop();
                        return true;
                    }
                }
                "form" => {
                    if self.in_stack("template").is_none() && self.form.is_none() {
                        self.form = Some(self.insert_for(t));
                        self.pop();
                    }
                    return true;
                }
                _ => {}
            },
            Tok::EndTag => match t.name.as_str() {
                "table" => {
                    if self.has_in_table_scope("table") {
                        self.pop_until("table");
                        self.reset_mode();
                    }
                    return true;
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {
                    return true;
                }
                "template" => return self.in_head(t),
                _ => {}
            },
            Tok::Eof => return self.in_body(t),
        }
        self.in_table_anything(t)
    }

    fn in_table_text(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Null => return true,
            Tok::Space | Tok::Text => {
                self.table_text.push_str(&t.data);
                self.table_text_solid |= t.ty == Tok::Text;
                return true;
            }
            _ => {}
        }
        let text = std::mem::take(&mut self.table_text);
        if self.table_text_solid {
            let mut chars = Token { ty: Tok::Text, data: text, ..Token::default() };
            self.in_table_anything(&mut chars);
        } else {
            self.insert_text(&text);
        }
        self.mode = self.original;
        false
    }

    fn in_caption(&mut self, t: &mut Token) -> bool {
        let end_caption = t.ty == Tok::EndTag && t.name == "caption";
        let other = t.ty == Tok::StartTag && among(&t.name, "caption col colgroup tbody td tfoot th thead tr")
            || t.ty == Tok::EndTag && t.name == "table";
        if end_caption || other {
            if !self.has_in_table_scope("caption") {
                return true;
            }
            self.implied("");
            self.pop_until("caption");
            self.clear_to_marker();
            self.mode = Mode::InTable;
            return end_caption;
        }
        if t.ty == Tok::EndTag && among(&t.name, "body col colgroup html tbody td tfoot th thead tr") {
            return true;
        }
        self.in_body(t)
    }

    fn in_column_group(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => {
                self.insert_text(&t.data);
                return true;
            }
            Tok::Comment => {
                self.add_comment(t, None);
                return true;
            }
            Tok::Doctype => return true,
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "col" => {
                    self.insert_for(t);
                    self.pop();
                    return true;
                }
                "template" => return self.in_head(t),
                _ => {}
            },
            Tok::EndTag => match t.name.as_str() {
                "colgroup" => {
                    if self.current_is("colgroup") {
                        self.pop();
                        self.mode = Mode::InTable;
                    }
                    return true;
                }
                "col" => return true,
                "template" => return self.in_head(t),
                _ => {}
            },
            Tok::Eof => return self.in_body(t),
            _ => {}
        }
        if !self.current_is("colgroup") {
            return true;
        }
        self.pop();
        self.mode = Mode::InTable;
        false
    }

    fn in_table_body(&mut self, t: &mut Token) -> bool {
        const CONTEXT: &str = "tbody tfoot thead template html";
        let (start, end) = (t.ty == Tok::StartTag, t.ty == Tok::EndTag);
        match t.name.as_str() {
            "tr" if start => {
                self.clear_to(CONTEXT);
                self.insert_for(t);
                self.mode = Mode::InRow;
                true
            }
            "th" | "td" if start => {
                self.clear_to(CONTEXT);
                self.insert_named("tr");
                self.mode = Mode::InRow;
                false
            }
            "tbody" | "tfoot" | "thead" if end => {
                if self.has_in_table_scope(&t.name) {
                    self.clear_to(CONTEXT);
                    self.pop();
                    self.mode = Mode::InTable;
                }
                true
            }
            name if start && among(name, "caption col colgroup tbody tfoot thead") || end && name == "table" => {
                if !self.has_in_table_scope("tbody thead tfoot") {
                    return true;
                }
                self.clear_to(CONTEXT);
                self.pop();
                self.mode = Mode::InTable;
                false
            }
            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr" if end => true,
            _ => self.in_table(t),
        }
    }

    fn leave_row(&mut self) {
        self.clear_to("tr template html");
        self.pop();
        self.mode = Mode::InTableBody;
    }

    fn in_row(&mut self, t: &mut Token) -> bool {
        let (start, end) = (t.ty == Tok::StartTag, t.ty == Tok::EndTag);
        match t.name.as_str() {
            "th" | "td" if start => {
                self.clear_to("tr template html");
                self.insert_for(t);
                self.mode = Mode::InCell;
                self.marker();
                true
            }
            "tr" if end => {
                if self.has_in_table_scope("tr") {
                    self.leave_row();
                }
                true
            }
            name if start && among(name, "caption col colgroup tbody tfoot thead tr") || end && name == "table" => {
                if !self.has_in_table_scope("tr") {
                    return true;
                }
                self.leave_row();
                false
            }
            "tbody" | "tfoot" | "thead" if end => {
                if !self.has_in_table_scope(&t.name) || !self.has_in_table_scope("tr") {
                    return true;
                }
                self.leave_row();
                false
            }
            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" if end => true,
            _ => self.in_table(t),
        }
    }

    fn close_cell(&mut self, names: &str) {
        self.implied("");
        self.pop_until(names);
        self.clear_to_marker();
        self.mode = Mode::InRow;
    }

    fn in_cell(&mut self, t: &mut Token) -> bool {
        let (start, end) = (t.ty == Tok::StartTag, t.ty == Tok::EndTag);
        match t.name.as_str() {
            "td" | "th" if end => {
                if self.has_in_table_scope(&t.name) {
                    self.close_cell(&t.name);
                }
                true
            }
            "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" if start => {
                if !self.has_in_table_scope("td th") {
                    return true;
                }
                self.close_cell("td th");
                false
            }
            "body" | "caption" | "col" | "colgroup" | "html" if end => true,
            "table" | "tbody" | "tfoot" | "thead" | "tr" if end => {
                if !self.has_in_table_scope(&t.name) {
                    return true;
                }
                self.close_cell("td th");
                false
            }
            _ => self.in_body(t),
        }
    }

    fn in_template(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space | Tok::Text | Tok::Null | Tok::Comment | Tok::Doctype => self.in_body(t),
            Tok::StartTag => {
                let mode = match t.name.as_str() {
                    "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
                    | "template" | "title" => return self.in_head(t),
                    "caption" | "colgroup" | "tbody" | "tfoot" | "thead" => Mode::InTable,
                    "col" => Mode::InColumnGroup,
                    "tr" => Mode::InTableBody,
                    "td" | "th" => Mode::InRow,
                    _ => Mode::InBody,
                };
                self.template_modes.pop();
                self.template_modes.push(mode);
                self.mode = mode;
                false
            }
            Tok::EndTag => t.name != "template" || self.in_head(t),
            Tok::Eof => {
                if self.in_stack("template").is_none() {
                    self.stopped = true;
                    return true;
                }
                self.pop_until("template");
                self.clear_to_marker();
                self.template_modes.pop();
                self.reset_mode();
                false
            }
        }
    }

    fn after_body(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => return self.in_body(t),
            Tok::Comment => {
                self.add_comment(t, self.open.first().copied());
                return true;
            }
            Tok::Doctype => return true,
            Tok::StartTag if t.name == "html" => return self.in_body(t),
            Tok::EndTag if t.name == "html" => {
                if self.fragment_context.is_none() {
                    self.mode = Mode::AfterAfterBody;
                }
                return true;
            }
            Tok::Eof => {
                self.stopped = true;
                return true;
            }
            _ => {}
        }
        self.mode = Mode::InBody;
        false
    }

    fn in_frameset(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => self.insert_text(&t.data),
            Tok::Comment => self.add_comment(t, None),
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "frameset" => {
                    self.insert_for(t);
                }
                "frame" => {
                    self.insert_for(t);
                    self.pop();
                }
                "noframes" => return self.in_head(t),
                _ => {}
            },
            Tok::EndTag => {
                if t.name == "frameset" && self.open.len() > 1 {
                    self.pop();
                    if self.fragment_context.is_none() && !self.current_is("frameset") {
                        self.mode = Mode::AfterFrameset;
                    }
                }
            }
            Tok::Eof => self.stopped = true,
            _ => {}
        }
        true
    }

    fn after_frameset(&mut self, t: &mut Token) -> bool {
        match t.ty {
            Tok::Space => self.insert_text(&t.data),
            Tok::Comment => self.add_comment(t, None),
            Tok::StartTag => match t.name.as_str() {
                "html" => return self.in_body(t),
                "noframes" => return self.in_head(t),
                _ => {}
            },
            Tok::EndTag => {
                if t.name == "html" {
                    self.mode = Mode::AfterAfterFrameset;
                }
            }
            Tok::Eof => self.stopped = true,
            _ => {}
        }
        true
    }

    fn after_after(&mut self, t: &mut Token) -> bool {
        let frames = self.mode == Mode::AfterAfterFrameset;
        match t.ty {
            Tok::Comment => {
                self.add_comment(t, Some(0));
                return true;
            }
            Tok::Doctype | Tok::Space => return self.in_body(t),
            Tok::StartTag if t.name == "html" => return self.in_body(t),
            Tok::StartTag if frames && t.name == "noframes" => return self.in_head(t),
            Tok::Eof => {
                self.stopped = true;
                return true;
            }
            _ => {}
        }
        if frames {
            return true;
        }
        self.mode = Mode::InBody;
        false
    }
}

fn is_hidden_input(t: &Token) -> bool {
    t.attrs.iter().any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden"))
}
