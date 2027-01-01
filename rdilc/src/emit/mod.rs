//! The emitter (dilc's dil_emit.cpp): a checked file as the Rust that runs it.
//!
//! Every binding is turned into straight-line Rust at build time; there is no interpreter
//! and no dependency tracking at run time. The shape is dilc's -- one type a component,
//! one bit a reactive slot, masks worked out by sema, a flush per layout level -- written
//! against rdil's runtime (DECISIONS D26): the elements are ids into the context's one
//! tree, the generated type takes `cx: &mut Cx`, and DIL's names are snake_case.
//!
//! **Ported so far:** a component's own properties and their
//! setters, the element tree of Item, Rectangle, Text, Image and the layouts, constant and
//! bound properties of those (lengths, sizes with percentages, colours, strings with
//! `{...}`, the plain operators), the masks, flush, layout and build. Anything else is
//! said by name -- "rdilc: ... is not emitted yet" -- rather than written wrong.

use crate::ast::{Assignment, Body, CompId, HandlerKind, Stmt, StmtKind, Target, ElemId, Element, Expr, ExprKind, File, PropDecl, Ref, SizeMode, Type, TypeKind, Unit};
use crate::sema::info::{Info, Slot};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

mod paint_static;
mod popups;
mod platform;
mod settings;
mod language;
mod blocks_more;
mod icons;
mod sortfilter;
mod canvas;
mod layers;
mod loader;
mod handles;
mod user_types;
pub use user_types::hiding_names;
mod marks;
mod imports;
mod later;
mod inline_create;
mod object_model;
mod enums;
mod fontelems;
mod images;
mod shapes;
mod transforms;
mod value_types;
mod date;
mod alias;
mod twoway;
mod view_trans;
mod native;
mod calls;
mod geo;
mod kids;
mod keyed;
mod replaceable;
mod controller;
mod global_reflect;
mod dyn_components;
mod native_element;
mod native_object;
mod global_signals;
mod regex;
mod watches;
mod text_input;
mod timer;
mod views;
mod table_views;
mod delegate_model;
mod tree_views;
mod detached;
mod requests;
pub mod dyn_table;
mod debug_lines;
mod shared_lookups;
pub use debug_lines::{emit_debug, json_str, DebugMap};

#[derive(Clone, Default)]
pub struct EmitOptions {
    /// e.g. "ui/main_screen.dil", for the banner
    pub source_name: String,
    /// Written in the app's own files rather than in a control's (a Text follows the app
    /// font).
    pub app_file: bool,
    /// Write the reflection too (`--hooks`; dilc's DIL_HOOKS): the type table, the tags on
    /// each item, the listeners a spy attaches. A test or preview build asks; nothing of
    /// it is in any other.
    pub hooks: bool,
    /// The requests the app's .req files declare (the catalog sema checked the Request
    /// elements against): what each one's generated struct is called.
    pub requests: Option<std::rc::Rc<crate::req::ast::ReqCatalog>>,
    /// The queries the app's .qry files declare (what sema checked the Query elements
    /// against).
    pub queries: Option<std::rc::Rc<crate::qry::ast::QryCatalog>>,
    /// `--debug-lines` (R15, D75): mark the code each .dil statement, binding and native
    /// body became, so [`emit_debug`] can write the `.dilmap` a debugger reads.
    pub debug_lines: bool,
    /// The components a document may name (DIL's dil_app DYNAMIC, `--dyn`): each is
    /// compiled with reflection, which the dynamic module drives it through.
    pub dyn_components: Vec<String>,
    /// DIL's FONT_SIZES em (`--em-font-sizes`), in an app's own file: a font size is the
    /// em, from before any text is measured (dilc's em_font_sizes).
    pub em_font_sizes: bool,
}

/// The expression context (dilc's `Ek`): whether lengths are evaluated in dp, to be
/// scaled once at the top.
#[derive(Clone, Copy, Default)]
struct Ek {
    length: bool,
}

impl Ek {
    fn plain(self) -> Ek {
        Ek { length: false }
    }
    fn scaled(self) -> Ek {
        Ek { length: true }
    }
}

struct Emitter<'a> {
    f: &'a File,
    infos: &'a [Info],
    opt: &'a EmitOptions,
    /// how ex() reads a percentage literal; see with_pct()
    pct_unit: std::cell::Cell<bool>,
    /// what this emitter does not write yet, each once
    missing: std::cell::RefCell<Vec<String>>,
    /// the elements the component being written measures across a class boundary
    cur_watch: std::cell::RefCell<Vec<ElemId>>,
    /// the component being written
    cur_name: std::cell::RefCell<String>,
    /// how the values of a binding written as a block are read: in a length, `10px` is pixels
    cur_k: std::cell::Cell<Ek>,
    /// the components the current one holds, by the number its walks know them by (kids.rs)
    kids: std::cell::RefCell<Vec<kids::Kid>>,
    /// whether its walks reach what was created while running
    made: std::cell::Cell<bool>,
    /// whether a signal is walked through what it holds
    here: std::cell::Cell<bool>,
    /// Whether the body being written has `up`, what holds the component (D27): a handler
    /// or a function that writes. Only there can a signal be emitted.
    cur_up: std::cell::Cell<bool>,
    /// The body being written is the handler of a signal of this component's instance,
    /// which is handed along as `from`: the instance is running, so it is reached through
    /// that rather than through its handle.
    cur_from: std::cell::Cell<Option<CompId>>,
    /// in the handler of a signal the runtime emits: its real parameters are floats there
    cur_f32_params: std::cell::Cell<bool>,
    /// in a Keys handler: `accepted` is the event's
    cur_keys: std::cell::Cell<bool>,
    /// what the function being written returns
    cur_ret: std::cell::RefCell<Option<Type>>,
    /// The label of the merged handler's part being written: what its `return` leaves.
    cur_leave: std::cell::RefCell<Option<String>>,
    /// The answer that ends the parts of the handler being written (merged_part()).
    cur_ends: std::cell::Cell<bool>,
    /// The handler being written: its component, and its method's parameters.
    cur_native: std::cell::RefCell<(String, String)>,
    /// The parts written so far, which number them.
    parts: std::cell::Cell<usize>,
}

/// A DIL name as Rust spells it: `cardWidth` is `card_width` (D26).
/// What generated code calls something a .dil author named: [`snake_plain`], with a '_' on
/// the end when that is a member the generated types have of their own (dilc keeps its own
/// apart with trailing underscores on the author's). The names dilc refuses outright
/// (`build`, `root`, `dirty`, `changed`, ...; sema/reserved.rs) never get here.
///
/// No two names come out the same, and none starts `set_`: every setter is `set_` and a
/// name from here, so a property `setX` -- whose getter would be the setter of `x` -- is
/// `dil_p_set_x`. (What an author spells `dil_...` gets the '_' like any other.)
pub fn snake(name: &str) -> String {
    let mut out = snake_plain(name);
    if out.starts_with("set_") {
        out.insert_str(0, "dil_p_");
    } else if is_generated_member(out.trim_end_matches('_')) {
        // (`sync` is `sync_`, and an author's own `sync_` is `sync__`)
        out.push('_');
    }
    out
}

fn is_generated_member(n: &str) -> bool {
    // (tools/screen-parity/gen.py has the same list, for the setters it calls)
    const OWN: &[&str] = &[
        "attach", "awake", "bind_sync", "construct", "detach", "dispatch", "element_at", "fast_frame", "flush", "flush_if", "flush_level", "from_name", "geo_moved", "given", "grew", "hooks", "instance_at", "layout", "layout_dirty", "me", "meas_depth", "models", "new", "new_root", "owner", "poll_scroll", "polled", "prop", "reflect", "reflect_mut", "run_changed", "set_prop", "sf_all", "sf_busy", "st", "step_anims", "sync", "sync_if", "tc", "update", "wake",
    ];
    // `dil_...` and `bpSet...` are the emitter's; `seenX` is not caught by dilc's rule,
    // which looks for `seen_` as written
    let numbered = |p: &str| n.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    // (and `h<N>`, `tap<N>`, `rep<N>`: a handler's method, its tap's id, a block's copies --
    // an element called `h0` clashed with the first handler, 2026-12-09)
    OWN.contains(&n) || n.starts_with("dil_") || n.starts_with("bp_set_") || n.starts_with("seen_") || numbered("sf") || numbered("h") || numbered("tap") || numbered("rep")
}

/// snake_case and nothing else: for names the runtime or a struct already has.
pub fn snake_plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let prev = if i > 0 { chars[i - 1] } else { '_' };
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            // a new word: after a lower-case letter or a digit, or at the last capital of a
            // run ("HTMLText" is html_text)
            if i > 0 && prev != '_' && (prev.is_ascii_lowercase() || prev.is_ascii_digit() || (prev.is_ascii_uppercase() && next_lower)) {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    if is_path_keyword(&out) {
        out.push('_');
    } else if is_rust_keyword(&out) {
        out.insert_str(0, "r#");
    }
    out
}

/// The keywords Rust takes no raw identifier of: `r#self`, `r#crate`, `r#super` and `r#Self`
/// are errors, so a property called `crate` (or `Self`, which is `self` in snake case) is
/// written `crate_` instead -- a name no .dil can write, since one ending in '_' is refused
/// (dilc review 2027-01-01: `pub fn r#crate(&self)` did not compile).
pub fn is_path_keyword(s: &str) -> bool {
    matches!(s, "self" | "Self" | "crate" | "super")
}

/// A name as Rust takes it where it is written as it is: a keyword raw, or with a '_' after
/// it when Rust has no raw form of it.
pub fn rust_ident(name: &str) -> String {
    if is_path_keyword(name) {
        format!("{name}_")
    } else if is_rust_keyword(name) {
        format!("r#{name}")
    } else {
        name.to_string()
    }
}

pub fn is_rust_keyword(s: &str) -> bool {
    matches!(
        s,
        "as" | "break" | "const" | "continue" | "crate" | "else" | "enum" | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self" | "static" | "struct" | "super" | "trait" | "true" | "type" | "unsafe" | "use" | "where" | "while" | "async" | "await" | "dyn" | "abstract" | "become" | "box" | "do" | "final" | "macro" | "override" | "priv" | "typeof" | "unsized" | "virtual" | "yield" | "try" | "gen"
    )
}

/// A string as a Rust literal.
fn rust_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A real as a Rust f64 literal.
fn rust_real(v: f64) -> String {
    if v.is_nan() {
        return "f64::NAN".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "f64::NEG_INFINITY".to_string() } else { "f64::INFINITY".to_string() };
    }
    let s = format!("{v:?}");
    if v < 0.0 { format!("({s})") } else { s }
}

fn rust_f32(v: f32) -> String {
    let s = format!("{v:?}");
    if v < 0.0 { format!("({s}f32)") } else { format!("{s}f32") }
}

fn rust_int(v: f64) -> String {
    let n = v as i64 as i32;
    if n < 0 { format!("({n})") } else { format!("{n}") }
}

fn words(m: &[u64]) -> String {
    let mut s = String::from("[");
    for (i, w) in m.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        let _ = write!(s, "0x{w:016X}");
    }
    s.push(']');
    s
}

fn type_is_number(t: &Type) -> bool {
    matches!(t.kind, TypeKind::Int | TypeKind::Real)
}

/// The fields every item has, which the node itself holds.
const NODE_FIELDS: &[&str] = &["active_focus_on_tab", "x", "y", "z", "opacity", "rotation", "scale", "visible", "enabled", "min_w", "max_w", "min_h", "max_h", "implicit_w", "implicit_h", "stretch", "align", "column_span", "row_span", "no_layout", "mirror", "mirror_children", "transform_origin"];
/// ...and those of a container's box.
/// What a MouseArea holds beside what an Item does (sema's kMouseArea).
const AREA_FIELDS: &[&str] = &[
    "hover_enabled", "accepted_buttons", "prevent_stealing", "keep_axis", "cursor_shape", "drag_axis", "drag_min_x", "drag_max_x", "drag_min_y", "drag_max_y",
    "drag_threshold_px", "drag_smoothed", "propagate_composed_events", "scroll_gesture_enabled", "press_and_hold_interval", "double_click_interval", "accepted",
];
/// ...and what it reports.
const AREA_READS: &[&str] = &["drag_active()", "pressed()", "contains_mouse()", "hovered()", "contains_press()", "pressed_by_mouse()", "pressed_buttons()", "mouse_x()", "mouse_y()", "velocity_x()", "velocity_y()"];

const PANEL_FIELDS: &[&str] = &["color", "border_color", "radius", "border", "border_aligned", "radius_tl", "radius_tr", "radius_br", "radius_bl", "border_l", "border_t", "border_r", "border_b"];

/// DocumentPage's payload (rdil-doc), which an app using the element depends on.
const DOC_PAGE: &str = "rdil_doc::DocumentPage";
/// Video's payload (rdil-video), likewise.
const VIDEO: &str = "rdil_video::VideoItem";

impl<'a> Emitter<'a> {
    /// Whether a component is compiled with reflection: every one with `hooks`, and those
    /// a document may name (DYNAMIC) always.
    fn reflects(&self, c: &crate::ast::Component) -> bool {
        self.opt.hooks || self.opt.dyn_components.iter().any(|n| *n == c.name)
    }

    fn todo(&self, what: &str) -> String {
        // RDILC_TODO_PANIC: stop at the first one, with where it was asked (a debugging aid)
        if std::env::var_os("RDILC_TODO_PANIC").is_some() {
            panic!("rdilc todo: {what}");
        }
        let mut m = self.missing.borrow_mut();
        if !m.iter().any(|x| x == what) {
            m.push(what.to_string());
        }
        "todo!()".to_string()
    }

    fn el(&self, id: ElemId) -> &'a Element {
        self.f.elem(id)
    }

    fn comp_of(&self, info: &Info) -> &'a crate::ast::Component {
        let id: CompId = info.comp.expect("an Info is a component's");
        &self.f.components[id.idx()]
    }

    /// An element's field in the generated type: dilc's `n_card_` is `n_card`.
    fn var(&self, e: &Element) -> String {
        e.var.trim_end_matches('_').to_string()
    }

    /// The item an element contributes to its parent's children, as generated code names
    /// it. An instance contributes its root, which is the only part of it a parent sees.
    fn item(&self, e: &Element) -> String {
        let own = if e.instance_of.is_some() { format!("{}_root", self.var(e)) } else { self.var(e) };
        match e.owning_repeat.map(|b| self.el(b)) {
            Some(b) => format!("{}{own}", self.copy_path(b)),
            None => format!("self.{own}"),
        }
    }

    /// `self.rep0[k0].`: one copy of a repeated block, where `k0` is its place among the
    /// copies -- in scope in everything written for a copy (D33: a block's copies are rows
    /// of data, and their code is the component's).
    fn copy_path(&self, b: &Element) -> String {
        format!("{}[k{}].", self.vec_path(b), b.repeat_index)
    }

    /// Where a block's own members are kept (its copies, its queue): the component, or the
    /// copy of the block it is written in.
    fn block_scope(&self, b: &Element) -> String {
        match b.owning_repeat.map(|o| self.el(o)) {
            Some(o) => self.copy_path(o),
            None => "self.".to_string(),
        }
    }

    /// The copies of a block: `self.rep0`, or `self.rep0[k0].rep1` for one inside another.
    fn vec_path(&self, b: &Element) -> String {
        format!("{}rep{}", self.block_scope(b), b.repeat_index)
    }

    /// The blocks around `b`, the outermost first; not `b` itself.
    fn blocks_around(&self, b: &Element) -> Vec<i32> {
        let mut out = Vec::new();
        let mut cur = b.owning_repeat;
        while let Some(o) = cur.map(|o| self.el(o)) {
            out.push(o.repeat_index);
            cur = o.owning_repeat;
        }
        out.reverse();
        out
    }

    /// The places of the copies around `b`, as parameters after others (`, k0: usize`).
    fn outer_params(&self, b: &Element) -> String {
        self.blocks_around(b).iter().map(|n| format!(", k{n}: usize")).collect()
    }

    /// ...as arguments after others (`, k0`).
    fn outer_args(&self, b: &Element) -> String {
        self.blocks_around(b).iter().map(|n| format!(", k{n}")).collect()
    }

    /// ...and before others (`k0, `).
    fn outer_first(&self, b: &Element) -> String {
        self.blocks_around(b).iter().map(|n| format!("k{n}, ")).collect()
    }

    /// The members a scope keeps for a block written in it: its copies, and what it follows.
    fn block_members(&self, name: &str, b: &Element) -> String {
        let n = b.repeat_index;
        let mut o = format!("    /// the copies of block {n}\n    rep{n}: Vec<{name}Rep{n}>,\n");
        o.push_str(&self.view_members(b));
        o.push_str(&self.block_event_members(b, false));
        if Self::block_follows(b) {
            let _ = writeln!(o, "    /// what its model said, until the frame applies it\n    rep{n}_q: ModelQueue,");
        }
        if b.model_kind == b'm' {
            let id = if b.table_cells { "TableModelId" } else { "ModelId" };
            let _ = writeln!(o, "    /// the model it follows\n    rep{n}_m: Option<{id}<{}>>,", self.rust_type(&b.row_type));
        }
        if let (b'v', Some(m)) = (b.model_kind, b.repeat_model.as_deref()) {
            let _ = writeln!(o, "    /// the list it repeats over, as last worked out, and what that said\n    rep{n}_own: {},\n    rep{n}_log: ModelLog,", self.rust_type(&m.ty));
        }
        if b.if_chain && b.branch == 0 {
            let _ = writeln!(o, "    /// an if / else chain: the conditions tested this recompute, and the branch that holds\n    /// (-1 while none does)\n    rep{n}_pickn: i32,\n    rep{n}_picked: i32,");
        }
        o
    }

    /// ...and what they start as; `wake` is the scope's.
    fn block_inits(&self, b: &Element, wake: &str) -> String {
        let n = b.repeat_index;
        let mut o = format!("            rep{n}: Vec::new(),\n");
        o.push_str(&self.view_inits(b));
        o.push_str(&self.block_event_members(b, true));
        if Self::block_follows(b) {
            let _ = writeln!(o, "            rep{n}_q: ModelQueue::new({wake}),");
        }
        if b.model_kind == b'm' {
            let _ = writeln!(o, "            rep{n}_m: None,");
        }
        if b.model_kind == b'v' {
            let _ = writeln!(o, "            rep{n}_own: Vec::new(),\n            rep{n}_log: ModelLog::new(),");
        }
        if b.if_chain && b.branch == 0 {
            let _ = writeln!(o, "            rep{n}_pickn: 0,\n            rep{n}_picked: -1,");
        }
        o
    }

    /// A block over a list: (its rows, its log of notices). A list property is its own
    /// model (dilc's ListRef); any other list is kept beside the block (dilc's VecModel).
    fn block_model(&self, b: &Element) -> Option<(String, String)> {
        match (b.model_kind, b.list_prop) {
            (b'l', Some(p)) => {
                let f = self.prop_field(&crate::sema::members::prop_decl(self.f, p).name);
                Some((format!("self.{f}"), format!("self.dil_list_{}", f.trim_start_matches("r#"))))
            }
            (b'v', _) => Some((format!("{}rep{}_own", self.block_scope(b), b.repeat_index), format!("{}rep{}_log", self.block_scope(b), b.repeat_index))),
            _ => None,
        }
    }

    /// The elements whose literal source is in the generated file, each picture once (by its
    /// path and whether it is kept as pixels), in the order they are met.
    fn image_blobs(&self) -> Vec<&'a Element> {
        let mut out: Vec<&'a Element> = Vec::new();
        for info in self.infos {
            if info.comp.is_none_or(|c| self.f.components[c.idx()].imported) {
                continue;
            }
            for e in info.elements.iter().map(|&el| self.el(el)) {
                if !e.image_data.is_empty() && !out.iter().any(|o| o.image_path == e.image_path && o.image_rgba == e.image_rgba) {
                    out.push(e);
                }
            }
        }
        out
    }

    /// The name of the blob an element's literal source is (dilc's image_blob_name).
    fn image_blob_name(&self, e: &Element) -> String {
        let i = self.image_blobs().iter().position(|o| o.image_path == e.image_path && o.image_rgba == e.image_rgba).unwrap_or(0);
        format!("IMAGE_{i}_{}", if e.image_rgba { "PX" } else { "PNG" })
    }

    /// The first branch of the if / else chain `b` is a branch of (dilc's chain_first).
    fn chain_first(&self, b: &'a Element) -> &'a Element {
        let Some(kids) = b.parent.map(|p| &self.el(p).children) else { return b };
        match kids.iter().position(|&k| std::ptr::eq(self.el(k), b)) {
            Some(i) if i >= b.branch.max(0) as usize => self.el(kids[i - b.branch.max(0) as usize]),
            _ => b,
        }
    }

    /// The row type of a ListModel written in the component.
    fn lm_row(&self, m: &Element) -> String {
        match m.row_struct.map(|id| crate::sema::declare::struct_decl(self.f, id)) {
            Some(st) => if st.cxx.is_empty() { st.name.clone() } else { st.cxx.clone() },
            None => "i32".to_string(),
        }
    }

    /// A ListModel's own methods, called from a handler: the model changed through the
    /// context, which logs what it did, and what reads its rows from outside a delegate
    /// told (dilc's list_model_call).
    fn list_model_call(&self, o: &mut String, call: &Expr, info: &Info, ind: &str) {
        let k = Ek::default();
        let Some(lm) = call.ref_elem.map(|m| self.el(m)) else {
            self.todo("a method of no ListModel");
            return;
        };
        // (one written in a block is the copy's)
        let sp = self.scope_path(lm);
        let (m, row) = (format!("{sp}{}", self.var(lm)), self.lm_row(lm));
        let sd = lm.row_struct.map(|id| crate::sema::declare::struct_decl(self.f, id));
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let row_ty = Type { kind: TypeKind::Struct, st: lm.row_struct, name: row.clone(), ..Type::default() };
        let arg = |i: usize, t: &Type| call.a.get(i).map_or("0".to_string(), |a| self.as_type(a, t, k));
        let with = |body: String| format!("cx.with_model({m}, |dil_m: &mut VecModel<{row}>, dil_l| {{ {body} }});");
        let _ = writeln!(o, "{ind}{{");
        let i2 = format!("{ind}    ");
        match call.text.as_str() {
            "append" => {
                let _ = writeln!(o, "{i2}let dil_v: {row} = {};\n{i2}{}", arg(0, &row_ty), with("dil_m.append(dil_v, dil_l);".to_string()));
            }
            "insert" => {
                let _ = writeln!(o, "{i2}let (dil_at, dil_v): (i32, {row}) = (({}) as i32, {});\n{i2}{}", arg(0, &int), arg(1, &row_ty), with("dil_m.insert(dil_at, dil_v, dil_l);".to_string()));
            }
            "remove" => {
                let n = if call.a.len() > 1 { format!("({}) as i32", arg(1, &int)) } else { "1".to_string() };
                let _ = writeln!(o, "{i2}let (dil_at, dil_n): (i32, i32) = (({}) as i32, {n});\n{i2}{}", arg(0, &int), with("dil_m.remove(dil_at, dil_n, dil_l);".to_string()));
            }
            "move" => {
                let n = if call.a.len() > 2 { format!("({}) as i32", arg(2, &int)) } else { "1".to_string() };
                let _ = writeln!(o, "{i2}let (dil_from, dil_to, dil_n): (i32, i32, i32) = (({}) as i32, ({}) as i32, {n});\n{i2}{}", arg(0, &int), arg(1, &int), with("dil_m.move_rows(dil_from, dil_to, dil_n, dil_l);".to_string()));
            }
            "clear" => {
                let _ = writeln!(o, "{i2}{}", with("dil_m.clear(dil_l);".to_string()));
            }
            // set() changes the roles it names and leaves the rest
            "set" if call.a.len() == 2 && call.a[1].kind == ExprKind::StructLit => {
                let lit = &call.a[1];
                let _ = writeln!(o, "{i2}let dil_i: i32 = ({}) as i32;", arg(0, &int));
                let mut body = "let mut dil_f = 0u64; if let Some(dil_r) = dil_m.edit(dil_i) {".to_string();
                for (n, (v, name)) in lit.a.iter().zip(&lit.fields).enumerate() {
                    let Some((fi, fd)) = sd.and_then(|sd| sd.fields.iter().enumerate().find(|(_, fd)| fd.name == *name)) else { continue };
                    let _ = writeln!(o, "{i2}let dil_v{n}: {} = {};", self.rust_type(&fd.ty), self.as_type(v, &fd.ty, k));
                    let _ = write!(body, " if dil_r.{0} != dil_v{n} {{ dil_r.{0} = dil_v{n}; dil_f |= {1}; }}", self.field_name(&fd.cxx), Self::field_flag(fi));
                }
                body.push_str(" dil_l.changed(dil_i, dil_i, dil_f); }");
                let _ = writeln!(o, "{i2}{}", with(body));
            }
            "set" => {
                let _ = writeln!(o, "{i2}let (dil_i, dil_v): (i32, {row}) = (({}) as i32, {});\n{i2}{}", arg(0, &int), arg(1, &row_ty), with("dil_m.set(dil_i, dil_v, ALL_FIELDS, dil_l);".to_string()));
            }
            "setProperty" => match (call.field, sd) {
                (Some(fr), Some(sd)) => {
                    let fd = &sd.fields[fr.index as usize];
                    let f = self.field_name(&fd.cxx);
                    let _ = writeln!(o, "{i2}let (dil_i, dil_v): (i32, {}) = (({}) as i32, {});\n{i2}{}", self.rust_type(&fd.ty), arg(0, &int), arg(2, &fd.ty), with(format!("if let Some(dil_r) = dil_m.edit(dil_i) {{ if dil_r.{f} != dil_v {{ dil_r.{f} = dil_v; dil_l.changed(dil_i, dil_i, {}); }} }}", Self::field_flag(fr.index as usize))));
                }
                _ => {
                    self.todo("setProperty of no role");
                }
            },
            other => {
                self.todo(&format!("a ListModel's {other}"));
            }
        }
        if let Some(sl) = usize::try_from(lm.list_rev_slot).ok().and_then(|i| info.slots.get(i)) {
            let g = format!("{}_g", snake(&self.comp_of(info).name));
            let _ = writeln!(o, "{i2}{sp}dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(sl, info));
        }
        let _ = writeln!(o, "{ind}}}");
    }

    /// The ListModels written in block `b`: each of its copies has its own.
    pub(super) fn copy_models(&self, info: &Info, b: &Element) -> Vec<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).filter(|e| e.kind == "ListModel" && e.owning_repeat.is_some_and(|x| std::ptr::eq(self.el(x), b))).collect()
    }

    /// The rows ListModel `m` starts with, from its ListElements, given to the model `at`.
    fn lm_rows(&self, m: &Element, at: &str) -> String {
        let Some(sd) = m.row_struct.map(|id| crate::sema::declare::struct_decl(self.f, id)) else { return String::new() };
        let mut rows = Vec::new();
        for ch in m.children.iter().map(|&ch| self.el(ch)).filter(|ch| ch.kind == "ListElement") {
            let mut row = format!("{{ let mut dil_t = {}::default();", self.lm_row(m));
            for fd in &sd.fields {
                if let Some(v) = ch.props.iter().find(|a| a.name == fd.name).and_then(|a| a.value.as_deref()) {
                    let _ = write!(row, " dil_t.{} = {};", self.field_name(&fd.cxx), self.as_type(v, &fd.ty, Ek::default()));
                }
            }
            rows.push(row + " dil_t }");
        }
        if rows.is_empty() {
            return String::new();
        }
        format!("        cx.with_model({at}, |dil_m: &mut VecModel<{}>, dil_l| dil_m.assign(vec![{}], dil_l));\n", self.lm_row(m), rows.join(", "))
    }

    /// Whether a block follows rows (a list, a model) rather than a count.
    fn block_follows(b: &Element) -> bool {
        matches!(b.model_kind, b'l' | b'v' | b'm')
    }

    /// How many rows what the block follows has.
    fn block_len(&self, b: &Element) -> String {
        match self.block_model(b) {
            Some((rows, _)) => format!("{rows}.len() as i32"),
            None => format!("cx.{}({}rep{}_m)", if b.table_cells { "table_row_count" } else { "model_count" }, self.block_scope(b), b.repeat_index),
        }
    }

    /// Row `i` of it: a default row when there is none.
    fn block_row(&self, b: &Element, i: &str) -> String {
        match self.block_model(b) {
            Some((rows, _)) => format!("row_at(&{rows}, {i})"),
            // a table's copy reads its cell
            None if b.table_cells => format!("cx.table_cell({}rep{}_m, {i}, {}col)", self.block_scope(b), b.repeat_index, self.copy_path(b)),
            None => format!("cx.model_row({}rep{}_m, {i})", self.block_scope(b), b.repeat_index),
        }
    }

    /// The statement that reads what it said since the last look.
    fn block_pull(&self, b: &Element) -> String {
        let (n, sp) = (b.repeat_index, self.block_scope(b));
        if b.model_kind == b'v' && b.owning_repeat.is_some() {
            return format!("{{ let dil_sc = &mut {}; dil_sc.rep{n}_q.pull(&dil_sc.rep{n}_log); }}", sp.trim_end_matches('.'));
        }
        match self.block_model(b) {
            Some((_, log)) => format!("{sp}rep{n}_q.pull(&{log});"),
            // a model of the context: gone, it has no rows from now on
            None if b.table_cells => format!("match cx.table_model_log({sp}rep{n}_m) {{ Some(dil_l) => {sp}rep{n}_q.pull(dil_l), None => {sp}rep{n}_q.gone() }}"),
            None => format!("match cx.model_log({sp}rep{n}_m) {{ Some(dil_l) => {sp}rep{n}_q.pull(dil_l), None => {sp}rep{n}_q.gone() }}"),
        }
    }

    /// Whether it has said anything the block has not read.
    fn block_behind(&self, b: &Element) -> String {
        let (n, sp) = (b.repeat_index, self.block_scope(b));
        match self.block_model(b) {
            Some((_, log)) => format!("{sp}rep{n}_q.behind(&{log})"),
            None if b.table_cells => format!("cx.table_model_log({sp}rep{n}_m).is_some_and(|dil_l| {sp}rep{n}_q.behind(dil_l))"),
            None => format!("cx.model_log({sp}rep{n}_m).is_some_and(|dil_l| {sp}rep{n}_q.behind(dil_l))"),
        }
    }

    /// The Rust type of a struct: its generated name.
    /// Whether a value of `t` goes into reflection's `Value` (D83): the plain types, the
    /// .dil's own enums, and its own structs whose fields all do.
    pub(super) fn reflectable(&self, t: &Type) -> bool {
        match t.kind {
            TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color => true,
            TypeKind::Enum => !t.name.is_empty() && self.f.enums.iter().any(|e| e.name == t.name && !e.builtin && !e.items.is_empty()),
            TypeKind::Struct => match t.st.filter(|id| id.0 < crate::sema::builtins::REGEX_BASE).map(|id| crate::sema::declare::struct_decl(self.f, id)) {
                Some(st) if !st.builtin && !st.native => st.fields.iter().all(|fd| fd.ty.kind != TypeKind::Struct || fd.ty.st != t.st) && st.fields.iter().all(|fd| self.reflectable(&fd.ty)),
                _ => false,
            },
            _ => false,
        }
    }

    /// A type JSON has a place for (rdil_ui::json_struct): a number, a bool, text, a colour,
    /// an enum or a struct of the .dil's, and a list or a text-keyed map of those.
    pub(super) fn jsonable(&self, t: &Type, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match t.kind {
            TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color => true,
            TypeKind::Enum => !t.name.is_empty() && self.f.enums.iter().any(|e| e.name == t.name && !e.builtin && !e.items.is_empty()),
            TypeKind::Struct => match t.st.filter(|id| id.0 < crate::sema::builtins::REGEX_BASE).map(|id| crate::sema::declare::struct_decl(self.f, id)) {
                Some(st) if !st.builtin && !st.native => st.fields.iter().all(|fd| self.jsonable(&fd.ty, depth + 1)),
                _ => false,
            },
            TypeKind::List => t.elem.as_deref().is_some_and(|el| self.jsonable(el, depth + 1)),
            TypeKind::Map => t.key.as_deref().is_some_and(|k| k.kind == TypeKind::String) && t.elem.as_deref().is_some_and(|el| self.jsonable(el, depth + 1)),
            _ => false,
        }
    }

    /// The `ValueType` a reflectable type is.
    pub(super) fn reflect_kind(t: &Type) -> &'static str {
        match t.kind {
            TypeKind::Int => "Int",
            TypeKind::Real => "Real",
            TypeKind::Bool => "Bool",
            TypeKind::String => "String",
            TypeKind::Enum => "Enum",
            TypeKind::Struct => "Struct",
            _ => "Color",
        }
    }

    fn struct_name(&self, t: &Type) -> String {
        match t.st.map(|id| crate::sema::declare::struct_decl(self.f, id)) {
            Some(st) if !st.cxx.is_empty() => st.cxx.clone(),
            _ => t.name.clone(),
        }
    }

    /// The flag a model's `changed` names a row's field by (dilc's F_<field>): one a field,
    /// the fields past 63 sharing the last.
    fn field_flag(index: usize) -> String {
        if index < 63 { format!("(1u64 << {index})") } else { "(!0u64 << 63)".to_string() }
    }

    /// The scope an element's own property (`property bool open` written on an element) is
    /// kept in: the copy's row when the element is in a block, the component otherwise.
    fn scope_path(&self, e: &Element) -> String {
        match e.owning_repeat.map(|b| self.el(b)) {
            Some(b) => self.copy_path(b),
            None => "self.".to_string(),
        }
    }

    /// The setter of an element's own property, as a call ending in `(`: the copy's place
    /// first when it is a copy's.
    fn block_prop_setter(&self, e: &Element, p: &crate::ast::PropDecl) -> String {
        let n = self.prop_field(&p.name);
        let n = n.trim_start_matches("r#");
        match e.owning_repeat.map(|b| self.el(b)) {
            Some(b) => format!("self.rep{0}_set_{n}({1}k{0}, ", b.repeat_index, self.outer_first(b)),
            None => format!("self.bp_set_{n}("),
        }
    }

    /// Which block a slot is evaluated in: a block's index and rows are its copies'; its
    /// count is whatever holds it (dilc's slot_block).
    fn slot_block(&self, s: &Slot) -> Option<ElemId> {
        let el = s.elem?;
        if s.is_index || s.is_row {
            return Some(el);
        }
        self.el(el).owning_repeat
    }

    /// What this slice of R7d writes of a block, and of what is written in one; the rest
    /// is refused by name.
    fn block_gate(&self, b: &Element, e: Option<&Element>) {
        if !matches!(b.model_kind, b'i' | b'c' | b'r' | b'l' | b'v' | b'm') {
            self.todo("a block over this kind of model");
        }
        self.detached_gate(b);
        if (b.in_view || b.view_section) && e.is_none() {
            self.view_gate(b);
        }
        if !b.block_props.is_empty() || !b.repeat_funcs.is_empty() || !b.local_func_decls.is_empty() {
            self.todo("a block's own properties or functions");
        }
        let Some(e) = e else { return };
        // an inline Component written in the block: its own block is what is made
        if e.kind == "Component" && e.pseudo {
            return;
        }
        // (a Connections on a global is heard by dil_walk, once a copy)
        // (and its on<Prop>Changed of the global is the copy's own watch: copy_global_changed)
        // (a ListModel and its rows are the copy's own model: copy_models; a Binding is a slot of
        // the copy's)
        if matches!(e.kind.as_str(), "ListModel" | "ListElement") || (e.kind == "Binding" && e.bind_elem.is_some()) {
            return;
        }
        // (a Connections on an instance, or on the component itself, is heard where the signal
        // arrives, by every copy: heard_calls; a property's change is the copy's own watch)
        if e.kind == "Connections"
            && e.handlers.iter().all(|h| (h.kind == HandlerKind::Signal && h.signal_of.is_some() && h.rt_field.is_empty() && (h.own_signal || e.conn_target.is_some())) || (h.kind == HandlerKind::Changed && h.prop.is_some() && h.param_names.is_empty()))
        {
            return;
        }
        if e.kind == "Connections" && e.handlers.iter().all(|h| h.signal_global.is_some() || (h.kind == HandlerKind::GlobalChanged && h.param_names.is_empty())) {
            return;
        }
        // (a Shape's paths and their elements, a gradient and its stops: parts of what
        // they are written in, made and wired with the copy -- shapes.rs)
        // (a transform step is a value on the item it turns, made with the copy -- transforms.rs)
        let shape_part = matches!(e.attached_as.as_str(), "shapePath" | "pathStep" | "fillGradient" | "gradient" | "transform") || e.kind == "GradientStop";
        // (a bar attached to a view in the copy rides on it from when the copy is made:
        // copy_bar_wiring)
        let shape_part = shape_part || Self::attached_bar(e).is_some();
        if (e.is_handler && !Self::is_handler_elem(e)) || e.pseudo || Self::is_anim_elem(e) || Self::is_behavior(e) || (!e.attached_as.is_empty() && !Self::is_handler_elem(e) && e.attached_as != "validator" && !shape_part) {
            self.todo(&format!("a handler element, an animation or an attached element in a repeated block ({}{}{})", e.kind, if e.attached_as.is_empty() { "" } else { " as " }, e.attached_as));
        }
        if !e.states.is_empty() {
            self.todo("anchors, keys, an animate or states in a repeated block");
        }
        for h in e.handlers.iter().filter(|h| !Self::table_signal(e, h) && h.kind != HandlerKind::Clicked && !(h.kind == HandlerKind::FuncOverride && e.instance_of.is_some()) && !(h.kind == HandlerKind::ViewEvent && b.in_view) && Self::elem_signal(e, h).is_none() && !(h.kind == HandlerKind::Keys && !e.is_handler && !h.has_param_list)
            // a global's signal
            && !(h.kind == HandlerKind::Signal && h.signal_global.is_some())
            // the component's own, which `Connections { target: root }` in the copy hears (sema
            // put the handler on the copy's root)
            && !(h.kind == HandlerKind::Signal && h.own_signal && h.signal_of.is_some())
            // a native object's signal (native_object.rs)
            && !(h.kind == HandlerKind::Signal && (Self::is_object(e) || Self::is_request(e)))
            // a watch of a property the copy keeps
            && !(h.kind == HandlerKind::Changed && h.prop.is_some() && (!h.has_param_list || h.param_names.is_empty())) && !Self::watched_poll(e, h)
            // a signal of the component a copy holds
            && !(h.kind == HandlerKind::Signal && e.instance_of.is_some() && h.signal_of.is_some() && h.rt_field.is_empty() && !h.own_signal && h.signal_global.is_none())) {
            self.todo(&format!("a handler of this kind in a repeated block ({:?}{})", h.kind, if h.rt_field.is_empty() { String::new() } else { format!(" {}", h.rt_field) }));
        }
    }

    /// The pointer handlers written as elements: (how one is made, what reaches its part).
    fn handler_part(kind: &str) -> Option<(&'static str, &'static str)> {
        Some(match kind {
            "TapHandler" => ("Handler::tap(TapHandler::default())", "tap"),
            "DragHandler" => ("Handler::drag(DragHandler::default())", "drag"),
            "PinchHandler" => ("Handler::pinch(PinchHandler::default())", "pinch"),
            "WheelHandler" => ("Handler::wheel(WheelHandler::default())", "wheelh"),
            "HoverHandler" => ("Handler::hover(HoverHandler::default())", "hoverh"),
            _ => return None,
        })
    }

    /// A handler written as an element.
    fn is_handler_elem(e: &Element) -> bool {
        e.is_handler && e.instance_of.is_none() && Self::handler_part(&e.kind).is_some()
    }

    /// A bar written `ScrollBar.vertical: ScrollBar { }` (or .horizontal, or an indicator):
    /// whether it is the vertical one.
    fn attached_bar(e: &Element) -> Option<bool> {
        if !matches!(e.kind.as_str(), "ScrollBar" | "ScrollIndicator") || e.instance_of.is_some() {
            return None;
        }
        match e.attached_as.as_str() {
            "ScrollBar.vertical" | "ScrollIndicator.vertical" => Some(true),
            "ScrollBar.horizontal" | "ScrollIndicator.horizontal" => Some(false),
            _ => None,
        }
    }

    /// In rep<N>_new: a bar attached to a view of the copy rides on it, as one outside a
    /// block does from the component's wiring.
    fn copy_bar_wiring(&self, o: &mut String, mine: &[&Element]) {
        for e in mine {
            if let (Some(vertical), Some(view)) = (Self::attached_bar(e), e.parent.map(|p| self.el(p))) {
                let _ = writeln!(o, "        cx.tree.bar_attach_to({}, {}, {vertical});", self.item(e), self.item(view));
            }
        }
    }

    /// The item a write to `e` is new drawing for: a handler's is the element it is on
    /// (dilc's repaint_first passes over what is not an Item).
    /// What an anchor of `e` names as `te`: a root's `parent` while it runs, or -- `e`
    /// written inside an instance that puts it in its default container, anchored to that
    /// instance -- the container it is placed in, as DIL's parent_item is (a ListView with
    /// `anchors.fill: parent` inside a BottomSheet filled the sheet's whole layer);
    /// otherwise the element's item.
    fn anchor_target(&self, e: &Element, te: &Element) -> String {
        if te.root_parent_marker {
            return "AnchorTarget::Parent".to_string();
        }
        if e.parent.is_some_and(|p| std::ptr::eq(self.el(p), te)) && crate::sema::tail::is_content_child(self.f, e) {
            let into = self.item(te);
            let h = into.strip_suffix("_root").unwrap_or(&into).to_string();
            return format!("AnchorTarget::Item(rdil_ui::generated::dil_ask({h}, cx, |k| k.dil_content_item()))");
        }
        format!("AnchorTarget::Item({})", self.item(te))
    }

    /// One `ToolTip.<field>` of `e` written as `v`: tip.rs told, through a dispatcher whose
    /// body is `fire` (`{}` for none).
    /// One `EditableToolBar.<field>` of `e` written as `v` (toolbar.rs; DIL's
    /// toolbar_piece_<field>): the element has its attached part from the first write.
    fn piece_write(&self, e: &Element, spec: &PropSpec, v: &str) -> String {
        let it = self.item(e);
        let set = match spec.field {
            "deletable" | "pinned" | "enabled" | "overflow" => format!("cx.tree.toolbar_piece_flag(dil_it, \"{}\", dil_v)", spec.field),
            "dil_role" => "cx.tree.toolbar_piece_dil_role(dil_it, dil_v as i32)".to_string(),
            f => format!("cx.tree.toolbar_piece_text(dil_it, \"{f}\", &dil_v)"),
        };
        let ty = match spec.field {
            "deletable" | "pinned" | "enabled" | "overflow" => "bool",
            "dil_role" => "i32",
            _ => "String",
        };
        format!("{{ let dil_v: {ty} = {v}; let dil_it = {it}; cx.tree.toolbar_piece_attach(dil_it); {set}; }}")
    }

    fn tip_write(&self, e: &Element, spec: &PropSpec, v: &str, fire: &str) -> String {
        let it = self.item(e);
        let d = format!("&mut |cx: &mut Cx, fr: Fire, args: &mut Args| {{ let _ = (&cx, fr, &args); {fire} }}");
        // (the item taken out first: the dispatcher borrows the component)
        match spec.field {
            "text" => format!("{{ let dil_v: String = {v}; let dil_it = {it}; rdil_ui::tip::tip_text(cx, {d}, dil_it, &dil_v); }}"),
            "visible" => format!("{{ let dil_v: bool = {v}; let dil_it = {it}; rdil_ui::tip::tip_visible(cx, {d}, dil_it, dil_v); }}"),
            "delay" => format!("{{ let dil_v = ({v}) as f32; rdil_ui::tip::tip_delay(cx, {it}, dil_v); }}"),
            _ => format!("{{ let dil_v = ({v}) as f32; rdil_ui::tip::tip_timeout(cx, {it}, dil_v); }}"),
        }
    }

    fn drawn_item(&self, e: &'a Element) -> String {
        let mut at = e;
        for _ in 0..64 {
            // (an animation is no more an Item than a handler is)
            // (an ObjectModel's item is drawn itself, where the view puts it)
            if !at.is_handler && (at.attached_as.is_empty() || at.attached_as == "objectItem") {
                break;
            }
            let Some(p) = at.parent else { break };
            at = self.el(p);
        }
        self.item(at)
    }

    /// The kind of that item: an instance's is its component's root's.
    fn item_kind(&self, e: &'a Element) -> &'a str {
        let mut at = e;
        for _ in 0..64 {
            let Some(c) = at.instance_of else { break };
            let Some(r) = self.f.components[c.idx()].root else { break };
            at = self.el(r);
        }
        // a TestCase's root is an Item
        if at.kind == "TestCase" { "Item" } else { at.kind.as_str() }
    }

    /// The generated type an instance is of.
    fn inst_type(&self, e: &Element) -> String {
        let Some(c) = e.instance_of else { return String::new() };
        let comp = &self.f.components[c.idx()];
        comp.name.clone()
    }

    /// One of a component's root properties its instances may write: the index of its
    /// "given" flag.
    fn given_id(prop: &str) -> String {
        prop.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect()
    }

    /// Where a runtime field of an element lives: on the node, in its box, or in what its
    /// kind holds (rdil's elements are one node type and a payload a kind, D13).
    /// A Shortcut's `sequence` or `sequences` worked out while running: read as it changes.
    fn shortcut_write(&self, e: &Element, name: &str, v: &Expr, k: Ek) -> String {
        let set = if name == "sequences" { "set_sequence_list" } else { "set_sequence_text" };
        format!("{{ let dil_v = {}; cx.tree.sc({}).{set}(&dil_v); }}", self.ex(v, k), self.item(e))
    }

    fn place(&self, e: &Element, field: &str) -> String {
        if let Some(p) = self.shapes_place(e, field).or_else(|| self.layers_place(e, field)).or_else(|| self.transforms_place(e, field)).or_else(|| self.images_place(e, field)).or_else(|| self.fonts_place(e, field)) {
            return p;
        }
        let it = self.item(e);
        // MouseArea's drag.filterChildren is kept with the handler it is
        if field == "drag_filter_children()" {
            return format!("*cx.tree.drag_filter_children({it})");
        }
        // DIL's ContentTo: read, where the content is; written, a move to there
        if matches!(field, "content_x_to" | "content_y_to") {
            return format!("(*cx.tree.{field}({it}))");
        }
        if Self::is_behavior(e) {
            return format!("self.{}.{field}", self.var(e));
        }
        if Self::is_anim_elem(e) {
            let prop = !matches!(e.kind.as_str(), "SequentialAnimation" | "ParallelAnimation" | "Transition" | "AnchorAnimation" | "ParentAnimation" | "PauseAnimation" | "ScriptAction" | "PropertyAction");
            return match (field, e.kind.as_str()) {
                ("ms", "AnchorAnimation") => format!("cx.tree.ana({it}).ms"),
                (f, "AnchorAnimation") if f.starts_with("easing.") => format!("cx.tree.ana({it}).easing.{}", &f[7..]),
                ("loops" | "always_run_to_end", _) => format!("cx.tree.an({it}).{field}"),
                ("enabled" | "reversible", "Transition") => format!("cx.tree.an({it}).{field}"),
                ("ms", "PauseAnimation") => format!("*cx.tree.an({it}).pause_ms_mut()"),
                ("from", "ColorAnimation") => format!("*cx.tree.anp({it}).from_color_mut()"),
                ("to", "ColorAnimation") => format!("*cx.tree.anp({it}).to_color_mut()"),
                ("from", _) if prop => format!("*cx.tree.anp({it}).from_mut()"),
                ("to", _) if prop => format!("*cx.tree.anp({it}).to_mut()"),
                ("ms", _) if prop => format!("cx.tree.anp({it}).ms"),
                ("spring" | "damping" | "mass" | "epsilon" | "modulus" | "max_velocity", "SpringAnimation") => format!("cx.tree.anp({it}).spring_mut().{field}"),
                ("velocity" | "max_ms" | "max_easing_ms", "SmoothedAnimation") => format!("cx.tree.anp({it}).smoothed_mut().{field}"),
                (f, _) if prop && f.starts_with("easing.") => format!("cx.tree.anp({it}).easing.{}", &f[7..]),
                _ => self.todo(&format!("an animation's {field}")),
            };
        }
        if e.kind == "Shortcut" && e.instance_of.is_none() {
            // all its own, `enabled` too: it answers to nothing that holds it
            return format!("cx.tree.sc({it}).{field}");
        }
        if Self::is_handler_elem(e) {
            // what every handler has is on the handler; the rest in its own part
            let own = if matches!(field, "enabled" | "margin" | "buttons" | "cursor_shape") { "hnd" } else { Self::handler_part(&e.kind).map_or("hnd", |p| p.1) };
            return format!("cx.tree.{own}({it}).{field}");
        }
        if NODE_FIELDS.contains(&field) {
            return format!("cx.tree.n({it}).{field}");
        }
        // what an element holds beside itself: its anchors, its Layout.*
        if let Some(f) = field.strip_prefix("anchors->") {
            return format!("cx.tree.anchors({it}).{f}");
        }
        if let Some(f) = field.strip_prefix("layout->") {
            return format!("cx.tree.layout({it}).{f}");
        }
        if let Some(f) = field.strip_prefix("keys->") {
            return format!("cx.tree.keysa({it}).{f}");
        }
        // `Drag.active` read back
        if field == "drag_attached_active()" {
            return format!("cx.tree.drag_attached({it}).active");
        }
        // `Drag.*`, made when first written
        if let Some(f) = field.strip_prefix("drag->") {
            return format!("cx.tree.drag_attached({it}).{f}");
        }
        // `Accessible.*` (only with --accessibility; without, sema took them out), made when
        // first written
        if let Some(f) = field.strip_prefix("accessible->") {
            return format!("cx.tree.acc({it}).{f}");
        }
        let kind = self.item_kind(e);
        if let Some(p) = self.view_place(kind, &it, field) {
            return p;
        }
        if kind == "DropArea" &&(matches!(field, "accept_keys" | "drop_action" | "drop_accepted" | "preferred_action") || field.ends_with("()")) {
            return format!("cx.tree.dropa({it}).{field}");
        }
        if matches!(kind, "Flickable" | "ScrollView") {
            if kind == "ScrollView" && matches!(field, "axis" | "padding") {
                return format!("cx.tree.sview({it}).{field}");
            }
            if !PANEL_FIELDS.contains(&field) && field != "clip" {
                return format!("cx.tree.flk({it}).{field}");
            }
        }
        // a table's or a tree's Flickable fields (acceptedButtons, interactive...) are its
        // flickable's, as a ListView's are (views.rs)
        if matches!(kind, "TableView" | "TreeView" | "HorizontalHeaderView" | "VerticalHeaderView") && crate::sema::tables::kFlickable.iter().any(|p| p.field == field) {
            return format!("cx.tree.flk({it}).{field}");
        }
        if matches!(kind, "ScrollBar" | "ScrollIndicator") {
            return format!("cx.tree.bar({it}).{field}");
        }
        if kind == "MouseArea" && AREA_FIELDS.contains(&field) {
            return format!("cx.tree.area({it}).{field}");
        }
        if kind == "MultiPointTouchArea" && matches!(field, "mouse_enabled" | "minimum_touch_points" | "maximum_touch_points") {
            return format!("cx.tree.tarea({it}).{field}");
        }
        // an item of rdil-doc's (custom.rs): its own fields on its payload
        if kind == "DocumentPage" && (field == "color" || !PANEL_FIELDS.contains(&field)) && field != "clip" {
            return format!("cx.tree.cst::<{DOC_PAGE}>({it}).{field}");
        }
        if kind == "Video" && !PANEL_FIELDS.contains(&field) && field != "clip" {
            return format!("cx.tree.cst::<{VIDEO}>({it}).{field}");
        }
        let own = match kind {
            "Text" => "txt",
            "TextInput" | "TextEdit" => "edit",
            "Timer" => "timer",
            "Image" => "img",
            "Item" | "Rectangle" | "MouseArea" | "MultiPointTouchArea" | "Flickable" | "ScrollView" | "DropArea" | "DocumentPage" | "Video" | "ListView" | "GridView" | "MasonryView" | "PathView" | "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else {
                    "ctr"
                }
            }
            "VerticalLayout" | "HorizontalLayout" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else {
                    "boxl"
                }
            }
            "GridLayout" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else {
                    "gridl"
                }
            }
            "Row" | "Column" | "Flow" | "Grid" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else if matches!(field, "spacing" | "padding" | "left_padding" | "right_padding" | "top_padding" | "bottom_padding" | "right_to_left" | "clip") {
                    "pos"
                } else if kind == "Flow" {
                    "flow"
                } else {
                    "grid"
                }
            }
            "StackLayout" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else {
                    "stack"
                }
            }
            // a Loader's and a Host's own fields go through their accessors (fontelems.rs);
            // what every item has is on its panel; the rest (a native body's typed view of
            // the element) is the Loader's struct
            "Loader" | "Host" => {
                if PANEL_FIELDS.contains(&field) {
                    "panel"
                } else {
                    "ldr"
                }
            }
            _ => return self.todo(&format!("a {kind}'s properties ({field})")),
        };
        format!("cx.tree.{own}({it}).{field}")
    }

    fn slot_id(&self, s: &Slot, info: &Info) -> String {
        let mut id = self.slot_id_base(s, info);
        let is_named_prop = s.is_prop && s.prop.is_some_and(|p| id == format!("S_{}", crate::sema::members::prop_decl(self.f, p).name));
        if id.starts_with("S_") && !id.ends_with('_') && !is_named_prop {
            id.push('_');
        }
        id
    }

    fn slot_id_base(&self, s: &Slot, _info: &Info) -> String {
        if s.is_scale {
            return "S_scale".to_string();
        }
        if s.is_bounds {
            return "S_bounds".to_string();
        }
        if s.is_state_set {
            return format!("S{}_set", s.name.get(3..).unwrap_or(""));
        }
        if s.is_prop
            && let Some(p) = s.prop
        {
            return format!("S_{}", crate::sema::members::prop_decl(self.f, p).name);
        }
        if let (Some(el), Some((ae, ai))) = (s.elem, s.assign) {
            let a = &self.el(ae).props[ai as usize];
            let e = self.el(el);
            let name: String = a.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            return format!("B{}_{}{}", s.index, e.var, name);
        }
        if let Some(el) = s.elem {
            let var = &self.el(el).var;
            if s.is_enabled {
                return format!("S_enabled_{var}");
            }
            if s.is_shown {
                return format!("S_shown_{var}");
            }
            if s.is_scroll {
                return format!("S_scroll_{var}");
            }
            if s.state_ov >= 0 {
                return format!("S_states{}_{var}", s.index);
            }
            if s.anchor_ov >= 0 {
                return format!("S_anchors{}_{var}", s.index);
            }
            if s.parent_ov >= 0 {
                return format!("S_parent{}_{var}", s.index);
            }
            if s.is_poll && s.through_base.is_none() {
                let name = match (s.poll_spec, s.poll_prop) {
                    (Some(sp), _) => sp.name.to_string(),
                    (None, Some(p)) => crate::sema::members::prop_decl(self.f, p).name.clone(),
                    _ => String::new(),
                };
                return format!("S_poll{}_{var}{}", s.index, name.replace('.', "_"));
            }
            // a member read through an element value (DIL's poll_name)
            if s.is_poll && s.through_base.is_some() && !s.through_window {
                let what = if s.through_what == b'N' { s.through_getter.clone() } else { format!("{}", s.through_what) };
                return format!("S_poll{}_{var}through_{what}", s.index);
            }
            // ...through a Window: its revision is what is compared
            if s.is_poll && s.through_base.is_some() && s.through_window {
                let what = if s.through_what == b'V' { "visibility".to_string() } else { format!("{}", s.through_what as char) };
                return format!("S_poll{}_{var}through_window_{what}", s.index);
            }
            // nothing is created into a container yet (R8): the slot is there, and
            // nothing dirties it after the first frame
            if s.is_created {
                return format!("S_created_{var}");
            }
        }
        if s.state_ov >= 0 {
            return format!("S_states{}_{}", s.index, s.name);
        }
        if s.is_bind {
            return format!("S_bind{}", s.index);
        }
        if s.is_global {
            return format!("S_global_{}", self.global_seen(s).trim_start_matches("seen_"));
        }
        if s.is_platform {
            return format!("S_platform{}", s.platform_prop);
        }
        if let (true, Some(b)) = (s.is_count || s.is_index, s.elem.map(|el| self.el(el))) {
            return format!("S_rep{}_{}_", b.repeat_index, if s.is_count { "count" } else { "index" });
        }
        if let (true, Some(p)) = (s.is_block_prop, s.prop) {
            return format!("S_bp{}_{}_", s.index, snake(&crate::sema::members::prop_decl(self.f, p).name).trim_start_matches("r#"));
        }
        if s.is_model_rev {
            return match (s.prop, s.elem) {
                (Some(p), _) => format!("S_rev_{}_", snake(&crate::sema::members::prop_decl(self.f, p).name).trim_start_matches("r#")),
                (None, Some(el)) => format!("S_rev_{}_", self.var(self.el(el))),
                _ => format!("S_rev{}_", s.index),
            };
        }
        if let (true, Some(b)) = (s.is_row, s.elem.map(|el| self.el(el))) {
            let field = usize::try_from(s.row_field).ok().and_then(|i| b.row_type.st.map(|id| crate::sema::declare::struct_decl(self.f, id).fields[i].cxx.clone()));
            return match field {
                Some(f) => format!("S_rep{}_row_{f}_", b.repeat_index),
                // (dilc's row_field_suffix: where a PathView's copy is on its path, and the
                // cell a table's copy shows, beside the whole row)
                None => format!("S_rep{}_{}_", b.repeat_index, match s.row_field {
                    -2 => "pathplace",
                    -3 => "cell",
                    _ => "row",
                }),
            };
        }
        if s.sf_what != 0 {
            return self.sf_slot_id(s);
        }
        if s.is_motion {
            return format!("S_motion{}", s.index);
        }
        if s.is_keyed {
            return format!("S_keyed{}", s.index);
        }
        if s.is_language {
            return "S_language".to_string();
        }
        let kind = [(s.is_scroll, "a scroll position"), (s.is_enabled, "an element's enabled"), (s.is_shown, "an element's visible"), (s.is_poll, "a read through an element value"), (s.is_bind, "a Binding"), (s.is_count, "a repeated block's count"), (s.is_index, "a repeated block's index"), (s.is_row, "a model row"), (s.is_block_prop, "a block's property"), (s.is_model_rev, "a model's contents"), (s.is_created, "what was created into a container"), (s.sf_what != 0, "a sort/filter model"), (s.is_global, "a global"), (s.is_keyed, "a keyed read"), (s.is_language, "the language"), (s.is_platform, "a platform fact"), (s.is_state_set, "an assigned state"), (s.state_ov >= 0, "a state's override"), (s.anchor_ov >= 0, "a state's anchors"), (s.parent_ov >= 0, "a state's parent"), (s.is_motion, "a positioner's transition")].iter().find(|k| k.0).map_or("an element property a handler writes", |k| k.1);
        self.todo(&format!("a slot for {kind}"));
        format!("S_slot{}", s.index)
    }

    fn slot_desc(&self, s: &Slot) -> String {
        let mut d = if s.is_scale {
            "display scale".to_string()
        } else if s.is_bounds {
            "window bounds".to_string()
        } else if s.is_prop
            && let Some(p) = s.prop
        {
            format!("property {}", crate::sema::members::prop_decl(self.f, p).name)
        } else if let (Some(el), Some((ae, ai))) = (s.elem, s.assign) {
            let e = self.el(el);
            format!("{} {} .{}", e.kind, e.var, self.el(ae).props[ai as usize].name)
        } else {
            format!("slot {}", s.index)
        };
        if s.level > 0 {
            let _ = write!(d, "  [after pass {}]", s.level);
        }
        if s.source {
            d.push_str("  [written by a handler]");
        }
        if s.breakable {
            d.push_str("  [a handler can replace it]");
        }
        d
    }

    /// A type whose values are not Copy: read as a copy, handed by value.
    fn heavy(t: &Type) -> bool {
        matches!(t.kind, TypeKind::String | TypeKind::Struct | TypeKind::List | TypeKind::Map | TypeKind::Native)
    }

    /// A struct's member as the generated Rust names it.
    fn field_name(&self, cxx: &str) -> String {
        // (a group's item reads its places through a call: `in_group(1)`)
        if cxx.ends_with(')') {
            return cxx.to_string();
        }
        snake_plain(cxx)
    }

    /// `e` where a field or an element of it is about to be read: the place itself when it
    /// is a plain one (no copy of a whole list to read one element), its value otherwise.
    fn place_or_value(&self, e: &Expr, k: Ek) -> String {
        match (e.kind, e.r#ref) {
            (ExprKind::Ident | ExprKind::Member, Ref::Prop) => format!("self.{}", self.prop_field(&e.text)),
            (ExprKind::Ident, Ref::Local) => Self::local_name(e.local, &e.text),
            (ExprKind::Ident, Ref::Param) => format!("p_{}", snake(&e.text).trim_start_matches("r#")),
            (ExprKind::Member, Ref::Field) => match (e.a.first(), e.field) {
                (Some(o), Some(fr)) => {
                    let fd = &crate::sema::declare::struct_decl(self.f, fr.st).fields[fr.index as usize];
                    format!("({}).{}", self.place_or_value(o, k), self.field_name(&fd.cxx))
                }
                _ => self.ex(e, k.plain()),
            },
            _ => self.ex(e, k.plain()),
        }
    }

    /// `struct Entry { name: string, ... }`: every field at its type's default until
    /// written, compared field by field (dilc's struct and its operator==).
    fn struct_def(&self, o: &mut String, st: &crate::ast::StructDecl) {
        let flag = |i: usize| if i < 63 { format!("1u64 << {i}") } else { "!0u64 << 63".to_string() };
        // `class` names the app's own struct, by its Rust path (D52): nothing to declare but
        // its fields' flags, in a module beside it (dilc's dil_flags_<name>)
        if st.native {
            if !st.fields.is_empty() {
                let m: String = st.cxx.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                let _ = writeln!(o, "\n/// The fields of `{}`, as a model's changed() names them.\n#[allow(non_upper_case_globals, dead_code)]\npub mod dil_flags_{m} {{", st.cxx);
                for (i, fd) in st.fields.iter().enumerate() {
                    let _ = writeln!(o, "    pub const F_{}: u64 = {};", fd.cxx, flag(i));
                }
                let _ = writeln!(o, "}}");
            }
            return;
        }
        let name = if st.cxx.is_empty() { &st.name } else { &st.cxx };
        let _ = writeln!(o, "\n#[allow(non_camel_case_types)]\n#[derive(Clone, Debug, Default, PartialEq)]\npub struct {name} {{");
        for fd in &st.fields {
            let _ = writeln!(o, "    pub {}: {},", self.field_name(&fd.cxx), self.rust_type(&fd.ty));
        }
        let _ = writeln!(o, "}}");
        // In reflection, its fields by their .dil names (D83): what a `global X reflect`, the
        // tests and the preview read and write it as. Only when every field can be.
        if st.fields.iter().all(|fd| self.reflectable(&fd.ty)) {
            let tos: String = st.fields.iter().map(|fd| format!("({}, rdil_ui::reflect::Reflected::to_value(&self.{})), ", rust_str(&fd.name), self.field_name(&fd.cxx))).collect();
            let froms: String = st.fields.iter().map(|fd| format!("            if let Some(x) = v.field({}).and_then(<{} as rdil_ui::reflect::Reflected>::from_value) {{\n                out.{} = x;\n            }}\n", rust_str(&fd.name), self.rust_type(&fd.ty), self.field_name(&fd.cxx))).collect();
            let _ = writeln!(o, "\nimpl rdil_ui::reflect::Reflected for {name} {{\n    fn to_value(&self) -> rdil_ui::reflect::Value {{\n        rdil_ui::reflect::Value::Struct(vec![{tos}])\n    }}\n    #[allow(unused_mut)]\n    fn from_value(v: &rdil_ui::reflect::Value) -> Option<{name}> {{\n        if !matches!(v, rdil_ui::reflect::Value::Struct(_)) {{\n            return None;\n        }}\n        let mut out = {name}::default();\n{froms}        Some(out)\n    }}\n}}");
        }
        // To JSON and back by its fields' .dil names (rdil_ui::json_struct, DIL's
        // dil_json_struct.h): when every field has a place in JSON.
        if !st.builtin && st.fields.iter().all(|fd| self.jsonable(&fd.ty, 0)) {
            let writes: String = st.fields.iter().map(|fd| format!("        o.set({}, rdil_ui::json_struct::JsonValue::json_write(&self.{}));\n", rust_str(&fd.name), self.field_name(&fd.cxx))).collect();
            let reads: String = st.fields.iter().map(|fd| format!("        rdil_ui::json_struct::read_field(j, {}, &mut self.{}, &mut ok);\n", rust_str(&fd.name), self.field_name(&fd.cxx))).collect();
            let _ = writeln!(o, "\n#[allow(unused_mut, unused_variables)]\nimpl rdil_ui::json_struct::JsonValue for {name} {{\n    fn json_write(&self) -> rdil_ui::generated::json::Value {{\n        let mut o = rdil_ui::generated::json::object();\n{writes}        o\n    }}\n    fn json_read(&mut self, j: &rdil_ui::generated::json::Value) -> bool {{\n        if !j.is_object() {{\n            return false;\n        }}\n        let mut ok = true;\n{reads}        ok\n    }}\n}}");
        }
        // One flag per field, for a model's changed(): which fields a change touched. Past
        // 63 fields they share the last one (dilc's F_<field>).
        if !st.fields.is_empty() {
            let _ = writeln!(o, "\n#[allow(non_upper_case_globals, dead_code)]\nimpl {name} {{");
            for (i, fd) in st.fields.iter().enumerate() {
                let _ = writeln!(o, "    pub const F_{}: u64 = {};", fd.cxx, flag(i));
            }
            let _ = writeln!(o, "}}");
        }
    }

    fn rust_type(&self, t: &Type) -> String {
        if let Some(s) = self.canvas_rust_type(t).or_else(|| self.value_rust_type(t)).or_else(|| self.date_rust_type(t)).or_else(|| self.regex_rust_type(t)).or_else(|| self.handle_rust_type(t)).or_else(|| self.dm_rust_type(t)) {
            return s;
        }
        match t.kind {
            TypeKind::Int => "i32".to_string(),
            TypeKind::Real => "f64".to_string(),
            TypeKind::Bool => "bool".to_string(),
            TypeKind::String => "String".to_string(),
            TypeKind::Color => "Color".to_string(),
            TypeKind::Enum if !t.name.is_empty() => t.name.clone(),
            // a struct of the .dil's own (the runtime's value types are not here yet)
            TypeKind::Struct if t.st.is_some_and(|id| id.0 < crate::sema::builtins::REGEX_BASE) => self.struct_name(t),
            // a model of the context, or none (D34)
            // an element value, as a handle is (D42)
            TypeKind::Element => "Option<ItemId>".to_string(),
            // the app's own object, held as DIL holds a pointer (D54)
            TypeKind::Native => format!("NativeRef<{}>", t.nt.map_or("()".to_string(), |nt| self.f.native_types[nt.idx()].cls.clone())),
            TypeKind::Tree => format!("Option<TreeModelId<{}>>", t.elem.as_deref().map_or("i32".to_string(), |el| self.rust_type(el))),
            TypeKind::Table => format!("Option<TableModelId<{}>>", t.elem.as_deref().map_or("i32".to_string(), |el| self.rust_type(el))),
            TypeKind::Model => format!("Option<ModelId<{}>>", t.elem.as_deref().map_or("i32".to_string(), |el| self.rust_type(el))),
            TypeKind::List => format!("Vec<{}>", t.elem.as_deref().map_or("i32".to_string(), |el| self.rust_type(el))),
            TypeKind::Map => format!("BTreeMap<{}, {}>", t.key.as_deref().map_or("i32".to_string(), |el| self.rust_type(el)), t.elem.as_deref().map_or("i32".to_string(), |el| self.rust_type(el))),
            _ => self.todo(&format!("a property of this type ({:?}{})", t.kind, if t.kind == TypeKind::Struct { format!(" {}", t.name) } else { String::new() })),
        }
    }

    // ---- expressions ----

    fn ex(&self, e: &Expr, k: Ek) -> String {
        let plain = k.plain();
        // `/.../flags`: one of this file's compiled matchers
        if e.kind == ExprKind::StringLit && e.op.starts_with('/') {
            return self.regex_value(e.regex);
        }
        match e.kind {
            ExprKind::Number => {
                // a percentage only reaches here inside width:/height:; see with_pct()
                if e.unit == Unit::Percent {
                    return if self.pct_unit.get() { rust_real(e.num / 100.0) } else { "0.0".to_string() };
                }
                // Divided by the scale because the whole expression is multiplied by it
                // once at the end, and multiplied by c.px so that what survives is device
                // pixels rather than surface pixels.
                if k.length && e.unit == Unit::Px {
                    return format!("({} * (c.px as f64) / (c.scale as f64))", rust_real(e.num));
                }
                if e.unit == Unit::Sp {
                    // 16sp is 16dp times the font scale
                    return format!("({} * (screen::font_scale(cx) as f64))", rust_real(e.num));
                }
                if e.ty.kind == TypeKind::Int && e.is_int {
                    return rust_int(e.num);
                }
                rust_real(e.num)
            }
            ExprKind::BoolLit => (if e.bval { "true" } else { "false" }).to_string(),
            ExprKind::StringLit => {
                if e.op.starts_with('/') {
                    return self.todo("a regular expression literal");
                }
                if e.coerced_image {
                    return format!("rdil_ui::value_types::ImageSource {{ source: {}.to_string() }}", rust_str(&e.text));
                }
                if e.coerced_color { format!("Color::new(0x{:08X})", e.color_val) } else { format!("String::from({})", rust_str(&e.text)) }
            }
            ExprKind::Interp => {
                // a block, so it can sit anywhere an expression can
                let mut s = String::from("{ let mut dil_s = String::new();");
                for p in &e.parts {
                    match (&p.expr, p.is_expr) {
                        (Some(x), true) => {
                            if x.ty.kind == TypeKind::Enum {
                                // an enum prints its name
                                let _ = write!(s, " append(&mut dil_s, ({}).name());", self.ex(x, plain));
                                continue;
                            }
                            let _ = write!(s, " append(&mut dil_s, &({}));", self.for_append(x, plain));
                        }
                        _ => {
                            let _ = write!(s, " dil_s.push_str({});", rust_str(&p.literal));
                        }
                    }
                }
                s.push_str(" dil_s }");
                s
            }
            ExprKind::Ident | ExprKind::Member => self.reference(e, k),
            // a binding written as a block, or a function inlined: dilc's lambda called at once
            ExprKind::Stmts => {
                let (Some(b), Some(info)) = (e.block.as_ref(), self.cur_info()) else { return self.todo("a block with no component") };
                let b = b.borrow();
                let was = (self.cur_ret.replace(Some(e.ty.clone())), self.cur_k.replace(k), self.cur_leave.replace(None));
                let mut out = String::new();
                self.block(&mut out, &b.stmts, &b, info, 3);
                self.cur_ret.replace(was.0);
                self.cur_leave.replace(was.2);
                self.cur_k.set(was.1);
                // one every path of which returns has nothing after it; one that answers
                // nothing is run for what it does
                if matches!(e.ty.kind, TypeKind::Void | TypeKind::Unknown) {
                    return format!("(|| {{
{out}    }})()");
                }
                format!("(|| -> {} {{
{out}        #[allow(unreachable_code)]
        Default::default()
    }})()", self.rust_type(&e.ty))
            }
            // `backButtonAction != null` (sema's fnset): whether the holder gave this instance's
            // `property function` a body -- asked up the holder chain, as its call is
            ExprKind::Unary if matches!(e.op.as_str(), "fnset" | "fnunset") => {
                let ask = format!("up.has_over_{}(&*self)", snake(&e.text).trim_start_matches("r#"));
                if e.op == "fnset" { format!("({ask})") } else { format!("(!{ask})") }
            }
            ExprKind::Unary => {
                let Some(a) = e.a.first() else { return self.todo("an operator with no operand") };
                match e.op.as_str() {
                    "-" => format!("(-{})", self.ex(a, k)),
                    "!" if a.ty.kind == TypeKind::Bool => format!("(!{})", self.ex(a, plain)),
                    // the bits of an int flipped
                    "~" => format!("(!(({}) as i32))", self.ex(a, plain)),
                    // A real given where an int is wanted, truncated as int properties
                    // take one, stopping at an int's ends.
                    "int" => format!("trunc_i(({}) as f64)", self.ex(a, plain)),
                    // A string compared with a number; Number(text) as JavaScript reads it.
                    "strnum" => format!("builtins::str_to_float(&({}), builtins::decimal_separator())", self.ex(a, plain)),
                    "jsnum" => format!("builtins::js_number(&({}))", self.ex(a, plain)),
                    "strnum_js" => format!("builtins::str_to_number(&({}), builtins::decimal_separator())", self.ex(a, plain)),
                    // A string given where a colour was wanted.
                    "strcolor" => format!("builtins::color_from_text(&({}))", self.ex(a, plain)),
                    // A handle to a component built on Window given where a Window is
                    // wanted (DIL's dil::handle_item): a handle is its root item already.
                    "handleitem" => self.ex(a, k),
                    // JavaScript's truthiness, where a condition was given something other
                    // than a bool.
                    "?" => {
                        let v = self.ex(a, plain);
                        match a.ty.kind {
                            TypeKind::String => format!("(!({v}).is_empty())"),
                            // NaN is false, as in JavaScript
                            TypeKind::Real => format!("builtins::truthy(({v}) as f64)"),
                            TypeKind::Int => format!("(({v}) != 0)"),
                            TypeKind::Element | TypeKind::Handle => format!("(({v}).is_some())"),
                            TypeKind::Native => format!("(({v}).0.is_some())"),
                            // a RegexMatch
                            TypeKind::Struct => format!("(({v}).index >= 0)"),
                            _ => self.todo(&format!("the truth of a value of this type ({:?})", a.ty.kind)),
                        }
                    }
                    op => self.todo(&format!("the unary operator {op}")),
                }
            }
            ExprKind::Binary => self.handle_cast(e).unwrap_or_else(|| self.binary(e, k)),
            ExprKind::Ternary => {
                if e.a.len() != 3 {
                    return self.todo("a ternary of another shape");
                }
                // an int beside a float is a float in the C++
                let arm = |x: &Expr| {
                    let s = self.as_type(x, &e.ty, k);
                    if self.is_f32(e) && x.ty.kind == TypeKind::Int { format!("(({}) as f32 as f64)", self.ex(x, k)) } else { s }
                };
                format!("(if {} {{ {} }} else {{ {} }})", self.cond(&e.a[0]), arm(&e.a[1]), arm(&e.a[2]))
            }
            ExprKind::Call => match self.math(e, k) {
                Some(s) => s,
                None => self.call(e),
            },
            // a list written out: each element as its type says
            ExprKind::ListLit if e.ty.kind == TypeKind::List => {
                let elem = e.ty.elem.as_deref().cloned().unwrap_or_default();
                let items: Vec<String> = e.a.iter().map(|x| self.as_type(x, &elem, k.plain())).collect();
                format!("vec![{}]", items.join(", "))
            }
            // `{ "text/plain": s }` as a map: its keys as written
            ExprKind::StructLit if e.ty.kind == TypeKind::Map => {
                let elem = e.ty.elem.as_deref().cloned().unwrap_or_default();
                let items: Vec<String> = e.a.iter().zip(&e.fields).map(|(v, key)| format!("({}.to_string(), {})", rust_str(key), self.as_type(v, &elem, k.plain()))).collect();
                // (`{}`, which any map takes: nothing for from() to work its types out of)
                if items.is_empty() { "BTreeMap::new()".to_string() } else { format!("BTreeMap::from([{}])", items.join(", ")) }
            }
            // a field left out keeps its default, and the fields can be written in any order
            ExprKind::StructLit => match e.ty.st.map(|id| crate::sema::declare::struct_decl(self.f, id)) {
                Some(sd) => {
                    // a runtime value type (a MouseEvent a handler hands on): its Rust name, its
                    // reals f32
                    let value = self.value_rust_type(&e.ty);
                    let ty = value.clone().unwrap_or_else(|| if sd.cxx.is_empty() { sd.name.clone() } else { sd.cxx.clone() });
                    let mut st = format!("{{ let mut dil_t = {ty}::default();");
                    for (v, name) in e.a.iter().zip(&e.fields) {
                        if let Some(fd) = sd.fields.iter().find(|fd| fd.name == *name) {
                            let val = self.as_type(v, &fd.ty, k.plain());
                            let val = if value.is_some() && fd.ty.kind == TypeKind::Real { format!("({val}) as f32") } else { val };
                            let _ = write!(st, " dil_t.{} = {val};", self.field_name(&fd.cxx));
                        }
                    }
                    st + " dil_t }"
                }
                None => self.todo("a literal of no struct"),
            },
            ExprKind::Index => match (e.a.first(), e.a.get(1)) {
                // a missing key reads as the value type's default
                (Some(c), Some(i)) if c.ty.kind == TypeKind::Map => {
                    let key = c.ty.key.as_deref().cloned().unwrap_or_default();
                    format!("map_get(&({}), &({}))", self.place_or_value(c, k), self.as_type(i, &key, k.plain()))
                }
                // out of range reads the default
                (Some(c), Some(i)) => format!("{{ let dil_i = ({}) as i32; at(&({}), dil_i, {}) }}", self.as_type(i, &Type { kind: TypeKind::Int, ..Type::default() }, k.plain()), self.place_or_value(c, k), e.loc.line),
                _ => self.todo("an index of nothing"),
            },
            _ => self.todo(&format!("an expression of this kind ({:?})", e.kind)),
        }
    }

    /// Whether dilc's C++ for `e` is a `float`: a read of the runtime's own fields and
    /// geometry, and arithmetic over nothing wider. C++ then works it out in single
    /// precision -- and prints it as a float -- where everything else of a .dil's `real`
    /// is a double; the Rust has to round where the C++ rounds to say the same.
    fn is_f32(&self, e: &Expr) -> bool {
        let int = |x: &Expr| x.ty.kind == TypeKind::Int;
        let pair = |l: &Expr, r: &Expr| (self.is_f32(l) && (self.is_f32(r) || int(r))) || (int(l) && self.is_f32(r));
        match e.kind {
            ExprKind::Ident | ExprKind::Member => match e.r#ref {
                Ref::ElemProp | Ref::Poll => e.ref_spec.is_some_and(|s| s.length || s.ty == TypeKind::Real),
                Ref::Geom | Ref::BoundSize | Ref::Implicit | Ref::Scroll => true,
                // what a runtime's signal carries is a float in dilc's C++
                Ref::Param => self.cur_f32_params.get() && e.ty.kind == TypeKind::Real,
                // a colour's channel is a float in DIL (written as one; widened in arithmetic)
                Ref::Builtin => matches!(e.builtin, crate::ast::Builtin::ColorR | crate::ast::Builtin::ColorG | crate::ast::Builtin::ColorB | crate::ast::Builtin::ColorA),
                _ => false,
            },
            ExprKind::Unary => e.op == "-" && e.a.first().is_some_and(|a| self.is_f32(a)),
            ExprKind::Binary => matches!(e.op.as_str(), "+" | "-" | "*") && e.a.len() == 2 && e.ty.kind != TypeKind::Int && e.ty.kind != TypeKind::String && pair(&e.a[0], &e.a[1]),
            ExprKind::Ternary => e.a.len() == 3 && pair(&e.a[1], &e.a[2]),
            _ => false,
        }
    }

    /// `e` for a string: a float is written as a float.
    fn for_append(&self, e: &Expr, k: Ek) -> String {
        let s = self.ex(e, k);
        if self.is_f32(e) { format!("(({s}) as f32)") } else { s }
    }

    /// A condition: a bool, as it is.
    fn cond(&self, e: &Expr) -> String {
        if e.ty.kind != TypeKind::Bool {
            return self.todo("a condition that is not a bool");
        }
        self.ex(e, Ek::default())
    }

    /// `e` as a value of type `want`: an int where a real is wanted is widened (C++ does it
    /// without being asked).
    fn as_type(&self, e: &Expr, want: &Type, k: Ek) -> String {
        let s = self.ex(e, k);
        if want.kind == TypeKind::Real && e.ty.kind == TypeKind::Int { format!("({s} as f64)") } else { s }
    }

    fn binary(&self, e: &Expr, k: Ek) -> String {
        if e.a.len() != 2 {
            return self.todo("a binary operator of another shape");
        }
        let (l, r) = (&e.a[0], &e.a[1]);
        let op = e.op.as_str();
        let numbers = type_is_number(&l.ty) && type_is_number(&r.ty);
        match op {
            "+" | "-" | "*" if numbers => {
                if e.ty.kind == TypeKind::Int {
                    // an int +, - or * wraps at 32 bits, as DIL says it does
                    let f = match op {
                        "+" => "wrapping_add",
                        "-" => "wrapping_sub",
                        _ => "wrapping_mul",
                    };
                    // (a bare literal on the left has no type to call a method on)
                    let left = self.ex(l, k);
                    let left = if left.bytes().all(|b| b.is_ascii_digit()) { format!("{left}_i32") } else if l.kind == ExprKind::Unary && left.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'(' | b')' | b'-')) { format!("{left} as i32") } else { left };
                    // (...nor has a choice between two of them: `(a ? 1 : 0) + 2 * b`)
                    let left = if l.kind == ExprKind::Ternary { format!("(({left}) as i32)") } else { left };
                    return format!("({left}).{f}({})", self.ex(r, k));
                }
                // float arithmetic where the C++ has it
                if self.is_f32(e) {
                    return format!("((({}) as f32 {op} ({}) as f32) as f64)", self.ex(l, k), self.ex(r, k));
                }
                let real = Type { kind: TypeKind::Real, ..Type::default() };
                format!("({} {op} {})", self.as_type(l, &real, k), self.as_type(r, &real, k))
            }
            "/" if numbers && e.ty.kind == TypeKind::Real => {
                let real = Type { kind: TypeKind::Real, ..Type::default() };
                format!("({} / {})", self.as_type(l, &real, k), self.as_type(r, &real, k))
            }
            // an int modulo 0 is 0; a real's is C's fmod, which is Rust's %
            "%" if numbers && e.ty.kind == TypeKind::Int => format!("mod_int({}, {})", self.ex(l, k), self.ex(r, k)),
            "%" if numbers => {
                let real = Type { kind: TypeKind::Real, ..Type::default() };
                format!("({} % {})", self.as_type(l, &real, k), self.as_type(r, &real, k))
            }
            "<" | "<=" | ">" | ">=" | "==" | "!=" if numbers => {
                // an int against a float is compared as a float
                if (self.is_f32(l) && r.ty.kind == TypeKind::Int) || (l.ty.kind == TypeKind::Int && self.is_f32(r)) {
                    return format!("((({}) as f32) {op} (({}) as f32))", self.ex(l, k.plain()), self.ex(r, k.plain()));
                }
                let wide = if l.ty.kind == TypeKind::Real || r.ty.kind == TypeKind::Real { TypeKind::Real } else { TypeKind::Int };
                let t = Type { kind: wide, ..Type::default() };
                format!("({} {op} {})", self.as_type(l, &t, k.plain()), self.as_type(r, &t, k.plain()))
            }
            "==" | "!=" if l.ty.kind == TypeKind::String && r.ty.kind == TypeKind::String => compare_strings(&self.ex(l, k.plain()), op, &self.ex(r, k.plain())),
            "==" | "!=" if l.ty.kind == r.ty.kind && matches!(l.ty.kind, TypeKind::Bool | TypeKind::Color | TypeKind::Enum) => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            "&&" | "||" if e.ty.kind == TypeKind::Bool && l.ty.kind == TypeKind::Bool && r.ty.kind == TypeKind::Bool => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            // `name || "Unnamed"` over two strings or two numbers: one of the values, the left
            // one's truth tested once
            "||" | "&&" if matches!(e.ty.kind, TypeKind::String | TypeKind::Real | TypeKind::Int) => {
                let test = match l.ty.kind {
                    TypeKind::String => "!dil_l.is_empty()",
                    TypeKind::Real => "builtins::truthy(dil_l as f64)",
                    _ => "dil_l != 0",
                };
                let (left, right) = (self.ex(l, k), self.as_type(r, &e.ty, k));
                let kept = match (e.ty.kind, l.ty.kind) {
                    (TypeKind::Real, TypeKind::Int | TypeKind::Real) => "(dil_l as f64)",
                    _ => "dil_l",
                };
                let (yes, no) = if op == "||" { (kept.to_string(), right) } else { (right, kept.to_string()) };
                format!("{{ let dil_l = {left}; if {test} {{ {yes} }} else {{ {no} }} }}")
            }
            "+" if e.ty.kind == TypeKind::String => {
                let mut s = String::from("{ let mut dil_s = String::new();");
                for x in [l, r] {
                    let _ = write!(s, " append(&mut dil_s, &({}));", self.for_append(x, k.plain()));
                }
                s.push_str(" dil_s }");
                s
            }
            // handles and elements: the same item, or both none
            "==" | "!=" if matches!(l.ty.kind, TypeKind::Handle | TypeKind::Element) && matches!(r.ty.kind, TypeKind::Handle | TypeKind::Element) => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            // a native type's value: the same object, or both none
            "==" | "!=" if l.ty.kind == TypeKind::Native && r.ty.kind == TypeKind::Native => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            // a .dil's own structs and the dates compare by value, dates and strings by order
            "==" | "!=" if l.ty.kind == TypeKind::Struct && r.ty.kind == TypeKind::Struct && l.ty.name == r.ty.name && l.ty.name != "regexp" => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            "==" | "!=" if matches!(l.ty.kind, TypeKind::List | TypeKind::Map) && l.ty.kind == r.ty.kind => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            "<" | "<=" | ">" | ">=" if (l.ty.name == "date" && r.ty.name == "date") || (l.ty.kind == TypeKind::String && r.ty.kind == TypeKind::String) => format!("({} {op} {})", self.ex(l, k.plain()), self.ex(r, k.plain())),
            // bits of whole numbers (`Popup.CloseOnEscape | Popup.CloseOnPressOutside`,
            // `(flags & mask) != 0`): JavaScript's, on 32-bit signed values
            "&" | "|" | "^" if l.ty.kind == TypeKind::Int && r.ty.kind == TypeKind::Int => format!("(({}) {op} ({}))", self.ex(l, k.plain()), self.ex(r, k.plain())),
            // ...and its shifts: the count taken modulo 32 (DIL's shl / sar / shr / shr_int)
            "<<" if l.ty.kind == TypeKind::Int && r.ty.kind == TypeKind::Int => format!("(({}) as i32).wrapping_shl(({}) as u32)", self.ex(l, k.plain()), self.ex(r, k.plain())),
            ">>" if l.ty.kind == TypeKind::Int && r.ty.kind == TypeKind::Int => format!("(({}) as i32).wrapping_shr(({}) as u32)", self.ex(l, k.plain()), self.ex(r, k.plain())),
            ">>>" if l.ty.kind == TypeKind::Int && r.ty.kind == TypeKind::Int => format!("(((({}) as i32) as u32).wrapping_shr(({}) as u32) as {})", self.ex(l, k.plain()), self.ex(r, k.plain()), if e.ty.kind == TypeKind::Int { "i32" } else { "f64" }),
            _ => self.todo(&format!("the operator {op} on these types")),
        }
    }

    /// A name read: what sema resolved it to.
    fn reference(&self, e: &Expr, _k: Ek) -> String {
        if matches!(e.r#ref, Ref::ElemProp | Ref::Poll) && e.ref_elem.is_some_and(|el| Self::is_object(self.el(el))) {
            return self.object_read(self.el(e.ref_elem.expect("checked")), e.ref_spec.map_or(e.text.as_str(), |s| s.name));
        }
        match e.r#ref {
            Ref::ViewTransition => self.view_info(e),
            // a bare id where an element is wanted
            // a native object's id where its type is wanted: the object it holds
            Ref::ElemRef if e.ty.kind == TypeKind::Native => match e.ref_elem {
                Some(el) => format!("NativeRef(Some({}{}.clone()))", self.object_scope(self.el(el)), Self::object_var(self.el(el))),
                None => self.todo("a native object naming no element"),
            },
            Ref::Through if e.ref_what == b'N' => match e.a.first() {
                Some(of) => format!("({}).0.as_ref().map(|dil_o| dil_o.{}()).unwrap_or_default()", self.place_or_value(of, _k), e.through_getter),
                None => self.todo("a read through no native object"),
            },
            // through a Window value (DIL's dil::window_read / window_title)
            Ref::Through if e.through_window => match e.a.first() {
                Some(of) => {
                    let b = self.ex(of, Ek::default());
                    match e.ref_what {
                        b't' => format!("rdil_ui::window::title(cx, {b})"),
                        b'v' => format!("(rdil_ui::window::read(cx, {b}, 'v') != 0.0)"),
                        w => format!("(rdil_ui::window::read(cx, {b}, '{}') as i32)", w as char),
                    }
                }
                None => self.todo("a read through no Window"),
            },
            // through an element value (window.rs through_read; DIL's dil_window.h)
            Ref::Through if !e.through_window => match e.a.first() {
                Some(of) => {
                    let read = format!("rdil_ui::window::through_read(&cx.tree, {}, '{}')", self.ex(of, Ek::default()), e.ref_what as char);
                    match e.ref_what {
                        b'v' | b'd' | b'm' | b'b' | b'R' => format!("({read} != 0.0)"),
                        b'Q' => format!("({read} as i32)"),
                        b'o' => format!("({read} as f32 as f64)"),
                        _ => format!("(({read} as f32 / c.scale) as f64)"),
                    }
                }
                None => self.todo("a read through no element value"),
            },
            Ref::ElemRef if e.ty.kind == TypeKind::Element => match e.ref_elem {
                Some(el) => format!("Some({})", self.item(self.el(el))),
                None => self.todo("an element value naming no element"),
            },
            Ref::Prop => {
                let f = format!("self.{}", self.prop_field(&e.text));
                if Self::heavy(&e.ty) { format!("{f}.clone()") } else { f }
            }
            // a struct's field, read of a copy of the struct (dilc reads through a reference)
            Ref::Field => match (e.a.first(), e.field) {
                _ if let Some(read) = self.canvas_field_read(e).or_else(|| self.value_field_read(e)).or_else(|| self.regex_field_read(e)) => read,
                (Some(o), Some(fr)) => {
                    let fd = &crate::sema::declare::struct_decl(self.f, fr.st).fields[fr.index as usize];
                    format!("({}).{}{}", self.place_or_value(o, _k), self.field_name(&fd.cxx), if Self::heavy(&e.ty) { ".clone()" } else { "" })
                }
                _ => self.todo("a field of nothing"),
            },
            Ref::Handle => self.handle_read(e),
            Ref::Created => self.created_read(e),
            Ref::Length => match e.a.first() {
                Some(o) => format!("(({}).len() as i32)", self.place_or_value(o, _k)),
                None => self.todo("the length of nothing"),
            },
            Ref::ElemProp => {
                let Some(el) = e.ref_elem else { return self.todo("a read of no element") };
                let re = self.el(el);
                let Some(spec) = e.ref_spec else {
                    if self.inst_alias(re, &e.text) {
                        return self.alias_read_of(re, &e.text);
                    }
                    // an instance's declared property is read through its getter
                    let get = snake(&e.text);
                    return match e.ty.kind {
                        TypeKind::String => self.inst_read(re, &format!("k.{get}().to_string()")),
                        // (a handle or an element, `Option<ItemId>`, is a copy too: ButtonGroup's
                        // checkedButton, StackView's currentItem)
                        TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::Color | TypeKind::Enum | TypeKind::Handle | TypeKind::Element => self.inst_read(re, &format!("k.{get}()")),
                        // (the getter lends these; a read is a value of its own)
                        TypeKind::List | TypeKind::Map | TypeKind::Struct => self.inst_read(re, &format!("k.{get}().clone()")),
                        _ => self.todo(&format!("a read of an instance's property of this type ({}.{}: {:?})", re.id, e.text, e.ty.kind)),
                    };
                };
                // an Image keeps its source behind a setter; reading it back is a getter too
                if spec.sink == Sink::ImageSrc {
                    return format!("cx.tree.image({}).map(|dil_i| dil_i.source().to_string()).unwrap_or_default()", self.item(re));
                }
                if let Some(v) = self.text_input_get(re, spec).or_else(|| self.view_read(re, spec)).or_else(|| self.painted_read(re, spec)) {
                    return v;
                }
                // an enum reads as its word, "ElideRight"
                if let Some(v) = self.sink_read(re, spec) {
                    return v;
                }
                if spec.sink != Sink::Field {
                    return self.todo(&format!("a read of `{}` ({:?})", e.text, spec.sink));
                }
                // An Accessible.* of an element that wrote none reads as nothing, and the read
                // does not make one: having one is what makes the element a node of the
                // accessibility tree (dilc, review 2026-11-14c).
                if let Some(f) = spec.field.strip_prefix("accessible->") {
                    let it = self.item(re);
                    return match spec.ty {
                        TypeKind::String => format!("cx.tree.accessible({it}).map_or_else(String::new, |dil_a| dil_a.{f}.clone())"),
                        _ => format!("cx.tree.accessible({it}).is_some_and(|dil_a| dil_a.{f})"),
                    };
                }
                // the runtime field itself: a length is dp again, an f32 is the .dil's real
                let v = self.side_read(re, spec).unwrap_or_else(|| self.place(re, spec.field));
                match (spec.length, spec.ty) {
                    (true, _) => format!("(({v} / c.scale) as f64)"),
                    (false, TypeKind::Real) => format!("({v} as f64)"),
                    (false, TypeKind::String) => format!("{v}.clone()"),
                    (false, TypeKind::Int | TypeKind::Bool | TypeKind::Color) => v,
                    // the runtime keeps a list of floats; the .dil's is of reals
                    (false, TypeKind::List) if spec.elem == TypeKind::Real => format!("{v}.iter().map(|&dil_x| f64::from(dil_x)).collect::<Vec<f64>>()"),
                    _ => self.todo(&format!("a read of `{}` (its type)", e.text)),
                }
            }
            // A TestCase reading inside an instance it holds (`c.inc.text`, DIL's dil_root_()
            // reads): each instance on the way through its `<id>_handle()`, a plain element
            // by its `<id>()` in the component it is in; the last's declared property by its
            // getter, or its node's enabled, visible or opacity.
            Ref::Inner => {
                let Some(el) = e.ref_elem else { return self.todo("an inner read of no element") };
                let last = e.inner_path.len().saturating_sub(1);
                let mut get = if e.inner_decl {
                    let g = snake(&e.text);
                    match e.ty.kind {
                        TypeKind::String => format!("k.{g}().to_string()"),
                        TypeKind::List | TypeKind::Map | TypeKind::Struct => format!("k.{g}().clone()"),
                        _ => format!("k.{g}()"),
                    }
                } else {
                    let id = snake(&e.inner_path[last].0);
                    match e.text.as_str() {
                        "opacity" => format!("cx.tree.get(k.{id}()).map_or(0.0, |n| f64::from(n.opacity))"),
                        f => format!("cx.tree.get(k.{id}()).is_some_and(|n| n.{f})"),
                    }
                };
                for (i, (id, inst)) in e.inner_path.iter().enumerate().rev() {
                    // the last is read in its holder, unless its own declared property
                    if *inst && (i < last || e.inner_decl) {
                        get = format!("k.{}_handle().read(cx).map(|k| {get}).unwrap_or_default()", snake(id).trim_start_matches("r#"));
                    }
                }
                self.inst_read(self.el(el), &get)
            }
            // a component root's `parent`: whether anything holds it, and how big that is
            // (for a root in the overlay, the element it is written in)
            Ref::ParentGeom => {
                let Some(el) = e.ref_elem else { return self.todo("a geometry read of nothing") };
                let it = self.item(self.el(el));
                match e.ref_what {
                    b'p' => format!("cx.tree.has_parent({it})"),
                    b'w' => format!("((cx.tree.parent_frame({it}).w / c.scale) as f64)"),
                    _ => format!("((cx.tree.parent_frame({it}).h / c.scale) as f64)"),
                }
            }
            Ref::Geom => {
                // x and y are relative to the parent; the root's parent is the host
                let Some(el) = e.ref_elem else { return self.todo("a geometry read of nothing") };
                let re = self.el(el);
                // an instance's content item, as DIL's dil_content_item_()
                let content_of = |inst: &Element| {
                    let into = self.item(inst);
                    let h = into.strip_suffix("_root").unwrap_or(&into).to_string();
                    format!("rdil_ui::generated::dil_ask({h}, cx, |k| k.dil_content_item())")
                };
                // Relative to what it is placed in: an instance's content item for its
                // content children, the instance for its content item (DIL's).
                let v = if e.ref_content { format!("cx.tree.frame({})", content_of(re)) } else { format!("cx.tree.frame({})", self.item(re)) };
                let pf = |axis: &str| match re.parent {
                    _ if e.ref_content => format!("cx.tree.frame({}).{axis}", self.item(re)),
                    // one a ParentChange moves is relative to what holds it now
                    Some(_) if !re.alt_parents.is_empty() => format!("{}.{axis}", self.parent_frame(re)),
                    Some(p) if crate::sema::tail::is_content_child(self.f, re) => format!("cx.tree.frame({}).{axis}", content_of(self.el(p))),
                    Some(p) => format!("cx.tree.frame({}).{axis}", self.item(self.el(p))),
                    None => format!("c.bounds.{axis}"),
                };
                match e.ref_what {
                    b'w' => format!("(({v}.w / c.scale) as f64)"),
                    b'h' => format!("(({v}.h / c.scale) as f64)"),
                    b'x' => format!("((({v}.x - {}) / c.scale) as f64)", pf("x")),
                    _ => format!("((({v}.y - {}) / c.scale) as f64)", pf("y")),
                }
            }
            Ref::BoundSize => {
                let Some(el) = e.ref_elem else { return self.todo("a size read of nothing") };
                let re = self.el(el);
                // A popup given a size: the size it was placed at once it has been (fitted
                // to the room it opened in), the one given until then.
                if re.overlay && matches!(e.ref_what, b'w' | b'h') {
                    let (it, ax) = (self.item(re), if e.ref_what == b'w' { "w" } else { "h" });
                    return format!("(({{ let dil_f = cx.tree.frame({it}).{ax}; if dil_f > 0.0 {{ dil_f }} else {{ cx.tree.n({it}).{ax}_off }} }} / c.scale) as f64)");
                }
                let f = match e.ref_what {
                    b'w' => "w_off",
                    b'h' => "h_off",
                    b'x' => "x",
                    _ => "y",
                };
                format!("((cx.tree.n({}).{f} / c.scale) as f64)", self.item(re))
            }
            Ref::Implicit => {
                let Some(el) = e.ref_elem else { return self.todo("an implicit size of nothing") };
                let re = self.el(el);
                let (it, v) = (self.item(re), self.var(re));
                let axis = if e.ref_what == b'w' { "w" } else { "h" };
                // Measured across a class boundary: what this read saw is kept, for the
                // look after those classes have flushed (measure checks).
                let watched = self.cur_watch.borrow().contains(&el);
                let row = if re.owning_repeat.is_some() { self.scope_path(re) } else { "self.".to_string() };
                if e.ref_own_size {
                    let read = format!("cx.tree.own_size({it}, c, {})", e.ref_what != b'w');
                    if watched {
                        return format!("(({{ let dil_m = {read}; {row}own_{v}.{axis} = dil_m; dil_m }} / c.scale) as f64)");
                    }
                    return format!("(({read} / c.scale) as f64)");
                }
                if watched {
                    return format!("(({{ let dil_m = cx.tree.implicit_size({it}, c); {row}meas_{v} = dil_m; dil_m }}.{axis} / c.scale) as f64)");
                }
                format!("((cx.tree.implicit_size({it}, c).{axis} / c.scale) as f64)")
            }
            Ref::Scroll => {
                let Some(el) = e.ref_elem else { return self.todo("a scroll position of nothing") };
                let get = match e.ref_what {
                    b'o' => "offset()",
                    b'x' => "content_x()",
                    b'y' => "content_y()",
                    b'w' => "content_size().w",
                    _ => "content_size().h",
                };
                format!("((cx.tree.flk({}).{get} / c.scale) as f64)", self.item(self.el(el)))
            }
            Ref::Enabled | Ref::Shown => {
                let Some(el) = e.ref_elem else { return self.todo("a read of no element") };
                format!("cx.tree.effective_{}({})", if e.r#ref == Ref::Enabled { "enabled" } else { "visible" }, self.item(self.el(el)))
            }
            Ref::ReqResult => self.request_result_read(e),
            Ref::QryResult => self.query_result_read(e),
            Ref::Poll => {
                let (Some(el), Some(spec)) = (e.ref_elem, e.ref_spec) else { return self.todo("a polled read of nothing") };
                match self.poll_place(self.el(el), spec) {
                    Some(v) if spec.enum_type.is_some() => format!("{}::from_value({v})", spec.enum_type.unwrap_or_default()),
                    Some(v) if spec.length => format!("(({v} / c.scale) as f64)"),
                    Some(v) if spec.ty == TypeKind::Real => format!("({v} as f64)"),
                    Some(v) if spec.ty == TypeKind::String => format!("{v}.clone()"),
                    Some(v) => v,
                    None => self.todo(&format!("a polled read of `{}`", spec.name)),
                }
            }
            // a Keys handler's `accepted` is the event's own: what it says is read when the
            // handler returns
            Ref::Param if self.cur_keys.get() && e.text == "accepted" => "ev.accepted".to_string(),
            Ref::Param => {
                let n = format!("p_{}", snake(&e.text).trim_start_matches("r#"));
                if Self::heavy(&e.ty) { format!("{n}.clone()") } else { n }
            }
            Ref::EnumValue => format!("{}::{}", e.ty.name, Self::enum_item(&e.text)),
            // what a handler last assigned: only the machine's own `state` reads it
            Ref::StateSet => match self.cur_info().and_then(|i| usize::try_from(e.prop_index).ok().and_then(|m| i.machines.get(m))) {
                Some(m) => format!("self.{}_set", m.prefix),
                None => self.todo("a read of no machine's state"),
            },
            Ref::Local => {
                let n = Self::local_name(e.local, &e.text);
                if Self::heavy(&e.ty) { format!("{n}.clone()") } else { n }
            }
            // an element's own property: the copy's, or the component's
            Ref::BlockProp => match e.ref_elem.map(|el| self.el(el)) {
                Some(on) => format!("{}{}{}", self.scope_path(on), self.prop_field(&e.text), if Self::heavy(&e.ty) { ".clone()" } else { "" }),
                None => self.todo("an element's property of no element"),
            },
            // a copy's row, read through what the block follows
            Ref::ModelRow => match e.ref_elem.map(|b| self.el(b)).filter(|b| Self::block_follows(b)) {
                Some(b) => self.block_row(b, &format!("{}i", self.copy_path(b))),
                None => self.todo(&format!("a read of `{}` (ModelRow)", e.text)),
            },
            // a ListModel written here, as the model it is
            Ref::ModelElem => match e.ref_elem.map(|m| self.el(m)) {
                Some(m) => format!("Some({}{})", self.scope_path(m), self.var(m)),
                None => self.todo("a ListModel with no element"),
            },
            Ref::ModelCount => match (e.ref_what, e.a.first()) {
                // a Repeater's count: how many copies there are
                (b'r', _) => match e.ref_elem.map(|b| self.el(b)) {
                    Some(b) => format!("({}.len() as i32)", self.vec_path(b)),
                    None => self.todo("the count of no block"),
                },
                (b'g', _) => self.dm_count(e),
                (_, Some(m)) => format!("cx.model_count({})", self.ex(m, _k.plain())),
                _ => self.todo("the count of no model"),
            },
            // ListView.isCurrentItem: the copy's row is the view's current one
            Ref::ViewCurrent => match e.ref_elem.map(|b| self.el(b)).and_then(|b| b.parent.map(|v| (b, self.el(v)))) {
                Some((b, v)) => format!("({}i{} == cx.tree.{}({}).expect(\"a view\").current_index())", self.copy_path(b), self.view_from(b), if v.kind == "PathView" { "path_view" } else { "list_view" }, self.item(v)),
                None => self.todo("isCurrentItem of no view"),
            },
            Ref::ViewDelay => match e.ref_elem.map(|b| self.el(b)) {
                Some(b) => self.view_delay_read(b),
                None => self.todo("delayRemove of no view"),
            },
            Ref::DelegateGroup => self.dm_read(e),
            Ref::TableCell => match e.ref_elem.map(|b| self.el(b)) {
                Some(b) => self.table_cell(b, e.ref_what),
                None => self.todo("a cell of no table"),
            },
            Ref::ViewSection => match e.ref_elem.map(|b| self.el(b)) {
                Some(b) => self.view_section_read(b, e.ref_what),
                None => self.todo("a section of no view"),
            },
            Ref::PathPlace => match e.ref_elem.map(|b| self.el(b)) {
                Some(b) => self.view_path_read(b, e.ref_what, e.group_bit),
                None => self.todo("a place on no path"),
            },
            // the block's variable: the copy's place
            Ref::RepeatVar => match e.ref_elem.map(|b| self.el(b)) {
                Some(b) => format!("{}i", self.copy_path(b)),
                None => self.todo("a block variable of no block"),
            },
            // a builtin read as a property: `Math.PI`, `name.length`, `tone.r`; what it is read
            // of is the one argument
            Ref::Builtin => {
                use crate::ast::Builtin as B;
                let of = || e.a.first().map_or("String::new()".to_string(), |o| self.ex(o, _k.plain()));
                match e.builtin {
                    B::PI => "3.141592653589793_f64".to_string(),
                    B::Infinity => "f64::INFINITY".to_string(),
                    B::NaN => "f64::NAN".to_string(),
                    B::ColorR => format!("(builtins::color_channel({}, 0) as f64)", of()),
                    B::ColorG => format!("(builtins::color_channel({}, 1) as f64)", of()),
                    B::ColorB => format!("(builtins::color_channel({}, 2) as f64)", of()),
                    B::ColorA => format!("(builtins::color_channel({}, 3) as f64)", of()),
                    // s.isEmpty, and s.characterCount in grapheme clusters
                    B::IsEmpty => format!("({}).is_empty()", of()),
                    B::CharacterCount => format!("builtins::str_character_count(&({}))", of()),
                    // s.length, in code points
                    B::Length => format!("builtins::str_length(&({}))", of()),
                    // Dil.locale(name).decimalPoint and its kin
                    B::LocaleNameOf => format!("rdil_ui::generated::i18n::dil_locale_name(&({}))", of()),
                    B::LocaleDecimalPoint | B::LocaleGroupSeparator | B::LocalePercent | B::LocaleZeroDigit | B::LocaleExponential | B::LocaleAmText | B::LocalePmText => {
                        format!("rdil_ui::generated::i18n::locale_text(&({}), rdil_ui::generated::i18n::LocaleField::{})", of(), format!("{:?}", e.builtin).trim_start_matches("Locale"))
                    }
                    B::LocaleFirstDayOfWeek | B::LocaleTextDirection => {
                        format!("rdil_ui::generated::i18n::locale_int(&({}), rdil_ui::generated::i18n::LocaleField::{})", of(), format!("{:?}", e.builtin).trim_start_matches("Locale"))
                    }
                    _ => self.todo(&format!("a read of `{}` ({:?}) at {}:{}", e.text, e.r#ref, e.loc.line, e.loc.col)),
                }
            }
            // Screen.width, Application.state, Clipboard.text: one read out of rdil-ui's
            // screen.rs. Every length there is already in dp.
            Ref::Platform => {
                // A fact of the screen the reading item's window is on: that item, the
                // component's root, or -- a global's -- none.
                let item = match e.ref_elem.map(|el| self.el(el)) {
                    Some(el) => format!("Some({})", self.drawn_item(el)),
                    None => "None".to_string(),
                };
                self.platform_rs(e.prop_index, &item).0
            }
            Ref::Global => match e.global.map(|g| &self.f.globals[g.idx()]) {
                Some(g) if e.prop_index >= 0 => format!("{}::{}(cx)", g.name, self.prop_field(&g.props[e.prop_index as usize].name)),
                _ => self.todo("a read of a global itself"),
            },
            _ => self.todo(&format!("a read of `{}` ({:?}) at {}:{}", e.text, e.r#ref, e.loc.line, e.loc.col)),
        }
    }

    // ---- the components held here ----

    /// Runs `body` -- Rust that names the instance `k` and the context `cx` -- on the
    /// component `e` holds, and gives `Some` of what it answers; `None` when the instance
    /// is running further up the stack and is not the one handed along.
    fn inst_do(&self, e: &Element, body: &str) -> String {
        let (v, sp) = (self.var(e), self.scope_path(e));
        let leased = format!("{{ let dil_h = {sp}{v}; dil_h.try_update(cx, |k, cx| {body}) }}");
        leased
    }

    /// Reads the component `e` holds: `get` names it `k`.
    fn inst_read(&self, e: &Element, get: &str) -> String {
        let (v, sp) = (self.var(e), self.scope_path(e));
        let stored = format!("{sp}{v}.read(cx).map(|k| {get}).unwrap_or_default()");
        stored
    }

    /// What a component held here is given as its holder: this component, with its own.
    fn up_for_inst(&self) -> String {
        format!("&mut {}With {{ this: self, up }}", self.cur_name.borrow())
    }

    /// The arguments of a call, each worked out before the call is made: `(the lets, the names)`.
    fn call_args(&self, e: &Expr, params: &[crate::ast::Param]) -> (String, String) {
        let (mut lets, mut names) = (String::new(), String::new());
        for (i, p) in params.iter().enumerate() {
            // a MouseEvent goes in by reference: a local, or the caller's own (sema saw to it)
            if let Some(a) = e.a.get(i).filter(|_| p.by_ref) {
                let _ = write!(names, ", &mut {}{}", if a.r#ref == Ref::Param { "*" } else { "" }, self.place_or_value(a, Ek::default()));
                continue;
            }
            let v = match (e.a.get(i), p.def.as_deref()) {
                (Some(a), _) => self.as_type(a, &p.ty, Ek::default()),
                (None, Some(d)) => self.as_type(d, &p.ty, Ek::default()),
                (None, None) => self.todo("a call with an argument left out"),
            };
            let _ = write!(lets, "let dil_a{i} = {v}; ");
            let _ = write!(names, ", dil_a{i}");
        }
        (lets, names)
    }

    /// JavaScript's Math, as dilc's builtin() writes it: an argument whose value is the
    /// call's keeps the conversion of what it is in (Math.max(10px, w) in a length).
    fn math(&self, e: &Expr, k: Ek) -> Option<String> {
        use crate::ast::Builtin as B;
        if e.callee != crate::ast::Callee::Builtin {
            return None;
        }
        let arg = |i: usize| e.a.get(i).map_or("0".to_string(), |a| self.ex(a, k.plain()));
        let larg = |i: usize| e.a.get(i).map_or("0".to_string(), |a| self.ex(a, k));
        let real = |i: usize| format!("(({}) as f64)", arg(i));
        let as_int = e.ty.kind == TypeKind::Int;
        let cast = |s: String| if as_int { format!("(({s}) as i32)") } else { format!("(({s}) as f64)") };
        let one = |f: &str| Some(format!("{}.{f}()", real(0)));
        Some(match e.builtin {
            B::Min | B::Max => {
                // Math.min(a, b, c) is min(min(a, b), c)
                let f = match (e.builtin == B::Min, as_int) {
                    (true, true) => "min_i",
                    (true, false) => "min_f",
                    (false, true) => "max_i",
                    (false, false) => "max_f",
                };
                let mut s = cast(larg(0));
                for i in 1..e.a.len() {
                    s = format!("{f}({s}, {})", cast(larg(i)));
                }
                s
            }
            B::Abs => format!("{}({})", if as_int { "abs_i" } else { "abs_f" }, cast(larg(0))),
            // the conversions to int: an int already is one
            B::Floor | B::Ceil | B::Round | B::Trunc => {
                if e.a.first().is_some_and(|a| a.ty.kind == TypeKind::Int) {
                    return Some(format!("({})", larg(0)));
                }
                let f = match e.builtin {
                    B::Floor => "floor_i",
                    B::Ceil => "ceil_i",
                    B::Round => "round_i",
                    _ => "trunc_i",
                };
                format!("{f}(({}) as f64)", larg(0))
            }
            B::Sqrt => return one("sqrt"),
            B::Sin => return one("sin"),
            B::Cos => return one("cos"),
            B::Tan => return one("tan"),
            B::Asin => return one("asin"),
            B::Acos => return one("acos"),
            B::Atan => return one("atan"),
            B::Log => return one("ln"),
            B::Log2 => return one("log2"),
            B::Log10 => return one("log10"),
            B::Exp => return one("exp"),
            B::Cbrt => format!("cbrt_of({})", real(0)),
            B::Pow => format!("{}.powf({})", real(0), real(1)),
            B::Atan2 => format!("{}.atan2({})", real(0), real(1)),
            B::PI => "3.141592653589793_f64".to_string(),
            B::Sign if as_int => format!("sign_i({})", larg(0)),
            B::Sign => format!("sign_f({})", real(0)),
            B::Hypot => {
                let mut s = "(0.0_f64".to_string();
                for i in 0..e.a.len() {
                    let _ = write!(s, " + {0} * {0}", real(i));
                }
                s + ").sqrt()"
            }
            B::Random => "builtins::random01()".to_string(),
            _ => return self.library(e, k),
        })
    }

    /// A value as text, as interpolation writes it (dilc's as_string).
    fn as_string(&self, v: &Expr, k: Ek) -> String {
        if v.ty.kind == TypeKind::String {
            return self.ex(v, k);
        }
        format!("{{ let mut dil_s = String::new(); append(&mut dil_s, &({})); dil_s }}", self.ex(v, k))
    }

    /// The builtin library: strings, numbers written out, colours (rdil-ui's builtins.rs,
    /// DIL's dil_builtins.h). The calls dilc's builtin() writes, by the same rules.
    fn library(&self, e: &Expr, k: Ek) -> Option<String> {
        use crate::ast::Builtin as B;
        let plain = k.plain();
        let arg = |i: usize| e.a.get(i).map_or("0".to_string(), |a| self.ex(a, plain));
        let int = |i: usize| format!("(({}) as i32)", arg(i));
        let num = |i: usize| format!("(({}) as f32)", arg(i));
        let st = |i: usize| format!("&({})", arg(i));
        let obj = || e.object.as_deref().map_or("String::new()".to_string(), |o| self.ex(o, plain));
        let so = || format!("&({})", obj());
        let is_struct = |i: usize| e.a.get(i).is_some_and(|a| a.ty.kind == TypeKind::Struct);
        let or1 = |i: usize| if e.a.len() > i { num(i) } else { "1.0f32".to_string() };
        Some(match e.builtin {
            B::Length => format!("builtins::str_length({})", so()),
            B::ToUpperCase => format!("builtins::str_upper({})", so()),
            B::ToLowerCase => format!("builtins::str_lower({})", so()),
            B::Trim => format!("builtins::str_trim({})", so()),
            B::TrimStart => format!("builtins::str_trim_start({})", so()),
            B::TrimEnd => format!("builtins::str_trim_end({})", so()),
            B::StartsWith => format!("builtins::str_starts_with({}, {})", so(), st(0)),
            B::EndsWith => format!("builtins::str_ends_with({}, {})", so(), st(0)),
            B::Includes => format!("builtins::str_includes({}, {})", so(), st(0)),
            B::Slice => match e.a.len() {
                0 => format!("builtins::str_slice({}, 0)", so()),
                1 => format!("builtins::str_slice({}, {})", so(), int(0)),
                _ => format!("builtins::str_slice_to({}, {}, {})", so(), int(0), int(1)),
            },
            // a number keeps its type, so a %L1 can write it the language's way
            B::Arg => match e.a.first().map(|a| a.ty.kind) {
                Some(TypeKind::Int) => format!("builtins::str_arg_int({}, {})", so(), int(0)),
                Some(TypeKind::Real) => format!("builtins::str_arg_num({}, ({}) as f64)", so(), arg(0)),
                Some(_) => format!("builtins::str_arg({}, &({}))", so(), self.as_string(&e.a[0], plain)),
                None => format!("builtins::str_arg({}, \"\")", so()),
            },
            B::Substring if e.a.len() > 1 => format!("builtins::str_substring_to({}, {}, {})", so(), int(0), int(1)),
            B::Substring => format!("builtins::str_substring({}, {})", so(), int(0)),
            B::CharAt => format!("builtins::str_char_at({}, {})", so(), int(0)),
            B::At => format!("builtins::str_at({}, {})", so(), int(0)),
            B::CodePointAt => format!("builtins::str_code_point_at({}, {})", so(), int(0)),
            B::IndexOf => format!("builtins::str_index_of({}, {}, {})", so(), st(0), if e.a.len() > 1 { int(1) } else { "0".to_string() }),
            B::LastIndexOf => format!("builtins::str_last_index_of({}, {}, {})", so(), st(0), if e.a.len() > 1 { int(1) } else { "0x7FFF_FFFF".to_string() }),
            B::Repeat => format!("builtins::str_repeat({}, {})", so(), int(0)),
            B::PadStart | B::PadEnd => format!(
                "builtins::str_pad_{}({}, {}, {})",
                if e.builtin == B::PadStart { "start" } else { "end" },
                so(),
                int(0),
                if e.a.len() > 1 { st(1) } else { "\" \"".to_string() }
            ),
            B::ToFloat => format!("builtins::str_to_float({}, builtins::decimal_separator())", so()),
            B::IsFloat => format!("builtins::str_is_float({}, builtins::decimal_separator())", so()),
            B::ToInt => format!("builtins::str_to_int({})", so()),
            B::IsInt => format!("builtins::str_is_int({})", so()),
            B::ParseInt => format!("builtins::js_parse_int({}, {})", so(), if e.a.is_empty() { "0".to_string() } else { int(0) }),
            B::ParseFloat => format!("builtins::js_parse_float({})", so()),
            B::EqualsIgnoreCase => format!("builtins::str_equals_ignore_case({}, {})", so(), st(0)),
            B::CompareIgnoreCase => format!("builtins::str_compare_ignore_case({}, {})", so(), st(0)),
            // (a regexp instead of a string is the REGEX runtime's: not here yet)
            B::Split if !is_struct(0) => format!("builtins::str_split({}, {}, {})", so(), st(0), if e.a.len() > 1 { int(1) } else { "-1".to_string() }),
            B::Replace if !is_struct(0) => format!("builtins::str_replace({}, {}, {})", so(), st(0), st(1)),
            B::ReplaceAll if !is_struct(0) => format!("builtins::str_replace_all({}, {}, {})", so(), st(0), st(1)),
            // xs.join(sep): a list of strings is joined as it is
            B::Join if e.object.as_deref().and_then(|o| o.ty.elem.as_deref()).is_some_and(|el| el.kind == TypeKind::String) => {
                format!("builtins::str_join({}, {})", so(), if e.a.is_empty() { "\",\"".to_string() } else { st(0) })
            }
            // xs.concat(ys): a new list, the two one after the other
            B::ListConcat => format!("{{ let mut dil_r = {}; dil_r.extend({}); dil_r }}", obj(), arg(0)),
            // the key is worked out once, as JavaScript does, not per element
            B::ListIndexOf => format!("{{ let dil_k = {}; ({}).iter().position(|dil_x| *dil_x == dil_k).map_or(-1, |dil_i| dil_i as i32) }}", arg(0), obj()),
            B::ListIncludes => format!("{{ let dil_k = {}; ({}).iter().any(|dil_x| *dil_x == dil_k) }}", arg(0), obj()),
            B::MapContains => format!("({}).contains_key(&({}))", obj(), arg(0)),
            B::MapKeys => format!("({}).into_keys().collect::<Vec<_>>()", obj()),
            // anything else is written out first, as interpolation writes it
            B::Join => format!(
                "{{ let dil_sep = {}; let mut dil_s = String::new(); for (dil_i, dil_v) in ({}).iter().enumerate() {{ if dil_i > 0 {{ dil_s.push_str(&dil_sep); }} append(&mut dil_s, dil_v); }} dil_s }}",
                if e.a.is_empty() { "\",\".to_string()".to_string() } else { arg(0) },
                obj()
            ),
            B::FromCodePoint => format!("builtins::str_from_code_points(&[{}])", (0..e.a.len()).map(int).collect::<Vec<_>>().join(", ")),
            B::EncodeUriComponent => format!("builtins::url_encode({})", st(0)),
            B::DecodeUriComponent => format!("builtins::url_decode({})", st(0)),
            B::Btoa => format!("builtins::base64_encode({})", st(0)),
            B::Atob => format!("builtins::base64_decode({})", st(0)),
            B::NumberToString if !e.a.is_empty() => format!("builtins::int_to_string(({}) as i32, {})", obj(), int(0)),
            B::NumberToString => match e.object.as_deref() {
                Some(o) => self.as_string(o, plain),
                None => "String::new()".to_string(),
            },
            B::ToFixed => format!(
                "builtins::to_fixed({}, {})",
                if e.object.is_some() { format!("({}) as f64", obj()) } else { "0.0".to_string() },
                if e.a.is_empty() { "0".to_string() } else { int(0) }
            ),
            // The form, with a locale: format_number_as(value, locale, format, precision)
            B::ToLocaleString if !e.a.is_empty() => format!(
                "builtins::format_number_as(({}) as f64, {}, {}, {})",
                if e.object.is_some() { obj() } else { "0.0".to_string() },
                st(0),
                if e.a.len() > 1 { st(1) } else { "\"f\"".to_string() },
                if e.a.len() > 2 { int(2) } else { "2".to_string() }
            ),
            B::ToLocaleString => format!(
                "builtins::format_number(({}) as f64, {})",
                if e.object.is_some() { obj() } else { "0.0".to_string() },
                if e.object.as_deref().is_some_and(|o| o.ty.kind == TypeKind::Int) { 0 } else { 2 }
            ),
            // Dil.rgba(r, g, b) is opaque
            B::Rgba => format!("builtins::rgba({}, {}, {}, {})", num(0), num(1), num(2), or1(3)),
            B::Hsla => format!("builtins::hsla({}, {}, {}, {})", num(0), num(1), num(2), or1(3)),
            B::Hsva => format!("builtins::hsva({}, {}, {}, {})", num(0), num(1), num(2), or1(3)),
            B::Oklch => format!("builtins::oklch({}, {}, {}, {})", num(0), num(1), num(2), or1(3)),
            B::OklchL => format!("builtins::oklch_l({})", arg(0)),
            B::OklchC => format!("builtins::oklch_c({})", arg(0)),
            B::OklchH => format!("builtins::oklch_h({})", arg(0)),
            B::Luminance => format!("builtins::luminance({})", arg(0)),
            B::Contrasting => format!("builtins::contrasting({}, {})", arg(0), num(1)),
            B::ColorEqual => format!("(({}) == ({}))", arg(0), arg(1)),
            B::Darker => format!("builtins::darker({}, {})", arg(0), if e.a.len() > 1 { num(1) } else { "2.0f32".to_string() }),
            B::Lighter => format!("builtins::lighter({}, {})", arg(0), if e.a.len() > 1 { num(1) } else { "1.5f32".to_string() }),
            B::Tint => format!("builtins::tint({}, {})", arg(0), arg(1)),
            B::Alpha => format!("builtins::alpha({}, {})", arg(0), num(1)),
            // the material2 style's (dil_material.cpp)
            B::MaterialColor => format!("builtins::material_color(({}) as i32, ({}) as i32)", arg(0), arg(1)),
            B::MaterialShade => format!("builtins::material_shade({}, ({}) as i32, {})", arg(0), arg(1), arg(2)),
            B::MaterialShadowOffset => format!("(builtins::material_shadow(0, ({}) as i32, ({}) as i32) as f64)", num(0), num(1)),
            B::MaterialShadowBlur => format!("(builtins::material_shadow(1, ({}) as i32, ({}) as i32) as f64)", num(0), num(1)),
            B::MaterialShadowSpread => format!("(builtins::material_shadow(2, ({}) as i32, ({}) as i32) as f64)", num(0), num(1)),
            _ => return None,
        })
    }

    /// A call (dilc's call()).
    fn call(&self, e: &Expr) -> String {
        use crate::ast::Callee;
        let void = e.ty.kind == TypeKind::Void || e.ty.kind == TypeKind::Unknown;
        match e.callee {
            Callee::Function => {
                let Some(fr) = e.func else { return self.todo("a call of no function") };
                let fd = crate::sema::members::func_decl(self.f, fr);
                if !matches!(fr.owner, crate::ast::Owner::Comp(_)) || fr.list != 0 {
                    return self.todo("a function declared on an element");
                }
                if fd.writes && !self.cur_up.get() {
                    return self.todo("a function that writes, called from a binding");
                }
                let (lets, names) = self.call_args(e, &fd.params);
                format!("{{ {lets}self.fn_{}(cx, c{}{names}) }}", snake(&fd.name).trim_start_matches("r#"), self.own_up(fd))
            }
            Callee::Callback => {
                if !self.cur_up.get() {
                    return self.todo("a signal emitted from a binding");
                }
                let comp = self.f.components.iter().find(|c| c.name == *self.cur_name.borrow());
                let Some(cb) = comp.and_then(|c| c.callbacks.iter().find(|cb| cb.name == e.text)) else { return self.todo("a signal of another scope") };
                let (lets, names) = self.call_args(e, &cb.params);
                format!("{{ {lets}self.emit_{}(cx, c, up{names}) }}", snake(&cb.name).trim_start_matches("r#"))
            }
            Callee::InstanceMethod => {
                let (Some(el), Some(fr)) = (e.ref_elem, e.func) else { return self.todo("a call on no instance") };
                let fd = crate::sema::members::func_decl(self.f, fr);
                if fd.writes && !self.cur_up.get() {
                    return self.todo("a function that writes, called from a binding");
                }
                let (lets, names) = self.call_args(e, &fd.params);
                // whether it takes `up`, as its own file decided it
                let callee_creates = match fr.owner {
                    crate::ast::Owner::Comp(cid) => self.creates_in_file_of(cid),
                    _ => self.creates(),
                };
                let up = match (fd.writes || fd.replaceable || callee_creates, self.cur_up.get()) {
                    (false, _) => String::new(),
                    (true, true) => format!(", {}", self.up_for_inst()),
                    (true, false) => ", &mut NoUp".to_string(),
                };
                let body = format!("k.fn_{}(cx, c{up}{names})", snake(&fd.name).trim_start_matches("r#"));
                let done = self.inst_do(self.el(el), &body);
                if void { format!("{{ {lets}let _ = {done}; }}") } else { format!("{{ {lets}{done}.unwrap_or_default() }}") }
            }
            Callee::ElementMethod => {
                let Some(el) = e.ref_elem.map(|el| self.el(el)) else { return self.todo("a method of no element") };
                match e.ref_what {
                    _ if Self::is_anim_elem(el) && matches!(e.text.as_str(), "start" | "stop" | "restart" | "pause" | "resume" | "complete") => {
                        // one started here begins with what its bindings say now
                        let fresh = if matches!(e.text.as_str(), "start" | "restart") { e.ref_elem.map_or(String::new(), |id| self.anim_refresh(id)) } else { String::new() };
                        format!("{{ {fresh}cx.tree.anim_{}({}) }}", e.text, self.item(el))
                    }
                    b'F' => format!("cx.tree.force_active_focus({})", self.item(el)),
                    // mapToGlobal / mapFromGlobal: dp from the window's corner, through the
                    // item's and its holders' scale and rotation (DIL's Item::map_to_global)
                    b'>' | b'<' if e.a.len() == 2 => {
                        let f = if e.ref_what == b'>' { "map_to_global" } else { "map_from_global" };
                        format!("{{ let (dil_x, dil_y) = (({}) as f32, ({}) as f32); let dil_p = cx.tree.{f}({}, c, dil_x, dil_y); rdil_ui::value_types::Point {{ x: dil_p.x, y: dil_p.y }} }}", self.ex(&e.a[0], Ek::default()), self.ex(&e.a[1], Ek::default()), self.item(el))
                    }
                    b'S' => self.sf_map(e, el),
                    b'G' => self.dm_method(e, el),
                    b'M' if el.kind == "DelegateModel" => self.dm_index(e, el),
                    _ if el.kind == "Timer" && el.instance_of.is_none() => self.timer_call(e, el),
                    _ if Self::is_request(el) => self.request_call(e, el),
                    b'V' => self.view_method(e, el),
                    b'T' if table_views::is_table(&el.kind) => self.table_method(e, el),
                    b'X' if matches!(el.kind.as_str(), "TextInput" | "TextEdit") => self.text_input_call(e, el),
                    b'X' if el.kind == "Text" && e.text == "linkAt" => self.text_link_at(e, el),
                    b'D' if matches!(e.text.as_str(), "drop" | "cancel") => format!("cx.tree.drag_{}({})", e.text, self.item(el)),
                    _ if Self::is_painted(el) => self.painted_call(e, el),
                    b'N' if Self::is_object(el) => {
                        // (an rdil native object's functions take the frame's Cx first, as its
                        // setters do; the arguments are worked out before it is lent)
                        let lets: String = e.a.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {}; ", self.ex(a, Ek::default()))).collect();
                        let pass: String = (0..e.a.len()).map(|i| format!(", dil_a{i}")).collect();
                        format!("{{ {lets}{}{}.{}(cx{pass}) }}", self.object_scope(el), Self::object_var(el), e.text)
                    }
                    _ if el.kind == "Canvas" && el.instance_of.is_none() => self.canvas_method(e, el),
                    b'P' if el.kind == "DocumentPage" => {
                        let page = format!("cx.tree.cst::<{DOC_PAGE}>({})", self.item(el));
                        let arg = |i: usize| e.a.get(i).map_or("Default::default()".to_string(), |a| self.ex(a, Ek::default()));
                        match e.text.as_str() {
                            "anchorAt" => format!("{{ let dil_n: String = ({}).to_string(); {page}.anchor_at(&dil_n) }}", arg(0)),
                            m => {
                                let f = if m == "imageAt" { "image_at" } else { "link_at" };
                                format!("{{ let (dil_x, dil_y) = (({}) as f32, ({}) as f32); {page}.{f}(dil_x, dil_y) }}", arg(0), arg(1))
                            }
                        }
                    }
                    // the attached ToolTip.show(text[, ms]) / ToolTip.hide() of a handler:
                    // the shared tip about this element, through this component's dispatcher
                    // (a timeout left out is the element's ToolTip.timeout: below 0)
                    b'Q' | b'q' => {
                        let up = if self.cur_up.get() { "&mut *up" } else { "&mut NoUp" };
                        let d = format!("&mut |cx: &mut Cx, fr: Fire, args: &mut Args| {{ self.dil_fire_out(cx, c, fr, args, {up}); }}");
                        let it = self.item(el);
                        if e.ref_what == b'q' {
                            return format!("{{ let dil_it = {it}; rdil_ui::tip::tip_hide(cx, {d}, dil_it); }}");
                        }
                        let text = e.a.first().map_or("String::new()".to_string(), |a| self.ex(a, Ek::default()));
                        let ms = e.a.get(1).map_or("-1.0".to_string(), |a| format!("({}) as f32", self.ex(a, Ek::default())));
                        format!("{{ let dil_t: String = ({text}).to_string(); let dil_ms: f32 = {ms}; let dil_it = {it}; rdil_ui::tip::tip_show(cx, {d}, dil_it, &dil_t, dil_ms); }}")
                    }
                    // a Repeater's itemAt(i): its copy at i as a handle, or none
                    b'I' if !e.a.is_empty() => match el.children.iter().map(|&k| self.el(k)).find(|k| !k.pseudo && !k.is_handler && k.attached_as.is_empty()) {
                        Some(root) => self.copy_named(el, &format!(
                            "{{ let dil_i = ({}) as i32; usize::try_from(dil_i).ok().and_then(|dil_i| {}.get(dil_i)).map(|dil_r| dil_r.{}) }}",
                            self.as_type(&e.a[0], &Type { kind: TypeKind::Int, ..Type::default() }, Ek::default()),
                            self.vec_path(el),
                            self.view_root_field(root)
                        )),
                        None => self.todo("itemAt of a Repeater that makes nothing"),
                    },
                    w => self.todo(&format!("an element's method of this kind ({})", w as char)),
                }
            }
            Callee::GlobalSignal => self.global_emit(e),
            Callee::GlobalFunction => self.global_call(e),
            Callee::Create => self.handle_create(e),
            Callee::HandleMethod => self.handle_call(e),
            Callee::Connect => self.handle_connect(e),
            // through a pointer that may be none: nothing is called, and the type's zero answers
            Callee::NativeMethod => match e.object.as_deref() {
                Some(of) => {
                    // the arguments worked out first, then a native object's function is given
                    // the frame's Cx first, through a pointer as through its element (a native
                    // type's is not)
                    let lets: String = e.a.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {}; ", self.ex(a, Ek::default()))).collect();
                    let mut args: Vec<String> = (0..e.a.len()).map(|i| format!("dil_a{i}")).collect();
                    let object = of.ty.nt.and_then(|nt| crate::sema::element_tables::native_kind(&self.f.native_types[nt.idx()].name)).is_some_and(|k| k.decl.object);
                    if object {
                        args.insert(0, "cx".to_string());
                    }
                    format!("{{ {lets}({}).0.as_ref().map(|dil_o| dil_o.{}({})).unwrap_or_default() }}", self.ex(of, Ek::default()), e.text, args.join(", "))
                }
                None => self.todo("a function of no native object"),
            },
            Callee::Builtin => match self.canvas_builtin(e).or_else(|| self.value_builtin(e)).or_else(|| self.date_builtin(e)).or_else(|| self.regex_builtin(e)).or_else(|| self.testcase_call(e)).or_else(|| self.platform_call(e)).or_else(|| self.later_call(e)).or_else(|| self.tr_call(e)) {
                Some(s) => s,
                None => self.todo(&format!("the built-in {:?}", e.builtin)),
            },
            // m.get(i): the row, or a default one when there is none
            Callee::ModelMethod if e.text == "get" => match (e.object.as_deref(), e.a.first()) {
                (Some(m), Some(i)) => format!("{{ let dil_i = {}; let dil_m = {}; cx.model_row(dil_m, dil_i) }}", self.as_type(i, &Type { kind: TypeKind::Int, ..Type::default() }, Ek::default()), self.ex(m, Ek::default())),
                _ => self.todo("get() of no model"),
            },
            other => self.todo(&format!("a call of this kind ({other:?})")),
        }
    }

    /// What makes a TestCase a suite (dilc's testcase_registration): one instance for the
    /// whole suite, each test_* / init / cleanup run inside a frame of it.
    fn testcase_registration(&self, o: &mut String, c: &crate::ast::Component) {
        let name = &c.name;
        let low = snake(name);
        let low = low.trim_start_matches("r#");
        let slot = format!("DTEST_{}", low.to_uppercase());
        let find = |n: &str| c.funcs.iter().find(|f| f.name == n);
        let call = |fd: &crate::ast::FuncDecl| format!("t.fn_{}(cx, c{});", snake(&fd.name).trim_start_matches("r#"), if self.takes_up(fd) { ", &mut NoUp" } else { "" });
        // init / cleanup / initTestCase / cleanupTestCase are all optional
        let hook = |n: &str| match find(n) {
            Some(fd) => format!("    rdil_test::case::call_ctx(&{slot}, |t, cx, c| {{\n        {}\n    }});\n", call(fd)),
            None => String::new(),
        };
        let _ = writeln!(o, "\nimpl rdil_test::case::TestCase for {name} {{\n    fn tc(&mut self) -> &mut rdil_test::case::TestCaseState {{\n        &mut self.tc\n    }}\n}}");
        let _ = writeln!(o, "\nthread_local! {{\n    /// The suite's one instance.\n    static {slot}: std::cell::RefCell<Option<rdil_test::case::Running<{name}>>> = const {{ std::cell::RefCell::new(None) }};\n}}");
        // each SignalSpy attached to what it listens to (dilc's spy_attach)
        let mut attach = String::new();
        for sp in c.spies.iter().filter(|sp| sp.resolved) {
            let _ = write!(attach, "            r.comp.dil_spy_{0} = rdil_test::case::spy_attach(&mut r.comp, &mut r.cx, {1}, {2});\n", sp.id, rust_str(&sp.target.join("/")), rust_str(&sp.signal));
        }
        let attach = if attach.is_empty() { String::new() } else { format!("    {slot}.with(|s| {{\n        if let Some(r) = s.borrow_mut().as_mut() {{\n{attach}        }}\n    }});\n") };
        let _ = writeln!(o, "\nfn dtest_{low}_init_suite() {{\n    {slot}.with(|s| *s.borrow_mut() = Some(rdil_test::case::begin::<{name}>()));\n{attach}{}}}", hook("initTestCase"));
        let _ = writeln!(o, "\nfn dtest_{low}_cleanup_suite() {{\n{}    {slot}.with(|s| {{\n        if let Some(r) = s.borrow_mut().take() {{\n            rdil_test::case::end(r);\n        }}\n    }});\n}}", hook("cleanupTestCase"));
        let _ = writeln!(o, "\nfn dtest_{low}_init() {{\n{}}}\n\nfn dtest_{low}_cleanup() {{\n{}}}", hook("init"), hook("cleanup"));
        let _ = writeln!(o, "\nrdil_test::rdil_suite_hooks!({name}, Some(dtest_{low}_init_suite), Some(dtest_{low}_cleanup_suite), Some(dtest_{low}_init), Some(dtest_{low}_cleanup));");
        for fd in &c.funcs {
            // benchmark_* : the call repeated and timed
            if fd.name.starts_with("benchmark_") {
                let _ = writeln!(o, "\nrdil_test::rdil_bench!({name}, {}, {{\n    let mut dil_bench = {};\n    while dil_bench.step() {{\n        rdil_test::case::call_ctx(&{slot}, |t, cx, c| {{\n            {}\n        }});\n    }}\n}});", fd.name, self.bench_loop(fd.loc.line), call(fd));
                continue;
            }
            if !fd.name.starts_with("test_") {
                continue;
            }
            // a test per data row, whose fields are the function's parameters
            if let Some(rows) = c.rows.iter().find(|r| r.func == fd.name) {
                let row = format!("DtestRow_{low}_{}", fd.name);
                let fields: String = fd.params.iter().map(|p| format!("    p_{}: {},
", snake(&p.name).trim_start_matches("r#"), self.rust_type(&p.ty))).collect();
                let _ = writeln!(o, "
#[allow(non_camel_case_types)]
struct {row} {{
    tag: &'static str,
{fields}}}");
                let values: Vec<String> = rows
                    .rows
                    .iter()
                    .map(|r| {
                        let mut s = format!("{row} {{ tag: {}", rust_str(&r.tag));
                        for p in &fd.params {
                            let v = r.fields.iter().find(|f| f.name == p.name).and_then(|f| f.value.as_deref()).map_or("Default::default()".to_string(), |v| self.as_type(v, &p.ty, Ek::default()));
                            let _ = write!(s, ", p_{}: {v}", snake(&p.name).trim_start_matches("r#"));
                        }
                        s + " }"
                    })
                    .collect();
                let args: String = fd.params.iter().map(|p| format!(", dil_row.p_{}.clone()", snake(&p.name).trim_start_matches("r#"))).collect();
                let with_args = call(fd).replacen(");", &format!("{args});"), 1);
                let _ = writeln!(o, "
rdil_test::rdil_test_rows!({name}, {}, {row}, [{}], |dil_row| {{
    rdil_test::case::call_ctx(&{slot}, |t, cx, c| {{
        {with_args}
    }});
}});", fd.name, values.join(", "));
                continue;
            }
            if !fd.params.is_empty() {
                self.todo("a test function with parameters and no rows");
            }
            let _ = writeln!(o, "\nrdil_test::rdil_test!({name}, {}, {{\n    rdil_test::case::call_ctx(&{slot}, |t, cx, c| {{\n        {}\n    }});\n}});", fd.name, call(fd));
        }
    }

    // ---- TestCase built-ins (dilc's builtin() Tc* cases, testcase_stmt, expr_text) ----

    /// C's default number text (six significant digits), for a failure's message.
    fn number_text(v: f64) -> String {
        if v == 0.0 || !v.is_finite() {
            return format!("{v}");
        }
        let sci = format!("{v:.5e}");
        let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        let trimmed = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
        if !(-4..6).contains(&exp) {
            return format!("{}e{}{:02}", trimmed(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs());
        }
        trimmed(&format!("{:.*}", (5 - exp) as usize, v))
    }

    /// `e`'s source text again, for a TestCase failure's message: the parsed expression
    /// written out. Covers what a test's own arguments look like in practice; anything
    /// else is "<expr>" rather than a wrong reconstruction.
    fn expr_text(e: &Expr) -> String {
        let of = |i: usize| e.a.get(i).map(Self::expr_text);
        match e.kind {
            ExprKind::Number => {
                if e.is_int { format!("{}", e.num as i64) } else { Self::number_text(e.num) }
            }
            ExprKind::StringLit => format!("\"{}\"", e.text),
            ExprKind::BoolLit => (if e.bval { "true" } else { "false" }).to_string(),
            ExprKind::Ident => e.text.clone(),
            ExprKind::Member => match of(0) {
                Some(a) => format!("{a}.{}", e.text),
                None => e.text.clone(),
            },
            ExprKind::Unary => format!("{}{}", e.op, of(0).unwrap_or_default()),
            ExprKind::Binary => match (of(0), of(1)) {
                (Some(a), Some(b)) => format!("{a} {} {b}", e.op),
                _ => "<expr>".to_string(),
            },
            ExprKind::Ternary => match (of(0), of(1), of(2)) {
                (Some(a), Some(b), Some(c)) => format!("{a} ? {b} : {c}"),
                _ => "<expr>".to_string(),
            },
            ExprKind::Index => match (of(0), of(1)) {
                (Some(a), Some(b)) => format!("{a}[{b}]"),
                _ => "<expr>".to_string(),
            },
            ExprKind::Call => {
                let head = match e.object.as_deref() {
                    Some(o) => format!("{}.{}", Self::expr_text(o), e.text),
                    None if e.qual.is_empty() => e.text.clone(),
                    None => format!("{}.{}", e.qual, e.text),
                };
                format!("{head}({})", e.a.iter().map(Self::expr_text).collect::<Vec<_>>().join(", "))
            }
            _ => "<expr>".to_string(),
        }
    }

    /// The state of a timed loop written at that line of the .dil.
    fn bench_loop(&self, line: i32) -> String {
        format!("rdil_test::BenchLoop::new(rdil_test::case::Loc {{ file: {}, line: {line} }})", rust_str(&self.opt.source_name))
    }

    fn testcase_loc(&self, e: &Expr) -> String {
        format!("rdil_test::case::Loc {{ file: {}, line: {} }}", rust_str(&self.opt.source_name), e.loc.line)
    }

    /// The two sides of a comparison, as one type: an int beside a real is a real.
    fn compared_pair(&self, a: &Expr, b: &Expr) -> (String, String) {
        let k = Ek::default();
        if type_is_number(&a.ty) && type_is_number(&b.ty) && (a.ty.kind == TypeKind::Real || b.ty.kind == TypeKind::Real) {
            let real = Type { kind: TypeKind::Real, ..Type::default() };
            return (self.as_type(a, &real, k), self.as_type(b, &real, k));
        }
        (self.ex(a, k), self.ex(b, k))
    }

    /// A TestCase built-in as an expression: a check answers whether it held, an action
    /// nothing. None for what is not one of them, or is not written yet.
    fn testcase_call(&self, e: &Expr) -> Option<String> {
        use crate::ast::Builtin;
        let k = Ek::default();
        let arg = |i: usize| e.a.get(i).map_or("0".to_string(), |x| self.ex(x, k));
        let txt = |i: usize| e.a.get(i).map_or("\"\"".to_string(), |x| rust_str(&Self::expr_text(x)));
        let num = |i: usize| format!("(({}) as f32)", arg(i));
        let int_or = |i: usize, d: &str| if i < e.a.len() { format!("(({}) as i32)", arg(i)) } else { d.to_string() };
        let loc = self.testcase_loc(e);
        Some(match e.builtin {
            Builtin::TcVerify | Builtin::TcTryVerify => {
                let msg = if e.builtin == Builtin::TcVerify && e.a.len() >= 2 { format!("Some(&({}))", arg(1)) } else { "None".to_string() };
                format!("rdil_test::case::verify({}, {}, {msg}, {loc})", arg(0), txt(0))
            }
            Builtin::TcCompare | Builtin::TcTryCompare => {
                let (a, b) = self.compared_pair(e.a.first()?, e.a.get(1)?);
                format!("rdil_test::case::compare(&({a}), &({b}), {}, {}, {loc})", txt(0), txt(1))
            }
            Builtin::TcFuzzyCompare => format!("rdil_test::case::compare_near(({}) as f64, ({}) as f64, ({}) as f64, {}, {}, {loc})", arg(0), arg(1), arg(2), txt(0), txt(1)),
            Builtin::TcSkip => format!("{{ rdil_test::case::skip(&({}), {loc}); false }}", arg(0)),
            Builtin::TcFail => format!("{{ rdil_test::case::fail(&({}), {loc}); false }}", arg(0)),
            // virtual time: this instance's own frame clock
            Builtin::TcWait => format!("rdil_test::case::advance(self, cx, ({}) as i32)", arg(0)),
            Builtin::TcTap if e.a.len() == 1 => format!("{{ let dil_sel = {}; rdil_test::case::tap_sel(self, cx, &dil_sel) }}", arg(0)),
            Builtin::TcTap => format!("{{ let (dil_x, dil_y) = ({}, {}); rdil_test::case::tap_xy(self, cx, dil_x, dil_y) }}", num(0), num(1)),
            // The test mouse functions (DIL's dil_test_mouse_*): (target, x, y, ...),
            // x/y in dp from the target's top-left, its middle when left out
            Builtin::TcMouseClick | Builtin::TcMousePress | Builtin::TcMouseRelease | Builtin::TcMouseDoubleClick | Builtin::TcMouseMove => {
                let numor = |i: usize| if i < e.a.len() { num(i) } else { "f32::NAN".to_string() };
                let op = match e.builtin {
                    Builtin::TcMouseClick => "Click",
                    Builtin::TcMousePress => "Press",
                    Builtin::TcMouseRelease => "Release",
                    Builtin::TcMouseMove => "Move",
                    _ => "DoubleClick",
                };
                // (mouseMove's own order: target, x, y, delay, buttons)
                let (button, mods, delay) = if e.builtin == Builtin::TcMouseMove { (int_or(4, "0"), "0".to_string(), int_or(3, "0")) } else { (int_or(3, "1"), int_or(4, "0"), int_or(5, "0")) };
                format!("{{ let dil_sel = {}; rdil_test::case::mouse(self, cx, rdil_test::case::MouseOp::{op}, &dil_sel, {}, {}, {button}, {mods}, {delay}) }}", arg(0), numor(1), numor(2))
            }
            Builtin::TcMouseDrag => format!("{{ let dil_sel = {}; rdil_test::case::mouse_drag(self, cx, &dil_sel, {}, {}, {}, {}, {}, {}, {}) }}", arg(0), num(1), num(2), num(3), num(4), int_or(5, "1"), int_or(6, "0"), int_or(7, "0")),
            Builtin::TcMouseWheel => format!("{{ let dil_sel = {}; rdil_test::case::mouse_wheel(self, cx, &dil_sel, {}, {}, {}, {}, {}, {}) }}", arg(0), num(1), num(2), num(3), num(4), int_or(6, "0"), int_or(7, "0")),
            Builtin::TcLongPress => format!("{{ let (dil_sel, dil_ms) = ({}, {}); rdil_test::case::long_press(self, cx, &dil_sel, dil_ms) }}", arg(0), int_or(1, "900")),
            Builtin::TcDoubleTap => format!("{{ let dil_sel = {}; rdil_test::case::double_tap(self, cx, &dil_sel) }}", arg(0)),
            Builtin::TcSwipe => format!("{{ let (dil_sel, dil_dx, dil_dy, dil_ms) = ({}, {}, {}, {}); rdil_test::case::swipe(self, cx, &dil_sel, dil_dx, dil_dy, dil_ms) }}", arg(0), num(1), num(2), int_or(3, "250")),
            Builtin::TcKeyClick => format!("{{ let (dil_k, dil_m) = ({}, {}); rdil_test::case::key_click(self, cx, dil_k, dil_m) }}", int_or(0, "0"), int_or(1, "0")),
            Builtin::TcKeyPress | Builtin::TcKeyRelease => format!(
                "{{ let (dil_k, dil_m, dil_ms) = ({}, {}, {}); rdil_test::case::key_{}(self, cx, dil_k, dil_m, dil_ms) }}",
                int_or(0, "0"),
                int_or(1, "0"),
                int_or(2, "0"),
                if e.builtin == Builtin::TcKeyPress { "press" } else { "release" }
            ),
            // (sema read the sequence: "key:modifiers" words)
            Builtin::TcKeySequence => format!("{{ let dil_s = {}; rdil_test::case::key_sequence(self, cx, &dil_s) }}", arg(0)),
            Builtin::TcIgnoreWarning => format!("rdil_test::case::ignore_warning(&({}), {loc})", arg(0)),
            // touchEvent(target).press(0, target, x, y).commit(): each step is queued, and
            // commit() sends them in one frame. (The sequence names its item the sequence is for; each
            // step names its own.)
            Builtin::TcTouchEvent => "rdil_test::case::TouchSeq::default()".to_string(),
            Builtin::TcTouchStep => {
                let seq = e.object.as_deref().map_or("rdil_test::case::TouchSeq::default()".to_string(), |x| self.ex(x, k));
                let numor = |i: usize| if i < e.a.len() { num(i) } else { "f32::NAN".to_string() };
                match e.text.as_str() {
                    f @ ("press" | "move" | "release") => format!("{{ let dil_q = {seq}; let dil_sel = {}; dil_q.{}(self, cx, {}, &dil_sel, {}, {}) }}", arg(1), if f == "move" { "move_to" } else { f }, int_or(0, "0"), numor(2), numor(3)),
                    // (a finger that stays where it is sends nothing)
                    "stationary" => seq,
                    _ => format!("{{ let dil_q = {seq}; dil_q.commit(self, cx) }}"),
                }
            }
            Builtin::TcType => format!("{{ let dil_t = {}; rdil_test::case::type_text(self, cx, &dil_t) }}", arg(0)),
            Builtin::TcBack => "rdil_test::case::back(self, cx)".to_string(),
            // a SignalSpy's (e.qual: its id)
            Builtin::TcSpyCount => format!("(self.dil_spy_{}.count() as i32)", e.qual),
            Builtin::TcSpyValid => format!("self.dil_spy_{}.valid()", e.qual),
            Builtin::TcSpyName => format!("self.dil_spy_{}.signal_name().to_string()", e.qual),
            Builtin::TcSpyClear => format!("self.dil_spy_{}.clear()", e.qual),
            Builtin::TcSpyWait => format!("{{ let dil_spy = self.dil_spy_{}.clone(); rdil_test::case::spy_wait(self, cx, &dil_spy, {}) }}", e.qual, int_or(0, "5000")),
            Builtin::TcSpyArg if e.a.len() >= 2 && e.ty.kind != TypeKind::Unknown => {
                format!("rdil_test::case::spy_arg::<{}>(&self.dil_spy_{}, ({}) as i32, {})", self.rust_type(&e.ty), e.qual, arg(0), e.a[1].num as i64)
            }
            Builtin::TcSpyArg => "0".to_string(),
            _ => return None,
        })
    }

    /// The TestCase built-ins that stop the test on failure (verify, compare, tryVerify,
    /// tryCompare) or always (skip, fail): each is more than the one expression
    /// testcase_call() gives back -- an `if ... { return; }`, or frames first -- so a bare
    /// statement that calls one is written here.
    fn testcase_stmt(&self, o: &mut String, e: &Expr, ind: &str) -> bool {
        use crate::ast::Builtin;
        if e.callee != crate::ast::Callee::Builtin {
            return false;
        }
        // How a failed check leaves: a function that answers something answers its type's
        // default, the test having already failed.
        let stop = format!("{}{};", self.leave(), if self.cur_ret.borrow().is_some() { " Default::default()" } else { "" });
        let k = Ek::default();
        let arg = |i: usize| e.a.get(i).map_or("0".to_string(), |x| self.ex(x, k));
        // the frames a try... runs while it waits, on the machine's clock
        let wait = |cond: String, ms: String| format!("{ind}{{\n{ind}    let dil_until = std::time::Instant::now() + std::time::Duration::from_millis(({ms}) as u64);\n{ind}    while !({cond}) && std::time::Instant::now() < dil_until {{\n{ind}        rdil_test::case::frame(self, cx);\n{ind}    }}\n{ind}}}\n");
        match e.builtin {
            Builtin::TcVerify | Builtin::TcCompare | Builtin::TcFuzzyCompare => {}
            Builtin::TcSkip | Builtin::TcFail => {
                let Some(call) = self.testcase_call(e) else { return false };
                let _ = writeln!(o, "{ind}{call};\n{ind}{stop}");
                return true;
            }
            Builtin::TcTryVerify => {
                o.push_str(&wait(arg(0), if e.a.len() >= 2 { arg(1) } else { "5000".to_string() }));
            }
            Builtin::TcTryCompare => {
                let (Some(a), Some(b)) = (e.a.first(), e.a.get(1)) else { return false };
                let (a, b) = self.compared_pair(a, b);
                o.push_str(&wait(format!("({a}) == ({b})"), if e.a.len() >= 3 { arg(2) } else { "5000".to_string() }));
            }
            _ => return false,
        }
        let Some(check) = self.testcase_call(e) else { return false };
        let _ = writeln!(o, "{ind}if !{check} {{\n{ind}    {stop}\n{ind}}}");
        true
    }

    // ---- polls (dilc's poll_read / poll_seen) ----

    /// What a polled element property is read from, in the runtime's own units. None for
    /// what rdil's runtime does not have yet.
    fn poll_place(&self, e: &'a Element, spec: &PropSpec) -> Option<String> {
        if Self::is_request(e) {
            return self.request_poll(e, spec.field);
        }
        if let Some(v) = self.view_read(e, spec) {
            return Some(v);
        }
        // how many pages a StackLayout has
        if spec.field == "count()" && self.item_kind(e) == "StackLayout" {
            return Some(format!("cx.tree.stack_count({})", self.item(e)));
        }
        if matches!(spec.field, "effective_visible()" | "effective_enabled()") {
            return Some(format!("cx.tree.{}({})", spec.field.trim_end_matches("()"), self.item(e)));
        }
        if let Some(v) = self.text_input_poll(e, spec).or_else(|| self.painted_read(e, spec)) {
            return Some(v);
        }
        // what a Text came to (lineCount, truncated, contentWidth...): the Text's own part
        if self.item_kind(e) == "Text" && e.instance_of.is_none() && matches!(spec.field, "line_count()" | "truncated()" | "content_width()" | "content_height()") {
            return Some(format!("cx.tree.txt({}).{}", self.item(e), spec.field));
        }
        // a TextMetrics' or FontMetrics' answers (lineCount, truncated...) are its own struct's
        if spec.field.ends_with("()")
            && matches!(e.kind.as_str(), "TextMetrics" | "FontMetrics")
            && let Some(v) = self.fonts_place(e, spec.field)
        {
            return Some(v);
        }
        if Self::is_anim_elem(e) {
            return match spec.field {
                "running()" => Some(format!("cx.tree.anim_running({})", self.item(e))),
                "paused()" => Some(format!("cx.tree.anim_paused({})", self.item(e))),
                _ => None,
            };
        }
        // a bar, wherever it is written: what holds it and what it draws from are the tree's
        if matches!(e.kind.as_str(), "ScrollBar" | "ScrollIndicator") && e.instance_of.is_none() && spec.field.ends_with(')') {
            let it = self.item(e);
            return Some(match spec.field {
                "pressed()" => format!("cx.tree.bar_pressed({it})"),
                "active()" => format!("cx.tree.bar_active({it})"),
                "size()" => format!("cx.tree.bar_size({it})"),
                "position()" => format!("cx.tree.bar_position({it})"),
                f => format!("cx.tree.bar({it}).{f}"),
            });
        }
        // originX and originY: contentX and contentY count from it
        if spec.field == "origin()" {
            return Some("0.0f32".to_string());
        }
        // focus is the tree's to say: it goes by scopes
        if matches!(spec.field, "has_focus()" | "active_focus()") && !Self::is_handler_elem(e) && !e.pseudo {
            return Some(format!("cx.tree.{}({})", spec.field.trim_end_matches("()"), self.item(e)));
        }
        if (crate::sema::element_tables::flick_kind(self.item_kind(e)) || self.item_kind(e) == "ScrollView") && spec.field.ends_with(')') && e.attached_as.is_empty() && !e.pseudo {
            return Some(format!("cx.tree.flk({}).{}", self.item(e), spec.field));
        }
        if Self::is_handler_elem(e) && spec.enum_type.is_none() {
            let (it, own) = (self.item(e), Self::handler_part(&e.kind)?.1);
            // a DragHandler's centroid is worked out from the points, which the tree holds
            return Some(match (own, spec.field) {
                ("drag", "centroid_x()") => format!("cx.tree.drag_centroid({it}).x"),
                ("drag", "centroid_y()") => format!("cx.tree.drag_centroid({it}).y"),
                ("drag", "press_x()") => format!("cx.tree.drag_press({it}).x"),
                ("drag", "press_y()") => format!("cx.tree.drag_press({it}).y"),
                ("drag", "scene_centroid_x()") => format!("cx.tree.drag({it}).scene_centroid().x"),
                ("drag", "scene_centroid_y()") => format!("cx.tree.drag({it}).scene_centroid().y"),
                _ => format!("cx.tree.{own}({it}).{}", spec.field),
            });
        }
        if e.is_handler || e.pseudo || !e.attached_as.is_empty() || spec.enum_type.is_some() {
            return None;
        }
        if !matches!(spec.ty, TypeKind::Bool | TypeKind::Int | TypeKind::Real | TypeKind::String | TypeKind::Color) {
            return None;
        }
        if self.item_kind(e) == "DropArea" && spec.field.ends_with("()") && e.attached_as.is_empty() && !e.pseudo {
            return Some(self.place(e, spec.field));
        }
        // what a DocumentPage's layout came to is its payload's to say
        if self.item_kind(e) == "DocumentPage" && spec.field.ends_with("()") {
            return Some(self.place(e, spec.field));
        }
        // focus is the tree's to say: it goes by scopes
        if matches!(spec.field, "has_focus()" | "active_focus()") {
            return Some(format!("cx.tree.{}({})", spec.field.trim_end_matches("()"), self.item(e)));
        }
        // what a MouseArea reports: where the pointer is comes from the tree's points
        if self.item_kind(e) == "MouseArea" && AREA_READS.contains(&spec.field) {
            let it = self.item(e);
            return Some(match spec.field {
                "mouse_x()" => format!("cx.tree.mouse_x({it})"),
                "mouse_y()" => format!("cx.tree.mouse_y({it})"),
                f => format!("cx.tree.area({it}).{f}"),
            });
        }
        if let Some(read) = self.fonts_read(e, spec.field) {
            return Some(read);
        }
        if let Some(read) = self.images_read(e, spec.field) {
            return Some(read);
        }
        // a Loader's status, a Canvas's available: their own kind's
        if matches!(spec.field, "status()" | "available()")
            && let Some(p) = self.layers_place(e, spec.field)
        {
            return Some(p);
        }
        // `Drag.active` read back: the attached record's, not the node's
        if spec.field == "drag_attached_active()" {
            return Some(self.place(e, spec.field));
        }
        // what the node answers rather than holds: `mirrored()`, `anchored_edge(0)`
        if spec.field.ends_with(')') {
            return Some(format!("cx.tree.n({}).{}", self.item(e), spec.field));
        }
        Some(self.place(e, spec.field))
    }

    /// (the read, its type, whether it is compared by reference) of a poll slot.
    fn poll_read(&self, s: &Slot) -> Option<(String, String)> {
        // a native object's property through a pointer to it
        if s.through_what == b'N'
            && let Some(of) = s.through_base.as_deref()
        {
            let read = format!("({}).0.as_ref().map(|dil_o| dil_o.{}()).unwrap_or_default()", self.ex(of, Ek::default()), s.through_getter);
            return Some((read, self.rust_type(&s.through_type)));
        }
        if let (Some(e), Some(spec)) = (s.elem.map(|e| self.el(e)), s.poll_spec)
            && Self::is_object(e)
        {
            // the declared type (a list's element with it), else the kind alone
            let declared = Self::object_chain(e).into_iter().find_map(|d| d.props.iter().find(|p| p.name == spec.name)).map(|p| p.ty.clone());
            let ty = declared.unwrap_or_else(|| Type { kind: spec.ty, ..Type::default() });
            return Some((self.object_read(e, spec.name), self.rust_type(&ty)));
        }
        let e = self.el(s.elem?);
        if let Some(p) = s.poll_prop {
            let p = crate::sema::members::prop_decl(self.f, p);
            let get = snake(&p.name);
            if p.is_alias {
                return Some((self.alias_read_of(e, &p.name), self.rust_type(&p.ty)));
            }
            return match p.ty.kind {
                TypeKind::String => Some((format!("{}{}.read(cx).map(|k| k.{get}().to_string()).unwrap_or_default()", self.scope_path(e), self.var(e)), "String".to_string())),
                TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::Color | TypeKind::Enum | TypeKind::Handle | TypeKind::Element => Some((format!("{}{}.read(cx).map(|k| k.{get}()).unwrap_or_default()", self.scope_path(e), self.var(e)), self.rust_type(&p.ty))),
                TypeKind::List | TypeKind::Map | TypeKind::Struct => Some((format!("{}{}.read(cx).map(|k| k.{get}().clone()).unwrap_or_default()", self.scope_path(e), self.var(e)), self.rust_type(&p.ty))),
                _ => None,
            };
        }
        let spec = s.poll_spec?;
        let place = self.poll_place(e, spec)?;
        Some(match spec.ty {
            TypeKind::Bool => (place, "bool".to_string()),
            TypeKind::Int => (place, "i32".to_string()),
            TypeKind::String => (format!("{place}.clone()"), "String".to_string()),
            TypeKind::Color => (place, "Color".to_string()),
            // a TreeView's rootPath
            TypeKind::List => (place, format!("Vec<{}>", self.rust_type(&Type { kind: spec.elem, ..Type::default() }))),
            _ => (place, "f32".to_string()),
        })
    }

    // ---- statements (dilc's block / stmt / assign) ----

    fn local_name(index: i32, name: &str) -> String {
        format!("l{index}_{}", snake(name).trim_start_matches("r#"))
    }

    fn block(&self, o: &mut String, b: &[Stmt], body: &Body, info: &Info, depth: usize) {
        for s in b {
            self.stmt(o, s, body, info, depth);
        }
    }

    /// One of the handlers merged into one: a labelled block its `return` leaves, so that the
    /// next runs; native code is a method of its own. Of those that answer something -- Back
    /// taken, a close refused -- the first that does is the answer, and the rest do not run.
    fn merged_part(&self, o: &mut String, s: &Stmt, body: &Body, info: &Info, depth: usize) {
        let ind = " ".repeat(depth * 4);
        let n = self.parts.get();
        self.parts.set(n + 1);
        if s.is_native {
            let (name, params) = self.cur_native.borrow().clone();
            let ret = if self.cur_ret.borrow().is_some() { "bool" } else { "" };
            o.push_str(&self.native_run(&name, &format!("part{n}"), &s.handler_params, &s.native, s.native_line, (&params, ret), true));
        }
        let label = format!("'dil_part{n}");
        let answers = self.cur_ret.borrow().is_some();
        // true ends onBackPressed and the app's onClosing; false a Window's dil_closing, which
        // answers whether it may close
        let ends = self.cur_ends.get();
        if !s.is_native {
            let _ = writeln!(o, "{ind}{}{label}: {{", if answers { "let dil_answer: bool = " } else { "" });
            let outer = self.cur_leave.replace(Some(label));
            self.block(o, &s.body, body, info, depth + 1);
            self.cur_leave.replace(outer);
            let _ = if answers { writeln!(o, "{ind}    {}\n{ind}}};", !ends) } else { writeln!(o, "{ind}}}") };
        }
        if answers {
            let _ = writeln!(o, "{ind}if dil_answer == {ends} {{\n{ind}    return {ends};\n{ind}}}");
        }
    }

    /// How a statement leaves what it is in: `return`, or `break` out of the handler it is part
    /// of.
    fn leave(&self) -> String {
        self.cur_leave.borrow().as_ref().map_or_else(|| "return".to_string(), |l| format!("break {l}"))
    }

    fn stmt(&self, o: &mut String, s: &Stmt, body: &Body, info: &Info, depth: usize) {
        // --debug-lines: this statement's Rust is its .dil line
        if s.loc.file == 0 {
            o.push_str(&self.dl_at(s.loc.line));
        }
        let ind = " ".repeat(depth * 4);
        let k = Ek::default();
        // (a local's values and what is answered are in the binding's units; the rest are plain)
        let units = self.cur_k.get();
        match s.kind {
            StmtKind::Block if s.handler_part => self.merged_part(o, s, body, info, depth),
            StmtKind::Block => {
                // `benchmark { }`: run again and again, timed (rdil_test's BenchLoop)
                if s.name == "benchmark" {
                    let _ = writeln!(o, "{ind}let mut dil_bench = {};\n{ind}while dil_bench.step() {{", self.bench_loop(s.loc.line));
                } else {
                    let _ = writeln!(o, "{ind}{{");
                }
                self.block(o, &s.body, body, info, depth + 1);
                let _ = writeln!(o, "{ind}}}");
            }
            StmtKind::Let => {
                let Some(l) = body.locals.get(s.local as usize) else {
                    self.todo("a local with no entry");
                    return;
                };
                let n = Self::local_name(s.local, &s.name);
                match s.value.as_deref() {
                    Some(v) => {
                        let _ = writeln!(o, "{ind}let mut {n}: {} = {};", self.rust_type(&l.ty), self.as_type(v, &l.ty, units));
                    }
                    // `var x;` -- no value yet: its type's default, until the first assignment
                    None => {
                        // (one nothing ever assigns has no type to have)
                        let ty = if l.ty.kind == TypeKind::Unknown { "()".to_string() } else { self.rust_type(&l.ty) };
                        let _ = writeln!(o, "{ind}let mut {n}: {ty} = Default::default();");
                    }
                }
            }
            StmtKind::Assign => {
                self.assign(o, s, body, info, &ind);
                o.push_str(&self.sf_after(info, &ind));
            }
            // a list's or a map's own method changes it where it is
            StmtKind::Expr if s.value.as_deref().is_some_and(|v| v.callee == crate::ast::Callee::ListMethod) => {
                self.path_write(o, s, body, info, &ind);
                o.push_str(&self.sf_after(info, &ind));
            }
            StmtKind::Expr if s.value.as_deref().is_some_and(|v| v.callee == crate::ast::Callee::ModelMethod && v.text != "get") => {
                if let Some(v) = s.value.as_deref() {
                    self.list_model_call(o, v, info, &ind);
                    o.push_str(&self.sf_after(info, &ind));
                }
            }
            StmtKind::Expr => {
                if let Some(v) = s.value.as_deref()
                    && !self.testcase_stmt(o, v, &ind)
                {
                    let _ = writeln!(o, "{ind}{};", self.ex(v, k));
                }
            }
            StmtKind::If => {
                // an `else` that holds one `if` and nothing else is written `else if`
                let mut at = s;
                let mut first = true;
                while let Some(v) = at.value.as_deref() {
                    let _ = writeln!(o, "{ind}{}if {} {{", if first { "" } else { "} else " }, self.cond(v));
                    self.block(o, &at.body, body, info, depth + 1);
                    first = false;
                    match at.else_body.as_slice() {
                        [one] if one.kind == StmtKind::If => at = one,
                        _ => break,
                    }
                }
                if !at.else_body.is_empty() {
                    let _ = writeln!(o, "{ind}}} else {{");
                    self.block(o, &at.else_body, body, info, depth + 1);
                }
                let _ = writeln!(o, "{ind}}}");
            }
            StmtKind::While => {
                let Some(v) = s.value.as_deref() else { return };
                let _ = writeln!(o, "{ind}while {} {{", self.cond(v));
                self.block(o, &s.body, body, info, depth + 1);
                let _ = writeln!(o, "{ind}}}");
            }
            // The body once, then as long as the test holds; a `continue` in the body goes
            // to the test, as JavaScript's and C++'s does.
            StmtKind::DoWhile => {
                let test = s.value.as_deref().map_or("false".to_string(), |v| self.cond(v));
                let _ = writeln!(o, "{ind}{{\n{ind}    let mut dil_first = true;\n{ind}    while std::mem::take(&mut dil_first) || {test} {{");
                self.block(o, &s.body, body, info, depth + 2);
                let _ = writeln!(o, "{ind}    }}\n{ind}}}");
            }
            StmtKind::For => {
                let (Some(from), Some(end)) = (s.value.as_deref(), s.end.as_deref()) else {
                    // Over a list's elements, or a map's keys. Over a copy: the body may
                    // change the list, and Rust lets nothing change under a loop.
                    let Some(v) = s.value.as_deref() else { return };
                    let n = Self::local_name(s.local, &s.name);
                    let src = if v.ty.kind == TypeKind::Map { format!("({}).into_keys()", self.ex(v, k)) } else { self.ex(v, k) };
                    let _ = writeln!(o, "{ind}#[allow(unused_variables, unused_mut)]\n{ind}for mut {n} in {src} {{");
                    self.block(o, &s.body, body, info, depth + 1);
                    let _ = writeln!(o, "{ind}}}");
                    return;
                };
                // the end of the range is evaluated once, before the first pass
                let _ = writeln!(o, "{ind}for {} in {}..{} {{", Self::local_name(s.local, &s.name), self.ex(from, k), self.ex(end, k));
                self.block(o, &s.body, body, info, depth + 1);
                let _ = writeln!(o, "{ind}}}");
            }
            StmtKind::Return => match s.value.as_deref() {
                Some(v) => {
                    let ret = self.cur_ret.borrow().clone();
                    let _ = writeln!(o, "{ind}{} {};", self.leave(), ret.map_or_else(|| self.ex(v, units), |t| self.as_type(v, &t, units)));
                }
                None => {
                    let _ = writeln!(o, "{ind}{}{};", self.leave(), if self.cur_ret.borrow().is_some() { " Default::default()" } else { "" });
                }
            },
            StmtKind::Break => {
                let _ = writeln!(o, "{ind}break;");
            }
            StmtKind::Continue => {
                let _ = writeln!(o, "{ind}continue;");
            }
        }
    }

    /// `it.tags[0] = v`, `xs.append(v)`, `xs.removeAt(i)`: the value first, then the walk
    /// down to where it goes -- a step past the end of a list goes nowhere. A property so
    /// changed tells what reads it, and what watches it (dilc's path_write).
    fn path_write(&self, o: &mut String, s: &Stmt, body: &Body, info: &Info, ind: &str) {
        let k = Ek::default();
        if s.kind != StmtKind::Expr && self.canvas_field_write(o, s, body, ind) {
            return;
        }
        let line = s.loc.line;
        let call = if s.kind == StmtKind::Expr { s.value.as_deref() } else { None };
        let prop = s.prop.map(|p| crate::sema::members::prop_decl(self.f, p));
        // A global's property or an instance's (dilc's `setter`): changed in a copy of it and
        // given back through its setter, which tells whatever watches it.
        let mut given: Option<(String, String)> = None;
        // an element's own property (a block's): where it is kept, a copy's row
        let row = s.elem.filter(|_| s.prop.is_some_and(|p| matches!(p.owner, crate::ast::Owner::Elem(_)))).map(|el| {
            let el = self.el(el);
            if el.owning_repeat.is_some() { self.scope_path(el) } else { "self.".to_string() }
        });
        if let Some(p) = prop {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#").to_string();
            if let Some(g) = s.global.map(|g| &self.f.globals[g.idx()]) {
                given = Some((format!("{}::{f}(cx)", g.name), format!("{}::set_{n}(cx, dil_c);", g.name)));
            } else if let Some(el) = s.elem.map(|el| self.el(el)).filter(|_| row.is_none()) {
                if el.instance_of.is_none() {
                    self.todo("a write into a list or a struct of an element");
                    return;
                }
                given = Some((self.inst_read(el, &format!("k.{f}().clone()")), format!("let _ = {};", self.inst_do(el, &format!("k.set_{n}(cx, c, dil_c.clone())")))));
            }
        }
        let follow = prop.filter(|_| given.is_none()).filter(|p| p.as_model).map(|p| format!("self.dil_list_{}", self.prop_field(&p.name).trim_start_matches("r#")));
        let base = match prop {
            Some(_) if given.is_some() => "dil_c".to_string(),
            Some(p) => format!("{}{}", row.as_deref().unwrap_or("self."), self.prop_field(&p.name)),
            None => match (&s.path_param, body.locals.get(s.local as usize)) {
                // a MouseEvent, by reference
                (Some(name), _) => format!("*p_{}", snake(name).trim_start_matches("r#")),
                (None, Some(l)) => Self::local_name(s.local, &l.name),
                (None, None) => return self.todo_stmt("a path into no local"),
            },
        };
        let _ = writeln!(o, "{ind}{{");
        let i2 = format!("{ind}    ");
        // every index and the value are worked out before the walk, in the order written:
        // the walk holds the list, and nothing else may be read while it does
        let mut idx = Vec::new();
        for (i, ps) in s.path.iter().enumerate() {
            match (ps.field, ps.index.as_deref()) {
                (None, Some(ix)) => {
                    // a list's index is an int, whatever the number was written as
                    let int = Type { kind: TypeKind::Int, ..Type::default() };
                    let _ = writeln!(o, "{i2}let dil_i{i} = {};", if ps.is_map { self.ex(ix, k) } else { format!("(({}) as i32)", self.as_type(ix, &int, k)) });
                    idx.push(format!("dil_i{i}"));
                }
                _ => idx.push(String::new()),
            }
        }
        let elem_of = |c: &Expr| c.object.as_deref().and_then(|ob| ob.ty.elem.as_deref()).cloned().unwrap_or_default();
        let insert = call.is_some_and(|c| c.text == "insert" && c.a.len() == 2);
        match call {
            None => {
                let (Some(v), Some(t)) = (s.value.as_deref(), s.target.as_deref()) else { return };
                let line = self.value_path_value(s, v).unwrap_or_else(|| format!("let dil_v: {} = {};", self.rust_type(&t.ty), self.as_type(v, &t.ty, k)));
                let _ = writeln!(o, "{i2}{line}");
            }
            Some(c) if c.text == "append" && !c.a.is_empty() => {
                let el = elem_of(c);
                let _ = writeln!(o, "{i2}let dil_v: {} = {};", self.rust_type(&el), self.as_type(&c.a[0], &el, k));
            }
            Some(c) if insert => {
                let el = elem_of(c);
                let _ = writeln!(o, "{i2}let dil_at: i32 = ({}) as i32;\n{i2}let dil_v: {} = {};", self.as_type(&c.a[0], &Type { kind: TypeKind::Int, ..Type::default() }, k), self.rust_type(&el), self.as_type(&c.a[1], &el, k));
            }
            Some(c) if c.text == "removeAt" && !c.a.is_empty() => {
                let _ = writeln!(o, "{i2}let dil_v: i32 = ({}) as i32;", self.as_type(&c.a[0], &Type { kind: TypeKind::Int, ..Type::default() }, k));
            }
            Some(c) if c.text == "remove" && !c.a.is_empty() => {
                let _ = writeln!(o, "{i2}let dil_v = {};", self.ex(&c.a[0], k));
            }
            Some(_) => {}
        }
        if let Some((read, _)) = &given {
            let _ = writeln!(o, "{i2}let mut dil_c = {read};");
        }
        let _ = writeln!(o, "{i2}#[allow(unused_mut, unused_assignments)]\n{i2}let mut dil_wrote = false;");
        if follow.is_some() && s.path.is_empty() && call.is_some_and(|c| c.text == "clear") {
            let _ = writeln!(o, "{i2}let dil_rows = {base}.len() as i32;");
        }
        // the walk: each step is a field, a key (made when it is new) or an index
        let mut ptr = format!("(&mut {base})");
        let mut depth = 0usize;
        let mut pad = i2.clone();
        // a field read through an accessor (a regexp's lastIndex: last_index()) is written
        // through its setter, the last step of the walk
        let mut accessor: Option<String> = None;
        for (i, ps) in s.path.iter().enumerate() {
            if let Some(fr) = ps.field {
                let fd = &crate::sema::declare::struct_decl(self.f, fr.st).fields[fr.index as usize];
                if let Some(getter) = fd.cxx.strip_suffix("()").filter(|_| i + 1 == s.path.len() && call.is_none()) {
                    accessor = Some(getter.to_string());
                    break;
                }
                let member = self.matrix_member(fr).unwrap_or_else(|| self.field_name(&fd.cxx));
                let _ = writeln!(o, "{pad}let dil_p{i} = &mut {ptr}.{member};");
            } else if ps.is_map {
                // a key it adds is a change by itself, whatever is then written there
                let _ = writeln!(o, "{pad}if !{ptr}.contains_key(&dil_i{i}) {{\n{pad}    dil_wrote = true;\n{pad}}}\n{pad}let dil_p{i} = {ptr}.entry(dil_i{i}.clone()).or_default();");
            } else {
                let _ = writeln!(o, "{pad}if let Some(dil_p{i}) = at_mut({ptr}, dil_i{i}, {line}) {{");
                depth += 1;
                pad.push_str("    ");
            }
            ptr = format!("dil_p{i}");
        }
        let target = if s.path.is_empty() { base.clone() } else { format!("*{ptr}") };
        let list = if s.path.is_empty() { base.clone() } else { ptr.clone() };
        match call {
            None if accessor.is_some() => {
                let g = accessor.as_deref().unwrap_or_default();
                let _ = writeln!(o, "{pad}if {list}.{g}() != dil_v {{\n{pad}    {list}.set_{g}(dil_v);\n{pad}    dil_wrote = true;\n{pad}}}");
            }
            None => {
                let _ = writeln!(o, "{pad}if {target} != dil_v {{\n{pad}    {target} = dil_v;\n{pad}    dil_wrote = true;\n{pad}}}");
            }
            Some(c) if c.text == "append" => {
                let _ = writeln!(o, "{pad}{list}.push(dil_v);\n{pad}dil_wrote = true;");
            }
            Some(_) if insert => {
                let _ = writeln!(o, "{pad}if insert_at(&mut {target}, dil_at, dil_v, {line}) {{\n{pad}    dil_wrote = true;\n{pad}}}");
            }
            Some(c) if c.text == "removeAt" => {
                let _ = writeln!(o, "{pad}if remove_at(&mut {target}, dil_v, {line}) {{\n{pad}    dil_wrote = true;\n{pad}}}");
            }
            Some(c) if c.text == "remove" => {
                let _ = writeln!(o, "{pad}if {list}.remove(&dil_v).is_some() {{\n{pad}    dil_wrote = true;\n{pad}}}");
            }
            Some(_) => {
                let _ = writeln!(o, "{pad}if !{list}.is_empty() {{\n{pad}    {list}.clear();\n{pad}    dil_wrote = true;\n{pad}}}");
            }
        }
        for d in (0..depth).rev() {
            let _ = writeln!(o, "{i2}{}}}", "    ".repeat(d));
        }
        if let Some((_, set)) = &given {
            let _ = writeln!(o, "{i2}if dil_wrote {{
{i2}    {set}
{i2}}}");
        } else if let Some(p) = prop.filter(|p| p.slot >= 0) {
            let g = format!("{}_g", snake(&self.comp_of(info).name));
            let slot = self.slot_id(&info.slots[p.slot as usize], info);
            // (a copy's watches compare the value themselves)
            let mut said = if row.is_none() && self.changed_handler(info, s.prop) { format!("\n{i2}    self.changed.set({g}::{slot});") } else { String::new() };
            if let Some(lref) = &follow {
                let row_write = s.path.first().is_some_and(|ps| ps.field.is_none());
                if row_write {
                    // the first field below the row, when there is one, is all that can have changed
                    let fields = match (s.path.get(1).and_then(|ps| ps.field), p.ty.elem.as_deref().map(|el| el.kind)) {
                        (Some(fr), Some(TypeKind::Struct)) => Self::field_flag(fr.index as usize),
                        _ => "ALL_FIELDS".to_string(),
                    };
                    let _ = write!(said, "\n{i2}    {lref}.changed(dil_i0, dil_i0, {fields});");
                } else if call.is_some_and(|c| c.text == "append") {
                    let _ = write!(said, "\n{i2}    {lref}.inserted({base}.len() as i32 - 1, {base}.len() as i32 - 1);");
                } else if s.path.is_empty() && insert {
                    let _ = write!(said, "\n{i2}    {lref}.inserted(dil_at, dil_at);");
                } else if s.path.is_empty() && call.is_some_and(|c| c.text == "removeAt") {
                    let _ = write!(said, "\n{i2}    {lref}.removed(dil_v, dil_v);");
                } else if s.path.is_empty() && call.is_some_and(|c| c.text == "clear") {
                    let _ = write!(said, "\n{i2}    {lref}.removed(0, dil_rows - 1);");
                } else if call.is_none() {
                    let _ = write!(said, "\n{i2}    {lref}.reset();");
                }
            }
            let to = row.as_deref().unwrap_or("self.");
            let _ = writeln!(o, "{i2}if dil_wrote {{\n{i2}    {to}dirty.or_sparse({g}::MASKS[{g}::{slot}]);{said}\n{i2}}}");
        } else {
            let _ = writeln!(o, "{i2}let _ = dil_wrote;");
        }
        let _ = writeln!(o, "{ind}}}");
    }

    fn todo_stmt(&self, what: &str) {
        self.todo(what);
    }

    fn assign(&self, o: &mut String, s: &Stmt, body: &Body, info: &Info, ind: &str) {
        let k = Ek::default();
        if s.tgt == Target::Path {
            self.path_write(o, s, body, info, ind);
            return;
        }
        let Some(v) = s.value.as_deref() else { return };
        let g = format!("{}_g", snake(&self.comp_of(info).name));
        match s.tgt {
            Target::Local => {
                let name = s.target.as_deref().map_or("", |t| t.text.as_str());
                let ty = body.locals.get(s.local as usize).map(|l| l.ty.clone()).unwrap_or_default();
                let _ = writeln!(o, "{ind}{} = {};", Self::local_name(s.local, name), self.as_type(v, &ty, self.cur_k.get()));
            }
            Target::Param if self.cur_keys.get() && s.target.as_deref().is_some_and(|t| t.text == "accepted") => {
                let _ = writeln!(o, "{ind}ev.accepted = {};", self.ex(v, k));
            }
            Target::Param => {
                let name = s.target.as_deref().map_or("", |t| t.text.as_str());
                let _ = writeln!(o, "{ind}p_{} = {};", snake(name).trim_start_matches("r#"), self.ex(v, k));
            }
            Target::BlockProp => {
                let (Some(on), Some(p)) = (s.elem.map(|el| self.el(el)), s.prop.map(|p| crate::sema::members::prop_decl(self.f, p))) else { return };
                let _ = writeln!(o, "{ind}{{ let dil_v = {}; {}dil_v); }}", self.as_type(v, &p.ty, k), self.block_prop_setter(on, p));
            }
            Target::Global => {
                let (Some(gl), Some(p)) = (s.global.map(|g| &self.f.globals[g.idx()]), s.prop.map(|p| crate::sema::members::prop_decl(self.f, p))) else { return };
                let _ = writeln!(o, "{ind}{{ let dil_v = {}; {}::set_{}(cx, dil_v); }}", self.as_type(v, &p.ty, k), gl.name, snake(&p.name).trim_start_matches("r#"));
            }
            Target::HandleProp => self.handle_assign(o, s, ind),
            Target::HandleParent => self.handle_move(o, s, ind),
            Target::State => {
                let Some(m) = usize::try_from(s.local).ok().and_then(|m| info.machines.get(m)) else { return };
                let _ = writeln!(o, "{ind}self.{}_set = {};\n{ind}self.dirty.or_sparse({g}::MASKS[{g}::{}]);", m.prefix, self.ex(v, k), self.slot_id(&info.slots[m.set_slot as usize], info));
            }
            Target::Scroll => {
                let Some(el) = s.elem else { return };
                let set = match s.name.as_str() {
                    "contentX" => "set_content_x",
                    "contentY" => "set_content_y",
                    _ => "set_scroll_offset",
                };
                let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.{set}({}, dil_v); }}", self.length_ex(v, k), self.item(self.el(el)));
            }
            Target::Prop => {
                let Some(p) = s.prop.map(|p| crate::sema::members::prop_decl(self.f, p)) else { return };
                let _ = writeln!(o, "{ind}let dil_v = {};\n{ind}self.set_{}(cx, c, dil_v);", self.as_type(v, &p.ty, k), snake(&p.name).trim_start_matches("r#"));
            }
            Target::InstProp => {
                let (Some(el), Some(p)) = (s.elem, s.prop.map(|p| crate::sema::members::prop_decl(self.f, p))) else { return };
                if let Some((i, ov)) = info.overrides.iter().enumerate().find(|(_, ov)| ov.elem == Some(el) && ov.inst.is_some() && ov.inst == s.prop) {
                    // changed by the states: it lands in what the property goes back to
                    let _ = writeln!(o, "{ind}self.dil_rest{i} = {};", self.as_type(v, &p.ty, k));
                    if Self::kept_member(ov) {
                        let _ = writeln!(o, "{ind}self.dil_kept{i} = true;");
                    }
                    let _ = writeln!(o, "{ind}self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[ov.slot as usize], info));
                    return;
                }
                // A Behavior or an `animate` on it here, in the holder: the value goes to the
                // animation, which writes the instance.
                let moved = s.prop.and_then(|ip| Self::anim_of_inst(info, el, ip)).map_or(String::new(), |an| {
                    let (av, cast) = (Self::anim_var(an), if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
                    format!("\n{ind}{av}.to(&mut cx.tree, c, dil_v, {});\n{ind}let dil_v = {av}.value(){cast};", self.anim_spec(an))
                });
                // An instance that is running now and is not the one handed along takes
                // the write when it returns (D13).
                let set = format!("k.set_{}(cx, c, dil_v.clone())", snake(&p.name).trim_start_matches("r#"));
                let _ = writeln!(o, "{ind}let dil_v = {};{moved}\n{ind}if {}.is_none() {{\n{ind}    let dil_c = *c;\n{ind}    let _ = {}{}.update(cx, move |k, cx| k.set_{}(cx, &dil_c, dil_v));\n{ind}}}", self.as_type(v, &p.ty, k), self.inst_do(self.el(el), &set), self.scope_path(self.el(el)), self.var(self.el(el)), snake(&p.name).trim_start_matches("r#"));
            }
            Target::ElemProp => {
                let (Some(el), Some(spec)) = (s.elem, s.spec) else { return };
                let e = self.el(el);
                if Self::is_object(e) {
                    let st = self.object_write(e, spec.name, self.ex(v, k));
                    let _ = writeln!(o, "{ind}{st}");
                    return;
                }
                if spec.field.starts_with("anchors->pick") && e.owning_repeat.is_none() {
                    // dilc: the pick, and the slot broken and dirtied -- whose flush lays out
                    let st = self.anchor_pick(e, spec.field, format!("(({}) as i32)", self.ex(v, k)));
                    let _ = writeln!(o, "{ind}{st}");
                    if let Some(a) = e.props.iter().find(|a| a.name == spec.name && a.slot >= 0) {
                        let sl = &info.slots[a.slot as usize];
                        if sl.breakable {
                            let _ = writeln!(o, "{ind}self.broken.set({g}::{});", self.slot_id(sl, info));
                        }
                        let _ = writeln!(o, "{ind}self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(sl, info));
                    }
                    return;
                }
                if (!e.attached_as.is_empty() && !Self::shapes_writable(e) && !Self::is_handler_elem(e) && !(Self::is_anim_elem(e) && !Self::is_behavior(e))) || e.pseudo || (e.is_handler && !Self::is_handler_elem(e)) {
                    self.todo("a handler's write to an attached element or a handler");
                    return;
                }
                // A property a state changes keeps its own value beside the states', so the
                // write lands there and the states' slot decides what shows.
                if let Some((i, ov)) = info.overrides.iter().enumerate().find(|(_, ov)| ov.elem == Some(el) && ov.spec.is_some_and(|sp| crate::sema::same_field(sp, spec))) {
                    if spec.sink == Sink::Size {
                        if v.r#ref == Ref::Keyword {
                            let _ = writeln!(o, "{ind}self.dil_rest{i}_mode = SizeMode::{};", if v.text == "content" { "Content" } else { "Fill" });
                        } else {
                            let frac = if Self::has_pct(v) { format!("((({}) - ({})) as f32)", self.with_pct(v, true), self.with_pct(v, false)) } else { "0.0f32".to_string() };
                            let _ = writeln!(o, "{ind}{{ let (dil_frac, dil_off) = ({frac}, ({}) as f32 * c.scale); self.dil_rest{i}_mode = SizeMode::Affine; self.dil_rest{i}_frac = dil_frac; self.dil_rest{i}_off = dil_off; }}", self.with_pct(v, false));
                        }
                    } else if Self::enum_ty(spec).is_some() {
                        let _ = writeln!(o, "{ind}self.dil_rest{i} = {};", self.enum_value(spec, v, k));
                    } else if Self::tri_state(spec) {
                        let _ = writeln!(o, "{ind}self.dil_rest{i} = {};", self.for_field(spec, v, self.ex(v, k)));
                    } else if spec.length {
                        let _ = writeln!(o, "{ind}self.dil_rest{i} = ({}) as f64;", self.length_ex(v, k));
                    } else {
                        let _ = writeln!(o, "{ind}self.dil_rest{i} = {};", self.as_type(v, &Type { kind: spec.ty, ..Type::default() }, k));
                    }
                    if ov.own_slot >= 0 && info.slots[ov.own_slot as usize].breakable {
                        let _ = writeln!(o, "{ind}self.broken.set({g}::{});", self.slot_id(&info.slots[ov.own_slot as usize], info));
                    }
                    let _ = writeln!(o, "{ind}self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[ov.slot as usize], info));
                    return;
                }
                if let Some(st) = self.anim_of(info, el, spec).and_then(|an| self.anim_write(an, e, spec, v, k)) {
                    let _ = writeln!(o, "{ind}{st}");
                } else if spec.sink == Sink::Size {
                    let it = self.item(e);
                    let f = format!("cx.tree.n({it}).{}", spec.field);
                    if v.r#ref == Ref::Keyword {
                        let _ = writeln!(o, "{ind}{f}_mode = SizeMode::{};", if v.text == "content" { "Content" } else { "Fill" });
                    } else {
                        // frac * available + off, split as a binding's is. The value at 0%
                        // once, kept: it is the offset, and the fraction is the value at
                        // 100% less it.
                        let frac = if Self::has_pct(v) { format!("(({}) as f32) - dil_at0", self.with_pct(v, true)) } else { "0.0".to_string() };
                        let _ = writeln!(o, "{ind}{f}_mode = SizeMode::Affine;\n{ind}{{\n{ind}    let dil_at0 = ({}) as f32;\n{ind}    let dil_frac = {frac};\n{ind}    {f}_frac = dil_frac;\n{ind}    {f}_off = dil_at0 * c.scale;\n{ind}}}", self.with_pct(v, false));
                        // pixels of this frame's scale, which no binding gives again
                        let _ = writeln!(o, "{ind}cx.tree.wrote_px({it}, |t, id| &mut t.n(id).{}_off, c.scale);", spec.field);
                    }
                } else if matches!(spec.field, "content_x_to" | "content_y_to") {
                    // a move to there (DIL's Flickable::ContentTo)
                    let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.set_{}({}, dil_v); }}", self.length_ex(v, k), spec.field.trim_end_matches("_to"), self.item(e));
                } else if spec.sink == Sink::DragActive {
                    let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.drag_set_active({}, dil_v); }}", self.ex(v, k), self.item(e));
                } else if spec.sink == Sink::Focus {
                    let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.set_focus({}, dil_v); }}", self.ex(v, k), self.item(e));
                } else if spec.sink == Sink::ImageSrc {
                    let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.set_image_source({}, &dil_v); }}", self.ex(v, k), self.item(e));
                } else if spec.sink == Sink::Accessor && Self::is_anim_elem(e) && matches!(spec.field, "running()" | "paused()") {
                    // `anim.running = true` starts it with what its bindings say now, as
                    // start() does (dilc's anim_refresh before the write)
                    let fresh = if spec.field == "running()" { s.elem.map_or(String::new(), |id| self.anim_refresh(id)) } else { String::new() };
                    let _ = writeln!(o, "{ind}{{ {fresh}let dil_v = {}; cx.tree.anim_set_{}({}, dil_v); }}", self.ex(v, k), spec.field.trim_end_matches("()"), self.item(e));
                } else if let Some(st) = self.text_input_write(e, spec, v, k).or_else(|| self.view_write(e, spec, v, k)).or_else(|| self.painted_write(e, spec, v, k)) {
                    let _ = writeln!(o, "{ind}{st}");
                } else if let Some(dil_word) = self.enum_run(spec, v, k) {
                    let _ = writeln!(o, "{ind}{{ let dil_v = {dil_word}; {} = dil_v; }}", self.place(e, spec.field));
                } else if spec.sink == Sink::FxColor {
                    // an effect keeps its colour as the draw list's 32 bits
                    let _ = writeln!(o, "{ind}{{ let dil_v = ({}).u32(); {} = dil_v; }}", self.ex(v, k), self.place(e, spec.field));
                } else if let Some((_, write, val)) = self.fonts_set(e, spec, v, k) {
                    // a Host's or a FontLoader's source, which is a call (as a binding's is)
                    let _ = writeln!(o, "{ind}{{ let dil_v = {val}; {write}; }}");
                } else if spec.sink != Sink::Field {
                    self.todo(&format!("a handler's write of `{}` ({:?})", spec.name, spec.sink));
                    return;
                } else if spec.length {
                    let place = self.place(e, spec.field);
                    // pixels of this frame's scale, which no binding gives again: followed
                    // when the scale changes
                    let field = place.replace("cx.tree.", "t.").replace(&format!("({})", self.item(e)), "(id)");
                    let _ = writeln!(o, "{ind}{place} = {};\n{ind}cx.tree.wrote_px({}, |t, id| &mut {field}, c.scale);", self.length_ex(v, k), self.item(e));
                } else if spec.field == "current_index" && self.item_kind(e) == "StackLayout" {
                    let _ = writeln!(o, "{ind}{{ let dil_v = {}; cx.tree.set_stack_index({}, dil_v); }}", self.for_field(spec, v, self.ex(v, k)), self.item(e));
                } else {
                    let _ = writeln!(o, "{ind}{} = {};", self.place(e, spec.field), self.for_field(spec, v, self.ex(v, k)));
                }
                // ...and so is the binding the instance's own component gives its root: the
                // write took the property over, as one written on the instance does.
                if let Some(ci) = e.instance_of
                    && self.f.components[ci.idx()].root_given.iter().any(|n| n == spec.name)
                {
                    let _ = writeln!(o, "{ind}let _ = {};", self.inst_do(e, &format!("k.given[{}::GIVEN_{}] = true", self.inst_type(e), Self::given_id(spec.name))));
                }
                // Whatever reads the property hears about the write, and a binding the
                // write replaces is not evaluated again. By field, as sema pairs them.
                for a in &e.props {
                    let same = a.name == spec.name || a.spec.is_some_and(|sp| sp.sink == spec.sink && sp.field == spec.field);
                    if !same || a.slot < 0 {
                        continue;
                    }
                    let sl = &info.slots[a.slot as usize];
                    let id = self.slot_id(sl, info);
                    if sl.breakable {
                        let row = if e.owning_repeat.is_some() { self.scope_path(e) } else { "self.".to_string() };
                        let _ = writeln!(o, "{ind}{row}broken.set({g}::{id});");
                    }
                    // (a copy's slot is dirty in its row)
                    let row = if e.owning_repeat.is_some() { self.scope_path(e) } else { "self.".to_string() };
                    let _ = writeln!(o, "{ind}{row}dirty.or_sparse({g}::MASKS[{g}::{id}]);");
                    break;
                }
            }
            // DelegateModel.inSelected = ...
            Target::DelegateGroup => match (s.elem.map(|b| self.el(b)), s.value.as_deref()) {
                (Some(b), Some(v)) => {
                    let st = self.dm_write(b, s.group_bit, &self.ex(v, k));
                    let _ = writeln!(o, "{ind}{st}");
                    o.push_str(&self.sf_after(info, ind));
                }
                _ => {
                    self.todo("a group of no DelegateModel");
                }
            },
            // ListView.delayRemove: the view holds the copy while it is set
            Target::ViewDelay => match (s.elem.map(|b| self.el(b)), s.value.as_deref()) {
                (Some(b), Some(v)) if b.parent.is_some() => {
                    let st = self.view_delay_write(b, &self.ex(v, k));
                    let _ = writeln!(o, "{ind}{st}");
                }
                _ => {
                    self.todo("delayRemove of no view");
                }
            },
            // through an element value: a Window's title, place, size... (DIL's
            // dil::window_set / window_set_title)
            Target::Through => match (s.target.as_deref().and_then(|t| t.a.first().map(|b| (t, b))), s.value.as_deref()) {
                (Some((t, b)), Some(v)) => {
                    let (b, v) = (self.ex(b, k), self.ex(v, k));
                    if t.ref_what == b't' {
                        let _ = writeln!(o, "{ind}rdil_ui::window::set_title(cx, {b}, &({v}));");
                    } else {
                        let _ = writeln!(o, "{ind}rdil_ui::window::set(cx, {b}, '{}', ({v}) as f64);", t.ref_what as char);
                    }
                }
                _ => {
                    self.todo("a write through no element value");
                }
            },
            _ => {
                self.todo(&format!("an assignment of this kind ({:?})", s.tgt));
            }
        }
    }

    fn prop_field(&self, name: &str) -> String {
        snake(name)
    }

    /// A length: evaluated in dp, scaled once. Into the item's geometry, which is f32 where
    /// a .dil's real is an f64.
    fn length_ex(&self, e: &Expr, k: Ek) -> String {
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        format!("(({}) * (c.scale as f64)) as f32", self.as_type(e, &real, k.scaled()))
    }

    /// A width:/height: expression with each percentage literal read either as its
    /// fraction (50% -> 0.5) or as 0. Evaluated in dp and left unscaled.
    fn has_pct(e: &Expr) -> bool {
        (e.kind == ExprKind::Number && e.unit == Unit::Percent) || e.a.iter().any(Self::has_pct)
    }

    fn with_pct(&self, e: &Expr, as_fraction: bool) -> String {
        let saved = self.pct_unit.replace(as_fraction);
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        let s = self.as_type(e, &real, Ek { length: true });
        self.pct_unit.set(saved);
        s
    }

    /// `s`, the Rust for `v`, as the runtime's field `spec` holds it: a real is an f64 to
    /// the .dil and an f32 to the runtime.
    fn for_field(&self, spec: &PropSpec, v: &Expr, s: String) -> String {
        // (Drag.mimeData is a .dil map; the runtime keeps pairs)
        if spec.field == "drag->mime_data" {
            return format!("({s}).into_iter().collect::<Vec<_>>()");
        }
        if let Some(converted) = self.value_for_field(spec, &s) {
            return converted;
        }
        if spec.ty == TypeKind::Real && matches!(v.ty.kind, TypeKind::Real | TypeKind::Int) {
            return format!("({s}) as f32");
        }
        // Layout.fillWidth: 1, 0, or -1 while unwritten
        // ...and LayoutMirroring.enabled likewise
        if matches!(spec.field, "layout->fill_w" | "layout->fill_h" | "mirror") {
            return format!("({s}) as i8");
        }
        s
    }

    // ---- the constructor ----

    fn size_enum(m: SizeMode) -> &'static str {
        match m {
            SizeMode::Affine => "SizeMode::Affine",
            SizeMode::Content => "SizeMode::Content",
            SizeMode::Fill => "SizeMode::Fill",
        }
    }

    /// The runtime's type for an enum a state can change, kept as the field is (dilc's
    /// ov_family).
    fn enum_ty(spec: &PropSpec) -> Option<&'static str> {
        Self::enum_type(spec.sink)
    }

    /// One side's padding or margin read (px): never given, it is what all four sides have
    /// (dilc's side_read).
    fn side_read(&self, e: &Element, spec: &PropSpec) -> Option<String> {
        if spec.sink != Sink::Field || spec.ty != TypeKind::Real {
            return None;
        }
        let (group, f) = spec.field.rsplit_once("->").map_or(("", spec.field), |(g, f)| (g, f));
        let (_, what) = f.split_once('_').filter(|(side, _)| matches!(*side, "left" | "right" | "top" | "bottom"))?;
        let all = match what {
            "padding" => "padding",
            "margin" => "margins",
            _ => return None,
        };
        let all = if group.is_empty() { all.to_string() } else { format!("{group}->{all}") };
        let (v, all) = (self.place(e, spec.field), self.place(e, &all));
        Some(format!("{{ let dil_v = {v}; if dil_v > rdil_ui::item::UNSET_MARGIN {{ dil_v }} else {{ {all} }} }}"))
    }

    /// What the runtime keeps in another form than the .dil's, read back as the .dil's: an
    /// enum as its word, an effect's 32 bits as a colour, whether a drag is on.
    fn sink_read(&self, e: &Element, spec: &PropSpec) -> Option<String> {
        if crate::sema::enum_family(spec.sink).is_some() {
            // (an Accessible.role nothing wrote is None, and reading it makes no node)
            if let Some(f) = spec.field.strip_prefix("accessible->") {
                return Self::enum_read(spec, &format!("cx.tree.accessible({}).map(|dil_a| dil_a.{f}).unwrap_or_default()", self.item(e)));
            }
            return Self::enum_read(spec, &self.place(e, spec.field));
        }
        match spec.sink {
            Sink::FxColor => Some(format!("Color::new({})", self.place(e, spec.field))),
            Sink::DragActive => Some(self.place(e, "drag_attached_active()")),
            // (read as answered, not as written: what sema reads directly too)
            Sink::Field => match spec.field {
                "layout->fill_w" => Some(format!("cx.tree.n({}).layout_fill_w()", self.item(e))),
                "layout->fill_h" => Some(format!("cx.tree.n({}).layout_fill_h()", self.item(e))),
                "mirror" => Some(format!("cx.tree.n({}).mirrored()", self.item(e))),
                _ => None,
            },
            _ => None,
        }
    }

    /// One of an enum's words as the runtime's value.
    fn enum_word(sink: Sink, word: &str) -> String {
        match sink {
            Sink::AlignEnum => Self::align_enum(word),
            Sink::TWrapEnum => match word {
                "WordWrap" => "Wrap::Word",
                "WrapAnywhere" => "Wrap::Anywhere",
                "Wrap" => "Wrap::WordOrAny",
                _ => "Wrap::None",
            },
            _ => match word {
                "ElideLeft" => "Elide::Left",
                "ElideMiddle" => "Elide::Middle",
                "ElideMiddleStart" => "Elide::MiddleStart",
                "ElideMiddleEnd" => "Elide::MiddleEnd",
                "ElideRight" => "Elide::Right",
                _ => "Elide::None",
            },
        }
        .to_string()
    }

    /// An enum's value from what a state or a handler writes: its word, written out, or one
    /// worked out while running through the family's mapper (dilc's enum_value).
    fn enum_value(&self, spec: &PropSpec, v: &Expr, k: Ek) -> String {
        if let Some(fam) = crate::sema::enum_family(spec.sink)
            && crate::sema::tail::enum_literal_form(v, fam)
        {
            let word = crate::sema::tail::enum_word_of(fam, &v.text);
            if let Some(value) = Self::enum_runtime(spec.sink, &word).filter(|_| !word.is_empty()) {
                return value;
            }
        }
        self.enum_run(spec, v, k).unwrap_or_else(|| Self::enum_first(spec.sink))
    }

    fn align_enum(s: &str) -> &'static str {
        match s {
            "center" => "Align::Center",
            "end" => "Align::End",
            "stretch" => "Align::Stretch",
            "justify" => "Align::Justify",
            _ => "Align::Start",
        }
    }

    /// Whether KeyNavigation hears a key before Keys does, where both come after the item:
    /// the one the element writes first hears a key first (dilc's keynav_before_keys).
    fn keynav_before_keys(e: &Element) -> bool {
        let far = (i32::MAX, i32::MAX);
        let (mut keys, mut nav) = (far, far);
        for a in e.props.iter().filter(|a| a.value.is_some()) {
            let at = (a.loc.line, a.loc.col);
            if a.name.starts_with("Keys.") && at < keys {
                keys = at;
            }
            if a.name.starts_with("KeyNavigation.") && at < nav {
                nav = at;
            }
        }
        for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Keys) {
            let at = (h.loc.line, h.loc.col);
            if at < keys {
                keys = at;
            }
        }
        keys != far && nav != far && nav < keys
    }

    /// Which of two elements is worked out later: the one inside the other, else the
    /// earlier in the file (dilc's implied_nav_later).
    fn implied_nav_later(&self, a: ElemId, b: ElemId) -> bool {
        let path = |mut at: ElemId| {
            let mut p = vec![at];
            while let Some(up) = self.el(at).parent {
                p.push(up);
                at = up;
            }
            p.reverse();
            p
        };
        let (pa, pb) = (path(a), path(b));
        let mut i = 0;
        while i < pa.len() && i < pb.len() && pa[i] == pb[i] {
            i += 1;
        }
        if i == pa.len() || i == pb.len() {
            return pa.len() > pb.len(); // the one inside the other is later
        }
        if i == 0 {
            return false;
        }
        // side by side under pa[i - 1]: the earlier in the file is later
        for &ch in &self.el(pa[i - 1]).children {
            if ch == pa[i] {
                return true;
            }
            if ch == pb[i] {
                return false;
            }
        }
        false
    }

    /// What reaches the part of the runtime that emits `e`'s signals, for the elements whose
    /// signals are emitted.
    fn signal_part(e: &Element) -> Option<&'static str> {
        if e.instance_of.is_some() {
            return None;
        }
        match e.kind.as_str() {
            _ if Self::is_anim_elem(e) => Some("an"),
            "MouseArea" => Some("area"),
            "MultiPointTouchArea" => Some("tarea"),
            "Shortcut" => Some("sc"),
            "TextInput" | "TextEdit" => Some("edit"),
            "Text" => Some("txt"),
            "DropArea" => Some("dropa"),
            "Canvas" => Some("cnv"),
            "Loader" | "Host" => Some("ldr"),
            k if e.is_handler => Self::handler_part(k).map(|p| p.1),
            _ => None,
        }
    }

    // ---- animation elements ----

    /// How one is made, for the kinds written out so far.
    fn anim_make(kind: &str) -> Option<&'static str> {
        Some(match kind {
            "SequentialAnimation" => "Animation::sequential()",
            "ParallelAnimation" | "Transition" => "Animation::parallel()",
            "PauseAnimation" => "Animation::pause(250.0)",
            "AnchorAnimation" => "Animation::anchor()",
            "ParentAnimation" => "Animation::parent_animation()",
            "ScriptAction" | "PropertyAction" => "Animation::action(None)",
            "NumberAnimation" => "Animation::property(PropertyAnimation::number())",
            "ColorAnimation" => "Animation::property(PropertyAnimation::color())",
            "RotationAnimation" => "Animation::property(PropertyAnimation::rotation())",
            "SpringAnimation" => "Animation::property(PropertyAnimation::spring())",
            "SmoothedAnimation" => "Animation::property(PropertyAnimation::smoothed())",
            _ => return None,
        })
    }

    /// An animation written as an element: a member of the component, not an item.
    fn is_anim_elem(e: &Element) -> bool {
        e.attached_as == "animation" && !e.pseudo && e.instance_of.is_none() && Self::anim_make(&e.kind).is_some()
    }

    /// One at the top of its tree: the component ticks it.
    fn anim_top(&self, e: &Element) -> bool {
        Self::is_anim_elem(e) && e.view_role == 0 && !e.parent.is_some_and(|p| Self::is_anim_elem(self.el(p)) || self.el(p).attached_as == "behavior")
    }

    /// `fields`, for `Tree::anim_set_fast`: 1 rotation, 2 opacity, 4 scale (dilc's
    /// fast_field).
    fn fast_field(name: &str) -> u8 {
        match name {
            "opacity" => 2,
            "scale" => 4,
            _ => 1,
        }
    }

    /// A `transform:` entry's own number -- a Translate's x or y, a Rotation's angle, a
    /// Scale's xScale or yScale -- is drawn and never laid out, as an item's rotation is:
    /// its bits as fast_field()'s, or 0 for anything else.
    fn fast_step(e: &Element, f: &str) -> u8 {
        if e.parent.is_none() {
            return 0;
        }
        match (e.kind.as_str(), f) {
            ("Translate", "dx" | "dy" | "x" | "y") => 1,
            ("Rotation", "angle") => 1,
            ("Scale", "sx" | "sy" | "xScale" | "yScale") => 4,
            _ => 0,
        }
    }

    /// What a fast frame moves for a write to `e`: the item, or for a `transform:` entry
    /// the item it belongs to.
    fn fast_owner(&self, e: &'a Element) -> &'a Element {
        match e.parent {
            Some(p) if matches!(e.kind.as_str(), "Translate" | "Rotation" | "Scale") => self.el(p),
            _ => e,
        }
    }

    /// The slots writing `p` dirties, when every one is a binding of a plain item's
    /// rotation, scale or opacity that no handler can break; None otherwise, or when
    /// nothing is drawn from it.
    fn fast_readers<'i>(&self, info: &'i Info, p: &crate::ast::PropDecl) -> Option<Vec<&'i Slot>> {
        let m = info.masks.get(usize::try_from(p.slot).ok()?)?;
        let mut out = Vec::new();
        for (k, sl) in info.slots.iter().enumerate() {
            if k as i32 == p.slot || (k >> 6) >= m.len() || (m[k >> 6] >> (k & 63)) & 1 == 0 {
                continue;
            }
            let (Some(el), Some((ae, ai))) = (sl.elem, sl.assign) else { return None };
            let e = self.el(el);
            if e.instance_of.is_some() || e.owning_repeat.is_some() || e.pseudo || sl.breakable || sl.state_ov >= 0 || sl.is_bind || sl.geometry || sl.is_prop || sl.source {
                return None;
            }
            let n = self.el(ae).props[ai as usize].name.as_str();
            if Self::fast_step(e, n) == 0 && !matches!(n, "rotation" | "scale" | "opacity") {
                return None;
            }
            if !sl.deps.contains(&p.slot) {
                return None; // reached through another slot, which is not one of these
            }
            out.push(sl);
        }
        if out.is_empty() { None } else { Some(out) }
    }

    /// An animation that does nothing but turn, scale or fade items, which runs in fast
    /// frames (rdil-ui's fast.rs): a NumberAnimation or a RotationAnimation -- an Animator
    /// is one -- that nothing holds (no group, Behavior or Transition), every property it
    /// moves an item's rotation, scale or opacity, and none of them followed by a
    /// Behavior. Or one hop away: the component's own number, every slot writing it
    /// dirties being a binding of a plain item's rotation, scale or opacity that no
    /// handler can break -- the fast writer then runs those bindings itself. The fields
    /// it moves, or None (dilc's fast_anim).
    fn fast_anim(&self, info: &Info, e: &Element) -> Option<u8> {
        if e.kind != "NumberAnimation" && e.kind != "RotationAnimation" {
            return None;
        }
        if !self.anim_top(e) || e.owning_repeat.is_some() || e.in_transition || e.view_top.is_some() || e.anim_props.is_empty() {
            return None;
        }
        let mut f = 0u8;
        for r in &e.anim_props {
            if r.view >= 0 || r.ov >= 0 || r.behavior.is_some() || r.inst.is_some() {
                return None;
            }
            if let Some(pr) = r.prop {
                let p = crate::sema::members::prop_decl(self.f, pr);
                if (r.ty != b'r' && r.ty != b'i') || info.anims.iter().any(|a| a.prop == Some(pr)) || self.changed_handler(info, Some(pr)) {
                    return None;
                }
                // Saved (`persist`) or linked (`<=>`): both are looked at in a full frame only.
                if p.persist || p.linked.is_some() {
                    return None;
                }
                for sl in self.fast_readers(info, p)? {
                    let (el, (ae, ai)) = (sl.elem?, sl.assign?);
                    let n = self.el(ae).props[ai as usize].name.as_str();
                    let step = Self::fast_step(self.el(el), n);
                    f |= if step != 0 { step } else { Self::fast_field(n) };
                }
                continue;
            }
            let (el, spec) = (r.elem?, r.spec?);
            let step = Self::fast_step(self.el(el), spec.field);
            if spec.sink != Sink::Field || (step == 0 && !matches!(spec.field, "rotation" | "scale" | "opacity")) {
                return None;
            }
            if self.anim_of(info, el, spec).is_some() {
                return None;
            }
            f |= if step != 0 { step } else { Self::fast_field(spec.field) };
        }
        Some(f)
    }

    /// The component's own properties a fast animation moves (one hop): what a holder
    /// reading one tells it through `dil_heard`.
    fn fast_props(&self, info: &Info) -> Vec<crate::ast::PropRef> {
        let mut out = Vec::new();
        for e in info.elements.iter().map(|&el| self.el(el)).filter(|e| self.fast_anim(info, e).is_some()) {
            for pr in e.anim_props.iter().filter_map(|r| r.prop) {
                if !out.contains(&pr) {
                    out.push(pr);
                }
            }
        }
        out
    }

    /// A fast animation's write in a fast frame: what it writes is an item's rotation,
    /// scale or opacity, and instead of marking the item for repaint it tells the tree it
    /// moved (dilc's anim_store with `fast`).
    fn fast_store(&self, info: &Info, mask: &str, r: &crate::ast::AnimRef, val: &str) -> String {
        let g = format!("{}_g", snake(&self.comp_of(info).name));
        let said = format!("self.dirty.or_mask(&{g}::{mask});");
        if let Some(pr) = r.prop {
            let p = crate::sema::members::prop_decl(self.f, pr);
            let field = self.prop_field(&p.name);
            let mut st = format!("let dil_n: {} = {val}; if self.{field} != dil_n {{ self.{field} = dil_n; {said} }}", self.rust_type(&p.ty));
            // Read by a holder (dil_heard, when it made this instance): what reads it there
            // runs only in a full frame, so one is asked for.
            let _ = write!(st, " if self.dil_heard_{} {{ cx.tree.want_next_frame(); }}", field.trim_start_matches("r#"));
            // A fast frame runs the bindings drawn from it here: no flush runs.
            for sl in self.fast_readers(info, p).unwrap_or_default() {
                if let Some(stmt) = self.slot_stmt(sl, info) {
                    let _ = write!(st, " {}", stmt.plain());
                }
                if let Some(el) = sl.elem {
                    let _ = write!(st, " cx.tree.fast_touch({});", self.item(self.fast_owner(self.el(el))));
                }
            }
            return st;
        }
        let (Some(el), Some(spec)) = (r.elem, r.spec) else { return self.todo("an animation of nothing") };
        let e = self.el(el);
        format!("let dil_n = {val}; {} = dil_n; {said} cx.tree.fast_touch({});", self.place(e, spec.field), self.item(self.fast_owner(e)))
    }

    /// `Behavior { }` itself: whether it is on.
    fn is_behavior(e: &Element) -> bool {
        e.attached_as == "behavior" && !e.pseudo
    }

    /// The slots that write a property an animation moves: its own binding and a state's
    /// slot (dilc's anim_writers).
    fn anim_writers(&self, r: &crate::ast::AnimRef) -> Vec<i32> {
        if r.inst.is_some() {
            return Vec::new(); // its setter does this
        }
        if let Some(p) = r.prop {
            return vec![crate::sema::members::prop_decl(self.f, p).slot];
        }
        let (Some(el), Some(spec)) = (r.elem, r.spec) else { return Vec::new() };
        let e = self.el(el);
        let mut w: Vec<i32> = e.props.iter().filter(|a| a.slot >= 0 && a.spec.is_some_and(|sp| sp.field == spec.field)).map(|a| a.slot).collect();
        w.extend(e.state_slots.iter().filter(|st| st.0.field == spec.field).map(|st| st.1));
        if let Some(info) = self.cur_info() {
            w.extend(info.slots.iter().filter(|s| s.is_bind && s.elem.is_some_and(|b| self.el(b).bind_elem == Some(el) && self.el(b).bind_spec.is_some_and(|sp| sp.field == spec.field))).map(|s| s.index));
        }
        w
    }

    /// What reads each property an animation moves, and none of what writes it: a binding
    /// under an animation is left in place.
    fn anim_readers(&self, info: &Info, r: &crate::ast::AnimRef) -> Vec<u64> {
        let w = self.anim_writers(r);
        let mut m = vec![0u64; info.words.max(1) as usize];
        for &sl in w.iter().filter(|&&sl| sl >= 0) {
            for (k, word) in info.masks[sl as usize].iter().enumerate() {
                if let Some(x) = m.get_mut(k) {
                    *x |= *word;
                }
            }
        }
        for &sl in w.iter().filter(|&&sl| sl >= 0) {
            if let Some(x) = m.get_mut((sl >> 6) as usize) {
                *x &= !(1u64 << (sl & 63));
            }
        }
        m
    }

    /// `val` -- in dp for a length, a Color for a colour -- into what `r` names, from the
    /// component (dilc's anim_store).
    fn anim_store(&self, info: &Info, mask: &str, r: &crate::ast::AnimRef, val: &str) -> String {
        let g = format!("{}_g", snake(&self.comp_of(info).name));
        let said = format!("self.dirty.or_mask(&{g}::{mask});");
        if let (Some(ip), Some(el)) = (r.inst, r.elem) {
            // its setter dirties what inside reads it
            let p = crate::sema::members::prop_decl(self.f, ip);
            return format!("let dil_n: {} = {val}; let _ = {};", self.rust_type(&p.ty), self.inst_do(self.el(el), &format!("k.set_{}(cx, c, dil_n.clone())", snake(&p.name).trim_start_matches("r#"))));
        }
        if let Some(pr) = r.prop {
            let p = crate::sema::members::prop_decl(self.f, pr);
            let field = self.prop_field(&p.name);
            let follow = info.anims.iter().find(|a| a.prop == Some(pr)).map_or(String::new(), |a| format!(" {}.set(&mut cx.tree, dil_n);", Self::anim_var(a)));
            let watched = if self.changed_handler(info, Some(pr)) && p.slot >= 0 { format!(" self.changed.set({g}::{});", self.slot_id(&info.slots[p.slot as usize], info)) } else { String::new() };
            return format!("let dil_n: {} = {val};{follow} if self.{field} != dil_n {{ self.{field} = dil_n; {said}{watched} }}", self.rust_type(&p.ty));
        }
        let (Some(el), Some(spec)) = (r.elem, r.spec) else { return self.todo("an animation of nothing") };
        let e = self.el(el);
        let it = self.item(e);
        let an = self.anim_of(info, el, spec);
        let mut st = String::new();
        if spec.sink == Sink::Size {
            let f = format!("cx.tree.n({it}).{}", spec.field);
            let _ = write!(st, "let dil_d: f32 = {val}; {f}_mode = SizeMode::Affine; {f}_frac = 0.0; {f}_off = dil_d * c.scale;");
            if let Some(a) = an {
                let _ = write!(st, " {}.set(&mut cx.tree, 0.0, dil_d as f64);", Self::anim_var(a));
            }
        } else {
            let place = self.place(e, spec.field);
            let _ = write!(st, "let dil_n = {val}; {place} = {};", if spec.length { "dil_n * c.scale" } else { "dil_n" });
            if let Some(a) = an {
                let _ = write!(st, " {}.set(&mut cx.tree, dil_n{});", Self::anim_var(a), if spec.ty == TypeKind::Color { "" } else { " as f64" });
            }
        }
        let _ = write!(st, " {said}");
        if spec.geometry {
            let _ = write!(st, " self.st.layout_dirty.set(true); cx.tree.relayout({it});");
        } else {
            let _ = write!(st, " cx.tree.repaint({});", self.drawn_item(e));
        }
        st
    }

    /// What an animation's floats are, as the value of what `r` names.
    fn anim_value(&self, r: &crate::ast::AnimRef) -> String {
        if let Some(ip) = r.inst {
            return match crate::sema::members::prop_decl(self.f, ip).ty.kind {
                TypeKind::Color => "premul_join(v)".to_string(),
                TypeKind::Int => "round_i(v[0] as f64)".to_string(),
                _ => "v[0] as f64".to_string(),
            };
        }
        let kind = match (r.prop, r.spec) {
            (Some(p), _) => crate::sema::members::prop_decl(self.f, p).ty.kind,
            (None, Some(sp)) => sp.ty,
            _ => TypeKind::Real,
        };
        match (kind, r.prop.is_some()) {
            (TypeKind::Color, _) => "premul_join(v)".to_string(),
            (TypeKind::Int, _) => "round_i(v[0] as f64)".to_string(),
            (_, true) => "v[0] as f64".to_string(),
            _ => "v[0]".to_string(),
        }
    }

    /// Where what `r` names is, as an animation's floats (dilc's anim_load).
    fn anim_load(&self, r: &crate::ast::AnimRef) -> String {
        if let (Some(ip), Some(el)) = (r.inst, r.elem) {
            let p = crate::sema::members::prop_decl(self.f, ip);
            let get = self.inst_read(self.el(el), &format!("k.{}()", snake(&p.name)));
            return if p.ty.kind == TypeKind::Color { format!("premul_split({get})") } else { format!("[{get} as f32, 0.0, 0.0, 0.0]") };
        }
        if let Some(p) = r.prop {
            let p = crate::sema::members::prop_decl(self.f, p);
            let field = self.prop_field(&p.name);
            return if p.ty.kind == TypeKind::Color { format!("premul_split(self.{field})") } else { format!("[self.{field} as f32, 0.0, 0.0, 0.0]") };
        }
        let (Some(el), Some(spec)) = (r.elem, r.spec) else { return "[0.0; 4]".to_string() };
        let e = self.el(el);
        if spec.sink == Sink::Size {
            return format!("[cx.tree.frame({}).{} / c.scale, 0.0, 0.0, 0.0]", self.item(e), spec.field);
        }
        let place = self.place(e, spec.field);
        match (spec.ty, spec.length) {
            (TypeKind::Color, _) => format!("{{ let dil_c = {place}; premul_split(dil_c) }}"),
            (_, true) => format!("[{place} / c.scale, 0.0, 0.0, 0.0]"),
            _ => format!("[{place} as f32, 0.0, 0.0, 0.0]"),
        }
    }

    /// An animation started here begins with what its bindings say now (dilc's
    /// anim_refresh): the slots written inside it, recomputed.
    fn anim_refresh(&self, anim: ElemId) -> String {
        let Some(info) = self.cur_info() else { return String::new() };
        let mut out = String::new();
        for sl in &info.slots {
            let (Some(_), Some(el)) = (sl.assign, sl.elem) else { continue };
            if sl.is_prop || sl.is_bind || sl.source || sl.deps.is_empty() {
                continue;
            }
            let mut at = Some(el);
            let mut inside = false;
            while let Some(x) = at {
                if x == anim {
                    inside = true;
                    break;
                }
                at = self.el(x).parent;
            }
            if !inside {
                continue;
            }
            let Some(st) = self.slot_stmt(sl, info) else { continue };
            // one a handler has replaced keeps what it was given
            if sl.breakable {
                let _ = write!(out, "if !self.broken.test({}_g::{}) {{ {} }} ", snake(&self.comp_of(info).name), self.slot_id(sl, info), st.plain());
            } else {
                let _ = write!(out, "{} ", st.plain());
            }
        }
        out
    }

    // ---- states ----

    /// The Info of the component being written.
    fn cur_info(&self) -> Option<&'a Info> {
        let name = self.cur_name.borrow();
        self.infos.iter().find(|i| i.comp.is_some_and(|c| self.f.components[c.idx()].name == *name))
    }

    /// `Binding { on: band.color; value: ...; when: ... }`. While `when` holds it writes
    /// `value`; otherwise it writes back what the element says itself, so the restore is
    /// exact and happens in the same frame. It depends on the slot it overrides, so it
    /// lands after it and re-applies whenever that recomputes.
    fn bind_stmt(&self, info: &Info, s: &Slot, k: Ek) -> Option<String> {
        let b = self.el(s.elem?);
        let of = |name: &str| b.props.iter().find(|a| a.name == name).and_then(|a| a.value.as_deref());
        let (val, when) = (of("value")?, of("when")?);
        if let Some(pr) = b.bind_prop {
            // On the component's own property or alias: its setter while `when` holds, and
            // the value it had when the Binding took it given back when `when` stops
            // (RestoreBindingOrValue).
            let p = crate::sema::members::prop_decl(self.f, pr);
            let (f, n, set) = (self.prop_field(&p.name), format!("self.dil_bind{}", s.index), format!("self.set_{}", snake(&p.name).trim_start_matches("r#")));
            let copy = if p.ty.kind == TypeKind::String { ".clone()" } else { "" };
            let now = if p.is_alias { format!("self.{f}(cx, c)") } else { format!("self.{f}{copy}") };
            return Some(format!(
                "{{ if {} {{ if !{n}_on {{ {n}_on = true; {n}_was = {now}; }} let dil_v = {}; {set}(cx, c, dil_v); }} else if {n}_on {{ {n}_on = false; let dil_v = {n}_was{copy}; {set}(cx, c, dil_v); }} }}",
                self.cond(when),
                self.as_type(val, &p.ty, k)
            ));
        }
        let (on_id, spec) = (b.bind_elem?, b.bind_spec?);
        let on = self.el(on_id);
        let rest = on.props.iter().find(|a| a.spec.is_some_and(|sp| crate::sema::same_field(sp, spec))).and_then(|a| a.value.as_deref())?;
        let an = self.anim_of(info, on_id, spec);
        let write = |src: &Expr| an.and_then(|an| self.anim_write(an, on, spec, src, k)).unwrap_or_else(|| self.plain_write(on, spec, src, k));
        Some(format!("{{ if {} {{ {} }} else {{ {} }} }}", self.cond(when), write(val), write(rest)))
    }

    /// The slot of a `Binding` over this property, or -1 (dilc's binding_slot).
    fn binding_slot(&self, info: &Info, e: ElemId, spec: &PropSpec) -> i32 {
        info.slots.iter().find(|s| s.is_bind && s.elem.is_some_and(|b| self.el(b).bind_elem == Some(e) && self.el(b).bind_spec.is_some_and(|sp| sp.field == spec.field))).map_or(-1, |s| s.index)
    }

    /// ParentChange: the container each state puts the element in, and its own (dilc's
    /// parent_stmt, for one no ParentAnimation takes through a `via`).
    fn parent_stmt(&self, info: &Info, s: &Slot) -> Option<String> {
        let po = info.parent_ovs.get(s.parent_ov as usize)?;
        let m = info.machines.get(usize::try_from(po.machine).ok()?)?;
        let el = po.elem?;
        let e = self.el(el);
        let state = crate::sema::members::prop_decl(self.f, m.prop?);
        let it = self.item(e);
        let mut r = format!("let (dil_to, dil_at): (ItemId, i32) = match self.{} {{ ", self.prop_field(&state.name));
        for (st, to) in &po.parents {
            let name = &self.f.elem(st.elem).states[st.index as usize].name;
            let _ = write!(r, "{}::{} => ({}, -1), ", m.enum_name, Self::enum_item(name), self.item(self.el(*to)));
        }
        let _ = write!(r, "_ => ({}, {}), }}; ", self.item(self.el(e.parent?)), e.home_index);
        // An x or a y a transition moves: its follower is in the old parent's terms until
        // it is told the difference.
        let xy: Vec<&crate::sema::info::StateOverride> = info.overrides.iter().filter(|ov| ov.elem == Some(el) && ov.inst.is_none() && ov.anim >= 0 && ov.spec.is_some_and(|sp| sp.name == "x" || sp.name == "y")).collect();
        if !xy.is_empty() {
            let _ = write!(r, "let dil_was = cx.tree.transit_home({it}).or(cx.tree.get({it}).and_then(|n| n.parent)); ");
        }
        if po.routes.is_empty() {
            let _ = write!(r, "cx.tree.move_item({it}, dil_to, dil_at); ");
        } else {
            // through a ParentAnimation's `via`, while the transition that has one runs
            let _ = write!(r, "cx.tree.transit_drop({it}); let dil_routed = match self.{}_trans {{ ", m.prefix);
            for (li, pa) in &po.routes {
                let _ = write!(r, "{li} => cx.tree.parent_anim_route({}, {it}, dil_to, dil_at), ", self.item(self.el(*pa)));
            }
            let _ = write!(r, "_ => false }}; if !dil_routed {{ cx.tree.move_item({it}, dil_to, dil_at); }} ");
        }
        if !xy.is_empty() {
            let _ = write!(r, "if let Some(dil_was) = dil_was.filter(|w| *w != dil_to) {{ let (dil_a, dil_b) = (cx.tree.child_origin(dil_was), cx.tree.child_origin(dil_to)); ");
            for ov in xy {
                let (an, axis) = (Self::anim_var(&info.anims[ov.anim as usize]), ov.spec.map_or("x", |sp| sp.name));
                let _ = write!(r, "{an}.shift((dil_a.{axis} - dil_b.{axis}) / c.scale); cx.tree.n({it}).{axis} = {an}.current() * c.scale; ");
            }
            r.push_str("} ");
        }
        Some(format!("{{ {r}}}"))
    }

    /// An edge whose line is chosen while running: DIL's AnchorPick, written as which of
    /// the lines the edge may follow it follows now (none when out of range).
    fn anchor_pick(&self, e: &Element, field: &str, index: String) -> String {
        const EDGES: [&str; 7] = ["left", "right", "hcenter", "top", "bottom", "vcenter", "baseline"];
        let i = field.strip_prefix("anchors->pick[").and_then(|w| w.trim_end_matches(']').parse::<usize>().ok()).unwrap_or(0).min(6);
        let it = self.item(e);
        let mut arms = String::new();
        for (k, ae) in e.anchor_choices[i].iter().enumerate() {
            let Some(te) = ae.target.map(|t| self.el(t)) else { continue };
            let line = match ae.line {
                b'l' => "Left",
                b'r' => "Right",
                b'h' => "HCenter",
                b't' => "Top",
                b'b' => "Bottom",
                b'v' => "VCenter",
                _ => "Baseline",
            };
            let to = self.anchor_target(e, te);
            let _ = write!(arms, "{k} => AnchorRef {{ item: {to}, line: AnchorLine::{line} }}, ");
        }
        format!("{{ let dil_v = match {index} {{ {arms}_ => AnchorRef::default() }}; cx.tree.anchors({it}).{} = dil_v; }}", EDGES[i])
    }

    /// AnchorChanges: the seven edges each state gives the element, and its own (dilc's
    /// anchor_stmt).
    fn anchor_stmt(&self, info: &Info, s: &Slot) -> Option<String> {
        const EDGES: [&str; 7] = ["left", "right", "hcenter", "top", "bottom", "vcenter", "baseline"];
        let ao = info.anchor_ovs.get(s.anchor_ov as usize)?;
        let m = info.machines.get(usize::try_from(ao.machine).ok()?)?;
        let e = self.el(ao.elem?);
        let state = crate::sema::members::prop_decl(self.f, m.prop?);
        let it = self.item(e);
        let edges = |set: &[crate::ast::AnchorEdge]| {
            let mut r = String::new();
            for (i, ae) in set.iter().enumerate().take(7) {
                // an edge chosen while running is its binding's or its handler's, unless
                // this state names a line for it
                if e.anchor_dyn[i] && ae.target.is_none() {
                    continue;
                }
                let to = match ae.target.map(|t| self.el(t)) {
                    Some(te) => {
                        let line = match ae.line {
                            b'l' => "Left",
                            b'r' => "Right",
                            b'h' => "HCenter",
                            b't' => "Top",
                            b'b' => "Bottom",
                            b'v' => "VCenter",
                            _ => "Baseline",
                        };
                        let item = self.anchor_target(e, te);
                        format!("AnchorRef {{ item: {item}, line: AnchorLine::{line} }}")
                    }
                    None => "AnchorRef::default()".to_string(),
                };
                let _ = write!(r, "cx.tree.anchors({it}).{} = {to}; ", EDGES[i]);
            }
            r
        };
        let mut r = format!("match self.{} {{ ", self.prop_field(&state.name));
        for (st, set) in &ao.sets {
            let name = &self.f.elem(st.elem).states[st.index as usize].name;
            let _ = write!(r, "{}::{} => {{ {}}} ", m.enum_name, Self::enum_item(name), edges(set));
        }
        let _ = write!(r, "_ => {{ {}}} }}", edges(&e.anchor));
        Some(r)
    }

    /// A state and what it extends, the oldest first.
    fn state_line(&self, owner: ElemId, st: &'a crate::ast::StateDecl) -> Vec<&'a crate::ast::StateDecl> {
        let _ = owner;
        let mut line = vec![st];
        let mut at = st;
        for _ in 0..64 {
            let Some(b) = at.base else { break };
            let Some(x) = self.el(b.elem).states.get(b.index as usize) else { break };
            line.insert(0, x);
            at = x;
        }
        line
    }

    /// A field that is yes, no, or not written: kept as the item keeps it.
    fn tri_state(spec: &PropSpec) -> bool {
        matches!(spec.field, "layout->fill_w" | "layout->fill_h" | "mirror")
    }

    /// Whether a handler watches this property (on<Prop>Changed).
    fn changed_handler(&self, info: &Info, p: Option<crate::ast::PropRef>) -> bool {
        let Some(p) = p else { return false };
        info.elements.iter().any(|&el| self.el(el).handlers.iter().any(|h| h.kind == HandlerKind::Changed && h.prop == Some(p)))
    }

    /// Whether a component's on<Prop>Changed is run only for a value other than the one it
    /// was last run for (`dil_told_<prop>`; dilc's told_by_value): a property that is a
    /// binding and nothing else, of a type that is cheap to keep a copy of. A binding can be
    /// worked out twice in a frame and end where it began -- a dialog opened again moved the
    /// keyboard to itself and back to its button, and the button's veil was told 1 again
    /// and faded to where it was (material2 dialog1, 2026-12-09) -- and that is no
    /// change. A property handlers assign keeps being told of every frame it was written in.
    fn told_by_value(p: &crate::ast::PropDecl) -> bool {
        if !p.derived || p.is_alias || p.is_state || p.twoway.is_some() || p.linked.is_some() || !p.bind_native.is_empty() || p.persist || p.rev_slot >= 0 || p.as_model {
            return false;
        }
        matches!(p.ty.kind, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Enum)
    }

    /// The properties of the component that are (dilc's told_props), each once.
    fn told_props(&self, info: &Info) -> Vec<crate::ast::PropRef> {
        let mut out = Vec::new();
        for &el in &info.elements {
            let e = self.el(el);
            if e.owning_repeat.is_some() {
                continue;
            }
            for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Changed) {
                if let Some(p) = h.prop
                    && Self::told_by_value(crate::sema::members::prop_decl(self.f, p))
                    && crate::sema::members::prop_decl(self.f, p).slot >= 0
                    && !out.contains(&p)
                {
                    out.push(p);
                }
            }
        }
        out
    }

    /// One value written into an element's property with nothing moving it (dilc's
    /// write_value without an animation).
    fn plain_write(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> String {
        let it = self.item(e);
        if spec.sink == Sink::Size {
            let f = format!("cx.tree.n({it}).{}", spec.field);
            if v.r#ref == Ref::Keyword {
                return format!("{f}_mode = SizeMode::{};", if v.text == "content" { "Content" } else { "Fill" });
            }
            let frac = if Self::has_pct(v) { format!("((({}) - ({})) as f32)", self.with_pct(v, true), self.with_pct(v, false)) } else { "0.0f32".to_string() };
            return format!("{{ let (dil_frac, dil_off) = ({frac}, ({}) as f32 * c.scale); {f}_mode = SizeMode::Affine; {f}_frac = dil_frac; {f}_off = dil_off; }}", self.with_pct(v, false));
        }
        let place = self.place(e, spec.field);
        if Self::enum_ty(spec).is_some() {
            return format!("{{ let dil_v = {}; {place} = dil_v; }}", self.enum_value(spec, v, k));
        }
        if spec.length {
            return format!("{{ let dil_v = {}; {place} = dil_v; }}", self.length_ex(v, k));
        }
        format!("{{ let dil_v = {}; {place} = dil_v; }}", self.for_field(spec, v, self.ex(v, k)))
    }

    /// An element's property from what it goes back to (dilc's rest_write_named).
    fn rest_write_named(&self, name: &str, a: Option<&crate::sema::info::AnimInfo>, e: &Element, spec: &PropSpec) -> String {
        let plain = self.rest_write(0, e, spec);
        let moved = a.map(|a| self.rest_write_anim(0, a, e, spec));
        moved.unwrap_or(plain).replace("self.dil_rest0", &format!("self.{name}"))
    }

    fn rest_write(&self, i: usize, e: &Element, spec: &PropSpec) -> String {
        let it = self.item(e);
        if spec.sink == Sink::Size {
            let f = format!("cx.tree.n({it}).{}", spec.field);
            return format!(
                "if self.dil_rest{i}_mode != SizeMode::Affine {{ {f}_mode = self.dil_rest{i}_mode; }} else {{ {f}_mode = SizeMode::Affine; {f}_frac = self.dil_rest{i}_frac; {f}_off = (self.dil_rest{i}_off / c.scale) * c.scale; }}"
            );
        }
        let place = self.place(e, spec.field);
        if Self::tri_state(spec) || Self::enum_ty(spec).is_some() {
            return format!("{place} = self.dil_rest{i};");
        }
        match (spec.length, spec.ty) {
            // kept as a .dil's real, a double; the item's own field is a float
            (true, _) => format!("{place} = ((self.dil_rest{i} / c.scale as f64) as f32) * c.scale;"),
            (false, TypeKind::Real) => format!("{place} = self.dil_rest{i} as f32;"),
            (false, TypeKind::String) => format!("{place} = self.dil_rest{i}.clone();"),
            _ => format!("{place} = self.dil_rest{i};"),
        }
    }

    /// Storage `r` (`self.dil_rest3`, `self.dil_snap3_open`) set from a value, as a handler's
    /// write sets it: px for a length (dilc's ov_assign).
    fn ov_assign(&self, ov: &crate::sema::info::StateOverride, r: &str, v: &Expr, k: Ek) -> String {
        if let Some(p) = ov.inst.or(ov.prop) {
            return format!("{r} = {};", self.as_type(v, &crate::sema::members::prop_decl(self.f, p).ty, k));
        }
        let Some(spec) = ov.spec else { return String::new() };
        if spec.sink == Sink::Size {
            if v.r#ref == Ref::Keyword {
                return format!("{r}_mode = SizeMode::{};", if v.text == "content" { "Content" } else { "Fill" });
            }
            let frac = if Self::has_pct(v) { format!("((({}) - ({})) as f32)", self.with_pct(v, true), self.with_pct(v, false)) } else { "0.0f32".to_string() };
            return format!("{{ let (dil_frac, dil_off) = ({frac}, ({}) as f32 * c.scale); {r}_mode = SizeMode::Affine; {r}_frac = dil_frac; {r}_off = dil_off; }}", self.with_pct(v, false));
        }
        if Self::enum_ty(spec).is_some() {
            return format!("{r} = {};", self.enum_value(spec, v, k));
        }
        if Self::tri_state(spec) {
            return format!("{r} = {};", self.for_field(spec, v, self.ex(v, k)));
        }
        if spec.length {
            return format!("{r} = ({}) as f64;", self.length_ex(v, k));
        }
        format!("{r} = {};", self.as_type(v, &Type { kind: spec.ty, ..Type::default() }, k))
    }

    /// One storage copied into another.
    fn ov_copy(ov: &crate::sema::info::StateOverride, from: &str, to: &str) -> String {
        if ov.spec.is_some_and(|sp| sp.sink == Sink::Size) {
            return format!("{to}_mode = {from}_mode; {to}_frac = {from}_frac; {to}_off = {from}_off;");
        }
        format!("{to} = {from}.clone();")
    }

    /// The members one storage is: what a state's change goes back to, a value worked out
    /// on entry, or one a transition holds back. (the declaration, its initial value)
    fn ov_storage(&self, ov: &crate::sema::info::StateOverride, name: &str) -> (String, String) {
        match (ov.spec, ov.prop) {
            (Some(sp), _) if sp.sink == Sink::Size => (format!("    {name}_mode: SizeMode,\n    {name}_frac: f32,\n    {name}_off: f32,"), format!("            {name}_mode: SizeMode::Fill,\n            {name}_frac: 0.0,\n            {name}_off: 0.0,")),
            (Some(sp), _) if Self::tri_state(sp) => (format!("    {name}: i8,"), format!("            {name}: -1,")),
            (Some(sp), _) if Self::enum_ty(sp).is_some() => (format!("    {name}: {},", Self::enum_ty(sp).unwrap_or("")), format!("            {name}: {},", Self::enum_first(sp.sink))),
            (Some(sp), _) => (format!("    {name}: {},", self.rust_type(&Type { kind: sp.ty, ..Type::default() })), format!("            {name}: Default::default(),")),
            (None, Some(p)) => (format!("    {name}: {},", self.rust_type(&crate::sema::members::prop_decl(self.f, p).ty)), format!("            {name}: Default::default(),")),
            (None, None) => match ov.inst {
                Some(p) => (format!("    {name}: {},", self.rust_type(&crate::sema::members::prop_decl(self.f, p).ty)), format!("            {name}: Default::default(),")),
                None => (String::new(), String::new()),
            },
        }
    }

    /// Whether the override remembers that its own binding lost: a state's value outlived it.
    fn kept_member(ov: &crate::sema::info::StateOverride) -> bool {
        ov.rest_bound && (ov.leave_keep || ov.inst.is_some())
    }

    /// What a transition held back, let go: its PropertyAction ran, or it ended without
    /// running it (dilc's defer_release).
    fn defer_release(&self, info: &Info, i: usize) -> String {
        let ov = &info.overrides[i];
        let (Some(el), Some(spec)) = (ov.elem, ov.spec) else { return String::new() };
        let e = self.el(el);
        let (it, g) = (self.item(e), format!("{}_g", snake(&self.comp_of(info).name)));
        let put = if spec.sink == Sink::Size {
            let f = format!("cx.tree.n({it}).{}", spec.field);
            format!("{f}_mode = self.dil_pend{i}_mode; {f}_frac = self.dil_pend{i}_frac; {f}_off = self.dil_pend{i}_off;")
        } else {
            format!("{} = self.dil_pend{i}.clone();", self.place(e, spec.field))
        };
        let mark = if spec.geometry { format!("self.st.layout_dirty.set(true); cx.tree.relayout({it});") } else { format!("cx.tree.repaint({});", self.drawn_item(e)) };
        format!("self.dil_defer{i} = false; {put} self.dirty.or_mask(&{g}::DF{i}); {mark}")
    }

    /// ...through the animation that moves the property.
    fn rest_write_anim(&self, i: usize, a: &crate::sema::info::AnimInfo, e: &Element, spec: &PropSpec) -> String {
        let (an, sp, it) = (Self::anim_var(a), self.anim_spec(a), self.item(e));
        if spec.sink == Sink::Size {
            let f = format!("cx.tree.n({it}).{}", spec.field);
            return format!(
                "if self.dil_rest{i}_mode != SizeMode::Affine {{ {f}_mode = self.dil_rest{i}_mode; }} else {{ if {f}_mode != SizeMode::Affine {{ let dil_was = cx.tree.frame({it}).{} / c.scale; {an}.set(&mut cx.tree, 0.0, dil_was as f64); {f}_mode = SizeMode::Affine; }} let (dil_frac, dil_off) = (self.dil_rest{i}_frac, self.dil_rest{i}_off / c.scale); {an}.to(&mut cx.tree, c, dil_frac as f64, dil_off as f64, {sp}); {f}_frac = {an}.frac(); {f}_off = {an}.off() * c.scale; }}",
                spec.field
            );
        }
        let place = self.place(e, spec.field);
        match (spec.length, spec.ty) {
            (true, _) => format!("{{ let dil_v = (self.dil_rest{i} / c.scale as f64) as f32; {an}.to(&mut cx.tree, c, dil_v as f64, {sp}); {place} = {an}.value() * c.scale; }}"),
            (false, TypeKind::Real) => format!("{{ let dil_v = self.dil_rest{i} as f32; {an}.to(&mut cx.tree, c, dil_v as f64, {sp}); {place} = {an}.value(); }}"),
            _ => format!("{{ let dil_v = self.dil_rest{i}; {an}.to(&mut cx.tree, c, dil_v, {sp}); {place} = {an}.value(); }}"),
        }
    }

    /// The states' slot for one property: the active state's value, or what the property
    /// says itself (dilc's override_stmt, for a change nothing animates or holds back).
    fn override_stmt(&self, info: &Info, s: &Slot, k: Ek) -> Option<String> {
        let i = s.state_ov as usize;
        let ov = info.overrides.get(i)?;
        let m = info.machines.get(usize::try_from(ov.machine).ok()?)?;
        let state = crate::sema::members::prop_decl(self.f, m.prop?);
        let state_field = self.prop_field(&state.name);
        let change_of = |ch: &crate::sema::info::ChangeRef| &self.f.elem(ch.state.elem).states[ch.state.index as usize].changes[ch.index as usize];
        let name_of = |st: &crate::ast::StateRef| self.f.elem(st.elem).states[st.index as usize].name.clone();
        // Once per state change: a value that outlives the state it was set in becomes what
        // the property goes back to, and a value worked out on entry is worked out.
        let mut once = String::new();
        if ov.snapshot || ov.leave_keep {
            let _ = write!(once, "if self.{0}_moved && self.dil_seen{i} != self.{0}_serial {{ self.dil_seen{i} = self.{0}_serial; ", m.prefix);
            if ov.leave_keep {
                let _ = write!(once, "match self.{}_from {{ ", m.prefix);
                for (st, ch) in &ov.values {
                    let chg = change_of(ch);
                    if chg.restore {
                        continue;
                    }
                    let put = match chg.value.as_deref().filter(|_| !chg.expl && chg.keep == 0) {
                        Some(v) => self.ov_assign(ov, &format!("self.dil_rest{i}"), v, k),
                        None => Self::ov_copy(ov, &format!("self.dil_snap{i}_{}", name_of(st)), &format!("self.dil_rest{i}")),
                    };
                    let kept = if Self::kept_member(ov) { format!(" self.dil_kept{i} = true;") } else { String::new() };
                    let _ = write!(once, "{}::{} => {{ {put}{kept} }} ", m.enum_name, Self::enum_item(&name_of(st)));
                }
                once.push_str("_ => {} } ");
            }
            if ov.snapshot {
                let _ = write!(once, "match self.{state_field} {{ ");
                for (st, ch) in &ov.values {
                    let chg = change_of(ch);
                    if let (true, Some(np), Some(el)) = (chg.keep != 0, chg.keep_parent, ov.elem) {
                        // its place on the screen, in the new parent's terms, px
                        let axis = if chg.keep == b'x' { "x" } else { "y" };
                        let _ = write!(once, "{}::{} => {{ self.dil_snap{i}_{} = (cx.tree.frame({}).{axis} - cx.tree.child_origin({}).{axis}) as f64; }} ", m.enum_name, Self::enum_item(&name_of(st)), name_of(st), self.item(self.el(el)), self.item(self.el(np)));
                        continue;
                    }
                    let Some(v) = chg.value.as_deref().filter(|_| chg.expl) else { continue };
                    let _ = write!(once, "{}::{} => {{ {} }} ", m.enum_name, Self::enum_item(&name_of(st)), self.ov_assign(ov, &format!("self.dil_snap{i}_{}", name_of(st)), v, k));
                }
                once.push_str("_ => {} } ");
            }
            once.push_str("} ");
        }
        if let (Some(ip), Some(el)) = (ov.inst, ov.elem) {
            // a property of a component held here: through its setter
            let (e, p) = (self.el(el), crate::sema::members::prop_decl(self.f, ip));
            let set = self.inst_do(e, &format!("k.set_{}(cx, c, dil_n.clone())", snake(&p.name).trim_start_matches("r#")));
            // through the animation a transition moves it by, when it has one (dilc's
            // ov_put_code)
            let an = usize::try_from(ov.anim).ok().and_then(|a| info.anims.get(a));
            let put = |val: String| match an {
                Some(a) => format!("{{ let dil_to = {val}; {0}.to(&mut cx.tree, c, dil_to, {1}); let dil_n: {2} = {0}.value(){3}; let _ = {set}; }}", Self::anim_var(a), self.anim_spec(a), self.rust_type(&p.ty), if p.ty.kind == TypeKind::Color { "" } else { " as f64" }),
                None => format!("{{ let dil_n: {} = {val}; let _ = {set}; }}", self.rust_type(&p.ty)),
            };
            let mut r = format!("{once}match self.{state_field} {{ ");
            for (st, ch) in &ov.values {
                let change = change_of(ch);
                let val = match change.value.as_deref().filter(|_| !change.expl) {
                    Some(v) => self.as_type(v, &p.ty, k),
                    None => format!("self.dil_snap{i}_{}.clone()", name_of(st)),
                };
                let _ = write!(r, "{}::{} => {} ", m.enum_name, Self::enum_item(&name_of(st)), put(val));
            }
            let own = e.props.iter().rfind(|a| a.inst_prop == Some(ip)).and_then(|a| a.value.as_deref());
            let stored = format!("self.dil_rest{i}.clone()");
            let rest = match own.filter(|_| ov.rest_bound) {
                Some(own) if Self::kept_member(ov) => format!("if self.dil_kept{i} {{ {} }} else {{ {} }}", put(stored), put(self.as_type(own, &p.ty, k))),
                Some(own) => put(self.as_type(own, &p.ty, k)),
                None => put(stored),
            };
            let _ = write!(r, "_ => {rest} }}");
            return Some(r);
        }
        if let Some(pr) = ov.prop {
            // a component's property, from the value's own code (dilc's ov_put_code)
            let p = crate::sema::members::prop_decl(self.f, pr);
            let (field, an) = (self.prop_field(&p.name), usize::try_from(ov.anim).ok().and_then(|a| info.anims.get(a)));
            let said = if self.changed_handler(info, Some(pr)) && p.slot >= 0 { format!(" self.changed.set({}_g::{});", snake(&self.comp_of(info).name), self.slot_id(&info.slots[p.slot as usize], info)) } else { String::new() };
            let put = |val: String| match an {
                Some(a) => format!("{{ let dil_to = {val}; {0}.to(&mut cx.tree, c, dil_to, {1}); let dil_n = {0}.value(){2}; if self.{field} != dil_n {{ self.{field} = dil_n;{said} }} }}", Self::anim_var(a), self.anim_spec(a), if p.ty.kind == TypeKind::Color { "" } else { " as f64" }),
                None => format!("{{ let dil_n: {} = {val}; if self.{field} != dil_n {{ self.{field} = dil_n;{said} }} }}", self.rust_type(&p.ty)),
            };
            let mut r = format!("{once}match self.{state_field} {{ ");
            for (st, ch) in &ov.values {
                let change = change_of(ch);
                let val = match change.value.as_deref().filter(|_| !change.expl) {
                    Some(v) => self.as_type(v, &p.ty, k),
                    None => format!("self.dil_snap{i}_{}.clone()", name_of(st)),
                };
                let _ = write!(r, "{}::{} => {} ", m.enum_name, Self::enum_item(&name_of(st)), put(val));
            }
            let stored = format!("self.dil_rest{i}{}", if p.ty.kind == TypeKind::String { ".clone()" } else { "" });
            let rest = match p.init.as_deref().filter(|_| ov.rest_bound) {
                Some(own) if Self::kept_member(ov) => format!("if self.dil_kept{i} {{ {} }} else {{ {} }}", put(stored), put(self.as_type(own, &p.ty, k))),
                Some(own) => put(self.as_type(own, &p.ty, k)),
                None => put(stored),
            };
            let _ = write!(r, "_ => {rest} }}");
            return Some(r);
        }
        let (e, spec) = (self.el(ov.elem?), ov.spec?);
        let an = usize::try_from(ov.anim).ok().and_then(|a| info.anims.get(a));
        // through its animation when it has one: it heads there, along what the moment says
        let put = |v: &Expr| an.and_then(|a| self.anim_write(a, e, spec, v, k)).unwrap_or_else(|| self.plain_write(e, spec, v, k));
        // from storage: what it goes back to, or a value worked out on entry
        let put_stored = |name: &str| match an {
            Some(a) => self.rest_write_named(name, Some(a), e, spec),
            None => self.rest_write_named(name, None, e, spec),
        };
        // Held back by a transition's PropertyAction: written aside, and the property left
        // as it was until the action lets it go.
        let it = self.item(e);
        let mut r = once;
        if ov.deferred {
            if spec.sink == Sink::Size {
                let _ = write!(r, "let (dil_om, dil_of, dil_oo) = {{ let n = cx.tree.n({it}); (n.{0}_mode, n.{0}_frac, n.{0}_off) }}; ", spec.field);
            } else {
                let _ = write!(r, "let dil_old = {}.clone(); ", self.place(e, spec.field));
            }
        }
        let _ = write!(r, "match self.{state_field} {{ ");
        for (st, ch) in &ov.values {
            let change = change_of(ch);
            let body = match change.value.as_deref().filter(|_| !change.expl && change.keep == 0) {
                Some(v) => put(v),
                None => put_stored(&format!("dil_snap{i}_{}", name_of(st))),
            };
            let _ = write!(r, "{}::{} => {{ {body} }} ", m.enum_name, Self::enum_item(&name_of(st)));
        }
        // what the property says itself: its own binding
        let own = e.props.iter().rfind(|a| a.spec.is_some_and(|sp| crate::sema::same_field(sp, spec))).and_then(|a| a.value.as_deref());
        let stored = put_stored(&format!("dil_rest{i}"));
        let rest = match own.filter(|_| ov.rest_bound) {
            Some(own) => {
                let bound = put(own);
                let mut cond = Vec::new();
                if ov.own_slot >= 0 && info.slots[ov.own_slot as usize].breakable {
                    cond.push(format!("self.broken.test({}_g::{})", snake(&self.comp_of(info).name), self.slot_id(&info.slots[ov.own_slot as usize], info)));
                }
                if Self::kept_member(ov) {
                    cond.push(format!("self.dil_kept{i}"));
                }
                if cond.is_empty() { bound } else { format!("if {} {{ {stored} }} else {{ {bound} }}", cond.join(" || ")) }
            }
            None => stored,
        };
        let _ = write!(r, "_ => {{ {rest} }} }}");
        if ov.deferred {
            if spec.sink == Sink::Size {
                let _ = write!(r, " if self.dil_defer{i} {{ let n = cx.tree.n({it}); (self.dil_pend{i}_mode, self.dil_pend{i}_frac, self.dil_pend{i}_off) = (n.{0}_mode, n.{0}_frac, n.{0}_off); (n.{0}_mode, n.{0}_frac, n.{0}_off) = (dil_om, dil_of, dil_oo); }}", spec.field);
            } else {
                let place = self.place(e, spec.field);
                let _ = write!(r, " if self.dil_defer{i} {{ self.dil_pend{i} = {place}.clone(); {place} = dil_old; }}");
            }
        }
        Some(r)
    }

    // ---- enums ----

    /// An enumerator as Rust spells it: the .dil's own word.
    fn enum_item(name: &str) -> String {
        rust_ident(name)
    }

    /// An `enum` of the .dil, or a component's states: the type, what interpolation prints
    /// for a value -- its name in the .dil -- and the value a name is.
    fn enum_def(&self, o: &mut String, en: &crate::ast::EnumDecl) {
        // (a Request's and a Query's failure are declared by sema, and written here)
        if (en.builtin && !matches!(en.name.as_str(), "ReqFailure" | "QryFailure")) || en.items.is_empty() {
            self.todo("an enum of the runtime's, or one with no values");
            return;
        }
        let name = &en.name;
        let _ = writeln!(o, "\n#[allow(non_camel_case_types)]\n#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]\n#[repr(i32)]\npub enum {name} {{");
        for (i, it) in en.items.iter().enumerate() {
            let _ = writeln!(o, "    {}{} = {},", if i == 0 { "#[default]\n    " } else { "" }, Self::enum_item(&it.name), it.value);
        }
        let _ = writeln!(o, "}}\n\n#[allow(dead_code)]\nimpl {name} {{\n    /// What interpolation prints for a value: its name in the .dil.\n    pub fn name(self) -> &'static str {{\n        match self {{");
        for (i, it) in en.items.iter().enumerate() {
            // (the state nothing is in has no name)
            let shown = if en.states && i == 0 { "" } else { it.name.as_str() };
            let _ = writeln!(o, "            {name}::{} => {},", Self::enum_item(&it.name), rust_str(shown));
        }
        let _ = writeln!(o, "        }}\n    }}\n\n    pub fn from_name(n: &str) -> Option<{name}> {{\n        match n {{");
        if en.states {
            let _ = writeln!(o, "            \"\" => Some({name}::{}),", Self::enum_item(&en.items[0].name));
        }
        for it in &en.items {
            let _ = writeln!(o, "            {} => Some({name}::{}),", rust_str(&it.name), Self::enum_item(&it.name));
        }
        let _ = writeln!(o, "            _ => None,\n        }}\n    }}\n\n    /// The value of that number (the first for one no value has): a polled int read as the enum.\n    pub fn from_value(v: i32) -> {name} {{\n        match v {{");
        for it in &en.items {
            let _ = writeln!(o, "            {} => {name}::{},", it.value, Self::enum_item(&it.name));
        }
        let _ = writeln!(o, "            _ => {name}::default(),\n        }}\n    }}\n}}");
        // in reflection, by its name and number (D83); a name or a number given back finds it
        let _ = writeln!(o, "\nimpl rdil_ui::reflect::Reflected for {name} {{\n    fn to_value(&self) -> rdil_ui::reflect::Value {{\n        rdil_ui::reflect::Value::Enum {{ name: self.name(), value: *self as i32 }}\n    }}\n    fn from_value(v: &rdil_ui::reflect::Value) -> Option<{name}> {{\n        match v {{\n            rdil_ui::reflect::Value::Enum {{ name, .. }} => {name}::from_name(name),\n            rdil_ui::reflect::Value::String(s) => {name}::from_name(s),\n            rdil_ui::reflect::Value::Int(i) => Some({name}::from_value(*i)),\n            _ => None,\n        }}\n    }}\n}}");
        // in JSON, its value's name; a number is read too (rdil_ui::json_struct)
        if !en.builtin {
            let _ = writeln!(o, "\nimpl rdil_ui::json_struct::JsonValue for {name} {{\n    fn json_write(&self) -> rdil_ui::generated::json::Value {{\n        rdil_ui::generated::json::Value::String(self.name().to_string())\n    }}\n    fn json_read(&mut self, j: &rdil_ui::generated::json::Value) -> bool {{\n        let found = if j.is_string() {{\n            {name}::from_name(j.str())\n        }} else if j.is_int() {{\n            Some({name}::from_value(j.to_int(0) as i32)).filter(|v| i64::from(*v as i32) == j.to_int(0))\n        }} else {{\n            None\n        }};\n        match found {{\n            Some(v) => {{\n                *self = v;\n                true\n            }}\n            None => false,\n        }}\n    }}\n}}");
        }
        // what `.arg(x)` and a string built of it write: its name, as interpolation does
        let _ = writeln!(o, "\nimpl rdil_ui::generated::Append for {name} {{\n    fn append_to(&self, s: &mut String) {{\n        s.push_str(self.name());\n    }}\n}}");
        // what a route passes it as, in a link and a persisted line: its name (DIL's
        // nav_text / nav_parse over dil_enum_name)
        let _ = writeln!(o, "\nimpl rdil_ui::navigator::NavValue for {name} {{\n    fn nav_text(&self) -> String {{\n        self.name().to_string()\n    }}\n    fn nav_parse(s: &str) -> Option<{name}> {{\n        {name}::from_name(&<String as rdil_ui::navigator::NavValue>::nav_parse(s)?)\n    }}\n}}");
    }

    /// A struct field a route may carry: what a link can write down (a value, a list of
    /// ints or strings, an enum of the .dil's, or such a struct).
    fn nav_able(&self, t: &Type, depth: u32) -> bool {
        match t.kind {
            TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color => true,
            TypeKind::List => t.elem.as_ref().is_some_and(|e| matches!(e.kind, TypeKind::Int | TypeKind::String)),
            TypeKind::Enum => !t.name.is_empty() && self.f.enums.iter().any(|e| e.name == t.name && !e.builtin),
            TypeKind::Struct => depth < 8 && t.st.is_some_and(|id| id.0 < crate::sema::builtins::REGEX_BASE) && t.st.map(|id| crate::sema::declare::struct_decl(self.f, id)).is_some_and(|st| !st.native && !st.builtin && st.fields.iter().all(|fd| self.nav_able(&fd.ty, depth + 1))),
            _ => false,
        }
    }

    /// A struct a route may pass: its fields under the key, dotted (DIL's nav_query_put /
    /// nav_query_get over dil_visit_fields).
    fn struct_nav(&self, o: &mut String, st: &crate::ast::StructDecl) {
        if st.native || st.builtin || st.fields.is_empty() || !st.fields.iter().all(|fd| self.nav_able(&fd.ty, 1)) {
            return;
        }
        let name = if st.cxx.is_empty() { &st.name } else { &st.cxx };
        let (mut put, mut get) = (String::new(), String::new());
        for fd in &st.fields {
            let (key, f) = (rust_str(&fd.name), self.field_name(&fd.cxx));
            let _ = write!(put, "\n        rdil_ui::navigator::query_put(q, &rdil_ui::navigator::dotted(key, {key}), &self.{f});");
            let _ = write!(get, "\n        match rdil_ui::navigator::query_get(q, &rdil_ui::navigator::dotted(key, {key}), &mut v.{f}) {{\n            r if r < 0 => bad = true,\n            0 => {{}}\n            _ => any = 1,\n        }}");
        }
        let _ = writeln!(o, "\nimpl rdil_ui::navigator::NavValue for {name} {{\n    fn nav_text(&self) -> String {{\n        rdil_ui::navigator::struct_text(|q| self.nav_query_put(q, \"\"))\n    }}\n    fn nav_parse(s: &str) -> Option<{name}> {{\n        let mut v = {name}::default();\n        rdil_ui::navigator::struct_parse(s, |q| <{name} as rdil_ui::navigator::NavValue>::nav_query_get(q, \"\", &mut v)).then_some(v)\n    }}\n    fn nav_query_put(&self, q: &mut String, key: &str) {{{put}\n    }}\n    fn nav_query_get(q: &rdil_ui::navigator::QueryItems, key: &str, v: &mut {name}) -> i32 {{\n        let (mut any, mut bad) = (0, false);{get}\n        if bad {{ -1 }} else {{ any }}\n    }}\n}}");
    }

    // ---- `animate` ----

    /// An `animate` and nothing else: no Behavior, no state, no transition moves it.
    fn anim_plain(a: &crate::sema::info::AnimInfo) -> bool {
        let _ = a;
        true
    }

    /// An instance's declared property its holder animates, by a Behavior or an `animate`
    /// written on the instance -- not one only a transition moves (dilc's anim_of_inst).
    fn anim_of_inst(info: &Info, e: ElemId, p: crate::ast::PropRef) -> Option<&crate::sema::info::AnimInfo> {
        info.anims.iter().find(|a| a.inst == Some(p) && a.elem == Some(e) && a.ov < 0 && (a.own.is_some() || a.behavior.is_some()))
    }

    /// A follower: a Behavior's tree, or a transition holding it, moves it.
    fn anim_tree(a: &crate::sema::info::AnimInfo) -> bool {
        a.behavior.is_some() || !a.held_by.is_empty() || a.inst.is_some()
    }

    /// A Behavior with `enabled` decides at run time whether a change moves.
    fn behavior_switch(&self, a: &crate::sema::info::AnimInfo) -> bool {
        a.behavior.is_some_and(|b| self.el(b).props.iter().any(|x| x.name == "enabled" && x.value.is_some()))
    }

    /// Whether how a change moves is decided when it happens: a state's `in` and `out`, or
    /// a Behavior that can be switched off.
    fn spec_is_dynamic(&self, a: &crate::sema::info::AnimInfo) -> bool {
        !a.ins.is_empty() || !a.outs.is_empty() || self.behavior_switch(a) || !a.held_by.is_empty()
    }

    /// How many floats a Behavior's follower is: what its tree's animations move.
    fn anim_channels(&self, a: &crate::sema::info::AnimInfo) -> i32 {
        match self.anim_type(a) {
            t if t.contains("Color") => 4,
            t if t.contains("Size") => 2,
            _ => 1,
        }
    }

    fn animate_decl(&self, r: crate::sema::info::AnimRef) -> Option<&'a crate::ast::AnimateDecl> {
        use crate::sema::info::AnimRef;
        match r {
            AnimRef::Own { elem, index } => self.el(elem).animates.get(index as usize),
            AnimRef::In { state, index } => self.el(state.elem).states.get(state.index as usize).and_then(|st| st.r#in.get(index as usize)),
            AnimRef::Out { state, index } => self.el(state.elem).states.get(state.index as usize).and_then(|st| st.out.get(index as usize)),
        }
    }

    /// A declared curve, as a value (dilc's spec_cxx). No declaration is a jump.
    fn spec_rs(d: Option<&crate::ast::AnimateDecl>) -> String {
        let Some(d) = d else { return "AnimSpec::default()".to_string() };
        let pts: Vec<String> = d.points.iter().map(|&p| rust_f32(p as f32)).collect();
        format!(
            "AnimSpec {{ ms: {}, easing: EasingCurve {{ kind: Easing::{}, amplitude: {}, period: {}, overshoot: {}, points: &[{}] }}, delay: {}, iterations: {}, direction: {}, holder: None }}",
            rust_f32(d.ms as f32),
            d.easing,
            rust_f32(d.amplitude as f32),
            rust_f32(d.period as f32),
            rust_f32(d.overshoot as f32),
            pts.join(", "),
            rust_f32(d.delay as f32),
            d.iterations,
            d.direction
        )
    }

    /// The animation of an element's property, if something animates it (dilc's anim_of).
    fn anim_of<'i>(&self, info: &'i Info, e: ElemId, spec: &PropSpec) -> Option<&'i crate::sema::info::AnimInfo> {
        info.anims.iter().find(|a| a.elem == Some(e) && a.spec.is_some_and(|s| crate::sema::same_field(s, spec)))
    }

    fn anim_var(a: &crate::sema::info::AnimInfo) -> String {
        format!("self.{}", a.var.trim_end_matches('_'))
    }

    /// The member an animation is: by what it moves.
    fn anim_type(&self, a: &crate::sema::info::AnimInfo) -> &'static str {
        // a Behavior's tree or a transition moves it, rather than a curve
        let tree = Self::anim_tree(a);
        let color = match (a.inst.or(a.prop), a.spec) {
            (Some(p), _) => crate::sema::members::prop_decl(self.f, p).ty.kind == TypeKind::Color,
            (None, Some(sp)) => sp.ty == TypeKind::Color,
            _ => false,
        };
        let size = a.prop.is_none() && a.spec.is_some_and(|sp| sp.sink == Sink::Size);
        match (tree, size, color) {
            (false, true, _) => "AnimSize",
            (false, _, true) => "AnimColor",
            (false, _, _) => "AnimReal",
            (true, true, _) => "AnimTreeSize",
            (true, _, true) => "AnimTreeColor",
            (true, _, _) => "AnimTreeReal",
        }
    }

    /// How a write to this property moves: the declared curve (dilc's spec_cxx). No
    /// declaration is a jump.
    fn anim_spec(&self, a: &crate::sema::info::AnimInfo) -> String {
        // with a state's `in` or `out` naming it, that is decided when it happens
        if self.spec_is_dynamic(a)
            && let Some(i) = self.cur_info().and_then(|info| info.anims.iter().position(|x| std::ptr::eq(x, a)))
        {
            return format!("self.dil_spec{i}()");
        }
        self.own_spec(a)
    }

    /// The spec a property's setter moves it by. Given before the component's first
    /// recompute -- what its holder binds it to, set as the instance is made -- the value is
    /// a jump: it is the property's first, not a change from the default the constructor
    /// seeded the animation with (dilc's first_value_jumps).
    fn first_value_jumps(&self, info: &Info, spec: String) -> String {
        let any = info.elements.iter().map(|&el| self.el(el)).any(|e| Self::is_anim_elem(e) && e.owning_repeat.is_none() && !e.pseudo);
        if any { format!("if self.dil_settled {{ {spec} }} else {{ AnimSpec::default() }}") } else { spec }
    }

    /// What a change moves along when no state change is deciding: the declared curve, or a
    /// Behavior's own tree.
    fn own_spec(&self, a: &crate::sema::info::AnimInfo) -> String {
        if a.behavior.is_some() { "AnimSpec::follow()".to_string() } else { Self::spec_rs(a.own.and_then(|r| self.animate_decl(r))) }
    }

    /// One value written into an element's animated property: it heads for the value, and
    /// the field holds where it has got to (dilc's write_value with an animation). None
    /// for what is not a move: a width given `content` or `fill`.
    fn anim_write(&self, a: &crate::sema::info::AnimInfo, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        let (an, sp, it) = (self.copy_anim_var(a), self.anim_spec(a), self.item(e));
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        if spec.sink == Sink::Size {
            if v.r#ref == Ref::Keyword {
                return None;
            }
            let f = format!("cx.tree.n({it}).{}", spec.field);
            let frac = if Self::has_pct(v) { format!("((({}) - ({})) as f32)", self.with_pct(v, true), self.with_pct(v, false)) } else { "0.0f32".to_string() };
            // coming from `content` or `fill`, it starts from the size layout gave it
            return Some(format!(
                "{{ if {f}_mode != SizeMode::Affine {{ let dil_was = cx.tree.frame({it}).{} / c.scale; {an}.set(&mut cx.tree, 0.0, dil_was as f64); {f}_mode = SizeMode::Affine; }} let (dil_frac, dil_off) = ({frac}, ({}) as f32); {an}.to(&mut cx.tree, c, dil_frac as f64, dil_off as f64, {sp}); {f}_frac = {an}.frac(); {f}_off = {an}.off() * c.scale; }}",
                spec.field,
                self.with_pct(v, false)
            ));
        }
        let place = self.place(e, spec.field);
        Some(if spec.length {
            format!("{{ let dil_v = {}; {an}.to(&mut cx.tree, c, dil_v, {sp}); {place} = {an}.value() * c.scale; }}", self.as_type(v, &real, k.scaled()))
        } else if spec.ty == TypeKind::Color {
            format!("{{ let dil_v = {}; {an}.to(&mut cx.tree, c, dil_v, {sp}); {place} = {an}.value(); }}", self.ex(v, k))
        } else {
            format!("{{ let dil_v = {}; {an}.to(&mut cx.tree, c, dil_v as f64, {sp}); {place} = {an}.value(); }}", self.for_field(spec, v, self.ex(v, k)))
        })
    }

    /// The slot whose readers an animation's step dirties (dilc's anim_slot).
    fn anim_slot(&self, info: &Info, a: &crate::sema::info::AnimInfo) -> i32 {
        if let Some(ov) = usize::try_from(a.ov).ok().and_then(|i| info.overrides.get(i)) {
            return ov.slot;
        }
        if let Some(p) = a.prop {
            return crate::sema::members::prop_decl(self.f, p).slot;
        }
        // An instance's property: its setter dirties what inside reads it; what here reads
        // it hangs off the binding that writes it.
        if let (Some(e), Some(_)) = (a.elem, a.inst) {
            return self.el(e).props.iter().find(|x| x.inst_prop == a.inst && x.slot >= 0).map_or(-1, |x| x.slot);
        }
        let (Some(e), Some(spec)) = (a.elem, a.spec) else { return -1 };
        let b = self.binding_slot(info, e, spec);
        if b >= 0 {
            return b;
        }
        self.el(e).props.iter().find(|x| x.spec.is_some_and(|sp| crate::sema::same_field(sp, spec))).map_or(-1, |x| x.slot)
    }

    /// A handler of a signal an element of the runtime emits (a TapHandler's onTapped):
    /// what it is wired to and how the fired `Args` become its arguments.
    fn elem_signal(e: &Element, h: &crate::ast::Handler) -> Option<&'static str> {
        if h.kind == HandlerKind::Triggered && e.kind == "Timer" {
            return Some("self.h#(cx, c, up)");
        }
        // StackView.onActivated and the rest, on a page: the stack's runtime fires them
        if h.kind == HandlerKind::StackEvent {
            return Some("self.h#(cx, c, up)");
        }
        // a MasonryView's onEndReached: its view asks (views.rs, ViewCall::EndReached)
        if Self::view_end_reached(e) == Some(h.index) {
            return Some("self.h#(cx, c, up)");
        }
        // Drag.onDragFinished is any item's
        if h.kind == HandlerKind::Signal && h.rt_field == "drag->on_drag_finished" && e.instance_of.is_none() && !e.is_handler {
            return Some("if let Args::Action(a) = *args { self.h#(cx, c, up, a); }");
        }
        let emits = Self::signal_part(e).is_some();
        if h.kind != HandlerKind::Signal || h.rt_field.is_empty() || !emits || h.own_signal || h.signal_global.is_some() {
            return None;
        }
        const DRAG: &str = "if let Args::Drag { x, y } = *args { self.h#(cx, c, up, x as f64, y as f64); }";
        const MOUSE: &str = "if let Args::Mouse { x, y, button } = *args { self.h#(cx, c, up, x as f64, y as f64, button); }";
        Some(match h.rt_field.as_str() {
            "on_started" | "on_stopped" | "on_finished" | "fn" if Self::is_anim_elem(e) => "self.h#(cx, c, up)",
            "on_activated" | "on_activated_ambiguously" if e.kind == "Shortcut" => "self.h#(cx, c, up)",
            "on_entered" | "on_position_changed" | "on_dropped" if e.kind == "DropArea" => DRAG,
            "on_exited" if e.kind == "DropArea" => "self.h#(cx, c, up)",
            // another app's drop, after onDropped (drop.rs's take_external_drop)
            "on_dropped_files" if e.kind == "DropArea" => "if let Args::Files(p) = &*args { self.h#(cx, c, up, p.clone()); }",
            "on_dropped_text" if e.kind == "DropArea" => "if let Args::Text(s) = &*args { self.h#(cx, c, up, s.clone()); }",
            "on_paint" | "on_painted" | "on_image_loaded" if e.kind == "Canvas" => "self.h#(cx, c, up)",
            "on_loaded" if matches!(e.kind.as_str(), "Loader" | "Host") => "self.h#(cx, c, up)",
            // a data-built node's handler named an action (dynamic.rs): its name and node id
            "on_action" if e.kind == "Host" => "if let Args::Names(n, id) = &*args { self.h#(cx, c, up, n.clone(), id.clone()); }",
            "on_pressed" | "on_released" | "on_clicked" | "on_double_clicked" | "on_press_and_hold" | "on_position_changed" if e.kind == "MouseArea" => MOUSE,
            "on_entered" | "on_exited" | "on_canceled" if e.kind == "MouseArea" => "self.h#(cx, c, up)",
            // every signal of a MultiPointTouchArea carries its points (touch.rs)
            "on_pressed" | "on_touch_updated" | "on_released" | "on_canceled" if e.kind == "MultiPointTouchArea" => "if let Args::Touch(p) = &*args { self.h#(cx, c, up, p.clone()); }",
            "on_accepted" | "on_editing_finished" | "on_text_edited" if matches!(e.kind.as_str(), "TextInput" | "TextEdit") => "self.h#(cx, c, up)",
            "on_link_activated" if matches!(e.kind.as_str(), "Text" | "TextEdit") => "if let Args::Text(s) = &*args { self.h#(cx, c, up, s.clone()); }",
            "on_wheel" => "if let Args::Wheel { dx, dy, x, y } = *args { self.h#(cx, c, up, dx as f64, dy as f64, x as f64, y as f64); }",
            "on_tapped" | "on_double_tapped" | "on_long_pressed" | "on_pressed_changed" | "on_active_changed" | "on_translation_changed" | "on_updated" | "on_hovered_changed" | "on_target_moved" => "self.h#(cx, c, up)",
            _ => return None,
        })
    }

    fn create(&self, e: &Element) -> String {
        if Self::is_step(e) {
            return self.owner_alias(e);
        }
        // (a Gradient or a path element is told by where it is written, not by its kind alone)
        if matches!(e.attached_as.as_str(), "gradient" | "fillGradient" | "layer.effect")
            && let Some(made) = self.shapes_create(e).or_else(|| self.layers_create(e))
        {
            return made;
        }
        match e.kind.as_str() {
            "Item" | "TestCase" => "cx.tree.create_item()".to_string(),
            "Rectangle" => "cx.tree.create_rect()".to_string(),
            "Behavior" => "Behavior::default()".to_string(),
            k if Self::anim_make(k).is_some() => format!("cx.tree.create_animation({})", Self::anim_make(k).unwrap_or("")),
            "MouseArea" => "cx.tree.create_mouse_area(MouseArea::default())".to_string(),
            "MultiPointTouchArea" => "cx.tree.create_touch_area(MultiPointTouchArea::default())".to_string(),
            "Shortcut" => "cx.tree.create_shortcut(Shortcut::default())".to_string(),
            "DropArea" => "cx.tree.create_drop_area(DropArea::default())".to_string(),
            "Flickable" => "cx.tree.create_flickable(Flickable::default())".to_string(),
            "ScrollView" => "cx.tree.create_scroll_view(Axis::Vertical, 0.0)".to_string(),
            "ListView" => "cx.tree.create_list_view(ViewProps::default())".to_string(),
            "GridView" => "cx.tree.create_grid_view()".to_string(),
            "MasonryView" => "cx.tree.create_masonry_view()".to_string(),
            "PathView" => "cx.tree.create_path_view()".to_string(),
            "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView" => self.table_create(&e.kind).unwrap_or_default(),
            "ScrollBar" => "cx.tree.create_scroll_bar(ScrollBar::default())".to_string(),
            "ScrollIndicator" => "cx.tree.create_scroll_bar(ScrollBar::indicator())".to_string(),
            "Text" => "cx.tree.create_text(Text::default())".to_string(),
            "TextInput" | "TextEdit" => self.text_input_create(e),
            "Timer" => "cx.tree.create_timer(Timer::default())".to_string(),
            "IntValidator" | "DoubleValidator" | "RegularExpressionValidator" if e.attached_as == "validator" => self.validator_create(e),
            "Image" => "cx.tree.create_image(Image::default())".to_string(),
            "DocumentPage" => format!("cx.tree.new_custom(Box::new({DOC_PAGE}::new()))"),
            "Video" => format!("cx.tree.new_custom(Box::new({VIDEO}::new()))"),
            "VerticalLayout" => "cx.tree.create(rdil_ui::generated::Kind::VerticalLayout(BoxLayout::new(Axis::Vertical)))".to_string(),
            "HorizontalLayout" => "cx.tree.create(rdil_ui::generated::Kind::HorizontalLayout(BoxLayout::new(Axis::Horizontal)))".to_string(),
            "GridLayout" => "cx.tree.create(rdil_ui::generated::Kind::GridLayout(GridLayout::default()))".to_string(),
            "Row" => "cx.tree.create(rdil_ui::generated::Kind::Row(Positioner::default()))".to_string(),
            "Column" => "cx.tree.create(rdil_ui::generated::Kind::Column(Positioner::default()))".to_string(),
            "Flow" => "cx.tree.create(rdil_ui::generated::Kind::Flow(Flow::default()))".to_string(),
            "Grid" => "cx.tree.create(rdil_ui::generated::Kind::Grid(Grid::default()))".to_string(),
            "StackLayout" => "cx.tree.create_stack()".to_string(),
            k => self.shapes_create(e).or_else(|| self.layers_create(e)).or_else(|| self.images_create(e)).or_else(|| self.fonts_create(e)).or_else(|| self.object_create(e)).or_else(|| self.painted_create(e)).or_else(|| Self::is_request(e).then(|| "cx.tree.create(rdil_ui::generated::Kind::Item(Container::default()))".to_string())).unwrap_or_else(|| self.todo(&format!("the element {k}"))),
        }
    }

    /// Whether flush() works this assignment out: its slot is a binding's, and not one that is
    /// there only for what a handler or an alias writes (a constant with such a slot is
    /// written as the element is made, like any other).
    pub(super) fn recomputed(&self, a: &Assignment) -> bool {
        usize::try_from(a.slot).is_ok_and(|i| self.cur_info().and_then(|info| info.slots.get(i)).is_some_and(|s| !s.source))
    }

    fn ctor_assignment(&self, o: &mut String, info: &Info, e: &Element, a: &Assignment) {
        if a.req_field.is_some() || a.qry_prop.is_some() {
            if let Some(w) = self.request_field_write(e, a, Ek::default()) {
                let _ = writeln!(o, "        {w}");
            }
            return;
        }
        // No value: sema added it for a property only a handler writes, so the runtime's
        // default stands until one does.
        let (Some(spec), Some(value)) = (a.spec, a.value.as_deref()) else { return };
        // a PathPercent on a ShapePath is ignored, its value with it
        if e.kind == "PathPercent" && e.parent.is_some_and(|p| self.el(p).kind == "ShapePath") && a.slot < 0 {
            return;
        }
        let it = self.item(e);
        if self.shapes_ctor(o, e, a, spec, value) || self.layers_ctor(o, e, a, spec, value) || self.transforms_ctor(o, e, a, spec, value) || self.images_ctor(o, e, a, spec, value) || self.enums_ctor(o, e, a, spec, value) || self.fonts_ctor(o, e, a, spec, value) || self.view_word(o, e, spec, &a.literal) {
            return;
        }
        // a view's currentIndex and numbered settings: one a binding gives is the
        // recompute's to write first
        // (a literal a handler also writes has a slot, but nothing recomputes it)
        if let Some(st) = self.view_write(e, spec, value, Ek::default()) {
            if usize::try_from(a.slot).ok().and_then(|i| info.slots.get(i)).is_none_or(|s| !s.derived) {
                let _ = writeln!(o, "        {st}");
            }
            return;
        }
        // the component this is an instance of stops binding it for itself
        if matches!(spec.sink, Sink::Size | Sink::Field)
            && let Some(c) = e.instance_of
            && self.f.components[c.idx()].root_given.iter().any(|n| n == spec.name)
        {
            let _ = writeln!(o, "        rdil_ui::generated::dil_tell({}{}, cx, |k| k.given[{}::GIVEN_{}] = true);", self.scope_path(e), self.var(e),self.inst_type(e), Self::given_id(spec.name));
        }
        // a native element's own property: through the app's type (D80)
        if Self::is_painted(e) && spec.sink == Sink::Accessor {
            if (a.slot < 0 || info.slots[a.slot as usize].source)
                && let Some(st) = self.painted_write(e, spec, value, Ek::default())
            {
                let _ = writeln!(o, "        {st}");
            }
            return;
        }
        if Self::is_object(e) {
            if a.slot < 0 || info.slots[a.slot as usize].source {
                let st = self.object_write(e, &a.name, self.ex(value, Ek::default()));
                let _ = writeln!(o, "        {st}");
            }
            return;
        }
        if self.text_input_ctor(o, info, e, a, spec, value) {
            return;
        }
        match spec.sink {
            Sink::Size => {
                // the mode is always constant; so is the fraction, usually -- when it is
                // not, flush() writes it along with the offset
                let f = spec.field;
                let _ = writeln!(o, "        cx.tree.n({it}).{f}_mode = {};", Self::size_enum(a.size_mode));
                if a.size_mode == SizeMode::Affine && a.size_frac_const && a.size_frac != 0.0 {
                    let _ = writeln!(o, "        cx.tree.n({it}).{f}_frac = {};", rust_f32(a.size_frac));
                }
                return;
            }
            Sink::Field if spec.field.starts_with("anchors->pick") => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let st = self.anchor_pick(e, spec.field, format!("(({}) as i32)", self.ex(value, Ek::default())));
                    let _ = writeln!(o, "        {st}");
                }
                return;
            }
            Sink::Field | Sink::AlignEnum | Sink::TWrapEnum | Sink::ElideEnum | Sink::DirEnum | Sink::FlowEnum | Sink::FillEnum | Sink::SizeModeEnum => {}
            // wired by anchor_wiring(), from what sema resolved
            Sink::Anchor => return,
            Sink::Accepted | Sink::ImageDecode => return,
            Sink::PolicyEnum if Self::is_handler_elem(e) => {
                let mut p = a.literal.clone();
                if let Some(first) = p.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let _ = writeln!(o, "        {} = TapPolicy::{p};", self.place(e, spec.field));
                return;
            }
            Sink::VertEnum if Self::is_handler_elem(e) => {
                let _ = writeln!(o, "        {} = {};", self.place(e, spec.field), a.literal == "vertical");
                return;
            }
            // acceptedButtons: button flags, as the mask the routing tests
            Sink::AnimTarget | Sink::AnimProperty | Sink::ActionValue | Sink::ScriptName | Sink::StateNames if Self::is_anim_elem(e) => return,
            Sink::EasingEnum if e.kind == "AnchorAnimation" => {
                let _ = writeln!(o, "        cx.tree.ana({it}).easing.kind = Easing::{};", a.literal);
                return;
            }
            Sink::EasingEnum if Self::is_anim_elem(e) => {
                let _ = writeln!(o, "        cx.tree.anp({it}).easing.kind = Easing::{};", a.literal);
                return;
            }
            Sink::BezierCurve if Self::is_anim_elem(e) => {
                let pts: Vec<String> = value.a.iter().map(|x| format!("({}) as f32", self.ex(x, Ek::default()))).collect();
                let _ = writeln!(o, "        cx.tree.anp({it}).easing.points = {{ static DIL_CURVE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new(); DIL_CURVE.get_or_init(|| vec![{}]).as_slice() }};", pts.join(", "));
                return;
            }
            Sink::RotDirEnum if Self::is_anim_elem(e) => {
                let mut w = a.literal.clone();
                if let Some(first) = w.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let _ = writeln!(o, "        *cx.tree.anp({it}).direction_mut() = RotationDirection::{w};");
                return;
            }
            Sink::ReversingEnum if Self::is_anim_elem(e) => {
                let mut w = a.literal.clone();
                if let Some(first) = w.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let _ = writeln!(o, "        cx.tree.anp({it}).smoothed_mut().reversing = Reversing::{w};");
                return;
            }
            Sink::Accessor if Self::is_anim_elem(e) && matches!(spec.field, "running()" | "paused()") => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.anim_set_{}({it}, dil_v); }}", self.ex(value, Ek::default()), spec.field.trim_end_matches("()"));
                }
                return;
            }
            Sink::BoundsEnum | Sink::FlickDirEnum | Sink::BarPolicyEnum => {
                let mut w = a.literal.clone();
                if let Some(first) = w.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let ty = match spec.sink {
                    Sink::BoundsEnum => "Bounds",
                    Sink::FlickDirEnum => "Direction",
                    _ => "BarPolicy",
                };
                let _ = writeln!(o, "        {} = {ty}::{w};", self.place(e, spec.field));
                return;
            }
            Sink::AxisEnum if self.item_kind(e) == "ScrollView" => {
                let _ = writeln!(o, "        {} = Axis::{};", self.place(e, spec.field), if a.literal == "horizontal" { "Horizontal" } else { "Vertical" });
                return;
            }
            // wired by construct(), from what sema resolved
            Sink::DragTarget | Sink::ItemRef => return,
            // a Shortcut's combinations, as sema read them: "key:modifiers" words joined by
            // ',' for a sequence's presses, and the sequences by ';'
            Sink::Sequence if e.kind == "Shortcut" && spec.field == "combos" => {
                for seq in a.literal.split(';').filter(|s| !s.is_empty()) {
                    let mut steps = seq.split(',').filter_map(|w| w.split_once(':'));
                    let Some((key, mods)) = steps.next() else { continue };
                    let then: Vec<String> = steps.map(|(k, m)| format!("Step {{ key: {k}, modifiers: {m} }}")).collect();
                    let _ = writeln!(o, "        cx.tree.sc({it}).combos.push(Combo {{ key: {key}, modifiers: {mods}, then: vec![{}] }});", then.join(", "));
                }
                return;
            }
            Sink::Sequence if e.kind == "Shortcut" && spec.field == "context" => {
                let _ = writeln!(o, "        cx.tree.sc({it}).application = {};", a.literal == "ApplicationShortcut");
                return;
            }
            // TreeView.expandKey: a literal dilc reads; tree_make gives the rows their key
            Sink::Sequence if spec.field == "expand_key" => return,
            Sink::Sequence if matches!(spec.field, "keys_priority" | "keys_forward_to") => {
                if spec.field == "keys_priority" {
                    let _ = writeln!(o, "        cx.tree.keysa({it}).after_item = {};", a.literal == "AfterItem");
                }
                return;
            }
            Sink::DragActive => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.drag_set_active({it}, dil_v); }}", self.ex(value, Ek::default()));
                }
                return;
            }
            Sink::ImageSrc => {
                // A literal source became bytes in this file. Anything else that is still
                // constant is handed over as a path and read through the platform's assets.
                if e.image_svg.is_some() {
                    self.icon_source(o, e, &it);
                } else if !e.image_data.is_empty() {
                    let blob = self.image_blob_name(e);
                    if e.image_rgba {
                        let _ = writeln!(o, "        cx.tree.embed_image_rgba({it}, {}, &{blob}, {}, {});", rust_str(&e.image_path), e.image_w, e.image_h);
                    } else {
                        let _ = writeln!(o, "        cx.tree.embed_image_bytes({it}, {}, &{blob});", rust_str(&e.image_path));
                    }
                } else if a.slot < 0 || info.slots[a.slot as usize].source {
                    let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.set_image_source({it}, &dil_v); }}", self.ex(value, Ek::default()));
                }
                return;
            }
            Sink::Accessor if e.kind == "Shortcut" && matches!(a.name.as_str(), "sequence" | "sequences") => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let st = self.shortcut_write(e, &a.name, value, Ek::default());
                    let _ = writeln!(o, "        {st}");
                }
                return;
            }
            Sink::Focus => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.set_focus({it}, dil_v); }}", self.ex(value, Ek::default()));
                }
                return;
            }
            Sink::ButtonsEnum if Self::is_handler_elem(e) || self.item_kind(e) == "MouseArea" => {
                let mask: Vec<&str> = a.literal.split('|').map(|w| match w {
                    "left" => "1u8",
                    "right" => "2u8",
                    "middle" => "4u8",
                    _ => "0xFFu8",
                }).collect();
                let _ = writeln!(o, "        {} = {};", self.place(e, spec.field), mask.join(" | "));
                return;
            }
            Sink::Piece => {
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let _ = writeln!(o, "        {}", self.piece_write(e, spec, &self.ex(value, Ek::default())));
                }
                return;
            }
            // a constant `ToolTip.visible: false` is what the tip starts as: nothing to say
            // (found porting DIL's tests/runtime-tips, R18)
            Sink::Tip if a.slot < 0 && spec.field == "visible" && value.kind == ExprKind::BoolLit && !value.bval => {
                return;
            }
            // a constant `ToolTip.*`: said as the component is made; a `visible: true` may ask a
            // tip host this component holds, through its own dispatcher
            Sink::Tip => {
                // (a binding's is its slot's, in the first recompute)
                if a.slot < 0 || info.slots[a.slot as usize].source {
                    let fire = if spec.field == "visible" { "self.dil_fire_out(cx, &Ctx::default(), fr, args, &mut NoUp);" } else { "{}" };
                    let _ = writeln!(o, "        {}", self.tip_write(e, spec, &self.ex(value, Ek::default()), fire));
                }
                return;
            }
            // a constant `Accessible.role`, the word sema read (dilc:
            // `n.accessible->role = dil::AccessibleRole::<word>;`); a bound one is flush()'s
            Sink::RoleEnum => {
                if !self.recomputed(a) {
                    let word = if a.literal.is_empty() { value.text.rsplit('.').next().unwrap_or("None").to_string() } else { a.literal.clone() };
                    let _ = writeln!(o, "        {} = rdil_ui::a11y::Role::{word};", self.place(e, spec.field));
                }
                return;
            }
            _ => {
                self.todo(&format!("the property {} ({:?})", a.name, spec.sink));
                return;
            }
        }
        // what reads ViewTransition has no slot: the positioner's setup writes it, per item
        if a.per_item {
            return;
        }
        // recomputed in flush(), unless the slot is only there for handlers
        if a.slot >= 0 && !info.slots[a.slot as usize].source {
            return;
        }
        if a.enum_expr {
            self.todo("an enum worked out while running");
            return;
        }
        let word = if a.literal.is_empty() { value.text.as_str() } else { a.literal.as_str() };
        let v = match spec.sink {
            Sink::AlignEnum if a.name == "Layout.alignment" => {
                // Layout.alignment is two words: the one across the layout, which goes
                // where `alignment` goes, and a GridLayout's vertical one. A third,
                // "across||along", is the flag along a box layout's line.
                let (across, rest) = a.literal.split_once('|').unwrap_or((a.literal.as_str(), ""));
                let (down, along) = match rest.strip_prefix('|') {
                    Some(along) => ("", along),
                    None => (rest, ""),
                };
                if !across.is_empty() {
                    let _ = writeln!(o, "        cx.tree.n({it}).align = {};", Self::align_enum(across));
                }
                if !down.is_empty() {
                    let _ = writeln!(o, "        cx.tree.layout({it}).v_align = {};", Self::align_enum(down));
                }
                if !along.is_empty() {
                    let _ = writeln!(o, "        cx.tree.layout({it}).along = {};", Self::align_enum(along));
                }
                return;
            }
            // layoutDirection and flow: one bool each at run time
            Sink::DirEnum | Sink::FlowEnum => (a.literal == "rightToLeft" || a.literal == "topToBottom").to_string(),
            Sink::AlignEnum | Sink::TWrapEnum | Sink::ElideEnum => Self::enum_word(spec.sink, word),
            // fontSizeMode, written literally: sema made it its number
            Sink::SizeModeEnum => word.to_string(),
            // an Image's fillMode, by its word (dilc's fill_enum)
            Sink::FillEnum => {
                let w = if a.literal.is_empty() { value.text.as_str() } else { a.literal.as_str() };
                format!("FillMode::{}", if matches!(w, "PreserveAspectFit" | "PreserveAspectCrop" | "Tile" | "TileVertically" | "TileHorizontally" | "Pad") { w } else { "Stretch" })
            }
            _ => self.for_field(spec, value, self.ex(value, Ek::default())),
        };
        let _ = writeln!(o, "        {} = {v};", self.place(e, spec.field));
    }

    /// Gives an anchored element the lines sema resolved.
    fn anchor_wiring(&self, o: &mut String, e: &Element) {
        self.shapes_wiring(o, e);
        self.layers_wiring(o, e);
        self.transforms_wiring(o, e);
        self.fonts_wiring(o, e);
        if !e.has_anchors {
            return;
        }
        let it = self.item(e);
        // one call for all that follow one target: four bits an edge, in AnchorSlot's order,
        // the line it follows and one
        let mut wires: Vec<(String, u32)> = Vec::new();
        for (i, ae) in e.anchor.iter().enumerate() {
            let Some(target) = ae.target else { continue };
            let to = self.anchor_target(e, self.el(target));
            let line = match ae.line {
                b'l' => 1,
                b'r' => 2,
                b'h' => 3,
                b't' => 4,
                b'b' => 5,
                b'v' => 6,
                _ => 7,
            } << (4 * i as u32);
            match wires.iter_mut().find(|w| w.0 == to) {
                Some(w) => w.1 |= line,
                None => wires.push((to, line)),
            }
        }
        for (to, lines) in wires {
            let _ = writeln!(o, "        cx.tree.wire_anchors({it}, {to}, 0x{lines:x});");
        }
    }

    // ---- flush ----

    /// What recomputing layout slot `s` tells the layout: the item whose size it may have
    /// changed, which the next pass then measures again with everything holding it.
    /// A store into an item's field followed by that item's relayout or repaint, as one call to
    /// rdil-ui's shared setter (`set_relayout(&mut cx.tree, it, dil_v, |t, i| &mut t.n(i).w_off);`)
    /// rather than the look-up, compare, store and walk written out (DECISIONS D90). Only the
    /// plain shape: `place` is `cx.tree.<accessor>(<item>).<field>` and `rl` is exactly
    /// `cx.tree.relayout(<item>);` or `cx.tree.repaint(<item>);`, on that item (after the content
    /// revision when `bump`) or on another plainly named one; anything else is written out as
    /// before.
    fn shared_store(place: &str, rl: &str, bump: bool) -> Option<String> {
        let rest = place.strip_prefix("cx.tree.")?;
        let open = rest.find('(')?;
        let acc = &rest[..open];
        if acc.is_empty() || !acc.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        let close = rest.rfind(").")?;
        let item = &rest[open + 1..close];
        let field = &rest[close + 2..];
        let plain = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !plain(field) || item.is_empty() || item.contains(['(', ')']) {
            return None;
        }
        let item_ok = item.split(['.', '[', ']']).filter(|w| !w.is_empty()).all(plain);
        if !item_ok {
            return None;
        }
        let rl = rl.trim();
        let field_fn = format!("|t, i| &mut t.{acc}(i).{field}");
        if rl == format!("cx.tree.relayout({item});") {
            let f = if bump { "set_bump_relayout" } else { "set_relayout" };
            return Some(format!("{f}(&mut cx.tree, {item}, dil_v, {field_fn});"));
        }
        if bump {
            return None;
        }
        if rl == format!("cx.tree.repaint({item});") {
            return Some(format!("set_repaint(&mut cx.tree, {item}, dil_v, {field_fn});"));
        }
        // another item answers for the change (a scroll bar's view)
        for (what, f) in [("relayout", "set_relayout_on"), ("repaint", "set_repaint_on")] {
            if let Some(on) = rl.strip_prefix(&format!("cx.tree.{what}(")).and_then(|r| r.strip_suffix(");"))
                && !on.is_empty()
                && on.split(['.', '[', ']']).filter(|w| !w.is_empty()).all(plain)
            {
                return Some(format!("{f}(&mut cx.tree, {item}, {on}, dil_v, {field_fn});"));
            }
        }
        None
    }

    fn relayout_stmt(&self, s: &Slot, info: &Info) -> String {
        if !s.geometry || Self::marks_nothing(s) {
            return String::new();
        }
        let Some(el) = s.elem else { return String::new() };
        if s.is_bind {
            // (an instance's or the component's own property: its own recompute)
            return match (self.el(el).bind_elem, self.el(el).bind_spec) {
                (Some(on), Some(_)) => format!("cx.tree.relayout({});", self.item(self.el(on))),
                _ => String::new(),
            };
        }
        if s.state_ov >= 0 && !self.override_marks(s, info) {
            return String::new();
        }
        if s.state_ov >= 0 || s.anchor_ov >= 0 || s.parent_ov >= 0 {
            return format!("cx.tree.relayout({});", self.item(self.el(el)));
        }
        match s.assign {
            Some((ae, ai)) if self.el(ae).props[ai as usize].inst_prop.is_some() => String::new(),
            Some((ae, ai)) if self.el(ae).props[ai as usize].spec.is_none() => "cx.tree.relayout_all();".to_string(),
            Some(_) => format!("cx.tree.relayout({});", self.item(self.el(el))),
            None if !s.source && !s.breakable => "cx.tree.relayout_all();".to_string(),
            None => format!("cx.tree.relayout({});", self.item(self.el(el))),
        }
    }

    /// Whether dilc's C++ for `e` holds a `;`: a lambda (a string with `{...}` in it), or a
    /// string literal with one. write_then_mark() looks for exactly that.
    fn cxx_has_statements(e: &Expr) -> bool {
        match e.kind {
            ExprKind::Interp | ExprKind::Stmts => true,
            // a number put into a string is made one by a lambda
            ExprKind::Binary if e.op == "+" && e.ty.kind == TypeKind::String && e.a.iter().any(|x| x.ty.kind != TypeKind::String) => true,
            ExprKind::StringLit => e.text.contains(';'),
            _ => e.a.iter().any(Self::cxx_has_statements) || e.parts.iter().any(|p| p.expr.as_deref().is_some_and(Self::cxx_has_statements)),
        }
    }

    /// The slots that are looked at rather than written: recomputing one writes no
    /// element, so there is nothing to lay out or paint again for it.
    fn marks_nothing(s: &Slot) -> bool {
        s.is_scale || s.is_bounds || s.is_scroll || s.is_enabled || s.is_shown || s.is_poll || s.is_count || s.is_index || s.is_row || s.is_block_prop || s.is_model_rev || s.is_created || s.is_motion || s.is_state_set || s.sf_what != 0 || s.is_language || s.is_platform || s.is_global || s.is_keyed || s.is_prop
    }

    /// What recomputing slot `s` tells the paint caches: the element it wrote. Nothing for
    /// what writes no element, nor for a geometry slot, whose relayout stamps already.
    fn paint_stmt(&self, s: &Slot, info: &Info) -> String {
        if s.geometry || Self::marks_nothing(s) {
            return String::new();
        }
        let Some(el) = s.elem else { return String::new() };
        // a native object is not drawn
        if Self::is_object(self.el(el)) {
            return String::new();
        }
        if s.is_bind {
            return match (self.el(el).bind_elem, self.el(el).bind_spec) {
                (Some(on), Some(_)) => format!("cx.tree.repaint({});", self.drawn_item(self.el(on))),
                _ => String::new(),
            };
        }
        if s.state_ov >= 0 && !self.override_marks(s, info) {
            return String::new();
        }
        if s.state_ov >= 0 || s.anchor_ov >= 0 || s.parent_ov >= 0 {
            return format!("cx.tree.repaint({});", self.drawn_item(self.el(el)));
        }
        match s.assign {
            Some((ae, ai)) if self.el(ae).props[ai as usize].inst_prop.is_some() => String::new(),
            Some((ae, ai)) if self.el(ae).props[ai as usize].spec.is_none() => "cx.tree.repaint_all();".to_string(),
            Some(_) => format!("cx.tree.repaint({});", self.drawn_item(self.el(el))),
            None if !s.source && !s.breakable => "cx.tree.repaint_all();".to_string(),
            None => format!("cx.tree.repaint({});", self.drawn_item(self.el(el))),
        }
    }

    /// The recompute step for one slot, as (place, value): one plain write, which flush
    /// makes -- and marks -- only when the value changed. Or a whole statement.
    fn slot_stmt(&self, s: &Slot, info: &Info) -> Option<SlotStmt> {
        if s.is_scale || s.is_bounds || s.is_motion || s.is_keyed || s.source {
            return None;
        }
        let k = Ek::default();
        if s.state_ov >= 0 {
            return self.override_stmt(info, s, k).map(SlotStmt::Whole);
        }
        if s.anchor_ov >= 0 {
            return self.anchor_stmt(info, s).map(SlotStmt::Whole);
        }
        if s.parent_ov >= 0 {
            return self.parent_stmt(info, s).map(SlotStmt::Whole);
        }
        if s.is_bind {
            return self.bind_stmt(info, s, k).map(SlotStmt::Whole);
        }
        // How many copies of a repeated block there are. Resizing also lists the
        // container's children again and renumbers what is left.
        if s.is_count {
            let b = self.el(s.elem?);
            let n = b.repeat_index;
            let (mut ka, sp) = (self.outer_args(b), self.block_scope(b));
            if self.view_needs_ctx(b) {
                ka.push_str(", c");
            }
            let int = Type { kind: TypeKind::Int, ..Type::default() };
            return Some(SlotStmt::Whole(match (b.model_kind, b.repeat_model.as_deref(), b.repeat_cond.as_deref(), b.repeat_from.as_deref(), b.repeat_to.as_deref()) {
                (b'i', Some(m), ..) => format!("{{ let dil_n = {}; self.rep{n}_resize(cx{ka}, dil_n, 0); }}", self.active_count(b, format!("max_i(0, ({}) as i32)", self.as_type(m, &int, k)))),
                // switched: off, it follows nothing and so has no rows
                (b'l', ..) if b.repeat_active.is_some() => {
                    let (_, log) = self.block_model(b)?;
                    let on = self.active_count_on(b);
                    format!("{{ let dil_on = {on}; if {sp}rep{n}_q.follow(u64::from(dil_on), if dil_on {{ Some(&{log}) }} else {{ None }}) {{ self.rep{n}_apply(cx{ka}); }} }}")
                }
                (b'm', Some(m), ..) if b.repeat_active.is_some() && !b.table_cells => format!("{{ let dil_m = {}; let dil_on = {}; let (dil_id, dil_l) = if dil_on {{ (model_name(dil_m), cx.model_log(dil_m)) }} else {{ (0, None) }}; if {sp}rep{n}_q.follow(dil_id, dil_l) {{ {sp}rep{n}_m = dil_m; self.rep{n}_apply(cx{ka}); }} }}", self.ex(m, k), self.active_count_on(b)),
                (b'v', Some(m), ..) if b.repeat_active.is_some() => {
                    let (ty, pull) = (self.rust_type(&m.ty), self.block_pull(b));
                    // (a row is borrowed whole, once; the component's two fields are apart)
                    let follow = if b.owning_repeat.is_some() {
                        format!("{{ let dil_sc = &mut {}; dil_sc.rep{n}_q.follow(1, Some(&dil_sc.rep{n}_log)); }}", sp.trim_end_matches('.'))
                    } else {
                        format!("{sp}rep{n}_q.follow(1, Some(&{sp}rep{n}_log));")
                    };
                    format!("{{ let dil_v: {ty} = if {} {{ {} }} else {{ Default::default() }}; if dil_v != {sp}rep{n}_own {{ {follow} {sp}rep{n}_own = dil_v; {sp}rep{n}_log.reset(); {pull} self.rep{n}_apply(cx{ka}); }} }}", self.active_count_on(b), self.ex(m, k))
                }
                // a list property's writes say what changed
                (b'l', ..) => return None,
                // A different model starts the copies again, here and now -- nothing is
                // running but the recompute -- and the same one does nothing, its notices
                // having said what changed.
                (b'm', Some(m), ..) if b.table_cells => format!("{{ let dil_m = {}; if {sp}rep{n}_q.follow(table_model_name(dil_m), cx.table_model_log(dil_m)) {{ {sp}rep{n}_m = dil_m; self.rep{n}_apply(cx{ka}); }} }}", self.ex(m, k)),
                (b'm', Some(m), ..) => format!("{{ let dil_m = {}; if {sp}rep{n}_q.follow(model_name(dil_m), cx.model_log(dil_m)) {{ {sp}rep{n}_m = dil_m; self.rep{n}_apply(cx{ka}); }} }}", self.ex(m, k)),
                // any other list: kept, and started again when it is another
                (b'v', Some(m), ..) => format!("{{ let dil_v: {} = {}; if dil_v != {sp}rep{n}_own {{ {sp}rep{n}_own = dil_v; {sp}rep{n}_log.reset(); {pull} self.rep{n}_apply(cx{ka}); }} }}", self.rust_type(&m.ty), self.ex(m, k), pull = self.block_pull(b)),
                // one branch of an if / else chain: the chain says which of them holds
                (b'c', ..) if b.if_chain => format!("{{ let dil_n = if self.rep{}_pick(cx, c{ka}, {}) {{ 1 }} else {{ 0 }}; self.rep{n}_resize(cx{ka}, dil_n, 0); }}", self.chain_first(b).repeat_index, b.branch),
                (b'c', _, Some(cond), ..) => format!("{{ let dil_n = if {} {{ 1 }} else {{ 0 }}; self.rep{n}_resize(cx{ka}, dil_n, 0); }}", self.cond(cond)),
                (b'r', _, _, Some(from), Some(to)) => format!("{{ let (dil_from, dil_to) = (({}) as i32, ({}) as i32); self.rep{n}_resize(cx{ka}, {len}, dil_from); }}", self.as_type(from, &int, k), self.as_type(to, &int, k), len = self.active_count(b, "max_i(0, dil_to.wrapping_sub(dil_from))".to_string())),
                _ => self.todo("a block's count of this kind"),
            }));
        }
        if s.sf_what != 0 {
            return self.sf_stmt(s).map(SlotStmt::Whole);
        }
        if s.is_index || s.is_row || s.is_model_rev {
            return None; // the copy's `i`, its row, a model's rows: marked, never written
        }
        // an element's own property a binding gives: worked out where it is kept
        if s.is_block_prop {
            let (on, p) = (self.el(s.elem?), crate::sema::members::prop_decl(self.f, s.prop?));
            let init = p.init.as_deref().filter(|_| s.derived)?;
            // one a handler watches is written when it changes, and said
            if on.owning_repeat.is_none() && self.changed_handler(info, s.prop) {
                let (at, v) = (format!("{}{}", self.scope_path(on), self.prop_field(&p.name)), self.as_type(init, &p.ty, k));
                return Some(SlotStmt::Whole(format!("{{ let dil_v = {v}; if {at} != dil_v {{ {at} = dil_v; self.changed.set({}_g::{}); }} }}", snake(&self.comp_of(info).name), self.slot_id(s, info))));
            }
            return Some(SlotStmt::Whole(format!("{}{} = {};", self.scope_path(on), self.prop_field(&p.name), self.as_type(init, &p.ty, k))));
        }
        if s.is_prop {
            let p: &PropDecl = crate::sema::members::prop_decl(self.f, s.prop?);
            if !s.derived {
                return None;
            }
            let init = p.init.as_deref()?;
            // the states' slot writes it, and works this binding out itself
            if info.overrides.iter().any(|ov| ov.prop == s.prop) {
                return None;
            }
            // Animated, and something watches it: heads for the new value, and the handler hears
            // each step (dilc looks at the animation before the watch)
            if !p.is_state
                && self.changed_handler(info, s.prop)
                && let Some(an) = info.anims.iter().find(|a| a.prop == s.prop)
            {
                let (av, cast, field) = (Self::anim_var(an), if p.ty.kind == TypeKind::Color { "" } else { " as f64" }, self.prop_field(&p.name));
                let given = if p.givable { format!("if !self.{}_given ", field.trim_start_matches("r#")) } else { String::new() };
                return Some(SlotStmt::Whole(format!(
                    "{given}{{ let dil_v = {}; {av}.to(&mut cx.tree, c, dil_v, {}); let dil_v = {av}.value(){cast}; if self.{field} != dil_v {{ self.{field} = dil_v; self.changed.set({}_g::{}); }} }}",
                    self.as_type(init, &p.ty, k),
                    self.anim_spec(an),
                    snake(&self.comp_of(info).name),
                    self.slot_id(s, info)
                )));
            }
            // What an `on<Prop>Changed` on a built-in element watches: the value it first comes to
            // is where the watch starts, not a change -- but for `visible`, whose item, shown from
            // the first frame, has become visible, as where it is placed
            if p.hidden && self.changed_handler(info, s.prop) {
                let (field, id) = (self.prop_field(&p.name), format!("{}_g::{}", snake(&self.comp_of(info).name), self.slot_id(s, info)));
                let seen = format!("self.dil_first_{}", field.trim_start_matches("r#"));
                let start = if init.kind == ExprKind::Member && init.text == "visible" { "false" } else { "dil_v.clone()" };
                return Some(SlotStmt::Whole(format!("{{ let dil_v = {}; if !{seen} {{ {seen} = true; self.{field} = {start}; }} if self.{field} != dil_v {{ self.{field} = dil_v; self.changed.set({id}); }} }}", self.as_type(init, &p.ty, k))));
            }
            // `state`, or a property something watches: written when it changes, and said
            if p.is_state || self.changed_handler(info, s.prop) {
                let field = self.prop_field(&p.name);
                // a value given from outside replaced the binding, here as below (a Dialog
                // given `modal: true` went back to the theme's at its first recompute)
                let given = if p.givable { format!("if !self.{}_given ", field.trim_start_matches("r#")) } else { String::new() };
                // a change remembers where it came from: a transition's `out` asks
                let track = info.machines.iter().find(|m| m.prop == s.prop && m.track).map_or(String::new(), |m| format!(" self.{0}_from = self.{field}; self.{0}_moved = true; self.{0}_serial = self.{0}_serial.wrapping_add(1);", m.prefix));
                let track = match info.machines.iter().enumerate().find(|(_, m)| m.prop == s.prop && !m.trans.is_empty()) {
                    // the one running lets go, and the change picks its own
                    Some((mi, m)) => format!(
                        "{track}{undefer} if let Some(dil_t) = self.dil_trans{mi}(self.{0}_trans) {{ cx.tree.anim_stop(dil_t); }} self.{0}_trans = -1; if self.dil_settled {{ let (dil_i, dil_rev) = self.dil_pick{mi}(cx, self.{field}, dil_v); self.{0}_trans = dil_i; if let Some(dil_t) = self.dil_trans{mi}(dil_i) {{ {defers}cx.tree.transition_run(dil_t, dil_rev); }} }}",
                        m.prefix,
                        undefer = if info.overrides.iter().any(|ov| ov.machine == mi as i32 && ov.deferred) { format!(" self.dil_undefer{mi}(cx);") } else { String::new() },
                        defers = {
                            let arms: Vec<String> = m.trans.iter().enumerate().filter(|(_, ti)| !info.trans[**ti as usize].deferred.is_empty()).map(|(li, ti)| format!("{li} => {{ {} }}", info.trans[*ti as usize].deferred.iter().map(|oi| format!("self.dil_defer{oi} = true;")).collect::<Vec<_>>().join(" "))).collect();
                            if arms.is_empty() { String::new() } else { format!("match dil_i {{ {} _ => {{}} }} ", arms.join(" ")) }
                        }
                    ),
                    None => track,
                };
                let track = if info.machines.iter().any(|m| m.prop == s.prop && m.scripts) { format!("{track} self.{}_enter = true;", info.machines.iter().find(|m| m.prop == s.prop).map_or("", |m| m.prefix.as_str())) } else { track };
                // (a list a block repeats over: its copies hear a whole new list)
                let said = if p.as_model { format!(" self.dil_list_{}.reset();", field.trim_start_matches("r#")) } else { String::new() };
                if !track.is_empty() {
                    let said = format!("{said}{}", if self.changed_handler(info, s.prop) { format!(" self.changed.set({}_g::{});", snake(&self.comp_of(info).name), self.slot_id(s, info)) } else { String::new() });
                    return Some(SlotStmt::Whole(format!("{given}{{ let dil_v = {}; if self.{field} != dil_v {{{track} self.{field} = dil_v;{said} }} }}", self.as_type(init, &p.ty, k))));
                }
                let said = format!("{said}{}", if self.changed_handler(info, s.prop) { format!(" self.changed.set({}_g::{});", snake(&self.comp_of(info).name), self.slot_id(s, info)) } else { String::new() });
                return Some(SlotStmt::Whole(format!("{given}{{ let dil_v = {}; if self.{field} != dil_v {{ self.{field} = dil_v;{said} }} }}", self.as_type(init, &p.ty, k))));
            }
            // Animated: heads for the new value, and the storage holds where it has got to,
            // which is what everything reading it sees.
            if let Some(a) = info.anims.iter().find(|a| a.prop == s.prop) {
                let (an, cast) = (Self::anim_var(a), if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
                let field = self.prop_field(&p.name);
                let given = if p.givable { format!("if !self.{}_given ", field.trim_start_matches("r#")) } else { String::new() };
                return Some(SlotStmt::Whole(format!("{given}{{ let dil_v = {}; {an}.to(&mut cx.tree, c, dil_v, {}); self.{field} = {an}.value(){cast}; }}", self.as_type(init, &p.ty, k), self.anim_spec(a))));
            }
            // a list a block repeats over: a new value is a whole new list to its copies, as
            // the setter says it (a `readonly property list<Op> ops: f(width)` over ShapePaths)
            if p.as_model {
                let field = self.prop_field(&p.name);
                let log = format!("self.dil_list_{}", field.trim_start_matches("r#"));
                let given = if p.givable { format!("if !self.{}_given ", field.trim_start_matches("r#")) } else { String::new() };
                return Some(SlotStmt::Whole(format!("{given}{{ let dil_v = {}; if self.{field} != dil_v {{ self.{field} = dil_v; {log}.reset(); }} }}", self.as_type(init, &p.ty, k))));
            }
            // a value given from outside replaced the binding
            if p.givable {
                let field = self.prop_field(&p.name);
                return Some(SlotStmt::Whole(format!("if !self.{}_given {{ let dil_v = {}; self.{field} = dil_v; }}", field.trim_start_matches("r#"), self.as_type(init, &p.ty, k))));
            }
            return Some(SlotStmt::Write(format!("self.{}", self.prop_field(&p.name)), self.as_type(init, &p.ty, k)));
        }
        let (ae, ai) = s.assign?;
        let a = &self.el(ae).props[ai as usize];
        // what reads ViewTransition is set per item, by the positioner's setup (view_trans.rs,
        // which asks with index -1)
        if a.per_item && s.index >= 0 {
            return None;
        }
        let e = self.el(s.elem?);
        // An instance's property: its generated setter, which dirties whatever inside that
        // component depends on it.
        if a.inst_prop.is_some() && info.overrides.iter().any(|ov| ov.elem == s.elem && ov.inst == a.inst_prop) {
            return None;
        }
        if a.req_field.is_some() || a.qry_prop.is_some() {
            return self.request_field_write(e, a, k).map(SlotStmt::Whole);
        }
        if let (Some(ip), Some(value)) = (a.inst_prop, a.value.as_deref()) {
            let p = crate::sema::members::prop_decl(self.f, ip);
            // `model: 24` on a list-of-strings model: the number model, the rows "0" to
            // "23" (DIL's dil::count_strings)
            if a.count_model {
                let int = crate::ast::Type { kind: TypeKind::Int, ..Default::default() };
                return Some(SlotStmt::Whole(format!(
                    "{{ let dil_v: Vec<String> = (0..({}).max(0)).map(|dil_i: i32| dil_i.to_string()).collect(); {}{}.try_update(cx, move |k, cx| k.set_{}(cx, c, dil_v)); }}",
                    self.as_type(value, &int, k),
                    self.scope_path(e),
                    self.var(e),
                    snake(&p.name).trim_start_matches("r#")
                )));
            }
            if let Some(an) = s.elem.and_then(|el| Self::anim_of_inst(info, el, ip)) {
                let (av, cast) = (Self::anim_var(an), if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
                return Some(SlotStmt::Whole(format!(
                    "{{ let dil_v = {}; {av}.to(&mut cx.tree, c, dil_v, {}); let dil_n = {av}.value(){cast}; {}{}.try_update(cx, move |k, cx| k.set_{}(cx, c, dil_n)); }}",
                    self.as_type(value, &p.ty, k),
                    self.anim_spec(an),
                    self.scope_path(e),
                    self.var(e),
                    snake(&p.name).trim_start_matches("r#")
                )));
            }
            // what a link's binding gives is noted for the link's watch
            let noted = self.link_watch_of(info, e, a).map_or(String::new(), |hi| format!("{}dil_pushed{hi} = Some(dil_v.clone()); ", self.scope_path(e)));
            // (through rdil-ui's dil_put: the lease once a component type and value type, the
            // setter by its path -- no closure or vtable at the site; D90)
            return Some(SlotStmt::Whole(format!(
                "{{ let dil_v = {}; {noted}dil_put({}{}, cx, c, dil_v, {}::set_{}); }}",
                self.as_type(value, &p.ty, k),
                self.scope_path(e),
                self.var(e),
                self.inst_type(e),
                snake(&p.name).trim_start_matches("r#")
            )));
        }
        let (spec, value) = (a.spec?, a.value.as_deref()?);
        // A property a state changes is written by the states' slot, which recomputes this
        // binding itself whenever no state is active.
        if info.overrides.iter().any(|ov| ov.elem == s.elem && ov.spec.is_some_and(|sp| crate::sema::same_field(sp, spec))) {
            return None;
        }
        if let Some(st) = s.elem.and_then(|el| self.anim_of(info, el, spec)).and_then(|an| self.anim_write(an, e, spec, value, k)) {
            return Some(SlotStmt::Whole(st));
        }
        if spec.field.starts_with("anchors->pick") {
            return Some(SlotStmt::Whole(self.anchor_pick(e, spec.field, format!("(({}) as i32)", self.ex(value, k)))));
        }
        if let Some(st) = self.guarded_call(e, &a.name, spec, value, k) {
            return Some(st);
        }
        if Self::is_object(e) {
            return Some(SlotStmt::Whole(self.object_write(e, &a.name, self.ex(value, k))));
        }
        if e.kind == "Shortcut" && spec.sink == Sink::Accessor && matches!(a.name.as_str(), "sequence" | "sequences") {
            return Some(SlotStmt::Whole(self.shortcut_write(e, &a.name, value, k)));
        }
        if let Some(st) = self.text_input_slot(e, spec, value, k).or_else(|| self.view_write(e, spec, value, k)).or_else(|| self.painted_write(e, spec, value, k)) {
            return Some(SlotStmt::Whole(st));
        }
        if let Some((place, v)) = self.enums_slot(e, a, spec, value, k) {
            return Some(SlotStmt::Write(place, v));
        }
        if spec.sink == Sink::FormatEnum {
            return None;
        }
        if let Some((read, write, v)) = self.fonts_set(e, spec, value, k) {
            return Some(SlotStmt::Call(read, write, v));
        }
        if let Some(st) = self.layers_put(e, spec, value, k) {
            return Some(SlotStmt::Whole(st));
        }
        if let Some((place, v)) = self.layers_slot(e, spec, value, k).or_else(|| self.transforms_slot(e, spec, value, k)).or_else(|| self.images_slot(e, spec, value, k)) {
            return Some(SlotStmt::Write(place, v));
        }
        match spec.sink {
            Sink::Size => {
                // frac * available + off. The offset is the expression with every
                // percentage read as 0. A fraction that is not a compile-time constant is
                // the difference between reading them as their value and as 0 -- exact,
                // because sema checked the expression is linear.
                let f = format!("cx.tree.n({}).{}", self.item(e), spec.field);
                let off = format!("(({}) * (c.scale as f64)) as f32", self.with_pct(value, false));
                if a.size_frac_const {
                    return Some(SlotStmt::Write(format!("{f}_off"), off));
                }
                Some(SlotStmt::Whole(format!("{{ let dil_off = {off}; let dil_frac = (({}) - ({})) as f32; {f}_off = dil_off; {f}_frac = dil_frac; }}", self.with_pct(value, true), self.with_pct(value, false))))
            }
            Sink::Accessor if Self::is_anim_elem(e) && matches!(spec.field, "running()" | "paused()") => {
                Some(SlotStmt::Whole(format!("{{ let dil_v = {}; cx.tree.anim_set_{}({}, dil_v); }}", self.ex(value, k), spec.field.trim_end_matches("()"), self.item(e))))
            }
            // (marked only when the source changes, as dilc's same_value has it)
            Sink::ImageSrc => Some(SlotStmt::Call(format!("cx.tree.img({}).source()", self.item(e)), format!("cx.tree.set_image_source({}, &dil_v)", self.item(e)), self.ex(value, k))),
            // Drag.active: a call, so a drag starts and ends the moment the binding says it
            // does rather than at the next frame that happens to look
            Sink::DragActive => Some(SlotStmt::Whole(format!("{{ let dil_v = {}; cx.tree.drag_set_active({}, dil_v); }}", self.ex(value, k), self.item(e)))),
            // a call, which says whether anything changed by what it reads back first
            Sink::Focus => {
                let it = self.item(e);
                Some(SlotStmt::Call(format!("cx.tree.has_focus({it})"), format!("cx.tree.set_focus({it}, dil_v)"), self.ex(value, k)))
            }
            // a `contentY:` binding: a move to there, when what it reads changes
            Sink::Field if matches!(spec.field, "content_x_to" | "content_y_to") => {
                let (it, get) = (self.item(e), spec.field.trim_end_matches("_to"));
                Some(SlotStmt::Call(format!("cx.tree.flk({it}).{get}()"), format!("cx.tree.set_{get}({it}, dil_v)"), self.length_ex(value, k)))
            }
            Sink::Field => {
                let place = self.place(e, spec.field);
                let v = if spec.length { self.length_ex(value, k) } else { self.for_field(spec, value, self.ex(value, k)) };
                // kept where a SplitView's drag put it while the binding says what it said
                // before the drag (LayoutAttached::bound_preferred)
                let v = match place.strip_suffix(".pref_w").map(|l| (l, true)).or_else(|| place.strip_suffix(".pref_h").map(|l| (l, false))) {
                    Some((l, horizontal)) if spec.field.starts_with("layout->") => format!("{{ let dil_b = {v}; {l}.bound_preferred({horizontal}, dil_b, c.scale) }}"),
                    _ => v,
                };
                // What a component says it measures to is read by whoever holds it, and
                // that read is a content read, which only looks again when something says
                // the content changed. Saying so here is what makes a label that measured
                // itself late reach the control around it.
                if spec.field == "implicit_w" || spec.field == "implicit_h" {
                    return Some(SlotStmt::Implicit(place, v));
                }
                if spec.field == "current_index" && self.item_kind(e) == "StackLayout" {
                    return Some(SlotStmt::Stack(self.item(e), v));
                }
                // dilc tests the value before it marks (set_changed) only when its C++ is
                // one plain expression; a string built in pieces is written and marked
                // every time it is recomputed
                if Self::cxx_has_statements(value) {
                    return Some(SlotStmt::Whole(format!("{place} = {v};")));
                }
                Some(SlotStmt::Write(place, v))
            }
            // `ToolTip.*` on an item (tip.rs; DIL's dil::tip_*): the item's attached tip, told
            // with the dispatcher a tip host is reached through (D61: flush has the chain)
            Sink::Tip => Some(SlotStmt::Whole(self.tip_write(e, spec, &self.ex(value, k), "self.dil_fire_out(cx, c, fr, args, &mut *up)"))),
            Sink::Piece => Some(SlotStmt::Whole(self.piece_write(e, spec, &self.ex(value, k)))),
            _ => {
                self.todo(&format!("a binding of {} ({:?})", a.name, spec.sink));
                None
            }
        }
    }

    // ---- a component ----

    fn component(&self, o: &mut String, info: &Info) {
        let c = self.comp_of(info);
        let Some(c_id) = info.comp else { return };
        let name = &c.name;
        *self.cur_watch.borrow_mut() = info.measure_watch.iter().filter_map(|w| w.elem).collect();
        *self.cur_name.borrow_mut() = name.clone();
        let Some(root_id) = c.root else {
            self.todo("a component with no root");
            return;
        };
        let root = self.item(self.el(root_id));
        let w = info.words.max(1) as usize;
        // every element written, a Connections among them; `elems` below is what has a part
        // in the tree
        let all: Vec<&Element> = info.elements.iter().map(|&id| self.el(id)).collect();
        let is_connections = |e: &Element| e.kind == "Connections" && e.conn_target.is_some();
        for &written in &all {
            // what a Connections gathers is heard on its target
            let e = if is_connections(written) { written.conn_target.map_or(written, |t| self.el(t)) } else { written };
            if written.repeat {
                self.todo("a repeated block among the elements");
            }
            if let Some(b) = written.owning_repeat.map(|b| self.el(b)) {
                self.block_gate(b, Some(written));
            }
            if (written.is_handler && !Self::is_handler_elem(written)) || (written.conn_target.is_some() && !is_connections(written)) {
                self.todo(&format!("a handler element of this kind ({})", written.kind));
            }
            for h in &written.handlers {
                let signal = h.kind == HandlerKind::Signal && e.instance_of.is_some() && h.signal_of.is_some() && h.rt_field.is_empty() && !h.own_signal && h.signal_global.is_none();
                // the component's own signal, handled by itself: emit_x() calls it
                // (and a Connections on it in a block, every copy's: heard_calls)
                let own = h.kind == HandlerKind::Signal && h.own_signal && h.signal_of.is_some();
                let keys = h.kind == HandlerKind::Keys && !e.is_handler && !h.has_param_list;
                let script = h.kind == HandlerKind::StateScript;
                // (`function onTextChanged() { }` and `onTextChanged: () => { }` name no parameter)
                let watch = script || h.kind == HandlerKind::Changed && h.prop.is_some() && (!h.has_param_list || h.param_names.is_empty());
                // Component.onCompleted: run once, at the end of the first recompute
                let completed = h.kind == HandlerKind::Completed && written.owning_repeat.is_none() && !h.has_param_list;
                let signal = signal || (h.kind == HandlerKind::Signal && (Self::is_object(e) || Self::is_request(e) || (Self::is_painted(e) && written.owning_repeat.is_none())));
                let heard = h.kind == HandlerKind::Signal && h.signal_global.is_some() && h.signal_of.is_some();
                let polled = Self::watched_poll(written, h);
                // (one in a copy is the copy's own: blocks_more.rs copy_global_changed)
                let global_watch = h.kind == HandlerKind::GlobalChanged && h.param_names.is_empty();
                if h.kind != HandlerKind::Clicked && h.kind != HandlerKind::FuncOverride && h.kind != HandlerKind::StackEvent && h.kind != HandlerKind::ViewEvent && !Self::table_signal(e, h) && !Self::block_signal(e, h) && !Self::group_signal(e, h) && !global_watch && !polled && !signal && !own && !heard && !keys && !watch && !completed && !((Self::is_lifecycle(h) || h.kind == HandlerKind::Destruction) && written.owning_repeat.is_none() && !h.has_param_list) && Self::elem_signal(e, h).is_none() {
                    self.todo(&format!("a handler of this kind ({:?} on {} field={} own={} global={} params={} inst={} prop={})", h.kind, e.kind, h.rt_field, h.own_signal, h.signal_global.is_some(), h.has_param_list, e.instance_of.is_some(), h.prop.is_some()));
                }
                if h.has_native() && h.kind == HandlerKind::Keys {
                    self.todo("a native handler in a repeated block, or one with parameters");
                }
            }
            let e = written;
            if e.attached_as == "animation" && !e.pseudo {
                let plain = Self::is_anim_elem(e) && e.owning_repeat.is_none();
                let held = |r: &crate::ast::AnimRef| usize::try_from(r.ov).ok().and_then(|i| info.overrides.get(i)).is_some_and(|ov| ov.anim >= 0 || (r.how == b'd' && ov.deferred));
                let moves = e.anim_props.iter().all(|r| (r.ov < 0 || held(r)) && r.spec.is_none_or(|sp| matches!(sp.sink, Sink::Field | Sink::Size) || (held(r) && Self::enum_ty(sp).is_some()))) && (e.anim_props.len() == 1 || e.anim_props.iter().all(|r| r.behavior.is_none()));
                if !plain || !moves {
                    self.todo(&format!("an animation element of this kind ({})", e.kind));
                }
            }
            // What is written as an element and is none at run time: a State and what it holds
            // (sema made them the states' slots), a StateGroup, and a Behavior holding one
            // plain animation (an `animate`).
            let folded = matches!(e.attached_as.as_str(), "states" | "stateItem" | "behavior" | "animation") || e.kind == "StateGroup" || e.kind == "Component" || e.kind == "ObjectModel" || matches!(e.kind.as_str(), "Binding" | "ListModel" | "ListElement") || (matches!(e.kind.as_str(), "SortFilterModel" | "DelegateModel" | "DelegateModelGroup" | "TreeRows") && e.owning_repeat.is_none());
            let on_global = e.kind == "Connections" && e.conn_target.is_none() && e.handlers.iter().all(|h| h.signal_global.is_some() || h.kind == HandlerKind::GlobalChanged);
            if e.pseudo && !is_connections(e) && !folded && !on_global {
                self.todo(&format!("the element {}", e.kind));
            }
            if e.instance_of.is_some() && e.children.iter().any(|&k| self.repeated_slot(e, self.el(k))) {
                self.todo("an instance with a slot of one element per copy");
            }
        }
        // The repeated blocks, and what is written in each: a copy's own (D33). `elems` is
        // what the component itself holds.
        let blocks: Vec<&Element> = info.repeats.iter().map(|&b| self.el(b)).collect();
        let tblocks: Vec<&Element> = blocks.iter().copied().filter(|b| b.owning_repeat.is_none()).collect();
        for b in &blocks {
            self.block_gate(b, None);
        }
        for sl in info.slots.iter().filter(|sl| self.slot_block(sl).is_some() && !sl.is_index) {
            if sl.is_block_prop {
                continue;
            }
            if (Self::polled(sl) || (sl.source && !sl.is_bind && !sl.is_prop && sl.state_ov < 0 && !sl.is_poll && !sl.is_scroll)) && !sl.breakable {
                continue;
            }
            // a binding a handler may replace: the row keeps whether it has
            if sl.breakable && sl.assign.is_some() && !sl.is_bind && !sl.is_prop && sl.state_ov < 0 && !sl.is_poll && !sl.is_scroll {
                continue;
            }
            // (a Binding on an element of its own copy is recomputed with the copy)
            if sl.is_bind && !sl.breakable {
                continue;
            }
            if sl.breakable || sl.state_ov >= 0 || sl.is_bind || sl.is_poll || sl.is_scroll || sl.is_prop || sl.source {
                self.todo("a slot of this kind in a repeated block");
            }
        }
        let lmodels: Vec<&Element> = all.iter().copied().filter(|e| e.kind == "ListModel" && e.owning_repeat.is_none()).collect();
        let belems = |b: &Element| -> Vec<&Element> { all.iter().copied().filter(|e| e.owning_repeat.map(|x| self.el(x).repeat_index) == Some(b.repeat_index) && !e.pseudo).collect() };
        let elems: Vec<&Element> = all.iter().copied().filter(|e| !is_connections(e) && !e.pseudo && e.owning_repeat.is_none()).collect();
        for fd in &c.funcs {
            if fd.dispatched || fd.key_reads {
                self.todo("a native, replaceable, dispatched or keyed function");
            }
        }
        for po in &info.parent_ovs {
            if po.elem.is_none_or(|e| self.el(e).owning_repeat.is_some()) {
                self.todo("a state's parent of a copy");
            }
        }
        for ao in &info.anchor_ovs {
            if ao.elem.is_none_or(|e| self.el(e).owning_repeat.is_some()) {
                self.todo("a state's anchors on a copy");
            }
        }
        for m in &info.machines {
            if m.prop.is_none() {
                self.todo("a state machine with no state property");
            }
        }
        for ov in &info.overrides {
            let moved = usize::try_from(ov.anim).ok().and_then(|i| info.anims.get(i));
            // (a ParentChange that keeps the item where it is, is not written out yet; what
            // is held back is an element's own field)
            let plain = moved.is_none_or(Self::anim_plain) && (!ov.deferred || ov.spec.is_some());
            let on = ov.elem.map(|e| self.el(e));
            // the component's own property, one of a component held here, or an element's field
            let held_here = ov.inst.is_some() && on.is_some_and(|e| e.instance_of.is_some() && e.owning_repeat.is_none());
            let named = ov.prop.is_some() || held_here || (ov.spec.is_some_and(|sp| matches!(sp.sink, Sink::Field | Sink::Size) || Self::enum_ty(sp).is_some()) && on.is_some_and(|e| (e.instance_of.is_none() || ov.spec.is_some_and(|sp| NODE_FIELDS.contains(&sp.field))) && e.owning_repeat.is_none() && !e.is_handler && !e.pseudo));
            if !plain || !named {
                self.todo("a state's change of this kind");
            }
            // an enum is not a number: nothing moves it there
            if ov.spec.is_some_and(|sp| Self::enum_ty(sp).is_some()) && ov.anim >= 0 {
                self.todo("an enum an animation moves");
            }
        }
        for a in &info.anims {
            if !Self::anim_plain(a) || (a.elem.is_some_and(|e| self.el(e).owning_repeat.is_some()) && !self.copy_anim(a)) {
                self.todo("an animation a Behavior, a state or a transition moves");
            }
        }

        // ---- the slots ----
        let g = format!("{}_g", snake(name));
        let _ = writeln!(o, "\n/// One bit per reactive slot. Writing a slot dirties the whole transitive set below\n/// it, which rdilc computed at build time, so invalidation at run time is a single OR.\n#[allow(non_upper_case_globals, dead_code)]\nmod {g} {{");
        for s in &info.slots {
            let _ = writeln!(o, "    pub const {}: usize = {};", self.slot_id(s, info), s.index);
        }
        let _ = writeln!(o, "\n    /// Layout passes per update. A slot at level N is evaluated after N passes; one\n    /// that reads resolved geometry sits a level above the geometry bindings that can\n    /// change what it reads.\n    pub const PASSES: usize = {};\n", info.passes);
        for s in &info.slots {
            let m = &info.masks[s.index as usize];
            let sparse = Self::sparse_mask(m);
            let _ = writeln!(o, "    const M{}: [u16; {}] = {:?}; // {}", s.index, sparse.len(), sparse, self.slot_desc(s));
        }
        let _ = write!(o, "\n    pub static MASKS: [&[u16]; {}] = [", info.slots.len());
        for i in 0..info.slots.len() {
            let _ = write!(o, "{}&M{i}", if i > 0 { ", " } else { "" });
        }
        let _ = writeln!(o, "];\n\n    pub const LAYOUT_MASK: [u64; {w}] = {};", words(&info.layout_mask));
        // What reads a property a transition's PropertyAction lets go.
        for (i, ov) in info.overrides.iter().enumerate().filter(|(_, ov)| ov.deferred && ov.slot >= 0) {
            let mut m = info.masks[ov.slot as usize].clone();
            if let Some(x) = m.get_mut((ov.slot >> 6) as usize) {
                *x &= !(1u64 << (ov.slot & 63));
            }
            let _ = writeln!(o, "    pub const DF{i}: [u64; {w}] = {};", words(&m));
        }
        // What reads each property an animation moves, and none of what writes it.
        for e in elems.iter().filter(|e| Self::is_anim_elem(e)) {
            for (i, r) in e.anim_props.iter().enumerate().filter(|(_, r)| r.behavior.is_none() && r.ov < 0 && r.view < 0) {
                let _ = writeln!(o, "    /// what reads {}\n    pub const AW{}_{i}: [u64; {w}] = {};", r.name, e.index, words(&self.anim_readers(info, r)));
            }
        }
        let _ = writeln!(o, "\n    /// The bindings that read where something ended up. A picture arriving from a worker\n    /// moves things without any slot having changed, so they are marked dirty together\n    /// when one does.\n    pub const GEOM_READ_MASK: [u64; {w}] = {};\n", words(&info.geom_read_mask));
        for b in &blocks {
            let mut m = vec![0u64; w];
            // (its own, and those of the blocks written in it: they are handed on through it)
            let within = |sl: &Slot| {
                let mut cur = self.slot_block(sl).map(|x| self.el(x));
                while let Some(x) = cur {
                    if x.repeat_index == b.repeat_index {
                        return true;
                    }
                    cur = x.owning_repeat.map(|o| self.el(o));
                }
                false
            };
            for sl in info.slots.iter().filter(|sl| within(sl)) {
                m[(sl.index >> 6) as usize] |= 1u64 << (sl.index & 63);
            }
            let _ = writeln!(o, "    /// what a copy of block {} works out: shared from the component's own dirty bits\n    pub const COPY{}: [u64; {w}] = {};\n", b.repeat_index, b.repeat_index, words(&m));
        }
        let _ = write!(o, "    pub const LEVELS: [[u64; {w}]; {}] = [", info.passes + 1);
        for (lv, m) in info.level_masks.iter().enumerate().take(info.passes as usize + 1) {
            let _ = write!(o, "{}{}", if lv > 0 { ", " } else { "" }, words(m));
        }
        let _ = writeln!(o, "];");
        let reflected = |t: &Type| self.reflectable(t);
        let vt = Self::reflect_kind;
        let rprops: Vec<&PropDecl> = c.props.iter().filter(|p| reflected(&p.ty) && !p.hidden && !p.is_alias).collect();
        let rcallbacks: Vec<&crate::ast::CallbackDecl> = c.callbacks.iter().filter(|k| k.params.iter().all(|p| reflected(&p.ty))).collect();
        if self.reflects(c) {
            let _ = writeln!(o, "\n    // ---- reflection (--hooks) ----\n    use rdil_ui::generated::{{CallbackInfo, ElementInfo, PropInfo, TypeInfo, ValueType}};\n\n    pub static TYPE_INFO: TypeInfo = TypeInfo {{\n        name: {},\n        base: {},\n        props: &[", rust_str(name), rust_str(&c.base));
            for p in &rprops {
                let derived = !p.is_alias && p.slot >= 0 && info.slots[p.slot as usize].derived;
                let _ = writeln!(o, "            PropInfo {{ name: {}, ty: ValueType::{}, readonly: {}, settable: {} }},", rust_str(&p.name), vt(&p.ty), derived || p.readonly, !(derived || p.readonly));
            }
            let _ = writeln!(o, "        ],\n        callbacks: &[");
            for k in &rcallbacks {
                let _ = writeln!(o, "            CallbackInfo {{ name: {}, param_count: {} }},", rust_str(&k.name), k.params.len());
            }
            let _ = writeln!(o, "        ],\n        elements: &[");
            for e in &all {
                let _ = writeln!(o, "            ElementInfo {{ id: {}, kind: {}, parent: {} }},", rust_str(&e.id), rust_str(&e.kind), e.parent.map_or(-1, |p| self.el(p).index));
            }
            let _ = writeln!(o, "        ],\n    }};");
        }
        let _ = writeln!(o, "}}");

        // ---- the type ----
        for b in &blocks {
            let n = b.repeat_index;
            let _ = writeln!(o, "\n/// One copy of block {n} (dilc's Rep{n}). Rows of data: what a copy does is {name}'s to do,\n/// by the copy's place among them (D33).\nstruct {name}Rep{n} {{\n    /// its number: the block's variable\n    i: i32,\n    /// the wakes of the components it holds\n    dil_kids: Vec<Rc<Wake>>,{cell}", cell = self.table_copy_fields(b));
            for e in belems(b) {
                o.push_str(&self.copy_member_decls(e));
                o.push_str(&self.copy_anim_decls(info, e));
            }
            for m in self.copy_models(info, b) {
                let _ = writeln!(o, "    /// ListModel {}\n    {}: ModelId<{}>,", m.id, self.var(m), self.lm_row(m));
            }
            o.push_str(&self.copy_global_fields(info, b, false));
            let _ = writeln!(o, "    /// what its handlers fire as\n    owner: u32,");
            for e in belems(b) {
                for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Clicked) {
                    let _ = writeln!(o, "    #[allow(dead_code)]\n    tap{}: HandlerId,", h.index);
                }
            }
            for e in belems(b) {
                for p in &e.block_props {
                    let _ = writeln!(o, "    /// `{}`, of each copy\n    {}: {},", p.name, self.prop_field(&p.name), self.rust_type(&p.ty));
                }
            }
            for x in blocks.iter().filter(|x| x.owning_repeat.map(|o| self.el(o).repeat_index) == Some(n)) {
                let _ = write!(o, "{}", self.block_members(name, x));
            }
            self.copy_geo_fields(o, info, info.repeats[n as usize]);
            let _ = writeln!(o, "    wake: Rc<Wake>,\n    dirty: DirtyBits<{w}>,\n    layout_dirty: LayoutFlag,\n}}");
        }
        let _ = writeln!(o, "\npub struct {name} {{\n    // properties");
        for p in &c.props {
            if p.is_alias {
                continue; // no storage: alias.rs's getter and setter
            }
            if p.persist {
                self.persist_ok(p);
            }
            let _ = writeln!(o, "    {}: {},", self.prop_field(&p.name), self.rust_type(&p.ty));
            if p.hidden {
                let _ = writeln!(o, "    /// the watch has had its first value\n    #[allow(dead_code)]\n    dil_first_{}: bool,", self.prop_field(&p.name).trim_start_matches("r#"));
            }
            if p.givable && p.slot >= 0 && info.slots[p.slot as usize].derived {
                let _ = writeln!(o, "    /// its binding was replaced: a value was given from outside\n    {}_given: bool,", self.prop_field(&p.name).trim_start_matches("r#"));
            }
        }
        let _ = writeln!(o, "\n    // the element tree");
        let insts: Vec<&Element> = elems.iter().copied().filter(|e| e.instance_of.is_some()).collect();
        self.kids_begin(&insts);
        for e in &elems {
            if e.instance_of.is_some() {
                let v = self.var(e);
                let _ = writeln!(o, "    {v}: Handle<{}>,\n    {v}_root: ItemId,\n    {v}_owner: u32,", self.inst_type(e));
            } else if Self::is_behavior(e) {
                let _ = writeln!(o, "    {}: Behavior,", self.var(e));
            } else if Self::is_anim_elem(e) {
                let _ = writeln!(o, "    {}: AnimId,", self.var(e));
            } else if Self::is_handler_elem(e) {
                let _ = writeln!(o, "    {}: HandlerId,", self.var(e));
            } else {
                let _ = writeln!(o, "    {}: ItemId,", self.var(e));
            }
        }
        let given = c.root_given.len();
        if given > 0 {
            let _ = writeln!(o, "\n    /// The root's properties an instance wrote: the component's own bindings of them\n    /// stand aside.\n    pub given: [bool; {given}],");
        }
        let handlers: Vec<(&Element, &crate::ast::Handler)> = all
            .iter()
            .flat_map(|&e| {
                let on = if is_connections(e) { e.conn_target.map_or(e, |t| self.el(t)) } else { e };
                e.handlers.iter().map(move |h| (on, h))
            })
            // a block's own: onItemAdded and the like (blocks are not among the elements)
            .chain(info.repeats.iter().map(|&r| self.el(r)).flat_map(|b| b.handlers.iter().filter(|h| Self::block_signal(b, h)).map(move |h| (b, h))))
            .collect();
        let breaks = info.slots.iter().any(|s| s.breakable);
        let _ = writeln!(o, "\n    /// what this component's handlers fire as (Fire::owner)\n    owner: u32,");
        if self.reflects(c) {
            let _ = writeln!(o, "    /// what a spy attached (Reflect::attach)\n    hooks: Listeners,");
        }
        let testcase = c.base == "TestCase" || c.ancestors.iter().any(|a| a == "TestCase");
        o.push_str(&self.created_fields(info).0);
        o.push_str(&self.own_content_field(info, false));
        o.push_str(self.later_fields().0);
        if testcase {
            if !self.opt.hooks {
                self.todo("a TestCase without --hooks");
            }
            let _ = writeln!(o, "    /// its clock and its draw list (rdil_test::case)\n    tc: rdil_test::case::TestCaseState,");
            // its SignalSpys, attached by the suite's start (dilc's dil_spy_<id>_)
            for sp in &c.spies {
                let _ = writeln!(o, "    #[allow(dead_code)]\n    dil_spy_{}: rdil_test::screen::SignalSpy,", sp.id);
            }
        }
        // (a copy's taps are the copy's: made with it)
        let taps: Vec<(&Element, &crate::ast::Handler)> = handlers.iter().copied().filter(|(e, h)| h.kind == HandlerKind::Clicked && e.owning_repeat.is_none()).collect();
        for (_, h) in &taps {
            let _ = writeln!(o, "    #[allow(dead_code)]\n    tap{}: HandlerId,", h.index);
        }
        if breaks {
            let _ = writeln!(o, "    /// bindings a handler has replaced\n    broken: Bits<{w}>,");
        }
        // what is polled: (the slot, the field that keeps what was last seen, the read, its type)
        let mut polls: Vec<(&Slot, String, String, String)> = Vec::new();
        for s in &info.slots {
            let Some(e) = s.elem.map(|el| self.el(el)) else { continue };
            if s.is_poll {
                if e.owning_repeat.is_some() {
                    continue; // each copy's own (copy_polls)
                }
                if s.through_base.is_some() && s.through_what == b'N' {
                    continue; // said by its id
                }
                if let Some(of) = s.through_base.as_deref() {
                    // through an element value: the member itself, compared as DIL's is (a
                    // Window's revision is R9's)
                    if s.through_window {
                        let read = format!("rdil_ui::window::window_revision(cx, {})", self.ex(of, Ek::default()));
                        polls.push((s, format!("seen_poll{}", s.index), read, "u32".to_string()));
                        continue;
                    }
                    let read = format!("rdil_ui::window::through_read(&cx.tree, {}, '{}')", self.ex(of, Ek::default()), s.through_what as char);
                    polls.push((s, format!("seen_poll{}", s.index), read, "f64".to_string()));
                    continue;
                }
                match self.poll_read(s) {
                    Some((read, ty)) => polls.push((s, format!("seen_poll{}", s.index), read, ty)),
                    None => {
                        self.todo("a polled read of this kind");
                    }
                }
            } else if (s.is_shown || s.is_enabled) && e.owning_repeat.is_none() {
                if e.owning_repeat.is_some() {
                    continue;
                }
                let what = if s.is_shown { ("shown", "visible") } else { ("enabled", "enabled") };
                polls.push((s, format!("seen_{}_{}", what.0, self.var(e)), format!("cx.tree.effective_{}({})", what.1, self.item(e)), "bool".to_string()));
            } else if s.is_scroll {
                if e.owning_repeat.is_some() && e.instance_of.is_none() {
                    continue; // each copy's own (copy_polls)
                }
                if e.owning_repeat.is_some() || e.instance_of.is_some() {
                    self.todo("a scroll position in a repeated block or of an instance");
                    continue;
                }
                // a view of its own keeps count of what moved it; a ScrollView has its offset
                let get = if e.kind == "ScrollView" { "offset()" } else { "scroll_serial()" };
                polls.push((s, format!("seen_{}", self.var(e)), format!("cx.tree.flk({}).{get}", self.item(e)), "f32".to_string()));
            }
        }
        for (_, seen, _, ty) in &polls {
            let _ = writeln!(o, "    {seen}: {ty},");
        }
        // what each watched read last saw
        let watches: Vec<(&Element, &crate::sema::info::MeasureWatch)> = info.measure_watch.iter().filter_map(|w| w.elem.map(|el| (self.el(el), w))).collect();
        for (e, _) in &watches {
            if e.owning_repeat.is_some() {
                continue; // the row's (blocks_more.rs)
            }
            let _ = writeln!(o, "    /// its implicit size, as last read\n    meas_{}: Size,", self.var(e));
            if e.instance_of.is_some() {
                let _ = writeln!(o, "    /// ...and its own (Tree::own_size)\n    own_{}: Size,", self.var(e));
            }
        }
        if !watches.is_empty() {
            let _ = writeln!(o, "    meas_depth: u8,");
        }
        for a in info.anims.iter().filter(|a| !self.copy_anim(a)) {
            let _ = writeln!(o, "    /// a value on its way (`animate`)\n    {}: {},", a.var.trim_end_matches('_'), self.anim_type(a));
        }
        let _ = writeln!(o, "    /// its bindings have been computed once: what an animation reads is there\n    dil_settled: bool,");
        for pr in self.fast_props(info) {
            let _ = writeln!(o, "    /// a holder reads it, which fast frames move\n    dil_heard_{}: bool,", self.prop_field(&crate::sema::members::prop_decl(self.f, pr).name).trim_start_matches("r#"));
        }
        // The version of each global property read here, as last seen, and the epoch they
        // were looked at in.
        if info.slots.iter().any(|sl| sl.is_global || sl.is_platform) {
            let _ = writeln!(o, "    /// Cx::globals_epoch() at the last look\n    seen_globals_ep: u32,");
        }
        // One counter per platform fact this component reads -- the display, the app's
        // lifecycle state, the clipboard.
        let reads = self.version_reads(info);
        if !reads.is_empty() {
            let _ = writeln!(o, "    /// the versions of the globals and platform facts it reads, as last synced (dil_reads)\n    dil_seen: [u32; {}],", reads.len());
        }
        for sl in info.slots.iter().filter(|sl| sl.is_global) {
            if !sl.changed_handlers.is_empty() {
            }
        }
        // A Binding on the component's own property: whether it holds it, and the value it
        // gives back when it lets go.
        for e in info.elements.iter().map(|&el| self.el(el)).filter(|e| e.bind_slot >= 0) {
            if let Some(p) = e.bind_prop.map(|p| crate::sema::members::prop_decl(self.f, p)) {
                let _ = writeln!(o, "    dil_bind{0}_on: bool,\n    dil_bind{0}_was: {1},", e.bind_slot, self.rust_type(&p.ty));
            }
        }
        for m in &info.machines {
            let _ = writeln!(o, "    /// what a handler last assigned\n    {}_set: {},", m.prefix, m.enum_name);
            if m.track {
                let _ = writeln!(o, "    /// the state it was in before, whether it changed this frame, and a count of changes\n    {0}_from: {1},\n    {0}_moved: bool,\n    {0}_serial: u32,", m.prefix, m.enum_name);
            }
            if !m.trans.is_empty() {
                let _ = writeln!(o, "    /// the transition running, or -1\n    {}_trans: i32,", m.prefix);
            }
            if m.scripts {
                let _ = writeln!(o, "    /// a state was entered: its scripts are due\n    {}_enter: bool,", m.prefix);
            }
        }
        for (i, ov) in info.overrides.iter().enumerate() {
            // what each property a state changes goes back to
            match ov.spec {
                Some(sp) if sp.sink == Sink::Size => {
                    let _ = writeln!(o, "    dil_rest{i}_mode: SizeMode,\n    dil_rest{i}_frac: f32,\n    dil_rest{i}_off: f32,");
                }
                // Layout.fillWidth, Layout.fillHeight and LayoutMirroring.enabled are three
                // things in the item -- yes, no, and not written (-1)
                Some(sp) if Self::tri_state(sp) => {
                    let _ = writeln!(o, "    dil_rest{i}: i8,");
                }
                Some(sp) if Self::enum_ty(sp).is_some() => {
                    let _ = writeln!(o, "    dil_rest{i}: {},", Self::enum_ty(sp).unwrap_or(""));
                }
                Some(sp) => {
                    let _ = writeln!(o, "    dil_rest{i}: {},", self.rust_type(&Type { kind: sp.ty, ..Type::default() }));
                }
                None => {
                    if let Some(p) = ov.prop.or(ov.inst) {
                        let _ = writeln!(o, "    dil_rest{i}: {},", self.rust_type(&crate::sema::members::prop_decl(self.f, p).ty));
                    }
                }
            }
        }
        for (i, ov) in info.overrides.iter().enumerate() {
            if ov.snapshot {
                for (st, ch) in &ov.values {
                    let res = { let chg = &self.f.elem(ch.state.elem).states[ch.state.index as usize].changes[ch.index as usize]; chg.expl || chg.keep != 0 }; if res {
                        let name = self.f.elem(st.elem).states[st.index as usize].name.clone();
                        let _ = writeln!(o, "    /// worked out as the state is entered\n{}", self.ov_storage(ov, &format!("dil_snap{i}_{name}")).0);
                    }
                }
            }
            if ov.snapshot || ov.leave_keep {
                let _ = writeln!(o, "    /// the state change it last looked at\n    dil_seen{i}: u32,");
            }
            if Self::kept_member(ov) {
                let _ = writeln!(o, "    /// its own binding lost for good\n    dil_kept{i}: bool,");
            }
            if ov.deferred {
                let _ = writeln!(o, "    /// a transition holds its value back\n    dil_defer{i}: bool,\n{}", self.ov_storage(ov, &format!("dil_pend{i}")).0);
            }
        }
        let watched = c.props.iter().enumerate().any(|(i, _)| self.changed_handler(info, Some(crate::sema::members::comp_prop(c_id, i))));
        if watched {
            let _ = writeln!(o, "    /// the properties that changed, for what watches them\n    changed: Bits<{w}>,");
            for p in self.told_props(info) {
                let p = crate::sema::members::prop_decl(self.f, p);
                let _ = writeln!(o, "    /// what its on<Property>Changed was last run for\n    dil_told_{}: {},", self.prop_field(&p.name).trim_start_matches("r#"), self.rust_type(&p.ty));
            }
        }
        let _ = writeln!(o, "    /// The polls have run once. Until then every one of them marks its slot: what `seen`\n    /// starts as is not what was last read.\n    polled: bool,");
        self.twoway_fields(o, info, c);
        self.geo_fields(o, info);
        self.object_fields(o, info);
        self.request_fields(o, info);
        self.keyed_fields(o, info);
        let completes: Vec<i32> = handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Completed && e.owning_repeat.is_none()).map(|(_, h)| h.index).collect();
        if !completes.is_empty() {
            let _ = writeln!(o, "    /// Component.onCompleted has run\n    completed: bool,");
        }
        o.push_str(&Self::app_fields(&handlers, false));
        o.push_str(&self.persist_fields(c, false));
        o.push_str(&self.sf_fields(info, false));
        o.push_str(&self.dm_fields(info, false));
        o.push_str(&self.tree_fields(info, false));
        o.push_str(Self::language_field(info, false));
        for e in elems.iter() {
            for p in &e.block_props {
                let _ = writeln!(o, "    /// `{}`, written on an element\n    {}: {},", p.name, self.prop_field(&p.name), self.rust_type(&p.ty));
            }
        }
        for b in &tblocks {
            let _ = write!(o, "{}", self.block_members(name, b));
        }
        for p in c.props.iter().filter(|p| p.as_model) {
            let _ = writeln!(o, "    /// what the list `{}` said: a block repeats over it\n    dil_list_{}: ModelLog,", p.name, self.prop_field(&p.name).trim_start_matches("r#"));
        }
        // a model property: which model, and its revision, as last looked at
        for p in c.props.iter().filter(|p| matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) && p.rev_slot >= 0) {
            let n = self.prop_field(&p.name);
            let n = n.trim_start_matches("r#");
            let _ = writeln!(o, "    seen_model_{n}: {},\n    seen_rev_{n}: u32,", self.rust_type(&p.ty));
        }
        // the ListModels written here: models of the context this component made (D34)
        for m in &lmodels {
            let _ = writeln!(o, "    /// ListModel {}\n    {}: ModelId<{}>,", m.id, self.var(m), self.lm_row(m));
        }
        if !blocks.is_empty() {
            let _ = writeln!(o, "    /// a block made copies: what reads sizes looks again\n    grew: bool,");
        }
        let _ = writeln!(o, "\n    dirty: DirtyBits<{w}>,\n    st: ComponentState,\n}}");

        let _ = writeln!(o, "\nimpl {name} {{");
        for (i, n) in c.root_given.iter().enumerate() {
            let _ = writeln!(o, "    pub const GIVEN_{}: usize = {i};", Self::given_id(n));
        }
        let _ = writeln!(o, "    /// Makes one in the context's component store: what a component holding it does.\n    pub fn create(cx: &mut Cx, up: Option<Rc<Wake>>) -> Handle<{name}> {{\n        let mut v = {name}::new(cx, up);\n        // its own place in the store, which it lends itself by while it calls out (D66)\n        v.st.me = Some(cx.entities().next_id());\n        let h = cx.entities().insert(v);\n{tag_comp}        h\n    }}\n\n    /// For a holder: the component, and what the holder keeps of it.\n    #[inline(never)]\n    pub fn dil_make(cx: &mut Cx, up: &mut rdil_ui::generated::Holder) -> (Handle<{name}>, ItemId, u32) {{\n        let mut v = {name}::new(cx, Some(up.wake.clone()));\n        up.kids.push(v.wake());\n        v.st.me = Some(cx.entities().next_id());\n        let (root, owner) = (v.root(), v.owner());\n        let h = cx.entities().insert(v);\n{tag_comp}        (h, root, owner)\n    }}\n\n    pub fn new(cx: &mut Cx, up: Option<Rc<Wake>>) -> {name} {{\n        let st = ComponentState::new(up);", tag_comp = if self.opt.hooks { "        if let Some(root) = h.read(cx).map(|k| k.root()) {\n            cx.tree.tag_component(root, CompRef::of(h));\n        }\n" } else { "" });
        for m in &lmodels {
            let _ = writeln!(o, "        let {} = cx.add_model(VecModel::<{}>::new());", self.var(m), self.lm_row(m));
        }
        o.push_str(&self.sf_make(info));
        o.push_str(&self.dm_make(info));
        o.push_str(&self.tree_make(info));
        o.push_str(&self.icon_register());
        let _ = writeln!(o, "        let mut this = {name} {{");
        for p in c.props.iter().filter(|p| !p.is_alias) {
            let _ = writeln!(o, "            {}: Default::default(),", self.prop_field(&p.name));
            if p.hidden {
                let _ = writeln!(o, "            dil_first_{}: false,", self.prop_field(&p.name).trim_start_matches("r#"));
            }
            if p.givable && p.slot >= 0 && info.slots[p.slot as usize].derived {
                let _ = writeln!(o, "            {}_given: false,", self.prop_field(&p.name).trim_start_matches("r#"));
            }
        }
        for e in &elems {
            let v = self.var(e);
            if e.instance_of.is_some() {
                let _ = writeln!(o, "            {v}: Default::default(),\n            {v}_root: Default::default(),\n            {v}_owner: 0,");
            } else {
                let _ = writeln!(o, "            {v}: Default::default(),");
            }
        }
        if given > 0 {
            let _ = writeln!(o, "            given: [false; {given}],");
        }
        let _ = writeln!(o, "            owner: 0,");
        if self.reflects(c) {
            let _ = writeln!(o, "            hooks: Listeners::default(),");
        }
        o.push_str(&self.created_fields(info).1);
        o.push_str(&self.own_content_field(info, true));
        o.push_str(self.later_fields().1);
        if testcase {
            let _ = writeln!(o, "            tc: Default::default(),");
            for sp in &c.spies {
                let _ = writeln!(o, "            dil_spy_{}: Default::default(),", sp.id);
            }
        }
        for (_, h) in &taps {
            let _ = writeln!(o, "            tap{}: Default::default(),", h.index);
        }
        if breaks {
            let _ = writeln!(o, "            broken: Bits::new(),");
        }
        for (_, seen, _, _) in &polls {
            let _ = writeln!(o, "            {seen}: Default::default(),");
        }
        for (e, _) in watches.iter().filter(|(e, _)| e.owning_repeat.is_none()) {
            let _ = writeln!(o, "            meas_{}: Size {{ w: -1.0, h: -1.0 }},", self.var(e));
            if e.instance_of.is_some() {
                let _ = writeln!(o, "            own_{}: Size {{ w: -1.0, h: -1.0 }},", self.var(e));
            }
        }
        if !watches.is_empty() {
            let _ = writeln!(o, "            meas_depth: 0,");
        }
        for a in info.anims.iter().filter(|a| !self.copy_anim(a)) {
            let _ = writeln!(o, "            {}: Default::default(),", a.var.trim_end_matches('_'));
        }
        let _ = writeln!(o, "            dil_settled: false,");
        if info.slots.iter().any(|sl| sl.is_global || sl.is_platform) {
            let _ = writeln!(o, "            seen_globals_ep: !0,");
        }
        let reads = self.version_reads(info);
        if !reads.is_empty() {
            let _ = writeln!(o, "            dil_seen: [0; {}],", reads.len());
        }
        for pr in self.fast_props(info) {
            let _ = writeln!(o, "            dil_heard_{}: false,", self.prop_field(&crate::sema::members::prop_decl(self.f, pr).name).trim_start_matches("r#"));
        }
        for e in info.elements.iter().map(|&el| self.el(el)).filter(|e| e.bind_slot >= 0 && e.bind_prop.is_some()) {
            let _ = writeln!(o, "            dil_bind{0}_on: false,\n            dil_bind{0}_was: Default::default(),", e.bind_slot);
        }
        for m in &info.machines {
            let first = m.initial.first().map_or("Default::default()".to_string(), |n| format!("{}::{}", m.enum_name, Self::enum_item(n)));
            let _ = writeln!(o, "            {}_set: {first},", m.prefix);
            if m.track {
                let _ = writeln!(o, "            {0}_from: Default::default(),\n            {0}_moved: false,\n            {0}_serial: 0,", m.prefix);
            }
            if !m.trans.is_empty() {
                let _ = writeln!(o, "            {}_trans: -1,", m.prefix);
            }
            if m.scripts {
                let _ = writeln!(o, "            {}_enter: false,", m.prefix);
            }
        }
        for (i, ov) in info.overrides.iter().enumerate() {
            match ov.spec {
                Some(sp) if sp.sink == Sink::Size => {
                    let _ = writeln!(o, "            dil_rest{i}_mode: SizeMode::Fill,\n            dil_rest{i}_frac: 0.0,\n            dil_rest{i}_off: 0.0,");
                }
                Some(sp) if Self::tri_state(sp) => {
                    let _ = writeln!(o, "            dil_rest{i}: -1,");
                }
                Some(sp) if Self::enum_ty(sp).is_some() => {
                    let _ = writeln!(o, "            dil_rest{i}: {},", Self::enum_first(sp.sink));
                }
                Some(_) => {
                    let _ = writeln!(o, "            dil_rest{i}: Default::default(),");
                }
                None => {
                    if ov.prop.is_some() || ov.inst.is_some() {
                        let _ = writeln!(o, "            dil_rest{i}: Default::default(),");
                    }
                }
            }
        }
        for (i, ov) in info.overrides.iter().enumerate() {
            if ov.snapshot {
                for (st, ch) in &ov.values {
                    let res = { let chg = &self.f.elem(ch.state.elem).states[ch.state.index as usize].changes[ch.index as usize]; chg.expl || chg.keep != 0 }; if res {
                        let name = self.f.elem(st.elem).states[st.index as usize].name.clone();
                        let _ = writeln!(o, "{}", self.ov_storage(ov, &format!("dil_snap{i}_{name}")).1);
                    }
                }
            }
            if ov.snapshot || ov.leave_keep {
                let _ = writeln!(o, "            dil_seen{i}: 0,");
            }
            if Self::kept_member(ov) {
                let _ = writeln!(o, "            dil_kept{i}: false,");
            }
            if ov.deferred {
                let _ = writeln!(o, "            dil_defer{i}: false,\n{}", self.ov_storage(ov, &format!("dil_pend{i}")).1);
            }
        }
        if watched {
            let _ = writeln!(o, "            changed: Bits::new(),");
            for p in self.told_props(info) {
                let p = crate::sema::members::prop_decl(self.f, p);
                let _ = writeln!(o, "            dil_told_{}: Default::default(),", self.prop_field(&p.name).trim_start_matches("r#"));
            }
        }
        let _ = writeln!(o, "            polled: false,");
        self.twoway_inits(o, info, c);
        self.geo_inits(o, info);
        self.object_inits(o, info);
        self.request_inits(o, info);
        self.keyed_inits(o, info);
        if !completes.is_empty() {
            let _ = writeln!(o, "            completed: false,");
        }
        o.push_str(&Self::app_fields(&handlers, true));
        o.push_str(&self.persist_fields(c, true));
        o.push_str(&self.sf_fields(info, true));
        o.push_str(&self.dm_fields(info, true));
        o.push_str(&self.tree_fields(info, true));
        o.push_str(Self::language_field(info, true));
        for e in elems.iter() {
            for p in &e.block_props {
                let _ = writeln!(o, "            {}: Default::default(),", self.prop_field(&p.name));
            }
        }
        for b in &tblocks {
            let _ = write!(o, "{}", self.block_inits(b, "st.wake.clone()"));
        }
        for p in c.props.iter().filter(|p| p.as_model) {
            let _ = writeln!(o, "            dil_list_{}: ModelLog::new(),", self.prop_field(&p.name).trim_start_matches("r#"));
        }
        for p in c.props.iter().filter(|p| matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) && p.rev_slot >= 0) {
            let n = self.prop_field(&p.name);
            let n = n.trim_start_matches("r#");
            let _ = writeln!(o, "            seen_model_{n}: None,\n            seen_rev_{n}: 0,");
        }
        for m in &lmodels {
            let _ = writeln!(o, "            {},", self.var(m));
        }
        if !blocks.is_empty() {
            let _ = writeln!(o, "            grew: false,");
        }
        let _ = writeln!(o, "            dirty: DirtyBits::new(st.wake.clone()),\n            st,\n        }};");
        if !insts.is_empty() {
            let _ = writeln!(o, "        let mut holder = rdil_ui::generated::Holder::new(&this.st.wake);");
        }
        // (made into the component itself, not into locals copied into it after: DECISIONS D94)
        for e in &elems {
            let v = self.var(e);
            if e.instance_of.is_some() {
                let _ = writeln!(o, "        (this.{v}, this.{v}_root, this.{v}_owner) = {}::dil_make(cx, &mut holder);", self.inst_type(e));
            } else if let Some((make, _)) = Self::handler_part(&e.kind).filter(|_| Self::is_handler_elem(e)) {
                // on the element it is written in, which was made before it
                let on = e.parent.map(|p| self.el(p)).map_or(String::new(), |p| if p.instance_of.is_some() { format!("this.{}_root", self.var(p)) } else { format!("this.{}", self.var(p)) });
                let _ = writeln!(o, "        this.{v} = cx.tree.attach_handler({on}, {make});");
            } else {
                let made = Self::made_plain(self.create(e));
                // (a part of another element is that element's own item, named alone)
                let made = if made.chars().all(|c| c.is_alphanumeric() || c == '_') { format!("this.{made}") } else { made };
                let _ = writeln!(o, "        this.{v} = {made};");
            }
        }
        let _ = writeln!(o, "        let owner = cx.tree.new_owner();\n        this.owner = owner;");
        for (e, h) in &taps {
            // a TapHandler on the item that takes the press, so nothing beneath hears it
            let _ = writeln!(o, "        this.tap{0} = cx.tree.attach_handler({1}, Handler::clicked(Fire {{ owner, index: {0} }}));", h.index, self.item(e).replacen("self.", "this.", 1));
        }
        if !insts.is_empty() {
            let _ = writeln!(o, "        this.st.kids = holder.kids;");
        }
        let _ = writeln!(o, "        this.construct(cx);\n        this\n    }}\n\n    pub fn wake(&self) -> Rc<Wake> {{\n        self.st.wake.clone()\n    }}\n\n    /// What its handlers fire as, and what tells it from the other components its holder has.\n    pub fn owner(&self) -> u32 {{\n        self.owner\n    }}\n\n    /// Its own place in the component store (D66): what a walk lends it by.\n    pub fn dil_me(&self) -> Option<Idx<()>> {{\n        self.st.me\n    }}\n");

        let _ = writeln!(o, "    fn construct(&mut self, cx: &mut Cx) {{");
        self.object_connects(o, info);
        // what a constant calls is handed a frame that has not happened yet
        let _ = writeln!(o, "        #[allow(unused_variables)]
        let c = &Ctx {{ scale: 1.0, dt: 0.0, bounds: Rect::default(), px: 1.0, time: 0.0, session: Default::default() }};");
        for e in &elems {
            self.clear_content(o, e);
            for &ch in &e.children {
                let child = self.el(ch);
                if child.pseudo || child.is_handler || !child.attached_as.is_empty() || child.repeat {
                    continue;
                }
                if !Self::placed_by_parent(child) {
                    self.overlay_parent_line(o, e, child);
                    continue;
                }
                self.add_child(o, e, child);
            }
        }
        for e in &elems {
            self.anchor_wiring(o, e);
        }
        for e in elems.iter().filter(|e| !e.is_handler && !e.pseudo) {
            let it = self.item(e);
            if e.spelled == "FocusScope" && e.instance_of.is_none() {
                let _ = writeln!(o, "        cx.tree.n({it}).focus_scope = true;");
            }
            if e.has_keys {
                if e.instance_of.is_some() {
                    // what is written here stands in for the component's own, as a whole
                    let _ = writeln!(o, "        *cx.tree.keysa({it}) = KeysAttached::default();");
                }
                for a in &e.props {
                    if a.spec.is_some_and(|sp| sp.sink == Sink::Sequence && sp.field == "keys_forward_to") {
                        for &t in &a.ref_targets {
                            let _ = writeln!(o, "        cx.tree.keysa({it}).forward_to.push({});", self.item(self.el(t)));
                        }
                    }
                }
                for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Keys) {
                    let fire = format!("Fire {{ owner: self.owner, index: {} }}", h.index);
                    if h.rt_field.is_empty() {
                        let _ = writeln!(o, "        cx.tree.keysa({it}).for_key.push(({}, {fire}));", h.key);
                    } else {
                        let _ = writeln!(o, "        cx.tree.keysa({it}).{} = Some({fire});", h.rt_field);
                    }
                }
            }
            self.keynav_wiring(o, e);
        }
        for e in elems.iter().filter(|e| e.kind == "MouseArea" && e.instance_of.is_none()) {
            let it = self.item(e);
            for a in &e.props {
                if let (Some(spec), Some(t)) = (a.spec, a.ref_target)
                    && spec.sink == Sink::DragTarget
                {
                    let _ = writeln!(o, "        cx.tree.area({it}).drag_target = Some({});", self.item(self.el(t)));
                }
            }
        }
        // a bar written `ScrollBar.vertical: ScrollBar { }` rides on the view it is written in
        // (one in a copy of a block, from when the copy is made: copy_bar_wiring)
        for e in elems.iter().filter(|e| matches!(e.kind.as_str(), "ScrollBar" | "ScrollIndicator") && e.instance_of.is_none() && !(e.owning_repeat.is_some() && Self::attached_bar(e).is_some())) {
            let vertical = match e.attached_as.as_str() {
                "ScrollBar.vertical" | "ScrollIndicator.vertical" => true,
                "ScrollBar.horizontal" | "ScrollIndicator.horizontal" => false,
                // written as an element of its own: its container places it, the view it
                // names drives it
                _ => {
                    if let Some(flick) = e.bar_flick.filter(|_| e.owning_repeat.is_none()) {
                        let _ = writeln!(o, "        cx.tree.bar_attach_standalone({}, {}, {});", self.item(e), self.item(self.el(flick)), e.bar_vertical);
                    }
                    continue;
                }
            };
            if let Some(view) = e.parent.map(|p| self.el(p)) {
                let _ = writeln!(o, "        cx.tree.bar_attach_to({}, {}, {vertical});", self.item(e), self.item(view));
            }
        }
        // ...and a bar's own background and handle
        for e in elems.iter().filter(|e| e.attached_as == "barpart" && e.owning_repeat.is_none()) {
            if let Some(bar) = e.parent.map(|p| self.el(p)) {
                let part = if e.bar_part == "background" { "background_item" } else { "content_item" };
                let (bar, it) = (self.item(bar), self.item(e));
                let _ = writeln!(o, "        cx.tree.scroll_bar_mut({bar}).expect(\"a scroll bar\").{part} = Some({it});
        if let Some(dil_n) = cx.tree.get_mut({it}) {{ dil_n.layout_owner = Some({bar}); }}");
            }
        }
        // what each of the runtime's own signals fires as
        for (e, h) in &handlers {
            // (a copy's is wired as the copy is made)
            if Self::elem_signal(e, h).is_none() || e.owning_repeat.is_some() {
                continue;
            }
            if h.kind == HandlerKind::Triggered {
                let _ = writeln!(o, "        cx.tree.timer({}).on_trigger = Some(Fire {{ owner: self.owner, index: {} }});", self.item(e), h.index);
            } else if h.kind == HandlerKind::StackEvent {
                // (DIL's StackPageHook member, attached here; dil_destroy unhooks it)
                let _ = writeln!(o, "        rdil_ui::nav::stack_page_hook(cx, {}, {}, Fire {{ owner: self.owner, index: {} }});", self.item(e), h.rt_field, h.index);
            } else if h.rt_field == "drag->on_drag_finished" {
                let _ = writeln!(o, "        cx.tree.drag_attached({}).on_drag_finished = Some(Fire {{ owner: self.owner, index: {} }});", self.item(e), h.index);
            } else if h.rt_field == "fn" {
                let _ = writeln!(o, "        *cx.tree.an({}).action_mut() = Some(Fire {{ owner: self.owner, index: {} }});", self.item(e), h.index);
            } else if let Some(part) = Self::signal_part(e) {
                let _ = writeln!(o, "        cx.tree.{part}({}).{} = Some(Fire {{ owner: self.owner, index: {} }});", self.item(e), h.rt_field, h.index);
            }
        }
        for e in elems.iter().filter(|e| Self::is_handler_elem(e)) {
            let Some((_, own)) = Self::handler_part(&e.kind) else { continue };
            // a DragHandler's or a PinchHandler's target: the item it is in unless it said
            // otherwise
            if let Some(t) = e.move_target.filter(|_| matches!(e.kind.as_str(), "DragHandler" | "PinchHandler")) {
                let _ = writeln!(o, "        cx.tree.{own}({}).target = Some({});", self.item(e), self.item(self.el(t)));
            }
        }
        let cached = paint_static::mark_paint_caches(self.f, info);
        for (e, id) in all.iter().zip(&info.elements) {
            // a static subtree: it starts with a recording (a copy's, as the copy is made)
            if cached.contains(id) && e.owning_repeat.is_none() {
                let _ = writeln!(o, "        cx.tree.set_static_paint({});", self.item(e));
            }
        }
        for e in &elems {
            // an Item that holds nothing is as big as nothing
            if e.children.is_empty() && matches!(e.kind.as_str(), "Item" | "MouseArea" | "MultiPointTouchArea" | "DropArea") && e.instance_of.is_none() {
                let _ = writeln!(o, "        cx.tree.n({0}).w_mode = SizeMode::Content;\n        cx.tree.n({0}).h_mode = SizeMode::Content;", self.item(e));
            }
            if self.opt.app_file && e.kind == "Text" && e.instance_of.is_none() {
                let _ = writeln!(o, "        cx.tree.txt({}).app_font = true;", self.item(e));
            }
            self.validator_install(o, e);
            for a in &e.props {
                self.ctor_assignment(o, info, e, a);
            }
            self.text_input_wiring(o, info, e);
            self.view_wiring(o, e);
            self.object_wiring(o, e);
        }
        // an element's own properties, of elements in no block
        for e in elems.iter() {
            for p in &e.block_props {
                let derived = p.slot >= 0 && info.slots[p.slot as usize].derived;
                if let Some(init) = p.init.as_deref().filter(|_| !derived) {
                    let _ = writeln!(o, "        self.{} = {};", self.prop_field(&p.name), self.as_type(init, &p.ty, Ek::default()));
                }
            }
        }
        for p in c.props.iter().filter(|p| !p.is_alias) {
            // a property with a binding is first written by the recompute
            let derived = p.slot >= 0 && info.slots[p.slot as usize].derived;
            if let Some(init) = p.init.as_deref().filter(|_| !derived) {
                let _ = writeln!(o, "        self.{} = {};", self.prop_field(&p.name), self.as_type(init, &p.ty, Ek::default()));
            }
            if let Some(a) = info.anims.iter().find(|a| !derived && a.ov < 0 && a.prop.is_some_and(|q| std::ptr::eq(crate::sema::members::prop_decl(self.f, q), p))) {
                let _ = writeln!(o, "        {}.set(&mut cx.tree, self.{});", Self::anim_var(a), self.prop_field(&p.name));
            }
        }
        // An animation joins its group, learns what it moves, and -- written `on` a property --
        // starts, as a value source does.
        let mut anim_fire = 0u32;
        for e in elems.iter().filter(|e| Self::is_anim_elem(e)) {
            let it = self.item(e);
            if let Some(p) = e.parent.map(|p| self.el(p)).filter(|p| Self::is_anim_elem(p)) {
                let _ = writeln!(o, "        cx.tree.anim_add({}, {it});", self.item(p));
            }
            self.view_register(o, info, e);
            if e.kind == "AnchorAnimation" {
                let items: Vec<String> = e.anim_items.iter().map(|&t| self.item(self.el(t))).collect();
                let _ = writeln!(o, "        cx.tree.ana({it}).set_items(&[{}]);", items.join(", "));
            } else if e.kind == "ParentAnimation" {
                let items: Vec<String> = e.anim_items.iter().map(|&t| self.item(self.el(t))).collect();
                let via = e.via.map_or("None".to_string(), |v| format!("Some({})", self.item(self.el(v))));
                let _ = writeln!(o, "        if let Some(dil_p) = cx.tree.an({it}).parent.as_mut() {{\n            (dil_p.items, dil_p.via) = (vec![{}], {via});\n        }}", items.join(", "));
            } else if e.kind == "ScriptAction" && e.in_transition && e.props.iter().any(|a| a.name == "scriptName") {
                let _ = writeln!(o, "        *cx.tree.an({it}).action_mut() = Some(Fire {{ owner: self.owner, index: {} }});", 0x5800_0000u32 + e.index as u32);
            } else if e.kind == "PropertyAction" {
                let _ = writeln!(o, "        *cx.tree.an({it}).action_mut() = Some(Fire {{ owner: self.owner, index: {} }});", 0x5000_0000u32 + e.index as u32);
            } else if e.anim_props.first().is_some_and(|r| r.view >= 0) {
                self.view_props(o, e);
            } else if e.kind != "PropertyAction" && e.anim_props.iter().any(|r| r.ov >= 0) {
                // through its follower, which the transition holds
                let mut props = Vec::new();
                for r in &e.anim_props {
                    let Some(ai) = usize::try_from(r.ov).ok().and_then(|i| info.overrides.get(i)).and_then(|ov| usize::try_from(ov.anim).ok()) else { continue };
                    let at = 0x6000_0000u32 + 4 * ai as u32;
                    props.push(format!("AnimProp {{ write: Fire {{ owner: self.owner, index: {} }}, read: Fire {{ owner: self.owner, index: {} }}, target: Some(Fire {{ owner: self.owner, index: {} }}), channels: {}, fast_write: None }}", at + 3, at + 1, at + 2, self.anim_channels(&info.anims[ai])));
                }
                let _ = writeln!(o, "        cx.tree.anp({it}).set_props(&[{}]);", props.join(", "));
                let given = |n: &str| e.props.iter().any(|a| a.name == n && a.value.is_some());
                let _ = writeln!(o, "        cx.tree.anp({it}).set_has({}, {});", given("from"), given("to"));
            } else if let Some(ai) = e.anim_props.first().and_then(|r| r.behavior).and_then(|b| info.anims.iter().position(|a| a.behavior == Some(b))) {
                // moving a Behavior's property: into its follower
                let at = 0x6000_0000u32 + 4 * ai as u32;
                let _ = writeln!(o, "        cx.tree.anp({it}).set_props(&[AnimProp {{ write: Fire {{ owner: self.owner, index: {at} }}, read: Fire {{ owner: self.owner, index: {} }}, target: Some(Fire {{ owner: self.owner, index: {} }}), channels: {}, fast_write: None }}]);", at + 1, at + 2, self.anim_channels(&info.anims[ai]));
                let given = |n: &str| e.props.iter().any(|a| a.name == n && a.value.is_some());
                let _ = writeln!(o, "        cx.tree.anp({it}).set_has({}, {});", given("from"), given("to"));
            } else if !e.anim_props.is_empty() && !matches!(e.kind.as_str(), "SequentialAnimation" | "ParallelAnimation" | "PauseAnimation" | "ScriptAction") {
                let fast = self.fast_anim(info, e);
                let props: Vec<String> = e.anim_props.iter().map(|_| {
                    anim_fire += 2;
                    let fw = if fast.is_some() { format!("Some(Fire {{ owner: self.owner, index: {} }})", 0x4800_0000u32 + anim_fire - 2) } else { "None".to_string() };
                    format!("AnimProp {{ write: Fire {{ owner: self.owner, index: {} }}, read: Fire {{ owner: self.owner, index: {} }}, target: None, channels: 0, fast_write: {fw} }}", 0x4000_0000u32 + anim_fire - 2, 0x4000_0000u32 + anim_fire - 1)
                }).collect();
                let _ = writeln!(o, "        cx.tree.anp({it}).set_props(&[{}]);", props.join(", "));
                // It only turns, scales or fades these: it runs in fast frames.
                if let Some(fields) = fast {
                    let mut moves: Vec<String> = Vec::new(); // each item once
                    for r in &e.anim_props {
                        let readers = r.prop.and_then(|pr| self.fast_readers(info, crate::sema::members::prop_decl(self.f, pr)));
                        let items: Vec<String> = match (readers, r.elem) {
                            (Some(rs), _) => rs.iter().filter_map(|sl| sl.elem).map(|el| self.item(self.fast_owner(self.el(el)))).collect(),
                            (None, Some(el)) => vec![self.item(self.fast_owner(self.el(el)))],
                            _ => Vec::new(),
                        };
                        for m in items {
                            if !moves.contains(&m) {
                                moves.push(m);
                            }
                        }
                    }
                    let _ = writeln!(o, "        cx.tree.anim_set_fast({it}, &[{}], {fields});", moves.join(", "));
                }
                let given = |n: &str| e.props.iter().any(|a| a.name == n && a.value.is_some());
                let _ = writeln!(o, "        cx.tree.anp({it}).set_has({}, {});", given("from"), given("to"));
            }
            if !e.on_prop.is_empty() && !e.props.iter().any(|a| a.name == "running" && a.value.is_some()) {
                let _ = writeln!(o, "        cx.tree.anim_set_running({it}, true); // a value source runs from the start");
            }
        }
        // a Behavior: its property's follower is driven by the animation inside
        for a in &info.anims {
            if let Some(kid) = a.behavior.and_then(|b| self.el(b).children.first().copied()) {
                let _ = writeln!(o, "        {}.0.bind({});", Self::anim_var(a), self.item(self.el(kid)));
            }
        }
        if !self.version_reads(info).is_empty() {
            let _ = writeln!(o, "        rdil_ui::generated::versions_seen(cx, Self::dil_reads(), &mut self.dil_seen);");
        }
        o.push_str(&self.app_start(&handlers, &root));
        o.push_str(&self.persist_loads(c));
        // The instances whose properties this component reads -- a binding polls them -- told
        // so as they are made, so one a fast animation moves asks for the full frame those
        // run in (dilc's heard_calls).
        let mut said: Vec<(ElemId, String)> = Vec::new();
        for sl in info.slots.iter().filter(|sl| sl.is_poll) {
            let (Some(el), Some(pp)) = (sl.elem, sl.poll_prop) else { continue };
            let (e, p) = (self.el(el), crate::sema::members::prop_decl(self.f, pp));
            if e.instance_of.is_none() || e.owning_repeat.is_some() || said.contains(&(el, p.name.clone())) {
                continue;
            }
            said.push((el, p.name.clone()));
            let _ = writeln!(o, "        let _ = self.{}.try_update(cx, |k, _| k.dil_heard({}));", self.var(e), rust_str(&p.name));
        }
        // Where each animation starts. One whose property a binding writes starts at that
        // first value, which to() takes as a jump; every other starts where its property
        // is, so the first change after construction animates.
        for a in info.anims.iter().filter(|a| !self.copy_anim(a)) {
            if a.ov >= 0 {
                continue;
            }
            if let (Some(el), Some(ip)) = (a.elem, a.inst) {
                let (e, p) = (self.el(el), crate::sema::members::prop_decl(self.f, ip));
                if !e.props.iter().any(|x| x.inst_prop == Some(ip) && x.value.is_some() && x.slot >= 0) {
                    let _ = writeln!(o, "        {{ let dil_v = {}; {}.set(&mut cx.tree, dil_v); }}", self.inst_read(e, &format!("k.{}()", snake(&p.name))), Self::anim_var(a));
                }
                continue;
            }
            let (Some(el), Some(spec)) = (a.elem, a.spec) else { continue };
            let e = self.el(el);
            let bound = e.props.iter().any(|x| x.spec.is_some_and(|sp| crate::sema::same_field(sp, spec)) && x.value.is_some() && x.slot >= 0 && !info.slots[x.slot as usize].source);
            if bound {
                continue;
            }
            let (an, it) = (Self::anim_var(a), self.item(e));
            if spec.sink == Sink::Size {
                let _ = writeln!(o, "        {{ let (dil_frac, dil_off) = (cx.tree.n({it}).{f}_frac, cx.tree.n({it}).{f}_off); {an}.set(&mut cx.tree, dil_frac as f64, dil_off as f64); }}", f = spec.field);
            } else if spec.ty == TypeKind::Color {
                let _ = writeln!(o, "        {{ let dil_v = {}; {an}.set(&mut cx.tree, dil_v); }}", self.place(e, spec.field));
            } else {
                let _ = writeln!(o, "        {{ let dil_v = {}; {an}.set(&mut cx.tree, dil_v as f64); }}", self.place(e, spec.field));
            }
        }
        // what each property a state changes goes back to: the value it was built with
        for (i, ov) in info.overrides.iter().enumerate() {
            if let Some(p) = ov.prop.filter(|_| !ov.rest_bound) {
                let p = crate::sema::members::prop_decl(self.f, p);
                let _ = writeln!(o, "        self.dil_rest{i} = self.{}{};", self.prop_field(&p.name), if p.ty.kind == TypeKind::String { ".clone()" } else { "" });
            }
            if let (Some(ip), Some(el)) = (ov.inst.filter(|_| !ov.rest_bound), ov.elem) {
                let p = crate::sema::members::prop_decl(self.f, ip);
                let get = format!("k.{}(){}", snake(&p.name), if p.ty.kind == TypeKind::String { ".to_string()" } else { "" });
                let read = if p.is_alias { self.alias_read_of(self.el(el), &p.name) } else { self.inst_read(self.el(el), &get) };
                let _ = writeln!(o, "        self.dil_rest{i} = {read};");
            }
            let (Some(el), Some(sp)) = (ov.elem, ov.spec) else { continue };
            let e = self.el(el);
            if sp.sink == Sink::Size {
                let (it, f) = (self.item(e), sp.field);
                let _ = writeln!(o, "        {{ let n = cx.tree.n({it}); (self.dil_rest{i}_mode, self.dil_rest{i}_frac, self.dil_rest{i}_off) = (n.{f}_mode, n.{f}_frac, n.{f}_off); }}");
            } else {
                let conv = match sp.ty {
                    _ if Self::tri_state(sp) || Self::enum_ty(sp).is_some() => "",
                    TypeKind::Real => " as f64",
                    TypeKind::String => ".clone()",
                    _ => "",
                };
                let _ = writeln!(o, "        {{ let dil_v = {}{conv}; self.dil_rest{i} = dil_v; }}", self.place(e, sp.field));
            }
        }
        if self.opt.hooks {
            // the type names each item answers to
            for e in &elems {
                if e.owning_repeat.is_none() && !e.pseudo && !e.is_handler && e.attached_as.is_empty() {
                    let _ = writeln!(o, "        cx.tree.tag_kind({}, {});", self.item(e), rust_str(&e.kind));
                }
            }
            // what it is built on, farthest first, so the nearest ends up first after its
            // own name (tag_kind puts each in front)
            for a in &c.ancestors {
                let _ = writeln!(o, "        cx.tree.tag_kind({root}, {});", rust_str(a));
            }
            let _ = writeln!(o, "        cx.tree.tag_kind({root}, {});", rust_str(name));
        }
        for b in &tblocks {
            if let Some((_, log)) = self.block_model(b).filter(|_| b.repeat_active.is_none()) {
                let _ = writeln!(o, "        self.rep{}_q.follow(1, Some(&{log}));", b.repeat_index);
            }
        }
        // the rows each ListModel starts with, from its ListElements
        for m in &lmodels {
            o.push_str(&self.lm_rows(m, &format!("self.{}", self.var(m))));
        }
        let _ = writeln!(o, "        self.dirty.set_all(); // nothing has been computed yet\n    }}");

        // ---- properties ----
        let _ = writeln!(o, "\n    // ---- properties ----");
        let dil_props_from = o.len();
        for p in &c.props {
            if p.is_alias {
                self.alias_methods(o, info, p);
                continue;
            }
            let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
            let by_value = !matches!(p.ty.kind, TypeKind::String);
            if Self::heavy(&p.ty) && by_value {
                // a struct, a list or a map is lent
                let _ = writeln!(o, "    pub fn {f}(&self) -> &{ty} {{\n        &self.{f}\n    }}");
            } else if by_value {
                let _ = writeln!(o, "    pub fn {f}(&self) -> {ty} {{\n        self.{f}\n    }}");
            } else {
                let _ = writeln!(o, "    pub fn {f}(&self) -> &str {{\n        &self.{f}\n    }}");
            }
            let slot = if p.slot >= 0 { self.slot_id(&info.slots[p.slot as usize], info) } else { String::new() };
            let derived = p.slot >= 0 && info.slots[p.slot as usize].derived;
            // From a holder, `card.state = "lit"`: what a handler inside would assign (a `when`
            // still wins)
            if p.is_state
                && let Some(m) = info.machines.iter().find(|m| m.prop.is_some() && m.prop == info.state_prop && m.prop.is_some_and(|r| std::ptr::eq(crate::sema::members::prop_decl(self.f, r), p)))
                && let Some(set) = usize::try_from(m.set_slot).ok().and_then(|i| info.slots.get(i))
            {
                let _ = writeln!(o, "    #[allow(unused_variables)]\n    pub fn set_{}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n        self.{}_set = v;\n        self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n    }}", f.trim_start_matches("r#"), m.prefix, self.slot_id(set, info));
                continue;
            }
            if let Some(other) = p.linked.filter(|_| derived && p.givable) {
                // given to itself the binding would be replaced, and the two would part
                let other = crate::sema::members::prop_decl(self.f, other);
                let v = if other.ty == p.ty { "v".to_string() } else { format!("v as {}", self.rust_type(&other.ty)) };
                let _ = writeln!(o, "    pub fn set_{}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n        self.set_{}(cx, c, {v});\n    }}", f.trim_start_matches("r#"), snake(&other.name).trim_start_matches("r#"));
                continue;
            }
            // one a binding gives has a setter only where a value may be given in its place
            if derived && !p.givable {
                continue;
            }
            if let Some((i, ov)) = info.overrides.iter().enumerate().find(|(_, ov)| ov.prop.is_some_and(|q| std::ptr::eq(crate::sema::members::prop_decl(self.f, q), p))) {
                // changed by the states: what it goes back to, which the states' slot shows
                let _ = writeln!(o, "    #[allow(unused_variables)]\n    pub fn set_{}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n        if self.dil_rest{i} == v {{\n            return;\n        }}\n        self.dil_rest{i} = v;\n        self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n    }}", f.trim_start_matches("r#"), self.slot_id(&info.slots[ov.slot as usize], info));
                continue;
            }
            if let Some(a) = info.anims.iter().find(|a| !derived && a.ov < 0 && a.prop.is_some_and(|q| std::ptr::eq(crate::sema::members::prop_decl(self.f, q), p))) {
                let (an, cast) = (Self::anim_var(a), if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
                let _ = writeln!(o, "    pub fn set_{}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n        {an}.to(&mut cx.tree, c, v, {});\n        let dil_n = {an}.value(){cast};\n        if self.{f} == dil_n {{\n            return;\n        }}\n        self.{f} = dil_n;", f.trim_start_matches("r#"), self.first_value_jumps(info, self.anim_spec(a)));
                if !slot.is_empty() {
                    let _ = writeln!(o, "        self.dirty.or_sparse({g}::MASKS[{g}::{slot}]);");
                    if c.props.iter().position(|q| std::ptr::eq(q, p)).is_some_and(|i| self.changed_handler(info, Some(crate::sema::members::comp_prop(c_id, i)))) {
                        let _ = writeln!(o, "        self.changed.set({g}::{slot});");
                    }
                }
                let _ = writeln!(o, "    }}");
                continue;
            }
            let given = if derived { format!("        self.{}_given = true;\n", f.trim_start_matches("r#")) } else { String::new() };
            let _ = writeln!(o, "    #[allow(unused_variables)]\n    pub fn set_{}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n{given}        if self.{f} == v {{\n            return;\n        }}\n        self.{f} = v;", f.trim_start_matches("r#"));
            if p.as_model {
                let _ = writeln!(o, "        self.dil_list_{}.reset(); // a whole new list", f.trim_start_matches("r#"));
            }
            if !slot.is_empty() {
                let _ = writeln!(o, "        self.dirty.or_sparse({g}::MASKS[{g}::{slot}]);");
                if c.props.iter().position(|q| std::ptr::eq(q, p)).is_some_and(|i| self.changed_handler(info, Some(crate::sema::members::comp_prop(c_id, i)))) {
                    let _ = writeln!(o, "        self.changed.set({g}::{slot});");
                }
            }
            let _ = writeln!(o, "    }}");
        }

        // a readonly property is written by the component alone: its setter is private
        let mut dil_props = o.split_off(dil_props_from);
        for p in c.props.iter().filter(|p| p.readonly && !p.is_alias) {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#");
            dil_props = dil_props.replace(&format!("pub fn set_{n}(&mut self"), &format!("#[allow(dead_code)]\n    fn set_{n}(&mut self"));
        }
        o.push_str(&dil_props);

        // ---- what watches a property (on<Prop>Changed) ----
        let _ = writeln!(o, "\n    /// Runs whatever watched a property that changed, until nothing more does.\n    #[allow(unused_variables)]\n    pub fn run_changed(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{");
        // what a block made or removed, announced (DIL's dil_run_changed_): here, so that a
        // component held by another hears its Repeaters too (an app's bar, 2026-12-18)
        o.push_str(&self.block_events(&blocks));
        o.push_str(&self.created_drive(info, "changed"));
        // A state entered this frame: its StateChangeScripts, and those of what it extends
        // first -- all but the ones the transition that runs runs itself.
        for m in info.machines.iter().filter(|m| m.scripts) {
            let (Some(owner), Some(state)) = (m.owner.or(c.root), m.prop.map(|p| crate::sema::members::prop_decl(self.f, p))) else { continue };
            let _ = writeln!(o, "        if self.{0}_enter {{\n            self.{0}_enter = false;\n            match self.{1} {{", m.prefix, self.prop_field(&state.name));
            for st in &self.el(owner).states {
                let mut runs = String::new();
                for x in self.state_line(owner, st) {
                    for sc in &x.scripts {
                        let Some(hr) = sc.handler else { continue };
                        let index = self.el(hr.elem).handlers[hr.index as usize].index;
                        let skip: Vec<String> = m.trans.iter().enumerate().filter(|(_, ti)| !sc.name.is_empty() && info.trans[**ti as usize].scripts.contains(&sc.name)).map(|(li, _)| format!("self.{}_trans != {li}", m.prefix)).collect();
                        if skip.is_empty() {
                            let _ = writeln!(runs, "                    self.h{index}(cx, c, up);");
                        } else {
                            let _ = writeln!(runs, "                    if {} {{\n                        self.h{index}(cx, c, up);\n                    }}", skip.join(" && "));
                        }
                    }
                }
                if !runs.is_empty() {
                    let _ = writeln!(o, "                {}::{} => {{\n{runs}                }}", m.enum_name, Self::enum_item(&st.name));
                }
            }
            let _ = writeln!(o, "                _ => {{}}\n            }}\n            self.update(cx, c, up);\n        }}");
        }
        if watched {
            let _ = writeln!(o, "        for _ in 0..8 {{\n            if !self.changed.any() {{\n                break;\n            }}\n            for _ in 0..4 {{\n                if !(self.poll_scroll(cx, c, up) || self.dil_pending(cx)) {{\n                    break;\n                }}\n                self.update(cx, c, up);\n            }}\n            let due = self.changed.take();");
            // a told one: due, and not the value it was last run for
            let told = self.told_props(info);
            for &p in &told {
                let d = crate::sema::members::prop_decl(self.f, p);
                let (f, sid) = (self.prop_field(&d.name), self.slot_id(&info.slots[d.slot as usize], info));
                let t = f.trim_start_matches("r#");
                let _ = writeln!(o, "            let dil_new_{t} = due.test({g}::{sid}) && self.dil_told_{t} != self.{f};\n            if dil_new_{t} {{\n                self.dil_told_{t} = self.{f}.clone();\n            }}");
            }
            for (_, h) in handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Changed && e.owning_repeat.is_none()) {
                if let Some(p) = h.prop {
                    let d = crate::sema::members::prop_decl(self.f, p);
                    if told.contains(&p) {
                        let _ = writeln!(o, "            if dil_new_{} {{\n                self.h{}(cx, c, up);\n            }}", self.prop_field(&d.name).trim_start_matches("r#"), h.index);
                    } else if d.slot >= 0 {
                        let _ = writeln!(o, "            if due.test({g}::{}) {{\n                self.h{}(cx, c, up);\n            }}", self.slot_id(&info.slots[d.slot as usize], info), h.index);
                    }
                }
            }
            let _ = writeln!(o, "            self.update(cx, c, up);\n        }}");
        }
        // (every copy's first, then what they wrote: a handler sees what the others wrote, not
        // what would be worked out from it, as in DIL)
        let before = o.len();
        self.copy_changed(o, info);
        self.copy_global_changed(o, info);
        if o.len() > before {
            o.insert_str(before, "        let mut dil_ran = false;\n");
            o.push_str("        if dil_ran {\n            self.update(cx, c, up);\n        }\n");
        }
        // ...and what the components held here watch
        o.push_str(&self.ask_kids(&insts, "Changed", None));
        for e in self.copy_instances(info) {
            o.push_str(&self.ask_copies(e, "Changed", None));
        }
        let _ = writeln!(o, "    }}");

        self.destroy_method(o, info);
        self.watch_due_method(o, info);
        self.content_item_method(o, c);
        // ---- elements, for native code to reach ----
        let _ = writeln!(o, "\n    // ---- elements ----\n    pub fn root(&self) -> ItemId {{\n        {root}\n    }}");
        // A holder reads these, which fast frames move: the fast writer then asks for the
        // full frame the holder's reads run in.
        let _ = writeln!(o, "\n    #[allow(unused_variables)]\n    pub fn dil_heard(&mut self, p: &str) {{");
        for pr in self.fast_props(info) {
            let p = crate::sema::members::prop_decl(self.f, pr);
            let _ = writeln!(o, "        if p == {} {{\n            self.dil_heard_{} = true;\n        }}", rust_str(&p.name), self.prop_field(&p.name).trim_start_matches("r#"));
        }
        let _ = writeln!(o, "    }}");
        // A frame only fast animations asked for (Cx::fast_only): they are stepped and what
        // they move is rewritten in last frame's list. False: build() it instead.
        let _ = writeln!(o, "\n    pub fn fast_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) -> bool {{\n        rdil_ui::fast::fast_frame(cx, dl, c, &mut |cx, f, args| {{\n            self.dispatch(cx, c, f, args, &mut NoUp);\n        }})\n    }}");
        for e in &elems {
            // (a Behavior is a value of the component's, not an item)
            if !e.id.is_empty() && !Self::is_behavior(e) && Some(e.var.as_str()) != self.el(root_id).var.as_str().into() {
                let ty = if Self::is_handler_elem(e) {
                    "HandlerId"
                } else if Self::is_anim_elem(e) {
                    "AnimId"
                } else {
                    "ItemId"
                };
                let _ = writeln!(o, "    pub fn {}(&self) -> {ty} {{\n        {}\n    }}", snake(&e.id), self.item(e));
                // an instance of a component: its handle too, for Rust that connects to its
                // signals (`h.try_update(cx, |k, cx| k.on_<signal>(cx, ..))`, D82)
                if e.instance_of.is_some() && e.owning_repeat.is_none() && !Self::is_handler_elem(e) && !Self::is_anim_elem(e) {
                    let _ = writeln!(o, "    pub fn {}_handle(&self) -> Handle<{}> {{\n        self.{}\n    }}", snake(&e.id).trim_start_matches("r#"), self.inst_type(e), self.var(e));
                }
            }
        }
        self.request_accessor(o, info);

        // ---- globals ----
        // Looked at only when something a global can say moved (Cx::globals_epoch):
        // unmoved, each version below is the one already seen.
        let model_blocks: Vec<&Element> = tblocks.iter().copied().filter(|b| Self::block_follows(b)).collect();
        let model_props: Vec<&crate::ast::PropDecl> = c.props.iter().filter(|p| matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) && p.rev_slot >= 0).collect();
        if info.slots.iter().any(|sl| sl.is_global || sl.is_platform) || Self::reads_language(info) || !model_blocks.is_empty() || !model_props.is_empty() || c.props.iter().any(|p| !p.bind_native.is_empty()) || info.slots.iter().any(|sl| sl.is_keyed) {
            let _ = writeln!(o, "\n    #[allow(unused_variables)]\n    fn bind_sync(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{");
            o.push_str(&self.language_sync(info, &g));
            o.push_str(&self.keyed_sync(info, &g));
            for p in c.props.iter().filter(|p| !p.bind_native.is_empty()) {
                let f = self.prop_field(&p.name);
                let _ = writeln!(o, "        {{ let dil_v: {} = {}; if self.{f} != dil_v {{ self.set_{}(cx, c, dil_v); }} }}", self.rust_type(&p.ty), p.bind_native, f.trim_start_matches("r#"));
            }
            // what each model said since the last look: read here, so a component at rest wakes
            for b in &model_blocks {
                let _ = writeln!(o, "        {}", self.block_pull(b));
            }
            // a model property: another model, or the same one having said something
            for p in &model_props {
                let f = self.prop_field(&p.name);
                let n = f.trim_start_matches("r#");
                let revision = match p.ty.kind {
                    TypeKind::Table => "table_model_revision",
                    TypeKind::Tree => "tree_model_revision",
                    _ => "model_revision",
                };
                let _ = writeln!(o, "        {{\n            let dil_m = self.{f};\n            let dil_r = cx.{revision}(dil_m);\n            if dil_m != self.seen_model_{n} || dil_r != self.seen_rev_{n} {{\n                self.seen_model_{n} = dil_m;\n                self.seen_rev_{n} = dil_r;\n                self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n            }}\n        }}", self.slot_id(&info.slots[p.rev_slot as usize], info));
            }
            if info.slots.iter().any(|sl| sl.is_global || sl.is_platform) {
                let _ = writeln!(o, "        if cx.globals_epoch() == self.seen_globals_ep {{\n            return;\n        }}\n        self.seen_globals_ep = cx.globals_epoch();");
            }
            // Each as a row of a table (dil_reads), looked at in order; a run of them ends where an
            // `onXChanged` of this component is to be told, which may move what is read after.
            let reads = self.version_reads(info);
            let mut from = 0;
            for (i, (_, _, sl)) in reads.iter().enumerate() {
                if !sl.changed_handlers.is_empty() || i + 1 == reads.len() {
                    let calls: String = sl.changed_handlers.iter().map(|hi| format!(" self.h{hi}(cx, c, up);")).collect();
                    let look = format!("rdil_ui::generated::versions_moved(cx, Self::dil_reads(), {from}..{}, &mut self.dil_seen, &mut self.dirty)", i + 1);
                    let _ = if calls.is_empty() { writeln!(o, "        {look};") } else { writeln!(o, "        if {look} {{{calls} }}") };
                    from = i + 1;
                }
            }
            let _ = writeln!(o, "        let _ = cx;\n    }}");
            if !self.version_reads(info).is_empty() {
                self.version_table(o, info);
            }
        }
        // What the models said since the last recompute, applied before anything reads the
        // copies. No handler is running here.
        if !model_blocks.is_empty() {
            // (a view that runs onPooled as it is told needs the frame's context)
            let takes_c = if model_blocks.iter().any(|b| self.view_needs_ctx(b)) { ", c: &Ctx" } else { "" };
            let _ = writeln!(o, "\n    fn models(&mut self, cx: &mut Cx{takes_c}) {{");
            for b in &model_blocks {
                let given = if self.view_needs_ctx(b) { ", c" } else { "" };
                let _ = writeln!(o, "        {pull}\n        if self.rep{n}_q.pending() {{\n            self.rep{n}_apply(cx{given});\n        }}", pull = self.block_pull(b), n = b.repeat_index);
            }
            let _ = writeln!(o, "    }}");
        }
        for b in blocks.iter().copied().filter(|b| Self::block_follows(b)) {
            let n = b.repeat_index;
            let (vp, sp, kp, ka, kf) = (self.vec_path(b), self.block_scope(b), self.outer_params(b), self.outer_args(b), self.outer_first(b));
            let count_dirty = format!("{sp}dirty");
            let rows = self.active_count(b, self.block_len(b));
            let holder = b.parent.map(|p| self.el(p));
            let rebuild = holder.filter(|_| !Self::is_detached(b)).map_or(String::new(), |h| format!("        self.rebuild_{}(cx{ka});\n", self.var(h)));
            // which of the copy's slots a change of its row dirties
            let _ = writeln!(o, "\n    fn rep{n}_row_changed(&mut self{kp}, k{n}: usize, fields: u64) {{");
            for sl in info.slots.iter().filter(|sl| sl.is_row && sl.elem == Some(info.repeats[n as usize])) {
                let id = self.slot_id(sl, info);
                match usize::try_from(sl.row_field) {
                    Ok(fi) => {
                        let _ = writeln!(o, "        if fields & {} != 0 {{\n            {vp}[k{n}].dirty.or_sparse({g}::MASKS[{g}::{id}]);\n        }}", Self::field_flag(fi));
                    }
                    Err(_) => {
                        let _ = writeln!(o, "        {vp}[k{n}].dirty.or_sparse({g}::MASKS[{g}::{id}]);");
                    }
                }
            }
            let _ = writeln!(o, "        let _ = (k{n}, fields);\n    }}");
            if b.in_view {
                let mut code = String::new();
                self.view_apply(&mut code, b, &g);
                o.push_str(&self.nest_view(b, code));
                continue;
            }
            let (came, gone, again) = self.apply_events(b, &vp);
            let _ = writeln!(
                o,
                r#"
    /// What block {n}'s model said, applied to its copies: rows that came get a copy where they
    /// are, rows that went lose theirs, the rest are renumbered. Notices that do not fit
    /// the copies there are start them again.
    fn rep{n}_apply(&mut self, cx: &mut Cx{kp}) {{
        let ops = {sp}rep{n}_q.take();
        let rows = {rows};
        let (mut made, mut fits) = (false, true);
        for op in &ops {{
            let n = {vp}.len() as i32;
            match op.kind {{
                ModelOpKind::Change => {{
                    for k in op.first.max(0)..=op.last.min(n - 1) {{
                        self.rep{n}_row_changed({kf}k as usize, op.fields);
                    }}
                    continue;
                }}
                ModelOpKind::Insert if op.first >= 0 && op.first <= n && op.last >= op.first => {{
                    for i in op.first..=op.last {{
{came}                        self.rep{n}_new(cx{ka}, i);
                        if let Some(r) = {vp}.pop() {{
                            {vp}.insert(i as usize, r);
                        }}
                    }}
                }}
                ModelOpKind::Remove if op.first >= 0 && op.last < n && op.last >= op.first => {{
{gone}                    let gone: Vec<{name}Rep{n}> = {vp}.drain(op.first as usize..=op.last as usize).collect();
                    for r in gone {{
                        Self::rep{n}_drop(cx, r);
                    }}
                }}
                ModelOpKind::Move if apply_op(&mut {vp}, op, |_| unreachable!("a move makes nothing"), |_| {{}}) => {{}}
                _ => {{
                    fits = false;
                }}
            }}
            made = true;
            if !fits {{
                break;
            }}
        }}
        if !fits || {vp}.len() as i32 != rows {{
{again}            for r in std::mem::take(&mut {vp}) {{
                Self::rep{n}_drop(cx, r);
            }}
            for k in 0..rows {{
                self.rep{n}_new(cx{ka}, k);
            }}
            made = true;
        }}
        if !made {{
            return;
        }}
        for k in 0..{vp}.len() {{
            self.rep{n}_renumber({kf}k, k as i32);
        }}
{rebuild}        {count_dirty}.or_sparse({g}::MASKS[{g}::S_rep{n}_count_]);
    }}"#
            );
        }

        // ---- polls ----
        let _ = writeln!(o, "\n    /// Looks again at what is read without being told when it changes -- what a held\n    /// component's properties are, whether an element is shown -- here and below. Says\n    /// whether anything moved.\n    pub fn poll_scroll(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) -> bool {{\n        let mut moved = false;");
        // (what a Host's document made, and wrote to it since: every frame -- dyn_components.rs)
        o.push_str(&self.host_adopt(info));
        o.push_str(&self.created_drive(info, "poll"));
        self.object_drain(o, info);
        self.request_drain(o, info);
        o.push_str(&self.persist_watch(c));
        let polled: Vec<&Element> = insts.iter().copied().filter(|e| e.instance_of.is_some_and(|c| self.f.components[c.idx()].has_scroll || self.persists(c) || self.hears_objects(c, 0))).collect();
        o.push_str(&self.ask_kids(&polled, "Poll", Some("moved = true;")));
        for e in self.copy_instances(info) {
            if e.instance_of.is_some_and(|c| self.f.components[c.idx()].has_scroll || self.persists(c) || self.hears_objects(c, 0)) {
                o.push_str(&self.ask_copies(e, "Poll", Some("moved = true;")));
            }
        }
        self.copy_polls(o, info, &g);
        self.copy_geo_checks(o, info, &g, &info.repeats);
        if c.has_scroll {
            let _ = writeln!(o, "        let first = !self.polled;\n        self.polled = true;");
            for (s, seen, read, _) in &polls {
                let _ = writeln!(o, "        let dil_now = {read};\n        if dil_now != self.{seen} || first {{\n{differs}            self.{seen} = dil_now;\n            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n            moved = true;\n{calls}        }}", self.slot_id(s, info), differs = Self::watch_differs(s, seen), calls = self.watch_calls(info, s, seen));
            }
        } else if !polls.is_empty() {
            self.todo("polls in a component sema says has none");
        }
        let _ = writeln!(o, "        let _ = cx;\n        moved\n    }}");

        // ---- handlers ----
        if !handlers.is_empty() {
            let _ = writeln!(o, "\n    // ---- handlers ----");
        }
        self.cur_up.set(true);
        for (e, h) in &handlers {
            // a signal's handler: the instance that emitted it is handed along, then what
            // the signal carries
            let mut params = String::new();
            if let Some(b) = self.heard_in(info, e, h) {
                let _ = write!(params, "{}, k{}: usize", self.outer_params(b), b.repeat_index);
            }
            self.cur_keys.set(h.kind == HandlerKind::Keys);
            self.cur_f32_params.set(Self::elem_signal(e, h).is_some());
            if Self::elem_signal(e, h).is_some() || Self::table_signal(e, h) || Self::block_signal(e, h) || Self::group_signal(e, h) {
                // what the signal carries, and nobody to hand along: the element is here
                if let Some(cb) = h.signal_of.map(|r| crate::sema::members::callback_decl(self.f, r)) {
                    for (i, p) in cb.params.iter().enumerate() {
                        let n = if p.name.is_empty() { format!("unused{i}") } else { format!("p_{}", snake(&p.name).trim_start_matches("r#")) };
                        let _ = write!(params, ", mut {n}: {}", self.rust_type(&p.ty));
                    }
                }
            } else if h.kind == HandlerKind::Signal {
                // (its own signal's has nobody to hand along)
                // (the instance that emitted is lent to the store while this runs, D65: it
                // is reached through its handle, here and in what this calls)
                if let Some(cb) = h.signal_of.map(|r| crate::sema::members::callback_decl(self.f, r)) {
                    for (i, p) in cb.params.iter().enumerate() {
                        let n = if p.name.is_empty() { format!("unused{i}") } else { format!("p_{}", snake(&p.name).trim_start_matches("r#")) };
                        let _ = write!(params, ", mut {n}: {}", self.rust_type(&p.ty));
                    }
                }
                self.cur_from.set(if h.own_signal || h.signal_global.is_some() { None } else { e.instance_of });
            }
            if h.kind == HandlerKind::Keys {
                params.push_str(", ev: &mut KeyEvent");
            }
            // a body given to an instance's `property function`
            let mut answers = None;
            if h.kind == HandlerKind::FuncOverride {
                // (a copy's keeps where its copy is, first, as every copy's handler does)
                let (given, ret) = self.override_signature(e, h);
                let places = e.owning_repeat.map(|b| self.el(b)).map_or(String::new(), |b| format!("{}, k{}: usize", self.outer_params(b), b.repeat_index));
                (params, answers) = (places + &given, ret);
                self.cur_from.set(e.instance_of);
            }
            // onBackPressed answers whether it took the key: falling off the end, it did not
            let back = matches!(h.kind, HandlerKind::BackPressed | HandlerKind::AppClosing);
            *self.cur_ret.borrow_mut() = back.then(|| Type::of(TypeKind::Bool)).or_else(|| answers.clone());
            let _ = writeln!(o, "    #[allow(unused_variables, unused_mut, unused_assignments, unreachable_code, non_local_definitions, clippy::all)]\n    fn h{}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up{params}){} {{", h.index, if back { " -> bool".to_string() } else { answers.as_ref().map_or(String::new(), |t| format!(" -> {}", self.rust_type(t))) });
            if h.kind == HandlerKind::Keys {
                // the key's names, in scope in the body
                let _ = writeln!(o, "        let (p_key, p_modifiers, p_text, p_is_auto_repeat, p_count) = (ev.key, ev.modifiers, ev.text.clone(), ev.auto_repeat, ev.count);");
            }
            if h.is_native {
                o.push_str(&self.native_handler(name, h, &params, &if back { "bool".to_string() } else { answers.as_ref().map_or(String::new(), |t| self.rust_type(t)) }));
            } else {
                self.cur_ends.set(back);
                *self.cur_native.borrow_mut() = (name.to_string(), params.clone());
                self.block(o, &h.body.stmts, &h.body, info, 2);
                o.push_str(&self.dl_back());
                self.cur_ends.set(false);
            }
            if back {
                let _ = writeln!(o, "        false");
            }
            if answers.is_some() {
                let _ = writeln!(o, "        Default::default()");
            }
            *self.cur_ret.borrow_mut() = None;
            let _ = writeln!(o, "    }}");
            self.cur_from.set(None);
            self.cur_f32_params.set(false);
            self.cur_keys.set(false);
        }
        self.cur_up.set(false);

        // ---- functions ----
        for fd in &c.funcs {
            let mut params = String::new();
            for p in &fd.params {
                // (a MouseEvent is the caller's own: writing its `accepted` reaches the area)
                let (by, of) = if p.by_ref { ("", "&mut ") } else { ("mut ", "") };
                let _ = write!(params, ", {by}p_{}: {of}{}", snake(&p.name).trim_start_matches("r#"), self.rust_type(&p.ty));
            }
            let void = fd.ret.kind == TypeKind::Void || fd.ret.kind == TypeKind::Unknown;
            let ret = if void { String::new() } else { format!(" -> {}", self.rust_type(&fd.ret)) };
            self.cur_up.set(self.takes_up(fd));
            *self.cur_ret.borrow_mut() = if void { None } else { Some(fd.ret.clone()) };
            let _ = writeln!(o, "\n    #[allow(unused_variables, unused_mut, unused_assignments, unreachable_code, non_local_definitions, clippy::all)]\n    pub fn fn_{}(&mut self, cx: &mut Cx, c: &Ctx{}{params}){ret} {{", snake(&fd.name).trim_start_matches("r#"), if self.takes_up(fd) { format!(", up: &mut dyn {name}Up") } else { String::new() });
            o.push_str(&self.override_ask(fd));
            if fd.is_native {
                o.push_str(&self.native_function(name, fd));
            } else {
                *self.cur_native.borrow_mut() = (name.to_string(), String::new());
                self.block(o, &fd.body.stmts, &fd.body, info, 2);
                o.push_str(&self.dl_back());
                if !void {
                    // (every path returned: sema saw to it)
                    let _ = writeln!(o, "        Default::default()");
                }
            }
            let _ = writeln!(o, "    }}");
            self.cur_up.set(false);
            *self.cur_ret.borrow_mut() = None;
        }

        self.call_defs(o, info, name);
        self.global_walk(o, info, name, &handlers);
        self.later_method(o, info, name);

        // ---- signals: what holds this component hears them (D27), and Rust that
        // connected to them (`on_<name>`, D82) ----
        for (dil_si, cb) in c.callbacks.iter().enumerate() {
            let (mut params, mut args) = (String::new(), String::new());
            for (i, p) in cb.params.iter().enumerate() {
                let _ = write!(params, ", a{i}: {}", self.rust_type(&p.ty));
                let _ = write!(args, ", a{i}");
            }
            let n = snake(&cb.name);
            let n = n.trim_start_matches("r#");
            let own: String = handlers
                .iter()
                .filter(|(e, h)| h.kind == HandlerKind::Signal && h.own_signal && h.signal_of.is_some_and(|r| crate::sema::members::callback_decl(self.f, r).name == cb.name) && self.heard_in(info, e, h).is_none())
                .map(|(_, h)| format!("self.h{}(cx, c, up{});\n        ", h.index, (0..cb.params.len()).map(|i| format!(", a{i}.clone()")).collect::<String>()))
                .collect();
            // ...then, after what holds this component, every copy's Connections on it
            let cloned: String = (0..cb.params.len()).map(|i| format!(", a{i}.clone()")).collect();
            let copies: String = handlers
                .iter()
                .filter(|(_, h)| h.kind == HandlerKind::Signal && h.own_signal && h.signal_of.is_some_and(|r| crate::sema::members::callback_decl(self.f, r).name == cb.name))
                .filter_map(|(e, h)| self.heard_in(info, e, h).map(|b| (b, h)))
                .map(|(b, h)| self.each_hearing(b, None, "self.", &|places| format!("        self.h{}(cx, c, up{places}{cloned});\n", h.index)))
                .collect();
            let linked = format!("{copies}{}", self.conn_emit(name, &cb.name, cb.params.len()));
            // Rust's listeners hear after the .dil's, with copies made only when one listens.
            let key = format!("rdil_ui::signals::ListenKey::Component(self.owner, {dil_si})");
            let tuple: String = (0..cb.params.len()).map(|i| format!("a{i}.clone(),")).collect();
            let moved = linked.is_empty();
            let hear = format!("        if let Some(dil_t) = dil_rl {{\n            rdil_ui::signals::hear(cx, {key}, std::boxed::Box::new(dil_t));\n        }}\n");
            let linked = format!("{linked}{hear}");
            let (linked, own) = if tuple.is_empty() {
                let linked = linked.replace(&hear, &format!("        rdil_ui::signals::hear_plain(cx, dil_rl, {key});\n"));
                (linked, format!("let dil_rl = rdil_ui::signals::wants(cx, {key});\n        {own}"))
            } else {
                (linked, format!("let dil_rl = rdil_ui::signals::wants(cx, {key}).then(|| ({tuple}));\n        {own}"))
            };
            let types = self.args_type(cb.params.iter().map(|p| self.rust_type(&p.ty)));
            let _ = writeln!(o, "\n    /// Rust hearing `{}` beside the .dil's handlers (DIL's `{}_signal().connect()`), until the\n    /// connection is disconnected or this component goes.\n    pub fn on_{n}(&self, cx: &mut Cx, f: impl FnMut(&mut Cx, &{types}) + 'static) -> rdil_ui::signals::Connection {{\n        rdil_ui::signals::listen(cx, {}, f)\n    }}", cb.name, cb.name, key);
            let args = if moved { args } else { (0..cb.params.len()).map(|i| format!(", a{i}.clone()")).collect() };
            if self.reflects(c) && rcallbacks.iter().any(|k| k.name == cb.name) {
                let vals: Vec<String> = (0..cb.params.len()).map(|i| format!("a{i}.to_value()")).collect();
                let _ = writeln!(o, "\n    pub fn emit_{n}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up{params}) {{\n        let dil_args = [{}];\n        {own}up.{n}(cx, c, self{args});\n        self.hooks.emit({}, &dil_args);\n{linked}    }}", vals.join(", "), rust_str(&cb.name));
                continue;
            }
            let _ = writeln!(o, "\n    pub fn emit_{n}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up{params}) {{\n        {own}up.{n}(cx, c, self{args});\n{linked}    }}");
        }

        let _ = writeln!(o, "\n    /// Runs the handler a pointer handler fired, here or in a component held here. Says\n    /// whether it was one of theirs.\n    pub fn dispatch(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args, up: &mut dyn {name}Up) -> bool {{\n{fired_created}        if f.owner == self.owner {{", fired_created = self.created_drive(info, "dispatch"));
        let fired: Vec<(&Element, &crate::ast::Handler, &str)> = handlers.iter().filter(|(e, _)| e.owning_repeat.is_none()).filter_map(|(e, h)| Self::elem_signal(e, h).map(|call| (*e, *h, call))).collect();
        let frame_arms = self.canvas_frame_arms(self.comp_of(info), &elems);
        if frame_arms.is_empty() && self.object_views(info).is_empty() && !blocks.iter().any(|b| b.in_view) && taps.is_empty() && fired.is_empty() &&!handlers.iter().any(|(_, h)| h.kind == HandlerKind::Keys) && !elems.iter().any(|e| Self::is_anim_elem(e)) && Self::back_arm(&handlers).is_empty() && !self.has_calls(info) {
            let _ = writeln!(o, "            return true;\n        }}");
        } else {
            let _ = writeln!(o, "            match f.index {{");
            o.push_str(&Self::back_arm(&handlers));
            o.push_str(&frame_arms);
            for (_, h) in &taps {
                let _ = writeln!(o, "                {0} => self.h{0}(cx, c, up),", h.index);
            }
            for (_, h) in handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Keys && e.owning_repeat.is_none()) {
                let _ = writeln!(o, "                {0} => {{ if let Args::Key(ev) = args {{ self.h{0}(cx, c, up, ev); }} }}", h.index);
            }
            {
                self.view_setup_arms(o, info);
                self.object_arms(o, info);
                let mut k = 0u32;
                for e in elems.iter().filter(|e| Self::is_anim_elem(e)) {
                    if e.kind == "PropertyAction" {
                        let _ = writeln!(o, "                {} => self.act{}(cx, c),", 0x5000_0000u32 + e.index as u32, e.index);
                        continue;
                    }
                    if e.kind == "ScriptAction" && e.in_transition && e.props.iter().any(|a| a.name == "scriptName") {
                        let _ = writeln!(o, "                {} => self.sa{}(cx, c, up),", 0x5800_0000u32 + e.index as u32, e.index);
                        continue;
                    }
                    if matches!(e.kind.as_str(), "SequentialAnimation" | "ParallelAnimation" | "PauseAnimation" | "ScriptAction") {
                        continue;
                    }
                    if e.anim_props.first().is_some_and(|r| r.behavior.is_some() || r.view >= 0) || e.anim_props.iter().any(|r| r.ov >= 0) {
                        continue;
                    }
                    for i in 0..e.anim_props.len() {
                        let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, .. }} = args {{ let dil_v = *v; self.aw{}_{i}(cx, c, &dil_v); }} }}", 0x4000_0000u32 + k, e.index);
                        let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, ok }} = args {{ (*v, *ok) = (self.ar{}_{i}(cx, c), true); }} }}", 0x4000_0000u32 + k + 1, e.index);
                        if self.fast_anim(info, e).is_some() {
                            let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, .. }} = args {{ let dil_v = *v; self.fw{}_{i}(cx, c, &dil_v); }} }}", 0x4800_0000u32 + k, e.index);
                        }
                        k += 2;
                    }
                }
            }
            for (ai, a) in info.anims.iter().enumerate().filter(|(_, a)| Self::anim_tree(a)) {
                let (an, at) = (Self::anim_var(a), 0x6000_0000u32 + 4 * ai as u32);
                let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, .. }} = args {{ {an}.0.held_write(v); }} }}", at + 3);
                let _ = writeln!(o, "                {at} => {{ if let Args::Values {{ v, .. }} = args {{ {an}.0.write(v); }} }}");
                let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, ok }} = args {{ (*v, *ok) = ({an}.0.read(), true); }} }}", at + 1);
                let _ = writeln!(o, "                {} => {{ if let Args::Values {{ v, ok }} = args {{ (*v, *ok) = ({an}.0.target(), true); }} }}", at + 2);
            }
            for n in blocks.iter().filter(|b| b.in_view && b.owning_repeat.is_none()).map(|b| b.repeat_index) {
                let asked = if blocks.iter().any(|b| b.repeat_index == n && self.table_block(b)) { "Table" } else { "View" };
                let _ = writeln!(o, "                {} => {{ if let Args::{asked}(call) = args {{ self.view{n}(cx, c, up, call); }} }}", views::VIEW_FIRE + n as u32);
            }
            for (_, h, call) in &fired {
                let _ = writeln!(o, "                {} => {{ {}; }}", h.index, call.replace("h#", &format!("h{}", h.index)).trim_end_matches(';'));
            }
            o.push_str(&self.call_arm(info));
            let _ = writeln!(o, "                _ => {{}}\n            }}\n            return true;\n        }}");
        }
        for b in &blocks {
            let n = b.repeat_index;
            let hs: Vec<&crate::ast::Handler> = handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Clicked && e.owning_repeat.map(|x| self.el(x).repeat_index) == Some(n)).map(|(_, h)| *h).collect();
            let signals: Vec<(i32, &str)> = handlers.iter().filter(|(e, _)| e.owning_repeat.map(|x| self.el(x).repeat_index) == Some(n)).filter_map(|(e, h)| Self::elem_signal(e, h).map(|call| (h.index, call))).collect();
            let keys: Vec<i32> = handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Keys && e.owning_repeat.map(|x| self.el(x).repeat_index) == Some(n)).map(|(_, h)| h.index).collect();
            let held_views: Vec<&Element> = blocks.iter().copied().filter(|x| x.in_view && x.owning_repeat.map(|o| self.el(o).repeat_index) == Some(n)).collect();
            if hs.is_empty() && signals.is_empty() && keys.is_empty() && held_views.is_empty() {
                continue;
            }
            let around = self.blocks_around(b);
            for &m in &around {
                let _ = writeln!(o, "        for k{m} in 0..{}.len() {{", self.vec_path(self.el(info.repeats[m as usize])));
            }
            let _ = writeln!(o, "        if let Some(k{n}) = {}.iter().position(|r| r.owner == f.owner) {{\n            match f.index {{", self.vec_path(b));
            for h in hs {
                let _ = writeln!(o, "                {0} => self.h{0}(cx, c, up{1}, k{n}),", h.index, self.outer_args(b));
            }
            for index in keys {
                let _ = writeln!(o, "                {index} => {{ if let Args::Key(ev) = args {{ self.h{index}(cx, c, up{}, k{n}, ev); }} }}", self.outer_args(b));
            }
            for (index, call) in signals {
                let _ = writeln!(o, "{}", Self::copy_signal_arm(call, index, &format!("{}, k{n}", self.outer_args(b))));
            }
            for x in held_views {
                let (xn, xa) = (x.repeat_index, self.outer_args(x));
                let asked = if self.table_block(x) { "Table" } else { "View" };
                let _ = writeln!(o, "                {} => {{ if let Args::{asked}(call) = args {{ self.view{xn}(cx{xa}, c, up, call); }} }}", views::VIEW_FIRE + xn as u32);
            }
            let _ = writeln!(o, "                _ => {{}}\n            }}\n            return true;\n        }}");
            for _ in &around {
                let _ = writeln!(o, "        }}");
            }
        }
        o.push_str(&self.ask_kids(&insts, "Fire(f, &mut *args)", Some("return true;")));
        for e in self.copy_instances(info) {
            o.push_str(&self.ask_copies(e, "Fire(f, &mut *args)", Some("return true;")));
        }
        let _ = writeln!(o, "        let _ = (cx, c, up, args);\n        false\n    }}");

        // ---- what the animation elements move ----
        {
            let mut k = 0u32;
            self.view_setup_fns(o, info);
            for e in elems.iter().filter(|e| Self::is_anim_elem(e)) {
                if e.kind == "ScriptAction" && e.in_transition {
                    // runs the StateChangeScript of that name of the state being entered,
                    // where it sits in the transition
                    let Some(sn) = e.props.iter().find(|a| a.name == "scriptName").and_then(|a| a.value.as_deref()).map(|v| v.text.clone()) else { continue };
                    let mut top = *e;
                    while top.kind != "Transition" {
                        let Some(p) = top.parent else { break };
                        top = self.el(p);
                    }
                    let Some(m) = top.parent.and_then(|p| usize::try_from(self.el(p).machine).ok()).and_then(|mi| info.machines.get(mi)) else { continue };
                    let (Some(owner), Some(state)) = (m.owner.or(c.root), m.prop.map(|p| crate::sema::members::prop_decl(self.f, p))) else { continue };
                    let _ = writeln!(o, "\n    #[allow(unused_variables, clippy::all)]\n    fn sa{}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{\n        match self.{} {{", e.index, self.prop_field(&state.name));
                    for st in &self.el(owner).states {
                        let found = self.state_line(owner, st).into_iter().flat_map(|x| x.scripts.iter()).find(|sc| sc.name == sn).and_then(|sc| sc.handler);
                        if let Some(hr) = found {
                            let _ = writeln!(o, "            {}::{} => self.h{}(cx, c, up),", m.enum_name, Self::enum_item(&st.name), self.el(hr.elem).handlers[hr.index as usize].index);
                        }
                    }
                    let _ = writeln!(o, "            _ => {{}}\n        }}\n    }}");
                    continue;
                }
                if e.kind == "PropertyAction" {
                    let value = e.props.iter().find(|a| a.name == "value").and_then(|a| a.value.as_deref());
                    let _ = writeln!(o, "\n    /// PropertyAction: sets what it names.\n    #[allow(unused_variables, clippy::all)]\n    fn act{}(&mut self, cx: &mut Cx, c: &Ctx) {{", e.index);
                    for (i, r) in e.anim_props.iter().enumerate() {
                        if r.view >= 0 {
                            if let Some(v) = value {
                                let _ = writeln!(o, "        {}", self.view_set(e, r.view, self.ex(v, Ek::default())));
                            }
                            continue;
                        }
                        if r.how == b'd' && r.ov >= 0 {
                            let _ = writeln!(o, "        if self.dil_defer{0} {{ {1} }}", r.ov, self.defer_release(info, r.ov as usize));
                            continue;
                        }
                        if let Some(ai) = usize::try_from(r.ov).ok().and_then(|i| info.overrides.get(i)).and_then(|ov| usize::try_from(ov.anim).ok()) {
                            let _ = writeln!(o, "        {}.0.held_jump();", Self::anim_var(&info.anims[ai]));
                            continue;
                        }
                        let Some(v) = value else { continue };
                        let val = match (r.prop, r.spec) {
                            (Some(p), _) => self.as_type(v, &crate::sema::members::prop_decl(self.f, p).ty, Ek::default()),
                            (None, Some(sp)) if sp.sink == Sink::Size || sp.length => format!("(({}) as f32)", self.as_type(v, &Type { kind: TypeKind::Real, ..Type::default() }, Ek::default().scaled())),
                            (None, Some(sp)) => self.for_field(sp, v, self.ex(v, Ek::default())),
                            _ => continue,
                        };
                        let _ = writeln!(o, "        {{ {} }}", self.anim_store(info, &format!("AW{}_{i}", e.index), r, &val));
                    }
                    let _ = writeln!(o, "    }}");
                    continue;
                }
                if matches!(e.kind.as_str(), "SequentialAnimation" | "ParallelAnimation" | "PauseAnimation" | "ScriptAction") {
                    continue;
                }
                // (one moving a Behavior's property, or what the states change, writes into
                // its follower)
                if e.anim_props.first().is_some_and(|r| r.behavior.is_some() || r.view >= 0) || e.anim_props.iter().any(|r| r.ov >= 0) {
                    continue;
                }
                for (i, r) in e.anim_props.iter().enumerate() {
                    let _ = writeln!(o, "\n    /// {} moves {}.\n    #[allow(unused_variables, clippy::all)]\n    fn aw{}_{i}(&mut self, cx: &mut Cx, c: &Ctx, v: &[f32; 4]) {{\n        {}\n    }}\n\n    #[allow(unused_variables, clippy::all)]\n    fn ar{}_{i}(&mut self, cx: &mut Cx, c: &Ctx) -> [f32; 4] {{\n        {}\n    }}", e.kind, r.name, e.index, self.anim_store(info, &format!("AW{}_{i}", e.index), r, &self.anim_value(r)), e.index, self.anim_load(r));
                    // In a fast frame (rdil-ui's fast.rs): the same write, with no repaint
                    // mark, and the item told it moved.
                    if self.fast_anim(info, e).is_some() {
                        let _ = writeln!(o, "\n    /// {} moves {}, in a fast frame.\n    #[allow(unused_variables, clippy::all)]\n    fn fw{}_{i}(&mut self, cx: &mut Cx, c: &Ctx, v: &[f32; 4]) {{\n        {}\n    }}", e.kind, r.name, e.index, self.fast_store(info, &format!("AW{}_{i}", e.index), r, &self.anim_value(r)));
                    }
                    k += 2;
                }
            }
            let _ = k;
        }

        self.sf_methods(o, info, &g);
        // ---- animations ----
        let _ = writeln!(o, "\n    /// Advances what this component is animating: writes where each got to and dirties\n    /// what reads it. True when anything moved.\n    #[allow(unused_variables, unused_mut)]\n    pub fn step_anims(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) -> bool {{\n        let mut moved = false;");
        o.push_str(&self.created_drive(info, "step"));
        o.push_str(&Self::app_step(&handlers)); // onSuspended / onActivated
        for m in info.machines.iter().filter(|m| m.track) {
            let _ = writeln!(o, "        self.{}_moved = false; // a state change belongs to its frame", m.prefix);
        }
        // The animation elements, each at the top of its group, once the component has
        // computed its bindings: before then `from` and `to` are not what the .dil says.
        for e in elems.iter().filter(|e| self.anim_top(e)) {
            let _ = writeln!(o, "        {{\n            let (dil_a, dil_settled) = ({}, self.dil_settled);\n            if rdil_ui::animation::tick(cx, &mut |cx, f, args| {{ self.dispatch(cx, c, f, args, up); }}, dil_a, c, dil_settled) {{\n                moved = true;\n            }}\n        }}", self.item(e));
        }
        // An AnchorAnimation moving something lays the screen out again, by dirtying the
        // anchors it moves.
        for e in elems.iter().filter(|e| e.kind == "AnchorAnimation" && Self::is_anim_elem(e)) {
            let _ = writeln!(o, "        if cx.tree.anim_take_layout({}) {{", self.item(e));
            for &t in &e.anim_items {
                for ao in info.anchor_ovs.iter().filter(|ao| ao.elem == Some(t) && ao.slot >= 0) {
                    let _ = writeln!(o, "            self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[ao.slot as usize], info));
                }
            }
            let _ = writeln!(o, "            moved = true;\n        }}");
        }
        self.view_steps(o, info, &g);
        // a transition that has ended lets go of what it held
        for (mi, m) in info.machines.iter().enumerate().filter(|(_, m)| !m.trans.is_empty()) {
            let undefer = if info.overrides.iter().any(|ov| ov.machine == mi as i32 && ov.deferred) { format!("\n            self.dil_undefer{mi}(cx);") } else { String::new() };
            let _ = writeln!(o, "        if self.{0}_trans >= 0 && !self.dil_trans{mi}(self.{0}_trans).is_some_and(|t| cx.tree.anim_running(t)) {{{undefer}\n            self.{0}_trans = -1;\n        }}", m.prefix);
        }
        self.copy_anim_steps(o, info, &g);
        for a in info.anims.iter().filter(|a| !self.copy_anim(a)) {
            let an = Self::anim_var(a);
            if Self::anim_tree(a) {
                // the tree's writes come back through this component: it ticks the tree
                let _ = writeln!(o, "        let dil_step = match {an}.0.begin_step() {{\n            TreeStep::Done(m) => m,\n            TreeStep::Curve => {an}.0.step_curve(&mut cx.tree, c),\n            TreeStep::Tree(dil_root) => {{\n                let m = rdil_ui::animation::tick(cx, &mut |cx, f, args| {{ self.dispatch(cx, c, f, args, up); }}, dil_root, c, true);\n                {an}.0.end_tree_step(&cx.tree);\n                m\n            }}\n        }};\n        if dil_step {{");
            } else {
                let _ = writeln!(o, "        if {an}.step(&mut cx.tree, c) {{");
            }
            if let Some(p) = a.prop {
                let p = crate::sema::members::prop_decl(self.f, p);
                let _ = writeln!(o, "            self.{} = {an}.value(){};", self.prop_field(&p.name), if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
            } else if let (Some(el), Some(ip)) = (a.elem, a.inst) {
                let p = crate::sema::members::prop_decl(self.f, ip);
                let set = self.inst_do(self.el(el), &format!("k.set_{}(cx, c, dil_n)", snake(&p.name).trim_start_matches("r#")));
                let _ = writeln!(o, "            let dil_n = {an}.value(){};\n            let _ = {set};", if p.ty.kind == TypeKind::Color { "" } else { " as f64" });
            } else if let (Some(el), Some(spec)) = (a.elem, a.spec) {
                let e = self.el(el);
                let it = self.item(e);
                if spec.sink == Sink::Size {
                    let _ = writeln!(o, "            cx.tree.n({it}).{f}_frac = {an}.frac();\n            cx.tree.n({it}).{f}_off = {an}.off() * c.scale;", f = spec.field);
                } else if spec.length {
                    let _ = writeln!(o, "            {} = {an}.value() * c.scale;", self.place(e, spec.field));
                } else {
                    let _ = writeln!(o, "            {} = {an}.value();", self.place(e, spec.field));
                }
                if spec.geometry {
                    let _ = writeln!(o, "            cx.tree.relayout({it});");
                } else {
                    let _ = writeln!(o, "            cx.tree.repaint({});", self.drawn_item(e));
                }
            }
            let slot = self.anim_slot(info, a);
            if slot >= 0 {
                let _ = writeln!(o, "            self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[slot as usize], info));
                // a step is a change too: on<Prop>Changed hears every one (DIL's sets
                // changed_ here)
                if a.prop.is_some() && self.changed_handler(info, a.prop) {
                    let _ = writeln!(o, "            self.changed.set({g}::{});", self.slot_id(&info.slots[slot as usize], info));
                }
            } else if a.spec.is_some_and(|sp| sp.geometry) {
                let _ = writeln!(o, "            self.st.layout_dirty.set(true);");
            }
            let _ = writeln!(o, "            moved = true;\n        }}");
        }
        let moving: Vec<&Element> = insts.iter().copied().filter(|e| e.instance_of.is_some_and(|ci| self.f.components[ci.idx()].has_anim || self.hears_app(ci))).collect();
        o.push_str(&self.ask_kids(&moving, "Step", Some("moved = true;")));
        for e in self.copy_instances(info) {
            if e.instance_of.is_some_and(|ci| self.f.components[ci.idx()].has_anim || self.hears_app(ci)) {
                o.push_str(&self.ask_copies(e, "Step", Some("moved = true;")));
            }
        }
        let _ = writeln!(o, "        moved\n    }}");
        for (mi, _) in info.machines.iter().enumerate() {
            if !info.overrides.iter().any(|ov| ov.machine == mi as i32 && ov.deferred) {
                continue;
            }
            let _ = writeln!(o, "\n    /// What a transition held back, let go: it ended without its PropertyAction running.\n    fn dil_undefer{mi}(&mut self, cx: &mut Cx) {{");
            for (i, ov) in info.overrides.iter().enumerate() {
                if ov.machine == mi as i32 && ov.deferred {
                    let _ = writeln!(o, "        if self.dil_defer{i} {{ {} }}", self.defer_release(info, i));
                }
            }
            let _ = writeln!(o, "    }}");
        }
        for (mi, m) in info.machines.iter().enumerate().filter(|(_, m)| !m.trans.is_empty()) {
            let _ = writeln!(o, "\n    fn dil_trans{mi}(&self, i: i32) -> Option<AnimId> {{\n        match i {{");
            for (li, &ti) in m.trans.iter().enumerate() {
                if let Some(te) = info.trans[ti as usize].elem {
                    let _ = writeln!(o, "            {li} => Some({}),", self.item(self.el(te)));
                }
            }
            let _ = writeln!(o, "            _ => None,\n        }}\n    }}");
            // Which transition a change runs, and whether backwards: the closest
            // description of the change (transition_fit), the first declared among equals.
            let _ = writeln!(o, "\n    fn dil_pick{mi}(&self, cx: &Cx, from: {0}, to: {0}) -> (i32, bool) {{\n        let (mut best, mut fit, mut rev) = (-1, -1, false);", m.enum_name);
            let list = |v: &[i32]| format!("&[{}]", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "));
            for (li, &ti) in m.trans.iter().enumerate() {
                let t = &info.trans[ti as usize];
                let Some(te) = t.elem else { continue };
                let var = self.item(self.el(te));
                // A reversible transition also describes the opposite change, with its ends
                // swapped; "*" to "*" reads the same both ways.
                for dir in 0..2 {
                    if dir == 1 && t.from_any && t.to_any {
                        break;
                    }
                    let (av, bv, aany, bany) = if dir == 1 { (&t.to, &t.from, t.to_any, t.from_any) } else { (&t.from, &t.to, t.from_any, t.to_any) };
                    let on = if dir == 1 { "x.enabled && x.reversible" } else { "x.enabled" };
                    let _ = writeln!(o, "        {{\n            let f = transition_fit(from as i32, {}, {aany}, to as i32, {}, {bany});\n            if f > fit && cx.tree.animation({var}).is_some_and(|x| {on}) {{\n                (fit, best, rev) = (f, {li}, {});\n            }}\n        }}", list(av), list(bv), dir == 1);
                }
            }
            let _ = writeln!(o, "        let _ = fit;\n        (best, rev)\n    }}");
        }
        // How a change moves a property that a state's `in` or `out` names: decided when
        // it happens (dilc's spec_defs).
        for (i, a) in info.anims.iter().enumerate() {
            if !self.spec_is_dynamic(a) {
                continue;
            }
            let _ = writeln!(o, "\n    fn dil_spec{i}(&self) -> AnimSpec {{");
            if let Some(&first) = a.held_by.first() {
                let mi = info.trans[first as usize].machine as usize;
                let m = &info.machines[mi];
                let held: Vec<String> = a.held_by.iter().filter_map(|&ti| m.trans.iter().position(|&x| x == ti)).map(|li| li.to_string()).collect();
                let _ = writeln!(o, "        if self.{0}_moved && matches!(self.{0}_trans, {1}) {{\n            return AnimSpec::hold(self.dil_trans{mi}(self.{0}_trans));\n        }}", m.prefix, if held.is_empty() { "i32::MIN".to_string() } else { held.join(" | ") });
            }
            if let Some(b) = a.behavior.filter(|_| self.behavior_switch(a)) {
                let _ = writeln!(o, "        if !self.{}.enabled {{\n            return AnimSpec::default();\n        }}", self.var(self.el(b)));
            }
            let Some((m, state)) = info.machines.iter().find(|m| m.prop == info.state_prop).and_then(|m| m.prop.map(|p| (m, crate::sema::members::prop_decl(self.f, p)))).filter(|_| !a.ins.is_empty() || !a.outs.is_empty()) else {
                let _ = writeln!(o, "        {}\n    }}", self.own_spec(a));
                continue;
            };
            let _ = writeln!(o, "        if self.{}_moved {{", m.prefix);
            for (which, list) in [(format!("self.{}", self.prop_field(&state.name)), &a.ins), (format!("self.{}_from", m.prefix), &a.outs)] {
                if list.is_empty() {
                    continue;
                }
                let _ = writeln!(o, "            match {which} {{");
                for (st, r) in list {
                    let name = &self.f.elem(st.elem).states[st.index as usize].name;
                    let _ = writeln!(o, "                {}::{} => return {},", m.enum_name, Self::enum_item(name), Self::spec_rs(self.animate_decl(*r)));
                }
                let _ = writeln!(o, "                _ => {{}}\n            }}");
            }
            let _ = writeln!(o, "        }}\n        {}\n    }}", self.own_spec(a));
        }

        // ---- flush ----
        // A slot of an earlier pass may be dirty again by now: a holder's own
        // later pass wrote a property after this component's earlier pass had
        // run (a TextField's gapWidth, which reads the field's width, into its
        // TextFieldBox). Recomputed first, or this pass's bindings read its old
        // value and clear their own bits -- and the earlier slot, recomputed
        // next frame, dirties nothing, so they stayed wrong (the outlined
        // field's gap, 2026-12-20; dil_emit.cpp's flush() alike).
        let _ = writeln!(o, "\n    fn flush(&mut self, cx: &mut Cx, c: &Ctx, level: usize, up: &mut dyn {name}Up) {{\n        let due = &{g}::LEVELS[level];\n        if !self.dirty.intersects(due) {{\n            return;\n        }}\n        for lv in 0..level {{\n            if self.dirty.intersects(&{g}::LEVELS[lv]) {{\n                self.flush(cx, c, lv, up);\n            }}\n        }}\n        if self.dirty.intersects_both(due, &{g}::LAYOUT_MASK) {{\n            self.st.layout_dirty.set(true);\n        }}\n        let _ = (&cx, c, &up);");
        o.push_str(&self.twoway_first(info, c, &g));
        for b in tblocks.iter().filter(|b| b.if_chain && b.branch == 0) {
            let _ = writeln!(o, "        self.rep{0}_pickn = 0; // each if chain picks again\n        self.rep{0}_picked = -1;", b.repeat_index);
        }
        let _ = writeln!(o, "        match level {{");
        // (the levels of one scope: None is the component's own)
        let levels = |scope: Option<ElemId>| -> String {
        let mut buf = String::new();
        let o = &mut buf;
        for lv in 0..=info.passes {
            let _ = writeln!(o, "            {lv} => {{");
            for &idx in &info.order {
                let s = &info.slots[idx as usize];
                if s.level != lv || self.slot_block(s) != scope {
                    continue;
                }
                let stmt = self.slot_stmt(s, info).map(|st| self.as_dilc_splits(s, st));
                let rl = format!("{}{}", self.relayout_stmt(s, info), self.paint_stmt(s, info));
                if stmt.is_none() && rl.is_empty() {
                    continue;
                }
                let id = self.slot_id(s, info);
                o.push_str(&self.geo_seen_marks(info, s, &id, &g, scope));
                // --debug-lines: the recompute is the binding's .dil line
                let dline = self.slot_line(s);
                o.push_str(&self.dl_at(dline));
                let back = if dline > 0 { self.dl_back() } else { String::new() };
                if s.breakable {
                    let broken = format!("!self.broken.test({g}::{id})");
                    match (stmt, rl.is_empty()) {
                        (Some(st), true) => {
                            let _ = writeln!(o, "                if self.dirty.test({g}::{id}) && {broken} {{\n                    {}\n                }}", st.plain());
                        }
                        (st, _) => {
                            let _ = writeln!(o, "                if self.dirty.test({g}::{id}) {{");
                            if let Some(st) = st {
                                let _ = writeln!(o, "                    if {broken} {{\n                        {}\n                    }}", st.plain());
                            }
                            let _ = writeln!(o, "                    {rl}\n                }}");
                        }
                    }
                    o.push_str(&back);
                    continue;
                }
                // an instance that wrote this property on the root has replaced the binding
                let given_guard = match (s.elem, s.assign) {
                    (Some(el), Some((ae, ai))) if Some(el) == c.root => self.el(ae).props[ai as usize].spec.filter(|sp| c.root_given.iter().any(|n| n == sp.name)).map(|sp| format!(" && !self.given[Self::GIVEN_{}]", Self::given_id(sp.name))),
                    _ => None,
                }
                .unwrap_or_default();
                // dilc's guard is on the write alone, and a guarded write is not one its
                // write_then_mark() can test: it marks every time the slot runs
                if !given_guard.is_empty() && !rl.is_empty() && stmt.as_ref().is_some_and(|st| !matches!(st, SlotStmt::Implicit(..))) {
                    let _ = writeln!(o, "                if self.dirty.test({g}::{id}) {{");
                    if let Some(st) = stmt {
                        let _ = writeln!(o, "                    if {} {{\n                        {}\n                    }}", given_guard.trim_start_matches(" && "), st.plain());
                    }
                    let _ = writeln!(o, "                    {rl}\n                }}");
                    o.push_str(&back);
                    continue;
                }
                let _ = writeln!(o, "                if self.dirty.test({g}::{id}){given_guard} {{");
                match (stmt, rl.is_empty()) {
                    (Some(SlotStmt::Implicit(place, v)), _) if let Some(call) = Self::shared_store(&place, &rl, true) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    {call}");
                    }
                    (Some(SlotStmt::Implicit(place, v)), _) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    if set_changed(&mut {place}, dil_v) {{\n                        cx.tree.bump_content_revision();\n                        {rl}\n                    }}");
                    }
                    (Some(SlotStmt::Write(place, v)), true) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    {place} = dil_v;");
                    }
                    (Some(SlotStmt::Write(place, v)), false) if let Some(call) = Self::shared_store(&place, &rl, false) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    {call}");
                    }
                    (Some(SlotStmt::Write(place, v)), false) => {
                        // one statement that writes, and marks, only when the value changed
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    if set_changed(&mut {place}, dil_v) {{\n                        {rl}\n                    }}");
                    }
                    (Some(SlotStmt::Call(read, write, v)), _) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    let dil_same = {read} == dil_v;\n                    {write};\n                    if !dil_same {{\n                        {rl}\n                    }}");
                    }
                    (Some(SlotStmt::Stack(it, v)), _) => {
                        let _ = writeln!(o, "                    let dil_v = {v};\n                    if cx.tree.stack({it}).current_index != dil_v {{\n                        cx.tree.set_stack_index({it}, dil_v);\n                        {rl}\n                    }}");
                    }
                    (Some(SlotStmt::Whole(st)), _) => {
                        let _ = writeln!(o, "                    {st}\n                    {rl}");
                    }
                    (None, _) => {
                        let _ = writeln!(o, "                    {rl}");
                    }
                }
                let _ = writeln!(o, "                }}");
                o.push_str(&back);
            }
            let _ = writeln!(o, "            }}");
        }
        buf
        };
        // (flush has the holder chain now, D61: a function a binding calls is handed it, and
        // with it what the holder gave the instance -- a SpinBox's textFromValue)
        self.cur_up.set(true);
        let _ = write!(o, "{}", levels(None));
        self.cur_up.set(false);
        let _ = writeln!(o, "            _ => {{}}\n        }}\n        self.dirty.clear_mask(due);\n    }}");

        // ---- the repeated blocks: their copies made, numbered, listed and recomputed ----
        for b in &blocks {
            let n = b.repeat_index;
            let (vp, sp, kp, ka, kf) = (self.vec_path(b), self.block_scope(b), self.outer_params(b), self.outer_args(b), self.outer_first(b));
            let inner: Vec<&Element> = blocks.iter().copied().filter(|x| x.owning_repeat.map(|o| self.el(o).repeat_index) == Some(n)).collect();
            // the wake above this block's copies: the component's, or the copy's it is in
            let pw = if b.owning_repeat.is_some() { format!("{sp}wake.clone()") } else { "self.st.wake.clone()".to_string() };
            let bid = info.repeats[n as usize];
            let row = format!("{vp}[k{n}]");
            let mine = belems(b);
            // a new copy, at the end
            let _ = writeln!(o, "\n    /// A new copy of block {n}, at the end: its items made, its handlers attached, what it\n    /// is built with written.\n    fn rep{n}_new(&mut self, cx: &mut Cx{kp}, i: i32) {{\n                let wake = Wake::new(Some({pw}));\n        let mut holder = rdil_ui::generated::Holder::new(&wake);");
            for e in &mine {
                let v = self.var(e);
                let to = if e.instance_of.is_some() { format!("({v}, {v}_root, {v}_owner)") } else { v };
                let _ = writeln!(o, "        let {to} = {};", self.copy_create(e));
            }
            let models = self.copy_models(info, b);
            for m in &models {
                let _ = writeln!(o, "        let {} = cx.add_model(VecModel::<{}>::new());", self.var(m), self.lm_row(m));
            }
            let _ = writeln!(o, "        let owner = cx.tree.new_owner();");
            for e in &mine {
                for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Clicked) {
                    let _ = writeln!(o, "        let tap{0} = cx.tree.attach_handler({1}, Handler::clicked(Fire {{ owner, index: {0} }}));", h.index, self.var(e));
                }
            }
            o.push_str(&self.copy_signal_wiring(&mine));
            let _ = writeln!(o, "        let mut dirty = DirtyBits::new(wake.clone());\n        dirty.set_all(); // a new copy has computed nothing yet\n        {vp}.push({name}Rep{n} {{\n            i,\n            dil_kids: holder.kids,{cell}", cell = self.table_copy_inits(b));
            for e in &mine {
                o.push_str(&self.copy_member_inits(e));
                o.push_str(&self.copy_anim_inits(info, e));
            }
            for m in &models {
                let _ = writeln!(o, "            {},", self.var(m));
            }
            o.push_str(&self.copy_global_fields(info, b, true));
            self.copy_geo_inits(o, info, bid);
            let _ = writeln!(o, "            owner,");
            for e in &mine {
                for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Clicked) {
                    let _ = writeln!(o, "            tap{},", h.index);
                }
            }
            for e in &mine {
                for p in &e.block_props {
                    let _ = writeln!(o, "            {}: Default::default(),", self.prop_field(&p.name));
                }
            }
            for x in &inner {
                let _ = write!(o, "{}", self.block_inits(x, "wake.clone()"));
            }
            let _ = writeln!(o, "            layout_dirty: LayoutFlag::new(wake.clone(), true),\n            wake,\n            dirty,\n        }});\n        let k{n} = {vp}.len() - 1;");
            // the rows each of the copy's ListModels starts with
            for m in &models {
                o.push_str(&self.lm_rows(m, &format!("{}{}", self.copy_path(b), self.var(m))));
            }
            // each block written in it follows its list from the start
            for x in &inner {
                if x.repeat_active.is_some() {
                    // (switched: it follows when it is on)
                } else if x.model_kind == b'v' {
                    let _ = writeln!(o, "        {{ let dil_sc = &mut {}; dil_sc.rep{1}_q.follow(1, Some(&dil_sc.rep{1}_log)); }}", self.block_scope(x).trim_end_matches('.'), x.repeat_index);
                } else if let Some((_, log)) = self.block_model(x) {
                    let _ = writeln!(o, "        {}rep{}_q.follow(1, Some(&{log}));", self.block_scope(x), x.repeat_index);
                }
            }
            for e in &mine {
                self.clear_content(o, e);
                for &ch in &e.children {
                    let child = self.el(ch);
                    if child.pseudo || child.is_handler || !child.attached_as.is_empty() || child.repeat {
                        continue;
                    }
                    if !Self::placed_by_parent(child) {
                        self.overlay_parent_line(o, e, child);
                        continue;
                    }
                    self.add_child(o, e, child);
                }
            }
            // A Shape's paths and their elements, a gradient and its stops: put where they
            // belong, in the order written, before any value is written (anchor_wiring
            // does it for an element outside a block; none of these has anchors).
            for e in mine.iter().filter(|e| !e.has_anchors) {
                self.shapes_wiring(o, e);
                self.transforms_wiring(o, e);
            }
            self.copy_bar_wiring(o, &mine);
            for e in &mine {
                // an Item that holds nothing is as big as nothing
                if e.children.is_empty() && matches!(e.kind.as_str(), "Item" | "MouseArea" | "MultiPointTouchArea" | "DropArea") && e.instance_of.is_none() {
                    let _ = writeln!(o, "        cx.tree.n({0}).w_mode = SizeMode::Content;\n        cx.tree.n({0}).h_mode = SizeMode::Content;", self.item(e));
                }
                if self.opt.app_file && e.kind == "Text" {
                    let _ = writeln!(o, "        cx.tree.txt({}).app_font = true;", self.item(e));
                }
                self.validator_install(o, e);
                for a in &e.props {
                    self.ctor_assignment(o, info, e, a);
                }
                self.text_input_wiring(o, info, e);
                if e.has_anchors {
                    self.anchor_wiring(o, e); // to its parent, a sibling in the copy, or outside it
                }
                self.copy_handler_target(o, e);
                self.copy_keys_wiring(o, e);
                self.keynav_wiring(o, e);
                self.copy_anim_seeds(o, info, e);
                self.object_connect(o, e);
                self.request_connect(o, e);
                if self.opt.hooks && !Self::is_handler_elem(e) && e.attached_as != "validator" {
                    let _ = writeln!(o, "        cx.tree.tag_kind({}, {});", self.item(e), rust_str(if e.spelled.is_empty() { &e.kind } else { &e.spelled }));
                }
            }
            for e in &mine {
                for p in &e.block_props {
                    // one a binding gives is first written by the recompute
                    let derived = p.slot >= 0 && info.slots[p.slot as usize].derived;
                    if let Some(init) = p.init.as_deref().filter(|_| !derived) {
                        let _ = writeln!(o, "        {}{} = {};", self.copy_path(b), self.prop_field(&p.name), self.as_type(init, &p.ty, Ek::default()));
                    }
                }
            }
            {
                let cached = paint_static::mark_paint_caches(self.f, info);
                for (e, id) in all.iter().zip(&info.elements) {
                    if cached.contains(id) && e.owning_repeat.map(|x| self.el(x).repeat_index) == Some(n) {
                        let _ = writeln!(o, "        cx.tree.set_static_paint({});", self.item(e));
                    }
                }
            }
            let _ = writeln!(o, "        let _ = k{n};\n    }}");

            for e in &mine {
                for p in e.block_props.iter().filter(|p| p.slot >= 0 && !info.slots[p.slot as usize].derived) {
                    let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
                    let _ = writeln!(o, "\n    #[allow(dead_code)]\n    fn rep{n}_set_{}(&mut self{kp}, k{n}: usize, v: {ty}) {{\n        if {row}.{f} == v {{\n            return;\n        }}\n        {row}.{f} = v;\n        {row}.dirty.or_sparse({g}::MASKS[{g}::{}]);\n    }}", f.trim_start_matches("r#"), self.slot_id(&info.slots[p.slot as usize], info));
                }
            }
            // the copy's place among them
            let _ = writeln!(o, "\n    fn rep{n}_renumber(&mut self{kp}, k{n}: usize, i: i32) {{\n        if {row}.i == i {{\n            return;\n        }}\n        {row}.i = i;\n        {row}.dirty.or_sparse({g}::MASKS[{g}::S_rep{n}_index_]);\n    }}");
            // A repeated slot of this component's own held in this block: the writer hands
            // in one element per copy (DIL's dil_slot_<name>_ and dil_fill_<name>_).
            let held = self.held_slots(info, bid);
            if !held.is_empty() && (b.owning_repeat.is_some() || b.in_view || b.view_section) {
                self.todo("a repeated slot in a nested block or a view");
            }
            for (cxx, h) in held.iter().filter(|_| b.owning_repeat.is_none() && !b.in_view && !b.view_section) {
                let he = self.el(*h);
                let hit = self.item(he);
                let mut defaults = String::new();
                for &ch in &he.children {
                    let c = self.el(ch);
                    if !c.pseudo && !c.is_handler && c.attached_as.is_empty() && !c.repeat {
                        let _ = writeln!(defaults, "        cx.tree.add(dil_h, {}); // the default", self.item(c));
                    }
                }
                let _ = writeln!(o, "\n    /// Copy k{n}'s '{cxx}' holder given the element handed in, or its default back.\n    #[allow(dead_code)]\n    fn rep{n}_fill_{cxx}(&mut self, cx: &mut Cx, k{n}: usize, it: Option<ItemId>) {{\n        let dil_h = {hit};\n        cx.tree.clear_children(dil_h);\n        cx.tree.relayout(dil_h);\n        if let Some(it) = it {{\n            cx.tree.add(dil_h, it);\n            return;\n        }}\n{defaults}    }}");
                let _ = writeln!(o, "\n    /// The writer's element for copy `i` (None: it is going): the copy that exists takes it\n    /// now, one made later when it is made.\n    pub fn dil_slot_{cxx}(&mut self, cx: &mut Cx, i: i32, it: Option<ItemId>) {{\n        if i < 0 {{\n            return;\n        }}\n        let i = i as usize;\n        if i >= self.dil_slot_{cxx}_items.len() {{\n            self.dil_slot_{cxx}_items.resize(i + 1, None);\n        }}\n        self.dil_slot_{cxx}_items[i] = it;\n        if i < {vp}.len() {{\n            self.rep{n}_fill_{cxx}(cx, i, it);\n        }}\n        self.st.layout_dirty.set(true);\n    }}");
            }

            // as many copies as the count says, numbered from `from` (a view's block: the
            // view makes them, and is only told)
            if b.in_view {
                if !Self::block_follows(b) {
                    let mut code = String::new();
                    self.view_resize(&mut code, b);
                    o.push_str(&self.nest_view(b, code));
                }
                let mut code = String::new();
                self.view_calls(&mut code, b, &g, info);
                o.push_str(&self.nest_view(b, code));
            }
            if b.view_section {
                // its copies are the view's to make and drop
                let _ = writeln!(o, "\n    fn rep{n}_resize(&mut self, _: &mut Cx{kp}, _: i32, _: i32) {{}}", kp = self.outer_params(b));
            }
            let holder = b.parent.map(|p| self.el(p));
            let (made, told) = self.loader_status(b);
            let rebuild = holder.filter(|_| !Self::is_detached(b)).map_or(String::new(), |h| format!("            self.rebuild_{}(cx{ka});\n{told}", self.var(h)));
            if !b.creatable.is_empty() {
                let _ = writeln!(o, "\n    fn rep{n}_resize(&mut self, _: &mut Cx{kp}, _: i32, _: i32) {{}}");
            }
            if !b.in_view && !b.view_section && b.creatable.is_empty() {
                let (fed_new, fed_gone) = self.feed_code(b, &vp);
                let mut held_new = String::new();
                for (cxx, _) in self.held_slots(info, bid).iter().filter(|_| b.owning_repeat.is_none()) {
                    let _ = writeln!(held_new, "            if let Some(Some(dil_it)) = usize::try_from(at.wrapping_sub(from)).ok().and_then(|i| self.dil_slot_{cxx}_items.get(i)).copied() {{\n                self.rep{n}_fill_{cxx}(cx, {vp}.len() - 1, Some(dil_it));\n            }}");
                }
                let _ = writeln!(o, "\n    /// As many copies of block {n} as `n`, numbered from `from`: the ones past the end go, new\n    /// ones are made, and what holds them lists its children again.\n    fn rep{n}_resize(&mut self, cx: &mut Cx{kp}, n: i32, from: i32) {{\n        let n = n.max(0) as usize;\n        let resized = {vp}.len() != n;\n{made}        if {vp}.len() < n {{\n            self.grew = true;\n        }}\n        while {vp}.len() > n {{\n{gone}{fed_gone}            if let Some(r) = {vp}.pop() {{", gone = self.block_event_queue(b, &vp).0);
                let _ = writeln!(o, "                Self::rep{n}_drop(cx, r);");
                let _ = writeln!(o, "            }}\n        }}\n        while {vp}.len() < n {{\n            let at = from.wrapping_add({vp}.len() as i32);\n            self.rep{n}_new(cx{ka}, at);\n{held_new}{fed_new}{came}        }}\n        for k in 0..n {{\n            self.rep{n}_renumber({kf}k, from.wrapping_add(k as i32));\n        }}\n        if resized {{\n{rebuild}        }}\n    }}", came = self.block_event_queue(b, &vp).1);
            }

            // one copy's recompute
            let body = levels(Some(bid)).replace("self.dirty.test(", &format!("{row}.dirty.test(")).replace("self.broken.test(", &format!("{row}.broken.test(")).replace("self.dil_cgeo", &format!("{row}.dil_geo"));
            // The copies inside share the slot table too; each if chain in the copy picks
            // again; what the models of the blocks in it said is applied first.
            let (mut pre, mut post) = (String::new(), String::new());
            for x in &inner {
                let (m, xv) = (x.repeat_index, self.vec_path(x));
                if x.if_chain && x.branch == 0 {
                    let _ = writeln!(pre, "        {row}.rep{m}_pickn = 0;\n        {row}.rep{m}_picked = -1;");
                }
                if Self::block_follows(x) {
                    let _ = writeln!(pre, "        if level == 0 {{\n            {}\n            if {row}.rep{m}_q.pending() {{\n                self.rep{m}_apply(cx{ka}, k{n}{given});\n            }}\n        }}", self.block_pull(x), given = if self.view_needs_ctx(x) { ", c" } else { "" });
                }
                let _ = writeln!(pre, "        if {row}.dirty.intersects(&{g}::COPY{m}) {{\n            let mut dil_s = *{row}.dirty.bits().words();\n            for (dil_w, dil_m) in dil_s.iter_mut().zip({g}::COPY{m}.iter()) {{\n                *dil_w &= dil_m;\n            }}\n            for r in &mut {xv} {{\n                r.dirty.or_mask(&dil_s);\n            }}\n        }}");
                let _ = writeln!(post, "        for k{m} in 0..{xv}.len() {{\n            if self.rep{m}_flush(cx, c{ka}, k{n}, k{m}, level, up) {{\n                need = true;\n            }}\n        }}");
            }
            // a component the copy holds is flushed with the copy (dilc: Rep::dil_flush_)
            let (held_flush, held_rest) = self.copy_held_flush(&mine, &row);
            post.insert_str(0, &held_flush);
            let (open, checks) = self.copy_measures(info, bid, &format!("{row}."), &g, &format!("self.rep{n}_flush(cx, c{ka}, k{n}, level, up)"));
            if !checks.is_empty() {
                post = format!("{open}{post}{checks}");
            }
            // a copy that holds blocks never rests: what is in it may have something to do
            let rest = if inner.is_empty() { format!("        if (0..={g}::PASSES).all(|l| !{row}.dirty.intersects(&{g}::LEVELS[l])){held_rest} {{\n            {row}.wake.rest();\n        }}\n") } else { String::new() };
            // a copy that goes takes what is written in it with it
            let mut drops = String::new();
            for x in &inner {
                drops.push_str(&self.inline_rows_gone(x));
                let _ = writeln!(drops, "        for dil_r in std::mem::take(&mut r.rep{0}) {{\n            Self::rep{0}_drop(cx, dil_r);\n        }}", x.repeat_index);
            }
            // an item written ToolTip.* on goes: its tip, if up, with it (as in dil_destroy)
            for e in mine.iter().filter(|e| e.props.iter().any(|a| a.name.starts_with("ToolTip."))) {
                let own = if e.instance_of.is_some() { format!("{}_root", self.var(e)) } else { self.var(e) };
                let _ = writeln!(drops, "        rdil_ui::tip::tip_gone(cx, r.{own});");
            }
            for e in mine.iter().rev() {
                drops.push_str(&self.copy_member_drop(e));
            }
            for m in &models {
                let _ = writeln!(drops, "        cx.remove_model(r.{});", self.var(m));
            }
            let _ = writeln!(o, "\n    #[allow(unused_mut)]\n    fn rep{n}_drop(cx: &mut Cx, mut r: {name}Rep{n}) {{\n{drops}        let _ = (cx, &mut r);\n    }}");
            let _ = writeln!(o, "\n    /// One level's recompute of one copy of block {n}; true when the layout must run.\n    #[allow(unused_variables, clippy::all)]\n    fn rep{n}_flush(&mut self, cx: &mut Cx, c: &Ctx{kp}, k{n}: usize, level: usize, up: &mut dyn {name}Up) -> bool {{\n{pre}        if level <= {g}::PASSES && {row}.dirty.intersects(&{g}::LEVELS[level]) {{\n            // The passes before this one first, those still dirty (see flush()).\n            for lv in 0..=level {{\n            let due = &{g}::LEVELS[lv];\n            if lv < level && !{row}.dirty.intersects(due) {{\n                continue;\n            }}\n            if {row}.dirty.intersects_both(due, &{g}::LAYOUT_MASK) {{\n                {row}.layout_dirty.set(true);\n            }}\n            match lv {{\n{body}            _ => {{}}\n            }}\n            {row}.dirty.clear_mask(due);\n            }}\n        }}\n        #[allow(unused_mut)]\n        let mut need = {row}.layout_dirty.get();\n        {row}.layout_dirty.set(false);\n{post}{rest}        need\n    }}");
        }
        // an element's own property, of an element in no block: the component keeps it
        for e in elems.iter() {
            for p in e.block_props.iter().filter(|p| p.slot >= 0 && !info.slots[p.slot as usize].derived) {
                let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
                let _ = writeln!(o, "\n    #[allow(dead_code)]\n    fn bp_set_{}(&mut self, v: {ty}) {{\n        if self.{f} == v {{\n            return;\n        }}\n        self.{f} = v;\n        self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n    }}", f.trim_start_matches("r#"), self.slot_id(&info.slots[p.slot as usize], info));
            }
        }
        // An if / else chain: whether `branch` is the one that holds. Each condition is tested
        // once a recompute, in order, and none past the one asked about: branch i reads
        // branch i-1's count, so the inputs of every condition up to its own are final.
        for f in blocks.iter().filter(|b| b.if_chain && b.branch == 0) {
            let n = f.repeat_index;
            let (sp, kp) = (self.block_scope(f), self.outer_params(f));
            let chain: Vec<&Element> = crate::sema::tail::chain_of(self.f, info.repeats[n as usize]).into_iter().map(|b| self.el(b)).collect();
            let conds = chain.iter().filter(|b| b.repeat_cond.is_some()).count();
            let _ = writeln!(o, "\n    #[allow(unused_variables)]\n    fn rep{n}_pick(&mut self, cx: &mut Cx, c: &Ctx{kp}, branch: i32) -> bool {{\n        while {sp}rep{n}_picked < 0 && {sp}rep{n}_pickn <= branch && {sp}rep{n}_pickn < {conds} {{\n            match {sp}rep{n}_pickn {{");
            for b in &chain {
                if let Some(cond) = b.repeat_cond.as_deref() {
                    let _ = writeln!(o, "                {0} => {{\n                    if {1} {{\n                        {sp}rep{n}_picked = {0};\n                    }}\n                }}", b.branch, self.cond(cond));
                }
            }
            let _ = writeln!(o, "                _ => {{}}\n            }}\n            {sp}rep{n}_pickn += 1;\n        }}\n        {sp}rep{n}_picked == branch || ({sp}rep{n}_picked < 0 && branch == {conds} && {sp}rep{n}_pickn == {conds})\n    }}");
        }
        // what holds a block lists its children again when the copies change: in the order
        // written, each block's copies where the block is
        let mut holders: Vec<ElemId> = Vec::new();
        for b in &blocks {
            if let Some(p) = b.parent.filter(|p| !b.in_view && !b.view_section && !Self::is_detached(b) && b.creatable.is_empty() && !holders.contains(p)) {
                holders.push(p);
            }
        }
        for h in holders.iter().map(|&p| self.el(p)) {
            // (the holder is in the same scope as the blocks it holds)
            let hkp: String = h.owning_repeat.map_or(String::new(), |o| format!("{}, k{}: usize", self.outer_params(self.el(o)), self.el(o).repeat_index));
            let _ = writeln!(o, "\n    fn rebuild_{}(&mut self, cx: &mut Cx{hkp}) {{", self.var(h));
            // a Shape lists its paths, not its children: its own ShapePaths and each copy's,
            // in order (DIL: a `for` of ShapePaths inside a Shape)
            if h.kind == "Shape" && h.instance_of.is_none() {
                let it = self.item(h);
                let _ = writeln!(o, "        cx.tree.clear_shape_paths({it});");
                for &ch in &h.children {
                    let child = self.el(ch);
                    if child.repeat {
                        let n = child.repeat_index;
                        for &inner in child.children.iter().filter(|&&i| self.el(i).kind == "ShapePath") {
                            let _ = writeln!(o, "        for k{n} in 0..{}.len() {{\n            cx.tree.add_shape_path({it}, {});\n        }}", self.vec_path(child), self.item(self.el(inner)));
                        }
                    } else if child.kind == "ShapePath" {
                        let _ = writeln!(o, "        cx.tree.add_shape_path({it}, {});", self.item(child));
                    }
                }
                let _ = writeln!(o, "    }}");
                continue;
            }
            let it = self.rebuild_into(o, h);
            // (what is written for a slot of an instance -- a Page's `header:` -- is in the slot,
            // not in what is listed here)
            let elsewhere = |x: &Element| !Self::placed_by_parent(x) || (h.instance_of.is_some() && !x.slot_name.is_empty());
            for &ch in &h.children {
                let child = self.el(ch);
                if child.repeat && (!child.creatable.is_empty() || Self::is_detached(child)) {
                    continue;
                }
                if child.repeat {
                    let n = child.repeat_index;
                    for &inner in &child.children {
                        let ie = self.el(inner);
                        if ie.pseudo || ie.is_handler || !ie.attached_as.is_empty() || elsewhere(ie) {
                            continue;
                        }
                        let _ = writeln!(o, "        for k{n} in 0..{}.len() {{\n            cx.tree.add({it}, {});\n        }}", self.vec_path(child), self.item(ie));
                    }
                    continue;
                }
                if child.pseudo || child.is_handler || !child.attached_as.is_empty() || elsewhere(child) {
                    continue;
                }
                let _ = writeln!(o, "        cx.tree.add({it}, {});", self.item(child));
            }
            let _ = writeln!(o, "    }}");
        }

        // ---- what the components held here are asked, each in turn ----
        let each = |line: &dyn Fn(&str) -> String| insts.iter().map(|e| line(&self.var(e))).collect::<String>();
        let sync_insts = self.ask_kids(&insts, "Sync(dil_hidden)", None);
        let flush_insts = self.ask_kids(&insts, "Flush(level)", Some("need = true;"));
        let flush_insts = flush_insts + &self.when_creating(info, "        if self.dil_created.flush(cx, c, level) {\n            need = true;\n        }\n");
        let rest_insts = if insts.is_empty() { "" } else { " && rdil_ui::generated::at_rest(&self.st.kids)" };
        // nothing created into it (DIL's `dil_created_.empty()`): what it created is no child
        // in its kids, and one at rest above an awake created component never heard it again
        // (a drive card made while an app's tree scrolled kept the size 0 it was made at)
        let rest_insts = rest_insts.to_string() + &self.when_creating(info, " && self.dil_created.is_empty()");
        // Every copy shares this component's slot table, so what went dirty out here goes
        // dirty in each of them too -- in the copies of each block that works any of it out.
        let mut share_copies = String::new();
        let (mut flush_copies, mut rest_copies, mut pending_copies) = (String::new(), String::new(), String::new());
        for b in &tblocks {
            let n = b.repeat_index;
            let _ = writeln!(share_copies, "        if self.dirty.intersects(&{g}::COPY{n}) {{\n            let mut dil_s = *self.dirty.bits().words();\n            for (dil_w, dil_m) in dil_s.iter_mut().zip({g}::COPY{n}.iter()) {{\n                *dil_w &= dil_m;\n            }}\n            for r in &mut self.rep{n} {{\n                r.dirty.or_mask(&dil_s);\n            }}\n        }}");
            // (a view's copy that changed has its view place the rows again, in the tick:
            // no layout pass of the screen's)
            let wants = match b.parent.filter(|_| b.in_view || b.view_section) {
                Some(p) => self.view_copies_changed(self.el(p)),
                None => "need = true;".to_string(),
            };
            let _ = writeln!(flush_copies, "        for k{n} in 0..self.rep{n}.len() {{\n            if (self.rep{n}[k{n}].wake.is_set() || self.rep{n}[k{n}].layout_dirty.get()) && self.rep{n}_flush(cx, c, k{n}, level, up) {{\n                {wants}\n            }}\n        }}");
            let _ = write!(rest_copies, " && self.rep{n}.iter().all(|r| !r.wake.is_set())");
            if Self::block_follows(b) {
                let behind = self.block_behind(b);
                let _ = write!(rest_copies, " && !self.rep{n}_q.pending() && !{behind}");
                let _ = writeln!(pending_copies, "        if self.rep{n}_q.pending() || {behind} {{\n            return true;\n        }}");
            }
            let _ = writeln!(pending_copies, "        if self.rep{n}.iter().any(|r| r.layout_dirty.get() || (0..={g}::PASSES).any(|l| r.dirty.intersects(&{g}::LEVELS[l]))) {{\n            return true;\n        }}");
        }
        // A block made copies in this flush: they measured as nothing when what reads a size
        // here ran, and have their sizes now that they have flushed, so those readers run
        // again before the layout.
        let grew = if blocks.is_empty() { String::new() } else { format!("        if self.grew {{\n            self.grew = false;\n            self.dirty.or_mask(&{g}::GEOM_READ_MASK);\n            if self.flush_level(cx, c, level, up) {{\n                need = true;\n            }}\n        }}\n") };
        if !blocks.is_empty() {
            rest_copies.push_str(" && !self.grew");
        }
        let (geo_checks, geo_conds) = (self.geo_watch_checks(info, &g), self.geo_watch_conds(info));
        // (through update_dyn: the lease once a component type, not at each check)
        let geo_insts = each(&|v| format!("        if rdil_ui::created::moved(self.{v}, cx) {{\n            return true;\n        }}\n"));
        let pending_insts = each(&|v| format!("        if rdil_ui::created::waiting(self.{v}, cx) {{\n            return true;\n        }}\n"));
        let pending_insts = pending_insts + &self.when_creating(info, "        if self.dil_created.pending(cx) {\n            return true;\n        }\n");
        // ...and the components the copies of blocks hold, asked the same
        let (mut geo_insts, mut pending_insts, mut sync_insts) = (geo_insts, pending_insts, sync_insts);
        let copied = self.copy_instances(info);
        for &e in &copied {
            let v = self.var(e);
            geo_insts.push_str(&self.each_copy(e, "self.", &|p| format!("        if rdil_ui::created::moved({p}{v}, cx) {{\n            return true;\n        }}\n")));
            pending_insts.push_str(&self.each_copy(e, "self.", &|p| format!("        if rdil_ui::created::waiting({p}{v}, cx) {{\n            return true;\n        }}\n")));
            sync_insts.push_str(&self.ask_copies(e, "Sync(dil_hidden)", None));
        }
        let hidden = format!("        let dil_hidden = self.st.hidden_in || !cx.tree.n({root}).visible;\n");
        let sync_all = if insts.is_empty() && copied.is_empty() { String::new() } else { format!("{hidden}{sync_insts}") };
        let sync_all = sync_all + &self.created_sync(info);
        let dil_later = self.later_run();
        let dil_watch_due = self.watch_due_test(info);
        // Hidden -- its own root, or what holds it -- it is not laid out, and its sync finds
        // only what the scale says moved: while that stands still there is nothing for it,
        // or for anything it holds, to find.
        // (dilc's: hidden, it syncs only when the globals' epoch or the scale moved)
        let quiet = if c.quiet_sync { format!("        if (hidden || !cx.tree.n({root}).visible) && self.st.sync_ep == cx.globals_epoch() && c.scale == self.st.last_scale {{\n            return;\n        }}\n        self.st.sync_ep = cx.globals_epoch();\n") } else { String::new() };

        // In flush_level, before the classes this one holds are flushed... and after: when
        // one of them was laid out anew, what a slot here measured across them may have
        // been their sizes of before this flush -- each is flushed after this class, at
        // every level. Measured again, and the readers marked and run when it is not what
        // they saw.
        let (mut meas_open, mut meas_checks) = (String::new(), String::new());
        if !watches.is_empty() {
            meas_open.push_str("        let own_need = need;\n        need = false;\n");
            meas_checks.push_str("        let kids = need;\n        need = need || own_need;\n        if kids {\n            let mut re = false;\n");
            for (e, w) in watches.iter().filter(|(e, _)| e.owning_repeat.is_none()) {
                let (it, v) = (self.item(e), self.var(e));
                let marks: String = w.readers.iter().map(|&r| format!("                self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n", self.slot_id(&info.slots[r as usize], info))).collect();
                let _ = write!(meas_checks, "            let dil_s = cx.tree.implicit_size({it}, c);\n            if self.meas_{v}.w >= 0.0 && dil_s != self.meas_{v} {{\n                self.meas_{v} = dil_s;\n{marks}                re = true;\n            }}\n");
                if e.instance_of.is_some() {
                    let _ = write!(meas_checks, "            let dil_o = Size {{ w: if self.own_{v}.w < 0.0 {{ -1.0 }} else {{ cx.tree.own_size({it}, c, false) }}, h: if self.own_{v}.h < 0.0 {{ -1.0 }} else {{ cx.tree.own_size({it}, c, true) }} }};\n            if dil_o != self.own_{v} {{\n                self.own_{v} = dil_o;\n{marks}                re = true;\n            }}\n");
                }
            }
            meas_checks.push_str("            if re && self.meas_depth < 8 {\n                self.meas_depth += 1;\n                if self.flush_level(cx, c, level, up) {\n                    need = true;\n                }\n                self.meas_depth -= 1;\n            }\n        }\n");
        }

        // ---- the recompute, the layout, the frame ----
        let _ = writeln!(
            o,
            r#"
    /// Anything to recompute here or below.
    pub fn awake(&self, cx: &Cx) -> bool {{
        self.st.wake.is_set() || self.st.layout_dirty.get() || self.st.seen_content != cx.tree.content_revision()
    }}

    /// One level's recompute; true when the layout must run.
    fn flush_level(&mut self, cx: &mut Cx, c: &Ctx, level: usize, up: &mut dyn {name}Up) -> bool {{
        if !self.awake(cx) {{
            return false;
        }}
{models_call}{share_copies}        if level <= {g}::PASSES {{
            self.flush(cx, c, level, &mut *up);
        }}
        let mut need = self.st.layout_dirty.get();
        self.st.layout_dirty.set(false); // reported to whoever owns the layout
        if cx.tree.content_revision() != self.st.seen_content {{
            self.st.seen_content = cx.tree.content_revision();
            self.dirty.or_mask(&{g}::GEOM_READ_MASK);
            need = true;
        }}
{meas_open}{flush_copies}{flush_insts}{meas_checks}{grew}{completed}        // (here and not in update(): a component held by another is driven through this)
        self.dil_settled = true; // what an animation reads has been computed
        let mut rest = !self.st.layout_dirty.get(){rest_copies}{rest_insts};
        for l in 0..={g}::PASSES {{
            if rest && self.dirty.intersects(&{g}::LEVELS[l]) {{
                rest = false;
            }}
        }}
        if rest {{
            self.st.wake.rest();
        }}
        need
    }}

    /// Written to since the last recompute.
    pub fn dil_pending(&self, cx: &Cx) -> bool {{
        if !self.awake(cx) {{
            return false; // at rest: nothing here or below
        }}
        if self.st.layout_dirty.get() {{
            return true;
        }}
        if (0..={g}::PASSES).any(|l| self.dirty.intersects(&{g}::LEVELS[l])) {{
            return true;
        }}
{pending_copies}{pending_insts}        false
    }}

    // ---- held by another component: it owns the layout, the painting and the taps, and
    // drives only the part that recomputes ----

    pub fn sync_if(&mut self, cx: &mut Cx, c: &Ctx, hidden: bool, up: &mut dyn {name}Up) {{
{quiet}        self.st.hidden_in = hidden;
        self.sync(cx, c, up);
    }}

    #[allow(unused_variables)]
    fn sync(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{
        self.st.held = true;
        if c.scale != self.st.last_scale {{
            self.st.last_scale = c.scale;
            self.dirty.or_sparse({g}::MASKS[{g}::S_scale_]);
        }}
        // Nested, the box this component was given is its root's frame, as the parent's last
        // layout left it. Only a new size is news: what a binding reads of a position is
        // relative to its parent, so moving the whole component changes none of them.
        let frame = cx.tree.frame({root});
        if frame.w != self.st.last_bounds.w || frame.h != self.st.last_bounds.h {{
            self.dirty.or_sparse({g}::MASKS[{g}::S_bounds_]);
        }}
        self.st.last_bounds = frame;
{geo_checks}{bind_sync}{sf_top}{sync_all}    }}

    /// The recompute, unless at rest.
    pub fn flush_if(&mut self, cx: &mut Cx, c: &Ctx, level: usize, up: &mut dyn {name}Up) -> bool {{
        if self.awake(cx) {{ self.flush_level(cx, c, level, up) }} else {{ false }}
    }}

    /// Geometry read, moved by a later layout.
    pub fn geo_moved(&mut self, cx: &mut Cx) -> bool {{
        // hidden, it is not laid out: nothing in it, or in what it holds, has moved
        if !cx.tree.n({root}).visible {{
            return false;
        }}
{geo_insts}{geo_conds}        let frame = cx.tree.frame({root});
        self.st.held && (frame.w != self.st.last_bounds.w || frame.h != self.st.last_bounds.h)
    }}

    fn update(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{
        let mut need = self.flush_level(cx, c, 0, up);
        if {g}::PASSES >= 1 && cx.tree.layout_requests() != self.st.seen_layout_req {{
            self.st.seen_layout_req = cx.tree.layout_requests();
            need = true;
        }}
        for pass in 1..={g}::PASSES {{
            if need {{
                if self.st.held {{
                    self.st.layout_dirty.set(true);
                }} else {{
                    self.layout(cx, c);
                }}
                need = false;
            }}
            if self.flush_level(cx, c, pass, up) {{
                need = true;
            }}
        }}
        if self.st.held && need {{
            self.st.layout_dirty.set(true); // the holder lays out what still wants it
        }}
    }}

    fn layout(&mut self, cx: &mut Cx, c: &Ctx) {{
        cx.tree.layout_begin(c, &mut self.st.layout_env);
        // (a view makes its rows while it is arranged: they call the screen, D35)
        Tree::layout_root(cx, {root}, c, c.bounds, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        if cx.tree.layout_check() {{
            cx.tree.layout_check_begin();
            // (a view makes its rows while it is arranged: they call the screen, D35)
        Tree::layout_root(cx, {root}, c, c.bounds, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
            cx.tree.layout_check_end();
        }}
        // what is open over the screen is placed by its layer, not by the tree
        rdil_ui::popup::overlay::layout(cx, c, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
    }}

    // ---- per frame ----

    /// Recomputes whatever went dirty -- with up to {passes} layout pass(es) -- ticks, and
    /// paints. A root's.
    pub fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {{
        if c.scale != self.st.last_scale {{
            self.st.last_scale = c.scale;
            self.dirty.or_sparse({g}::MASKS[{g}::S_scale_]);
        }}
        if c.bounds != self.st.last_bounds {{
            self.st.last_bounds = c.bounds;
            self.dirty.or_sparse({g}::MASKS[{g}::S_bounds_]);
        }}
{geo_checks}        // What the navigation containers look at once a frame (DIL's frame-task hooks,
        // which a host runs before the frame: a pager's or a TabBar's watch of its row).
        rdil_ui::nav::frame_tasks(cx, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Deferred);
        // Animations first: whatever they moved is recomputed below, in this frame.
        self.step_anims(cx, c, &mut NoUp);
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Anims);
        // Input is routed before the recompute, against last frame's rectangles, so
        // whatever a handler changes is visible in this frame rather than the next one.
{queued}        route_input(cx, c, {root}, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        if cx.tree.layout_requests() != self.st.seen_layout_req {{
            self.st.seen_layout_req = cx.tree.layout_requests();
            self.st.layout_dirty.set(true);
        }}
        if self.st.layout_env.seen && self.st.layout_env.font_gen != rdil_render::font::generation() {{
            self.st.layout_dirty.set(true);
        }}
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Input);
        // What a handler wrote is read in this recompute, with whatever else it wrote. Not
        // before the first recompute: a poll then would see a value its binding has not
        // given it yet, and pass that on.
        if self.st.frame_seen {{
            self.poll_scroll(cx, c, &mut NoUp);
        }}
        let dil_root_up: &mut dyn {name}Up = &mut NoUp;
        let up = dil_root_up;
{bind_sync}{sf_top}{sync_all}        let worked = self.dil_pending(cx); // this frame recomputes something
        self.update(cx, c, up);
        if worked {{
            for _ in 0..4 {{
                if !(self.poll_scroll(cx, c, &mut NoUp) || self.dil_pending(cx)) {{
                    break;
                }}
                self.update(cx, c, up);
            }}
        }}
        // A Flickable made or destroyed by that recompute: the controls watching for one
        // hear it now, in this frame, and what they wrote is recomputed (D62).
        if rdil_ui::flick::deliver_notes(cx, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }}) {{
            self.update(cx, c, up);
        }}
{view_events}{block_events}        rdil_ui::phase::mark(rdil_ui::phase::Phase::Sync);
        self.run_changed(cx, c, &mut NoUp);// whatever watched a property that changed
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Changed);
        tick(cx, {root}, c, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
{detached_ticks}        tick_unreached(cx, c, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        let mut again = self.poll_scroll(cx, c, &mut NoUp);
        if self.dil_pending(cx) {{
            again = true; // and what a tick wrote, this frame
        }}
        if again {{
            self.update(cx, c, up);
        }}
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Tick);
        for _ in 0..4 {{
            if !self.geo_moved(cx) {{
                break;
            }}
{sync_all}            self.update(cx, c, up);
            // What the instances worked out just now from where things ended up is what
            // this component's bindings read of them, polled: looked at again, and
            // recomputed in this frame rather than the next.
            if self.poll_scroll(cx, c, &mut NoUp) {{
                self.update(cx, c, up);
            }}
        }}
        if self.geo_moved(cx) {{
            cx.tree.want_next_frame();
        }}
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Geo);
{dil_later}        if self.dil_pending(cx){dil_watch_due} {{
            cx.tree.want_next_frame();
        }}
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Later);
        // (painting calls the screen too: a Canvas's onPaint, D36)
        Tree::render(cx, {root}, c, dl, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        // an editor's touch handles and its bar: over the screen (DIL has them as an overlay
        // of the editor's)
        cx.tree.paint_text_touch({root}, dl);
        // ...and what is open over it, last
        rdil_ui::popup::overlay::paint(cx, c, dl, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        // an element grabbed to an image file this frame (DIL's run at dil::end(), D89)
        rdil_ui::grab::end_of_frame(cx, c, &mut |cx, f, args| {{
            self.dispatch(cx, c, f, args, &mut NoUp);
        }});
        rdil_ui::phase::mark(rdil_ui::phase::Phase::Render);
        self.st.frame_seen = true; // what a frame computes has been, once
    }}
}}"#,
            passes = info.passes,
            flush_insts = flush_insts,
            share_copies = share_copies,
            // A component held by another is driven through this rather than through
            // build(), so Component.onCompleted runs here too -- once, at the end of the
            // first pass, when what it reads has been computed. (A signal it emits from a
            // held component reaches nobody yet: there is no holder to hand it to here.)
            // (what a Settings keeps under a category is read before onCompleted)
            completed = self.persist_late(c) + &if completes.is_empty() {
                String::new()
            } else {
                format!("        if !self.completed && level == 0 {{\n            self.completed = true;\n{}            need = true; // whatever it wrote is recomputed this frame\n        }}\n", completes.iter().map(|i| format!("            self.h{i}(cx, c, up);\n")).collect::<String>())
            },
            flush_copies = flush_copies,
            grew = grew,
            rest_copies = rest_copies,
            pending_copies = pending_copies,
            meas_open = meas_open,
            meas_checks = meas_checks,
            rest_insts = rest_insts,
            pending_insts = pending_insts,
            geo_insts = geo_insts,
            sync_all = sync_all,
            sf_top = self.sf_after(info, "        "),
            bind_sync = if info.slots.iter().any(|sl| sl.is_global || sl.is_platform || sl.is_keyed) || Self::reads_language(info) ||tblocks.iter().any(|b| Self::block_follows(b)) || c.props.iter().any(|p| p.ty.kind == TypeKind::Model && p.rev_slot >= 0 || !p.bind_native.is_empty()) { "        self.bind_sync(cx, c, up);\n" } else { "" },
            view_events = self.view_events(&blocks),
            block_events = "",
            detached_ticks = self.detached_ticks(&blocks),
            queued = self.global_queued(),
            models_call = if tblocks.iter().any(|b| Self::block_follows(b) && self.view_needs_ctx(b)) { "        if level == 0 {\n            self.models(cx, c);\n        }\n" } else if tblocks.iter().any(|b| Self::block_follows(b)) { "        if level == 0 {\n            self.models(cx);\n        }\n" } else { "" },
            quiet = quiet
        );

        let _ = writeln!(o, "\nimpl rdil_ui::Component for {name} {{\n    fn new_root(cx: &mut Cx) -> {name} {{\n        {name}::new(cx, None)\n    }}\n\n    fn root(&self) -> ItemId {{\n        {name}::root(self)\n    }}\n\n    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {{\n        {name}::build(self, cx, c, dl);\n    }}\n\n    fn fast_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) -> bool {{\n        {name}::fast_frame(self, cx, c, dl)\n    }}\n\n    fn destroy(&mut self, cx: &mut Cx) {{\n        {name}::dil_destroy(self, cx);\n    }}\n\n    fn window_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList, root: ItemId) {{\n        rdil_ui::window::host_frame(cx, c, dl, root, &mut |cx, f, args| {{\n            self.dispatch(cx, c, f, args, &mut NoUp);\n        }});\n    }}\n\n    fn dispatch_with(&mut self, cx: &mut Cx, c: &Ctx, f: &mut dyn FnMut(&mut Cx, rdil_ui::input::Dispatch<'_>)) {{\n        f(cx, &mut |cx, fire, args| {{\n            self.dispatch(cx, c, fire, args, &mut NoUp);\n        }});\n    }}{}\n}}", if self.reflects(c) { "\n\n    fn reflect(&self) -> Option<&dyn Reflect> {\n        Some(self)\n    }\n\n    fn reflect_mut(&mut self) -> Option<&mut dyn Reflect> {\n        Some(self)\n    }" } else { "" });
        if self.reflects(c) {
            let _ = writeln!(o, "\nimpl Reflect for {name} {{\n    fn type_info(&self) -> &'static TypeInfo {{\n        &{g}::TYPE_INFO\n    }}\n\n    fn prop(&self, name: &str) -> Option<Value> {{\n        match name {{");
            for p in &rprops {
                let _ = writeln!(o, "            {} => Some(rdil_ui::reflect::Reflected::to_value(&self.{})),", rust_str(&p.name), self.prop_field(&p.name));
            }
            let _ = writeln!(o, "            _ => None,\n        }}\n    }}\n\n    #[allow(unused_variables)]\n    fn set_prop(&mut self, cx: &mut Cx, c: &Ctx, name: &str, v: &Value) -> bool {{\n        match name {{");
            for p in &rprops {
                let derived = !p.is_alias && p.slot >= 0 && info.slots[p.slot as usize].derived;
                if derived || p.readonly {
                    continue;
                }
                let _ = writeln!(o, "            {} => match <{} as rdil_ui::reflect::Reflected>::from_value(v) {{\n                Some(x) => {{\n                    self.set_{}(cx, c, x);\n                    true\n                }}\n                None => false,\n            }},", rust_str(&p.name), self.rust_type(&p.ty), self.prop_field(&p.name).trim_start_matches("r#"));
            }
            let _ = writeln!(o, "            _ => false,\n        }}\n    }}\n\n    fn element_at(&self, index: usize) -> Option<ItemId> {{\n        match index {{");
            for e in &elems {
                if e.pseudo || e.is_handler || !e.attached_as.is_empty() || e.owning_repeat.is_some() {
                    continue; // not an item, or inside a repeated block
                }
                let _ = writeln!(o, "            {} => Some({}),", e.index, self.item(e));
            }
            let _ = writeln!(o, "            _ => None,\n        }}\n    }}\n\n    fn instance_at(&self, index: usize) -> Option<CompRef> {{\n        match index {{");
            for e in &insts {
                // (a held component compiled without reflection -- one only DYNAMIC
                // reflects -- is reached by none)
                if e.owning_repeat.is_none() && !e.pseudo && e.instance_of.is_some_and(|k| self.reflects(&self.f.components[k.idx()])) {
                    let _ = writeln!(o, "            {} => Some(CompRef::of(self.{})),", e.index, self.var(e));
                }
            }
            let _ = writeln!(o, "            _ => None,\n        }}\n    }}\n\n    fn attach(&mut self, sink: SignalSink) -> u32 {{\n        self.hooks.attach(sink)\n    }}\n\n    fn detach(&mut self, listener: u32) {{\n        self.hooks.detach(listener);\n    }}\n\n    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {{\n        self\n    }}\n}}");
        }

        self.instance_impl(o, name, &handlers);

        if testcase {
            self.testcase_registration(o, c);
        }

        // ---- what holds a component hears its signals (D27) ----
        let _ = writeln!(o, "\n/// What holds a {name} hears: its signals, each with the {name} that emitted it.\n#[allow(unused_variables)]\npub trait {name}Up {{");
        for cb in &c.callbacks {
            let mut params = String::new();
            for (i, p) in cb.params.iter().enumerate() {
                let _ = write!(params, ", a{i}: {}", self.rust_type(&p.ty));
            }
            let _ = writeln!(o, "    fn {}(&mut self, cx: &mut Cx, c: &Ctx, from: &mut {name}{params}) {{}}", snake(&cb.name).trim_start_matches("r#"));
            // (asked by a native body: `self.hears_<signal>()`, native.rs)
            let _ = writeln!(o, "    /// Whether a handler was written for it on the instance with this owner number.\n    fn hears_{}(&self, owner: u32) -> bool {{\n        false\n    }}", snake(&cb.name).trim_start_matches("r#"));
        }
        self.global_up_method(o, name);
        self.override_up_methods(o, c);
        self.find_up_method(o);
        let _ = writeln!(o, "}}\n\n/// A root's: nothing holds it.\nimpl {name}Up for NoUp {{}}");
        if !insts.is_empty() || !self.copy_instances(info).is_empty() || self.is_creator(info) {
            let _ = writeln!(o, "\n/// A {name} as the holder of the components it holds: itself, and what holds it.\npub struct {name}With<'a, 'b> {{\n    this: &'a mut {name},\n    up: &'a mut (dyn {name}Up + 'b),\n}}");
            let mut types: Vec<CompId> = Vec::new();
            if self.is_creator(info) {
                types.extend(self.infos.iter().filter_map(|i| i.comp));
            }
            for e in insts.iter().copied().chain(self.copy_instances(info)) {
                if let Some(ci) = e.instance_of
                    && !types.contains(&ci)
                {
                    types.push(ci);
                }
            }
            for ci in types {
                let held = &self.f.components[ci.idx()];
                let _ = writeln!(o, "\nimpl {}Up for {name}With<'_, '_> {{", held.name);
                self.global_up_forward(o, name, &held.name);
                self.override_up_forward(o, ci, &handlers);
                self.find_up_forward(o, &held.name);
                for cb in &held.callbacks {
                    // every handler of this signal written on an instance of that type
                    let hs: Vec<(&Element, &crate::ast::Handler)> = handlers.iter().copied().filter(|(e, h)| e.instance_of == Some(ci) && h.kind == HandlerKind::Signal && !h.own_signal && h.signal_global.is_none() && h.signal_of.is_some_and(|r| crate::sema::members::callback_decl(self.f, r).name == cb.name)).collect();
                    if hs.is_empty() {
                        continue;
                    }
                    let (mut params, mut args) = (String::new(), String::new());
                    for (i, p) in cb.params.iter().enumerate() {
                        let _ = write!(params, ", a{i}: {}", self.rust_type(&p.ty));
                        let _ = write!(args, ", a{i}.clone()");
                    }
                    // which instances hear it: the ones a handler was written on
                    let _ = writeln!(o, "    fn hears_{}(&self, owner: u32) -> bool {{", snake(&cb.name).trim_start_matches("r#"));
                    for (e, _) in &hs {
                        let v = self.var(e);
                        if e.owning_repeat.is_some() {
                            o.push_str(&self.each_copy(e, "self.this.", &|p| format!("        if owner == {p}{v}_owner {{\n            return true;\n        }}\n")));
                        } else {
                            let _ = writeln!(o, "        if owner == self.this.{v}_owner {{\n            return true;\n        }}");
                        }
                    }
                    let _ = writeln!(o, "        false\n    }}");
                    let _ = writeln!(o, "    fn {}(&mut self, cx: &mut Cx, c: &Ctx, from: &mut {}{params}) {{", snake(&cb.name).trim_start_matches("r#"), held.name);
                    // by the instance: its own handler and every Connections on it, then the
                    // copies' Connections (the instance's own scope hears it first, as DIL's fan)
                    let mut done: Vec<*const Element> = Vec::new();
                    for &(e, _) in &hs {
                        if done.contains(&std::ptr::from_ref(e)) {
                            continue;
                        }
                        done.push(std::ptr::from_ref(e));
                        let v = self.var(e);
                        // (the sender is lent to the store while its handlers run, D65)
                        let mut mine: Vec<&crate::ast::Handler> = hs.iter().filter(|x| std::ptr::eq(x.0, e)).map(|x| x.1).collect();
                        let deeper = |h: &crate::ast::Handler| self.heard_in(info, e, h).filter(|b| e.owning_repeat.is_none_or(|x| !std::ptr::eq(self.el(x), *b)));
                        mine.sort_by_key(|h| deeper(h).is_some());
                        let runs = |here: &str| -> String {
                            mine.iter()
                                .map(|h| match deeper(h) {
                                    None => format!("            dil_h.lend(cx, from, |cx| self.this.h{}(cx, c, &mut *self.up{here}{args}));\n", h.index),
                                    Some(b) => self.each_hearing(b, e.owning_repeat, "self.this.", &|places| format!("            dil_h.lend(cx, from, |cx| self.this.h{}(cx, c, &mut *self.up{places}{args}));\n", h.index)),
                                })
                                .collect()
                        };
                        if let Some(b) = e.owning_repeat.map(|b| self.el(b)) {
                            // a copy's: the one holding who emitted
                            let places = format!("{}, k{}", self.outer_args(b), b.repeat_index);
                            o.push_str(&self.each_copy(e, "self.this.", &|p| format!("        if from.owner() == {p}{v}_owner {{\n            let dil_h = {p}{v};\n{}            return;\n        }}\n", runs(&places))));
                            continue;
                        }
                        let _ = writeln!(o, "        if from.owner() == self.this.{v}_owner {{\n            let dil_h = self.this.{v};\n{}            return;\n        }}", runs(""));
                    }
                    let _ = writeln!(o, "    }}");
                }
                let _ = writeln!(o, "}}");
            }
        }
    }

    /// The member a component keeps the version of a global's property it last saw in.
    fn platform_label(row: i32) -> String {
        let p = &crate::sema::tables::kPlatform[row.max(0) as usize];
        format!("{}.{}", p.ns.trim_start_matches('$'), p.name)
    }

    /// The Rust that reads one row of kPlatform, and the Rust that gives its version
    /// counter (the table's `read` and `version` are dilc's C++). `item` is the item
    /// reading it, for a fact of the screen its window is on.
    fn platform_rs(&self, row: i32, item: &str) -> (String, String) {
        let p = &crate::sema::tables::kPlatform[row.max(0) as usize];
        let field = snake_plain(p.name);
        let field = field.trim_start_matches("r#");
        let (screen_v, app_v, clip_v) = ("screen::version(cx)", "screen::app::version(cx)", "screen::clipboard::version(cx)");
        let once = "1u32";
        let (read, version) = match (p.ns, p.name) {
            ("Screen", "width" | "height" | "pixelDensity" | "devicePixelRatio" | "safeLeft" | "safeTop" | "safeRight" | "safeBottom" | "keyboardHeight") => (format!("(screen::metrics(cx).{field} as f64)"), screen_v),
            ("Screen", "orientation") => ("screen::orientation_name(cx).to_string()".to_string(), screen_v),
            ("Screen", "fontScale") => ("(screen::font_scale(cx) as f64)".to_string(), screen_v),
            ("Screen", "darkMode") => ("screen::metrics(cx).dark".to_string(), screen_v),
            ("Screen", "reduceMotion") => ("screen::metrics(cx).reduce_motion".to_string(), screen_v),
            ("Screen", "accent") => ("Color::new(screen::metrics(cx).accent)".to_string(), screen_v),
            ("Screen", "edgeToEdge") => ("screen::platform::edge_to_edge(cx)".to_string(), screen_v),
            ("Screen", "hideNavigationBar") => ("screen::platform::hide_navigation(cx)".to_string(), screen_v),
            ("Screen", "fullScreen") => ("screen::platform::full_screen(cx)".to_string(), screen_v),
            ("Screen", "topGapColor") => ("Color::new(screen::platform::top_gap_color(cx))".to_string(), screen_v),
            ("Screen", "visibleHeight") => ("(screen::visible_height(cx) as f64)".to_string(), screen_v),
            ("Screen", "dynamicColors") => ("(screen::dynamic_colors(cx).serial as i32)".to_string(), screen_v),
            ("Screen", "name" | "manufacturer" | "model" | "serialNumber") => (format!("screen::screen_of(cx, {item}).{field}.clone()"), screen_v),
            // the screen the item's window is on, whole (a Window's dil_onScreen)
            ("Screen", "dil_screen") => (format!("screen::screen_of(cx, {item}).into_owned()"), screen_v),
            ("Screen", "virtualX") => (format!("(screen::screen_of(cx, {item}).x as f64)"), screen_v),
            ("Screen", "virtualY") => (format!("(screen::screen_of(cx, {item}).y as f64)"), screen_v),
            ("Screen", "desktopAvailableWidth" | "desktopAvailableHeight") => (format!("(screen::screen_of(cx, {item}).{field} as f64)"), screen_v),
            // every screen there is, as a list of screeninfo (Dil.application.screens)
            ("Application", "screens") => ("screen::screens(cx).into_owned()".to_string(), screen_v),
            ("Application", "state") =>("screen::app::state_name(cx).to_string()".to_string(), app_v),
            ("Application", "active") => ("screen::app::active(cx)".to_string(), app_v),
            ("Application", "keyboardNavigation") => ("screen::app::keyboard_navigation(cx)".to_string(), app_v),
            ("Clipboard", "text" | "image" | "html") => (format!("screen::clipboard::{field}(cx)"), clip_v),
            ("Clipboard", "hasImage") => ("screen::clipboard::has_image(cx)".to_string(), clip_v),
            ("Clipboard", "files" | "formats") => (format!("screen::clipboard::{field}(cx)"), clip_v),
            ("$platform", "os") => ("screen::platform::os_name(cx).to_string()".to_string(), once),
            ("$platform", "isDesktop") => ("screen::platform::is_desktop(cx)".to_string(), once),
            ("$platform", "isMobile") => ("screen::platform::is_mobile(cx)".to_string(), once),
            ("$platform", "dragThreshold") => ("(rdil_ui::input::DRAG_THRESHOLD_DP as f64)".to_string(), once),
            ("$platform", "name" | "version" | "productType" | "arch" | "hostName" | "machineId") => (format!("screen::platform::system_info(cx).{field}.clone()"), once),
            ("$platform", "deviceModel") => ("screen::platform::system_info(cx).model.clone()".to_string(), once),
            ("$platform", "deviceManufacturer") => ("screen::platform::system_info(cx).manufacturer.clone()".to_string(), once),
            ("$platform", "apiLevel") => ("screen::platform::system_info(cx).api_level".to_string(), once),
            ("$permissions", _) => ("0".to_string(), "screen::platform::permissions_version(cx)"),
            ("Notification", "permitted") => ("screen::notify::permitted(cx)".to_string(), "screen::platform::permissions_version(cx)"),
            ("Notification", "lastTap") => ("screen::notify::last_tap_payload(cx).to_string()".to_string(), "screen::notify::tap_count(cx)"),
            ("Notification", "tapCount") => ("(screen::notify::tap_count(cx) as i32)".to_string(), "screen::notify::tap_count(cx)"),
            _ => (self.todo(&format!("the platform fact {}.{}", p.ns, p.name)), once),
        };
        (read, version.to_string())
    }

    /// A slot's mask in the form `or_sparse` reads.
    fn sparse_mask(m: &[u64]) -> Vec<u16> {
        // dilc's sparse forms: [count, part, bits, ...], or runs of equal parts, or the parts
        // themselves, whichever is shortest -- in quarters of its words (rdil-core's bits.rs)
        let m: Vec<u16> = m.iter().flat_map(|w| (0..4).map(move |q| (w >> (q * 16)) as u16)).collect();
        let mut sparse: Vec<u16> = vec![0];
        for (i, &bits) in m.iter().enumerate() {
            if bits != 0 {
                sparse.push(i as u16);
                sparse.push(bits);
                sparse[0] += 1;
            }
        }
        let mut runs: Vec<u16> = vec![u16::MAX - 1, 0];
        let mut i = 0;
        while i < m.len() {
            if m[i] == 0 {
                i += 1;
                continue;
            }
            let mut end = i + 1;
            while end < m.len() && m[end] == m[i] {
                end += 1;
            }
            runs.extend_from_slice(&[i as u16, (end - i) as u16, m[i]]);
            runs[1] += 1;
            i = end;
        }
        if runs.len() < sparse.len() && runs.len() < m.len() + 1 {
            return runs;
        }
        if sparse.len() > m.len() + 1 {
            sparse = vec![u16::MAX];
            sparse.extend_from_slice(&m);
        }
        sparse
    }

    /// The globals' properties and the platform's facts this component reads, each with what says
    /// its version (a `fn(&Cx, usize) -> u32`) and the number it is asked with: globals first, as
    /// they are looked at.
    fn version_reads<'i>(&self, info: &'i Info) -> Vec<(String, usize, &'i Slot)> {
        let mut out = Vec::new();
        for sl in info.slots.iter().filter(|sl| sl.is_global) {
            let Some(gl) = sl.global.map(|g| &self.f.globals[g.idx()]) else { continue };
            let i = sl.global_prop.max(0) as usize;
            if gl.props[i].derived {
                // (worked out first: by its own function, so that one nothing reads stays out)
                out.push((format!("|cx, _| {}::{}_version(cx)", gl.name, snake(&gl.props[i].name).trim_start_matches("r#")), 0, sl));
            } else {
                out.push((format!("{}::dil_version", gl.name), i, sl));
            }
        }
        out.extend(info.slots.iter().filter(|sl| sl.is_platform).map(|sl| (format!("|cx, _| {}", self.platform_rs(sl.platform_prop, "None").1), 0, sl)));
        out
    }

    /// ...as the table sync and the constructor walk (rdil-ui's `Reads`): a row is what to ask,
    /// with which number, and where its slot's mask starts among the words.
    fn version_table(&self, o: &mut String, info: &Info) {
        let (mut says, mut rows, mut marks) = (Vec::<String>::new(), String::new(), Vec::<u16>::new());
        for (ask, with, sl) in self.version_reads(info) {
            let who = says.iter().position(|s| *s == ask).unwrap_or_else(|| {
                says.push(ask);
                says.len() - 1
            });
            let mask = Self::sparse_mask(&info.masks[sl.index as usize]);
            // (one another row has too is there already)
            let at = marks.windows(mask.len()).position(|w| w == mask).unwrap_or_else(|| {
                marks.extend_from_slice(&mask);
                marks.len() - mask.len()
            });
            let _ = write!(rows, "[{who}, {with}, {at}], ");
        }
        let _ = writeln!(o, "\n    #[inline(always)]\n    fn dil_reads() -> rdil_ui::generated::Reads {{\n        static SAYS: [fn(&Cx, usize) -> u32; {}] = [{}];\n        static ROWS: [[u16; 3]; {}] = [{rows}];\n        static MARKS: [u16; {}] = {:?};\n        rdil_ui::generated::Reads {{ says: &SAYS, rows: &ROWS, marks: &MARKS }}\n    }}", says.len(), says.join(", "), self.version_reads(info).len(), marks.len(), marks);
    }

    fn global_seen(&self, s: &Slot) -> String {
        match s.global.map(|g| &self.f.globals[g.idx()]) {
            Some(g) => format!("seen_{}_{}", snake(&g.name).trim_start_matches("r#"), snake(&g.props[s.global_prop.max(0) as usize].name).trim_start_matches("r#")),
            None => String::new(),
        }
    }

    /// A global keeps these in a Cell, the rest in a RefCell.
    fn global_copy(ty: &Type) -> bool {
        matches!(ty.kind, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::Color | TypeKind::Enum)
    }

    /// `global Brand { ... }`: a struct the context holds, one per Cx (D31), where dilc
    /// writes a class of statics (its global_decls and global_defs). A property a binding
    /// gives is worked out when it is asked for, and only when something a global can say
    /// has moved since (`Cx::globals_epoch`).
    fn global_def(&self, o: &mut String, g: &crate::ast::GlobalDecl) {
        // (a .nav's global is an ordinary one: its native bodies are Rust over
        // rdil_ui::navigator, written by rdilc's nav front end)
        self.controller_types(o, g);
        let name = &g.name;
        let _ = writeln!(o, "\n/// global {name}, from {}: one for each Cx.\n#[derive(Debug)]\npub struct {name} {{", self.opt.source_name);
        for p in &g.props {
            // (the parser takes no `persist` in a global)
            if p.twoway.is_some() || !p.bind_native.is_empty() || p.is_alias {
                self.todo("an alias, two-way or native-bound property");
            }
            let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
            let _ = writeln!(o, "    {f}: {},", if Self::global_copy(&p.ty) { format!("std::cell::Cell<{ty}>") } else { format!("std::cell::RefCell<{ty}>") });
        }
        let _ = writeln!(o, "    /// each property's version, and when a computed one was worked out\n    dil_p: [GlobalProp; {}],", g.props.len());
        self.keyed_global_fields(o, g);
        if g.controller {
            let _ = writeln!(o, "    dil_controller: std::cell::RefCell<{}Registered>,", g.name);
        }
        let _ = writeln!(o, "}}\n\nimpl Global for {name} {{\n    #[allow(unused_variables)]\n    fn new(cx: &Cx) -> {name} {{\n        {name} {{");
        for p in &g.props {
            let f = self.prop_field(&p.name);
            let init = match p.init.as_deref().filter(|_| !p.derived) {
                Some(init) => self.as_type(init, &p.ty, Ek::default()),
                None => "Default::default()".to_string(),
            };
            let _ = writeln!(o, "            {f}: {}::new({init}),", if Self::global_copy(&p.ty) { "std::cell::Cell" } else { "std::cell::RefCell" });
        }
        let _ = writeln!(o, "            dil_p: [const {{ GlobalProp::new() }}; {}],", g.props.len());
        self.keyed_global_inits(o, g);
        if g.controller {
            let _ = writeln!(o, "            dil_controller: Default::default(),");
        }
        let _ = writeln!(o, "        }}\n    }}\n}}\n");
        if self.reflects_global(g) {
            // what rdilc::build's registry lists (the preview's globals)
            let _ = writeln!(o, "// dil-registry: global {name}");
        }
        let _ = writeln!(o, "#[allow(clippy::all, unused_parens)]\nimpl {name} {{");
        let _ = writeln!(o, "    /// The version of a plain property by its number (a computed one is worked out first, by its\n    /// own function).\n    #[allow(dead_code)]\n    pub fn dil_version(cx: &Cx, i: usize) -> u32 {{\n        cx.global::<{name}>().dil_p[i].version()\n    }}\n");
        self.keyed_global_methods(o, g);
        self.controller_methods(o, g);
        self.global_reflection(o, g);
        for (i, p) in g.props.iter().enumerate() {
            let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
            let n = f.trim_start_matches("r#");
            let copy = Self::global_copy(&p.ty);
            let (get, by) = if copy { ("get()", "") } else { ("borrow().clone()", "_ref") };
            if p.derived {
                // (what is the same for every property is GlobalProp's: rdil_ui::globals)
                let ins = g.inputs.get(i).cloned().unwrap_or_default();
                let _ = writeln!(o, "    fn refresh_{n}(cx: &Cx) -> &{name} {{\n        let g = cx.global::<{name}>();\n        if g.dil_p[{i}].fresh(cx) {{\n            return g;\n        }}");
                let mut seen = Vec::new();
                for (gi, pi) in &ins {
                    let og = &self.f.globals[gi.idx()];
                    seen.push(format!("{}::{}_version(cx)", og.name, snake(&og.props[*pi as usize].name).trim_start_matches("r#")));
                }
                // ...and the platform facts it reads, each against its own counter
                for row in g.platform_inputs.get(i).map_or(&[][..], |v| &v[..]) {
                    let _ = writeln!(o, "        // {}", Self::platform_label(*row));
                    seen.push(self.platform_rs(*row, "None").1);
                }
                let seen = seen.iter().enumerate().map(|(k, v)| if k == 0 { format!("({v})") } else { format!(".wrapping_add({v})") }).collect::<String>();
                let val = p.init.as_deref().map_or("Default::default()".to_string(), |init| self.as_type(init, &p.ty, Ek::default()));
                let _ = writeln!(o, "        if !g.dil_p[{i}].same({}) {{\n            let dil_n: {ty} = {val};\n            g.dil_p[{i}].put{by}(&g.{f}, dil_n);\n        }}\n        g\n    }}\n", if seen.is_empty() { "0" } else { &seen });
                let _ = writeln!(o, "    /// computed from other global properties: no setter\n    pub fn {f}(cx: &Cx) -> {ty} {{\n        Self::refresh_{n}(cx).{f}.{get}\n    }}\n\n    pub fn {n}_version(cx: &Cx) -> u32 {{\n        Self::refresh_{n}(cx).dil_p[{i}].version()\n    }}\n");
                continue;
            }
            // One the app's Rust holds and a .dil may assign (`read ... write`): the setter
            // gives the value to the app's, and keeps what the app then answers -- it may
            // have clamped it. What stores is then `dil_put_`, which refresh() calls too.
            let put = if p.native_set.is_empty() { format!("pub fn set_{n}") } else { format!("fn dil_put_{n}") };
            if !p.native_set.is_empty() {
                let _ = writeln!(o, "    pub fn set_{n}(cx: &mut Cx, v: {ty}) {{\n        {}(cx, v);\n        let dil_v: {ty} = {};\n        Self::dil_put_{n}(cx, dil_v);\n    }}\n", p.native_set, Self::native_read(p));
            }
            let _ = writeln!(o, "    pub fn {f}(cx: &Cx) -> {ty} {{\n        cx.global::<{name}>().{f}.{get}\n    }}\n\n    {put}(cx: &mut Cx, v: {ty}) {{\n        let g = cx.global::<{name}>();\n        if g.dil_p[{i}].set{by}(&g.{f}, v) {{\n            cx.global_moved(); // what reads it looks again\n        }}\n    }}\n\n    /// Bumped on every real change; a component compares it once a frame.\n    pub fn {n}_version(cx: &Cx) -> u32 {{\n        cx.global::<{name}>().dil_p[{i}].version()\n    }}\n");
        }
        // What the app's Rust holds (`read`): refresh() takes each again, and what changed
        // moves what reads it -- the setters' own test.
        if g.props.iter().any(|p| !p.native_get.is_empty()) {
            let _ = writeln!(o, "    /// Reads every `read` property from the app's Rust again.\n    pub fn refresh(cx: &mut Cx) {{");
            for p in g.props.iter().filter(|p| !p.native_get.is_empty()) {
                let f = self.prop_field(&p.name);
                let n = f.trim_start_matches("r#");
                let put = if p.native_set.is_empty() { format!("set_{n}") } else { format!("dil_put_{n}") };
                let _ = writeln!(o, "        let dil_v: {} = {};\n        Self::{put}(cx, dil_v);", self.rust_type(&p.ty), Self::native_read(p));
            }
            let _ = writeln!(o, "    }}");
        }
        let _ = writeln!(o, "}}");
    }

    /// What the app's Rust is read through (a getter's call, or the expression written): a
    /// number is cast to the property's type, so an i64 or a usize behind an `int` needs
    /// no wrapper, and text is made a String of (a `&str` or a `String` alike).
    fn native_read(p: &crate::ast::PropDecl) -> String {
        match p.ty.kind {
            TypeKind::Int => format!("({}) as i32", p.native_get),
            TypeKind::Real => format!("({}) as f64", p.native_get),
            TypeKind::String => format!("String::from({})", p.native_get),
            _ => p.native_get.clone(),
        }
    }

    fn run(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "// Generated by rdilc {} from {}. Do not edit.\n//\n// Every binding below was turned into straight-line Rust at build time; there is no\n// interpreter and no dependency tracking at run time.\n", crate::VERSION, self.opt.source_name);
        let _ = writeln!(o, "#[allow(unused_imports)]\nuse rdil_ui::generated::*;");
        self.import_uses(&mut o);
        self.dil_types(&mut o);
        self.icon_statics(&mut o);
        self.regex_defs(&mut o);
        self.native_defs(&mut o);
        self.painted_defs(&mut o);
        self.dyn_entries(&mut o);
        // What the file does as the program starts (D60): DIL's static initializers. A
        // file-level native block says it by defining `dil_file_init`; the app's start-up
        // calls every module's init once for each context.
        let em = if self.opt.em_font_sizes { "    // FONT_SIZES em: a font size is the em.\n    rdil_render::font::set_em_sizes(true);\n" } else { "" };
        let init = format!("{em}{}{}", self.dyn_inits(), if self.f.natives.iter().any(|n| n.text.contains("fn dil_file_init(")) { "    dil_file_init(cx);\n" } else { "" });
        let _ = writeln!(o, "\n/// What this file does as the program starts: called once for each context (D60).\n#[allow(dead_code)]\npub fn dil_module_init(cx: &mut Cx) {{\n{init}    let _ = cx;\n}}");
        self.persist_defs(&mut o);
        for e in self.image_blobs() {
            let _ = write!(o,"\n/// {} -- {}x{}, {} ({} bytes)\nstatic {}: [u8; {}] = [", e.image_path, e.image_w, e.image_h, if e.image_rgba { "its pixels" } else { "the file, decoded the first time it is drawn" }, e.image_data.len(), self.image_blob_name(e), e.image_data.len());
            for (i, b) in e.image_data.iter().enumerate() {
                let _ = write!(o, "{}0x{b:02X},", if i % 16 == 0 { "\n    " } else { " " });
            }
            let _ = writeln!(o, "\n];");
        }
        for st in self.f.structs.iter().filter(|st| !st.imported) {
            self.struct_def(&mut o, st);
            self.struct_nav(&mut o, st);
        }
        for en in self.f.enums.iter().filter(|en| !en.imported) {
            self.enum_def(&mut o, en);
        }
        for g in self.f.globals.iter().filter(|g| !g.imported) {
            self.global_def(&mut o, g);
            self.global_functions(&mut o, g);
        }
        for info in self.infos {
            let Some(id) = info.comp else { continue };
            if self.f.components[id.idx()].imported {
                continue;
            }
            self.component(&mut o, info);
            self.kids_end(&mut o, &self.comp_of(info).name);
        }
        o
    }
}

enum SlotStmt {
    /// `place = value`
    Write(String, String),
    /// `place = value` of an implicit size: a change is a content change too
    Implicit(String, String),
    /// (what reads it back, what writes `dil_v`, the value): written by a call, marked when
    /// what was read differs from what is written (dilc's same_value)
    Call(String, String, String),
    /// (the stack, the index): a StackLayout's currentIndex, which arranges the stack again
    /// when it changes (DIL's StackLayout::Index)
    Stack(String, String),
    Whole(String),
}

impl SlotStmt {
    /// The statement as it is, with no test of whether the value changed.
    fn plain(&self) -> String {
        match self {
            SlotStmt::Write(place, v) => format!("{place} = {v};"),
            SlotStmt::Implicit(place, v) => format!("let dil_v = {v};\n                    if set_changed(&mut {place}, dil_v) {{ cx.tree.bump_content_revision(); }}"),
            SlotStmt::Call(_, write, v) => format!("{{ let dil_v = {v}; {write}; }}"),
            SlotStmt::Stack(it, v) => format!("{{ let dil_v = {v}; cx.tree.set_stack_index({it}, dil_v); }}"),
            SlotStmt::Whole(st) => st.clone(),
        }
    }
}

/// The Rust for a checked file, or what of it rdilc cannot write yet.
impl<'a> Emitter<'a> {
    /// An emitter for writing tables over an analyzed file (dyn_table.rs), not a screen.
    pub(crate) fn for_tables(f: &'a File, infos: &'a [Info], opt: &'a EmitOptions) -> Emitter<'a> {
        Emitter { f, infos, opt, pct_unit: std::cell::Cell::new(false), missing: std::cell::RefCell::new(Vec::new()), cur_watch: std::cell::RefCell::new(Vec::new()), cur_name: std::cell::RefCell::new(String::new()), cur_k: Default::default(), kids: Default::default(), made: Default::default(), here: Default::default(), cur_up: std::cell::Cell::new(false), cur_from: std::cell::Cell::new(None), cur_f32_params: std::cell::Cell::new(false), cur_keys: std::cell::Cell::new(false), cur_ret: std::cell::RefCell::new(None), cur_leave: Default::default(), cur_ends: Default::default(), cur_native: Default::default(), parts: Default::default() }
    }

    pub(crate) fn create_pub(&self, e: &Element) -> String {
        self.create(e)
    }

    pub(crate) fn enum_runtime_pub(sink: Sink, word: &str) -> Option<String> {
        Self::enum_runtime(sink, word).or_else(|| Some(Self::enum_word(sink, word)).filter(|w| !w.is_empty()))
    }
}

pub fn emit(f: &File, infos: &[Info], opt: &EmitOptions) -> Result<String, Vec<String>> {
    if opt.debug_lines {
        return emit_debug(f, infos, opt).map(|(text, _)| text);
    }
    let e = new_emitter(f, infos, opt);
    let out = shared_lookups::steps(&shared_lookups::share(&user_types::restore_strings(&e.run())));
    let missing = e.missing.into_inner();
    if missing.is_empty() { Ok(out) } else { Err(missing) }
}

fn new_emitter<'a>(f: &'a File, infos: &'a [Info], opt: &'a EmitOptions) -> Emitter<'a> {
    Emitter { f, infos, opt, pct_unit: std::cell::Cell::new(false), missing: std::cell::RefCell::new(Vec::new()), cur_watch: std::cell::RefCell::new(Vec::new()), cur_name: std::cell::RefCell::new(String::new()), cur_k: Default::default(), kids: Default::default(), made: Default::default(), here: Default::default(), cur_up: std::cell::Cell::new(false), cur_from: std::cell::Cell::new(None), cur_f32_params: std::cell::Cell::new(false), cur_keys: std::cell::Cell::new(false), cur_ret: std::cell::RefCell::new(None), cur_leave: Default::default(), cur_ends: Default::default(), cur_native: Default::default(), parts: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::snake;

    #[test]
    fn names() {
        assert_eq!(snake("cardWidth"), "card_width");
        assert_eq!(snake("off"), "off");
        assert_eq!(snake("HTMLText"), "html_text");
        assert_eq!(snake("x2Pos"), "x2_pos");
        assert_eq!(snake("type"), "r#type");
        assert_eq!(snake("already_snake"), "already_snake");
    }
}

/// Two strings compared without a copy of either: a literal stays a literal, and a field (or,
/// against a literal, any place) is read where it is. Anything else as it was written.
fn compare_strings(l: &str, op: &str, r: &str) -> String {
    fn literal(s: &str) -> Option<&str> {
        let inner = s.strip_prefix("String::from(")?.strip_suffix(')')?;
        // one literal and nothing after it
        let body = inner.strip_prefix('"')?.strip_suffix('"')?;
        let mut escaped = false;
        for ch in body.chars() {
            match ch {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => return None,
                _ => {}
            }
        }
        (!escaped).then_some(inner)
    }
    fn place(s: &str, any: bool) -> Option<&str> {
        let p = s.strip_suffix(".clone()")?;
        let plain = p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.') || (any && matches!(c, '[' | ']')));
        (plain && (any || p.starts_with("self."))).then_some(p)
    }
    let (ll, rl) = (literal(l), literal(r));
    let side = |s: &str, own: Option<&str>, other: bool| own.or_else(|| place(s, other)).unwrap_or(s).to_string();
    format!("({} {op} {})", side(l, ll, rl.is_some()), side(r, rl, ll.is_some()))
}

#[cfg(test)]
mod string_compare_tests {
    use super::compare_strings;

    #[test]
    fn no_copies() {
        assert_eq!(compare_strings("self.text.clone()", "!=", "String::from(\"\")"), "(self.text != \"\")");
        assert_eq!(compare_strings("self.a.clone()", "==", "self.b.clone()"), "(self.a == self.b)");
        assert_eq!(compare_strings("x.clone()", "==", "String::from(\"a\\\"b\")"), "(x == \"a\\\"b\")");
        assert_eq!(compare_strings("self.rep0[k0].model_data.clone()", "==", "String::from(\"a\")"), "(self.rep0[k0].model_data == \"a\")");
        // a local may be a reference: left alone against anything but a literal
        assert_eq!(compare_strings("x.clone()", "==", "self.b.clone()"), "(x.clone() == self.b)");
        assert_eq!(compare_strings("f(a).clone()", "==", "String::from(\"a\")"), "(f(a).clone() == \"a\")");
    }
}
