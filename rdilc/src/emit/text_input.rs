//! TextInput and TextEdit, and a TextInput's validators: what dil_emit.cpp writes for them,
//! against rdil-ui's textinput.rs. (TextField and TextArea are controls, not elements.)
//!
//! A validator element is no item and the editor owns its [`Validator`] value, so the
//! element's name is bound to the editor's own id and its properties are written into the
//! editor.

use super::{Ek, Emitter, rust_f32, rust_str};
use crate::ast::{Assignment, Element, Expr, TypeKind};
use crate::sema::info::Info;
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// A TextInput or a TextEdit element, or an instance whose root is one.
    pub(super) fn is_editor(&self, e: &'a Element) -> bool {
        e.attached_as.is_empty() && !e.pseudo && matches!(self.item_kind(e), "TextInput" | "TextEdit")
    }

    fn is_editor_validator(e: &Element) -> bool {
        e.attached_as == "validator" && matches!(e.kind.as_str(), "IntValidator" | "DoubleValidator" | "RegularExpressionValidator")
    }

    pub(super) fn text_input_create(&self, e: &Element) -> String {
        let make = if e.kind == "TextEdit" { "TextInput::text_edit()" } else { "TextInput::default()" };
        let mut set = String::new();
        if self.opt.app_file {
            set.push_str("dil_t.app_font = true; ");
        }
        // markup worked out while running: the editor parses it as `text` changes
        match e.runtime_override.as_str() {
            "dil::RichTextEdit" => set.push_str("dil_t.markup = rdil_ui::text::markup(Markup::Rich); "),
            "dil::MarkdownTextEdit" => set.push_str("dil_t.markup = rdil_ui::text::markup(Markup::Markdown); "),
            _ => {}
        }
        if set.is_empty() {
            format!("cx.tree.create_text_input({make})")
        } else {
            format!("{{ let mut dil_t = {make}; {set}cx.tree.create_text_input(dil_t) }}")
        }
    }

    /// Written on a control round an editor (`validator:` on a TextField, as is usual
    /// the TextInput): handed to the control's root, which gives it to its editor (DIL's
    /// validator_to / validator_take).
    fn validator_on_control(&self, e: &Element) -> bool {
        e.parent.map(|p| self.el(p)).is_some_and(|p| p.instance_of.is_some())
    }

    /// The validator's name stands for the editor it is written in -- or, on a control, for
    /// the control's root, whose handover holds it.
    pub(super) fn validator_create(&self, e: &Element) -> String {
        match e.parent.map(|p| self.el(p)) {
            Some(p) if p.instance_of.is_none() && p.kind == "TextInput" => self.var(p),
            Some(p) if p.instance_of.is_some() => format!("{}_root", self.var(p)),
            _ => self.todo("a validator here"),
        }
    }

    /// What follows an element's constructor assignments: the editor's validator and rich
    /// literal, and what is not written yet, said by name.
    pub(super) fn text_input_wiring(&self, o: &mut String, info: &Info, e: &'a Element) {
        if Self::is_editor_validator(e) {
            return;
        }
        if e.kind == "Text" && e.instance_of.is_none() {
            self.text_markup(o, e);
        }
        if !self.is_editor(e) {
            return;
        }
        let it = self.item(e);
        for &ch in &e.children {
            let child = self.el(ch);
            if !child.pseudo && !child.is_handler && child.attached_as.is_empty() {
                self.todo("an element inside a TextInput or TextEdit");
            }
        }
        for ov in info.overrides.iter().filter(|ov| ov.elem.is_some_and(|x| self.el(x).index == e.index)) {
            if ov.spec.is_some_and(|sp| !matches!(sp.sink, Sink::Field | Sink::Size) && Self::enum_type(sp.sink).is_none()) {
                self.todo("a state's change of this property of an editor");
            }
        }
        for b in info.elements.iter().map(|&id| self.el(id)).filter(|b| b.kind == "Binding") {
            let on_this = b.bind_elem.is_some_and(|x| self.el(x).index == e.index);
            if on_this && b.bind_spec.is_some_and(|sp| !matches!(sp.sink, Sink::Field | Sink::Size)) {
                self.todo("a Binding on this property of an editor");
            }
        }
        if e.rich_literal && e.instance_of.is_none() {
            let links: String = e.rich_links.iter().map(|l| format!(" dil_t.add_link({});", rust_str(l))).collect();
            let _ = writeln!(o, "        cx.tree.text_input_do({it}, |dil_t| {{ dil_t.set_rich({}, &[{}]);{links} }});", rust_str(&e.rich_plain), Self::rich_runs(e));
        }
    }

    /// A Text's markup: what rdilc parsed of a literal, or the parser for one worked out
    /// while running.
    fn text_markup(&self, o: &mut String, e: &Element) {
        let it = self.item(e);
        match e.runtime_override.as_str() {
            "dil::RichText" => {
                let _ = writeln!(o, "        cx.tree.txt({it}).markup = rdil_ui::text::markup(Markup::Rich);");
            }
            "dil::MarkdownText" => {
                let _ = writeln!(o, "        cx.tree.txt({it}).markup = rdil_ui::text::markup(Markup::Markdown);");
            }
            _ => {}
        }
        if e.rich_literal {
            let _ = writeln!(o, "        cx.tree.txt({it}).set_rich({}, &[{}]);", rust_str(&e.rich_plain), Self::rich_runs(e));
            for l in &e.rich_links {
                let _ = writeln!(o, "        cx.tree.txt({it}).add_link({});", rust_str(l));
            }
        }
    }

    fn rich_runs(e: &Element) -> String {
        let runs: Vec<String> = e
            .rich_runs
            .iter()
            .map(|r| {
                format!(
                    "RichRun {{ from: {}, to: {}, bold: {}, italic: {}, px: {}, color: 0x{:08X}, has_color: {}, scale: {}, link: {}, underline: {}, strike: {} }}",
                    r.from, r.to, r.bold, r.italic, rust_f32(r.px), r.color, r.has_color, rust_f32(r.scale), r.link, r.underline, r.strike
                )
            })
            .collect();
        runs.join(", ")
    }

    /// A validator's property, written into the editor.
    fn validator_stmt(&self, e: &Element, spec: &PropSpec, v: &Expr, literal: &str, k: Ek) -> String {
        let it = self.item(e);
        if e.kind == "RegularExpressionValidator" {
            // a pattern rdilc compiled: its instructions and ranges, as constants
            if spec.sink != Sink::Regex {
                return self.todo(&format!("a validator's {}", spec.name));
            }
            if self.validator_on_control(e) {
                return format!("cx.tree.validator_to({it}, Some(Validator::RegularExpression({})));", Self::regex_program(literal));
            }
            return format!("cx.tree.edit({it}).validator = Some(Validator::RegularExpression({}));", Self::regex_program(literal));
        }
        let (get, number) = match (e.kind == "IntValidator", self.validator_on_control(e)) {
            (true, false) => ("int_validator", "i32"),
            (false, false) => ("double_validator", "f64"),
            (true, true) => ("handed_int_validator", "i32"),
            (false, true) => ("handed_double_validator", "f64"),
        };
        if spec.sink == Sink::NotationEnum {
            return format!("cx.tree.{get}({it}).notation = Notation::{literal};");
        }
        if spec.sink != Sink::Field {
            return self.todo(&format!("a validator's {}", spec.name));
        }
        let ty = if spec.field == "decimals" { "i32" } else { number };
        format!("{{ let dil_v = ({}) as {ty}; cx.tree.{get}({it}).{} = dil_v; }}", self.ex(v, k), spec.field)
    }

    /// sema's "count:{op, neg, a, b}, ...|lo, hi, ..." as the runtime's RegexProgram.
    fn regex_program(literal: &str) -> String {
        let (insts, ranges) = literal.split_once(':').map_or(literal, |p| p.1).split_once('|').unwrap_or(("", ""));
        let insts: Vec<String> = insts
            .split('{')
            .filter_map(|w| w.split_once('}'))
            .map(|(w, _)| {
                let f: Vec<&str> = w.split(',').map(str::trim).collect();
                let at = |i: usize| f.get(i).copied().unwrap_or("0");
                let op = ["Class", "Any", "Split", "Jump", "Match"][at(0).parse::<usize>().unwrap_or(4).min(4)];
                format!("rdil_ui::validator::Inst {{ op: rdil_ui::validator::Op::{op}, neg: {}, a: {}, b: {} }}", at(1) != "0", at(2), at(3))
            })
            .collect();
        let ends: Vec<&str> = ranges.split(',').map(str::trim).filter(|w| !w.is_empty()).collect();
        let pairs: Vec<String> = ends.chunks(2).map(|p| format!("({}, {})", p[0], p.get(1).copied().unwrap_or(p[0]))).collect();
        format!("rdil_ui::validator::RegexProgram {{ insts: &[{}], ranges: &[{}] }}", insts.join(", "), pairs.join(", "))
    }

    /// `validator: IntValidator { }`: put on the editor as the element's first property is.
    pub(super) fn validator_install(&self, o: &mut String, e: &Element) {
        if !Self::is_editor_validator(e) {
            return;
        }
        let value = match e.kind.as_str() {
            "IntValidator" => "Validator::Int(IntValidator::default())".to_string(),
            "DoubleValidator" => "Validator::Double(DoubleValidator::default())".to_string(),
            _ => "Validator::RegularExpression(Default::default())".to_string(),
        };
        if self.validator_on_control(e) {
            let _ = writeln!(o, "        cx.tree.validator_to({}, Some({value}));", self.item(e));
            return;
        }
        let _ = writeln!(o, "        cx.tree.edit({}).validator = Some({value});", self.item(e));
    }

    /// An enum's value as the runtime writes it, from the word sema took it for.
    fn editor_enum(sink: Sink, word: &str) -> Option<String> {
        Some(match sink {
            Sink::EchoEnum => format!("echo_mode = EchoMode::{word}"),
            Sink::WrapEnum => format!("wrap_mode = WrapMode::{word}"),
            Sink::CaseEnum => format!("capitalization = Capitalization::{word}"),
            Sink::LineModeEnum => format!("line_height_fixed = {word}"),
            _ => return None,
        })
    }

    /// `text`, `cursorPosition`, `inputMask`: calls, which the editor changes itself too.
    fn accessor_write(&self, it: &str, field: &str, v: &Expr, k: Ek) -> String {
        let call = match field {
            "text()" => "set_text(&dil_v)",
            "cursor_position()" => "set_cursor_position(dil_v)",
            "input_mask()" => "set_input_mask(&dil_v)",
            _ => return self.todo(&format!("a write of an editor's {field}")),
        };
        format!("{{ let dil_v = {}; cx.tree.text_input_do({it}, |dil_t| dil_t.{call}); }}", self.ex(v, k))
    }

    /// A constructor assignment of an editor or a validator. False: the usual path.
    pub(super) fn text_input_ctor(&self, o: &mut String, info: &Info, e: &'a Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        // a binding writes it from flush()
        let constant = a.slot < 0 || info.slots[a.slot as usize].source;
        if Self::is_editor_validator(e) {
            if spec.sink != Sink::Accepted && (constant || spec.sink == Sink::NotationEnum) {
                let _ = writeln!(o, "        {}", self.validator_stmt(e, spec, v, &a.literal, Ek::default()));
            }
            return true;
        }
        if !self.is_editor(e) {
            return false;
        }
        let it = self.item(e);
        match spec.sink {
            Sink::Accessor => {
                if constant {
                    let _ = writeln!(o, "        {}", self.accessor_write(&it, spec.field, v, Ek::default()));
                }
                true
            }
            // (the markup above says what the text is)
            Sink::FormatEnum => true,
            sink => match Self::editor_enum(sink, &a.literal) {
                Some(write) if !a.literal.is_empty() => {
                    let _ = writeln!(o, "        cx.tree.edit({it}).{write};");
                    true
                }
                Some(_) => {
                    self.todo(&format!("an editor's {} that is not a literal", spec.name));
                    true
                }
                None => false,
            },
        }
    }

    /// The recompute of a bound property that is not a plain field. None: the usual path.
    pub(super) fn text_input_slot(&self, e: &'a Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        if Self::is_editor_validator(e) {
            return Some(self.validator_stmt(e, spec, v, "", k));
        }
        if !self.is_editor(e) {
            return None;
        }
        match spec.sink {
            Sink::Accessor => Some(self.accessor_write(&self.item(e), spec.field, v, k)),
            // a word worked out while running is the enums' path (enums.rs: the family's
            // mapper, written in place), as dilc's `dil_enum_echo_()` and the rest
            Sink::EchoEnum | Sink::WrapEnum | Sink::CaseEnum if crate::sema::enum_family(spec.sink).is_some() && matches!(v.ty.kind, TypeKind::String | TypeKind::Int | TypeKind::Real) => None,
            Sink::EchoEnum | Sink::WrapEnum | Sink::CaseEnum | Sink::LineModeEnum => Some(self.todo(&format!("a binding of an editor's {}", spec.name))),
            _ => None,
        }
    }

    /// A handler's write. None: the usual path.
    pub(super) fn text_input_write(&self, e: &'a Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        if !self.is_editor(e) {
            return None;
        }
        match spec.sink {
            Sink::Accessor => Some(self.accessor_write(&self.item(e), spec.field, v, k)),
            Sink::EchoEnum | Sink::WrapEnum => {
                let word = crate::sema::enum_family(spec.sink).map(|fam| crate::sema::tail::enum_word_of(fam, &v.text)).unwrap_or_default();
                let write = Self::editor_enum(spec.sink, &word).filter(|_| !word.is_empty());
                Some(match write {
                    Some(write) => format!("cx.tree.edit({}).{write};", self.item(e)),
                    None => self.todo(&format!("a handler's write of an editor's {} worked out while running", spec.name)),
                })
            }
            _ => None,
        }
    }

    /// What reads an editor's accessor or polled property: text as an owned string.
    pub(super) fn text_input_poll(&self, e: &'a Element, spec: &PropSpec) -> Option<String> {
        if !self.is_editor(e) || !matches!(spec.sink, Sink::Poll | Sink::Accessor) || matches!(spec.field, "has_focus()" | "active_focus()") {
            return None;
        }
        // (what every item answers is the node's)
        let own = matches!(
            spec.field,
            "text()" | "cursor_position()" | "input_mask()" | "display_text()" | "length()" | "line_count()" | "selection_start()" | "selection_end()" | "selected_text()" | "acceptable_input()" | "input_method_composing()" | "preedit_text()" | "can_undo()" | "can_redo()" | "can_paste()" | "cursor_visible()" | "content_width()" | "content_height()"
        );
        if !own {
            return None;
        }
        let owned = if matches!(spec.field, "text()" | "input_mask()") { ".to_string()" } else { "" };
        Some(format!("cx.tree.edit({}).{}{owned}", self.item(e), spec.field))
    }

    /// `field.text` read in an expression. None: the usual path.
    pub(super) fn text_input_get(&self, e: &'a Element, spec: &PropSpec) -> Option<String> {
        if spec.sink != Sink::Accessor {
            return None;
        }
        self.text_input_poll(e, spec)
    }

    /// selectAll(), insert() and the rest of a TextInput's methods.
    pub(super) fn text_input_call(&self, call: &Expr, e: &Element) -> String {
        let it = self.item(e);
        let arg = |i: usize| call.a.get(i).map_or_else(|| "0".to_string(), |x| self.ex(x, Ek::default()));
        let run = |lets: String, body: String| format!("{{ {lets}cx.tree.text_input_do({it}, |dil_t| {body}); }}");
        match call.text.as_str() {
            "selectAll" => run(String::new(), "dil_t.select_all()".into()),
            m @ ("deselect" | "undo" | "redo" | "clear") => run(String::new(), format!("dil_t.{m}()")),
            m @ ("cut" | "copy" | "paste") => format!("clipboard_call(cx, {it}, |dil_t, dil_clip| dil_t.{m}(dil_clip))"),
            m @ ("select" | "remove") => run(format!("let dil_a = {}; let dil_b = {}; ", arg(0), arg(1)), format!("dil_t.{m}(dil_a, dil_b)")),
            "insert" => run(format!("let dil_a = {}; let dil_b = {}; ", arg(0), arg(1)), "dil_t.insert(dil_a, &dil_b)".into()),
            "positionAt" => {
                let y = if call.a.len() > 1 { format!("(({}) as f64 * (c.scale as f64)) as f32", arg(1)) } else { "0.0".to_string() };
                format!("{{ let dil_x = (({}) as f64 * (c.scale as f64)) as f32; let dil_y = {y}; cx.tree.edit({it}).position_at(dil_x, dil_y) }}", arg(0))
            }
            // px back to dp, as the rect's fields are
            "positionToRectangle" => format!("{{ let dil_p = {}; let dil_r = cx.tree.edit({it}).position_to_rectangle(dil_p); Rect {{ x: dil_r.x / c.scale, y: dil_r.y / c.scale, w: dil_r.w / c.scale, h: dil_r.h / c.scale }} }}", arg(0)),
            other => self.todo(&format!("an editor's {other}()")),
        }
    }
}
