//! The Sema class (dil_sema.cpp 4991..), its run() and the passes that open it:
//! check_written_names, native_elements, canonical_kinds (with effect_kind).
//!
//! Sema holds the run's state; the File is passed to each method, and a value being checked
//! is taken out of its element and put back (DECISIONS.md D14, 2026-12-06), so the rest of
//! the File stays readable meanwhile.
//!
//! `upto()` is dilc's: with `--dump-stage <pass>` run() does the passes up to that one and
//! none after (kStages, same names, same order).

use super::effects::{EffectKindInfo, keep, register_effect_kind};
use super::element_tables::{NativeKind, find_spec, look, native_kind, register_native_kind, reset_native_registry, runtime_class, synonym_of};
use super::info::{Info, SemaOptions};
use super::tables::*;
use super::states::state_enums_walk;
use super::tail::{parse_color, parse_color_name};
use super::*;
use crate::ast::{Assignment, ElemId, Expr, ExprKind, File, NativeTypeDecl, NativeTypeId, Type, TypeKind, Unit};
use crate::diag::{Diags, Loc};
use crate::glsl;
use std::cell::Cell;
use std::collections::BTreeSet;

/// run()'s passes in its order, as --dump-stage names them.
pub const STAGES: &[&str] = &[
    "check_written_names",
    "native_elements",
    "canonical_kinds",
    "material_state_changes",
    "view_extras",
    "element_states",
    "settings_elements",
    "window_connections",
    "window_closing",
    "alias_identities",
    "layout_fill_defaults",
    "mouse_event_params",
    "drop_event_params",
    "lift_timers",
    "instance_item_changed",
    "popup_xy_writes",
    "handler_events",
    "spinbox_validators",
    "root_function_values",
    "function_refs",
    "scroll_bar_elements",
    "calendars",
    "delegate_choosers",
    "delegate_models",
    "views",
    "repeaters",
    "loaders",
    "twoway_links",
    "popup_visible_bindings",
    "root_connections_in_blocks",
    "own_prop_bindings",
    "builtin_watches",
    "list_model_struct",
    "state_enums",
    "declare_types",
    "check_reserved",
    "component",
];

pub fn stage_index(name: &str) -> i32 {
    STAGES.iter().position(|s| *s == name).map_or(-1, |i| i as i32)
}

/// The names --dump-stage takes; false for any other.
pub fn sema_stage_known(name: &str) -> bool {
    stage_index(name) >= 0
}

/// The passes rdilc has ported so far, in run()'s order: --dump-stage takes only these
/// (a later stage would print a File some pass had not rewritten).
pub const PORTED: &[&str] = &["check_written_names", "native_elements", "canonical_kinds", "material_state_changes", "view_extras", "element_states", "settings_elements", "window_connections", "window_closing", "alias_identities", "layout_fill_defaults", "mouse_event_params", "drop_event_params", "lift_timers", "instance_item_changed", "popup_xy_writes", "handler_events", "spinbox_validators", "root_function_values", "function_refs", "scroll_bar_elements", "calendars", "delegate_choosers", "delegate_models", "views", "repeaters", "loaders", "twoway_links", "popup_visible_bindings", "root_connections_in_blocks", "own_prop_bindings", "builtin_watches", "list_model_struct", "state_enums", "declare_types", "check_reserved", "component"];

pub struct Sema<'a> {
    pub d: &'a mut Diags,
    pub opt: &'a SemaOptions,
    /// ids made for an element whose method a call named unqualified, or a scope
    pub scope_ids: i32,
    /// the component property index per component (prop_slot_of), emptied by each run
    pub prop_index: std::collections::HashMap<crate::ast::CompId, super::twoway::PropIndex>,
    /// `w <=> o` on an element: what assigning `<element>.w` writes instead (twoway_links)
    pub twoway_w: std::collections::HashMap<(ElemId, String), Expr>,
    /// `property T p <=> q`: what assigning p writes instead (q)
    pub twoway_p: std::collections::HashMap<crate::ast::MemberRef, Expr>,
    /// the indexes row_target() gives blocks that name none, counted per run
    pub made_row_index: i32,
    /// the checker's maps of the file's declarations (declare.rs)
    pub decl: super::declare::Declared,
    /// the Info of the component being checked (dilc's current_info_): component() moves
    /// it in while it checks, and out into run()'s list after
    pub current_info: Option<Info>,
    /// what an Env points at (env.rs)
    pub scratch: super::env::Scratch,
    /// the regexp and RegexMatch declarations of regex literals that name groups
    pub regex_decls: super::types::RegexDecls,
    /// a machine property's `when` chain while its init is out of the File being checked:
    /// the addresses of its values (ident.rs chain_values); component() pushes and pops
    pub checking_chains: Vec<(crate::ast::PropRef, Vec<*const crate::ast::Expr>)>,
    /// per function of the component being checked (dilc's fns_)
    pub fns: Vec<super::read_element::FnInfo>,
    /// a Flickable's or a ScrollView's slot for its scroll position (dilc's scroll_slot_)
    pub scroll_slot: std::collections::HashMap<ElemId, i32>,
    /// the function checking of the component being checked (call.rs)
    pub fncheck: super::call::FnCheck,
    /// every assignment of an element property a handler or function makes (dilc's written_)
    pub written: Vec<super::functions::Written>,
    /// component properties a handler or function assigns: checked once `derived` is known
    pub assigned: Vec<(crate::diag::Loc, crate::ast::PropRef)>,
    /// create() and handle writes, the same
    pub given: Vec<(crate::diag::Loc, crate::ast::PropRef)>,
    /// The links assign() is writing through right now, and those already said to come
    /// back to themselves (dilc review 2026-10-28: dilc died of a stack overflow).
    pub twoway_busy: std::collections::BTreeSet<(ElemId, String)>,
    pub twoway_ring_said: std::collections::BTreeSet<(ElemId, String)>,
    /// per element, by the anchor's code: 'l' 'r' 'h' 't' 'b' 'v' 'B' 'F' 'C' (anchors)
    pub raw_anchors: std::collections::BTreeMap<ElemId, std::collections::BTreeMap<u8, super::component::RawAnchor>>,
    /// Which of its own properties each property of an already-checked component
    /// transitively reads: the edges a binding cycle through an instance boundary travels
    /// (dilc review pass 2, 2026-10-18). Filled by summarise(), read by instance_edges().
    pub inst_reads: std::collections::HashMap<crate::ast::CompId, std::collections::BTreeMap<crate::ast::PropRef, Vec<crate::ast::PropRef>>>,
    /// reach_of()'s closures, by property
    pub reach_memo: std::collections::HashMap<crate::ast::PropRef, std::collections::HashSet<crate::ast::PropRef>>,
    /// the DelegateItem structs made so far, by shape (dilc's dm_item_cache().by_shape)
    pub dm_by_shape: std::collections::BTreeMap<String, crate::ast::StructId>,
    /// levels(): through which slot each one got its level (dilc's via_), for chain()
    pub via: Vec<i32>,
    /// the numbers of the files the shader dump directories get (translate_shader.rs)
    pub shader_serials: super::translate_shader::ShaderSerials,
}

impl<'a> Sema<'a> {
    pub fn new(d: &'a mut Diags, opt: &'a SemaOptions) -> Self {
        Sema { d, opt, scope_ids: 0, prop_index: Default::default(), twoway_w: Default::default(), twoway_p: Default::default(), made_row_index: 0, decl: Default::default(), current_info: None, scratch: Default::default(), regex_decls: Default::default(), checking_chains: Vec::new(), fns: Vec::new(), scroll_slot: Default::default(), fncheck: Default::default(), written: Vec::new(), assigned: Vec::new(), given: Vec::new(), twoway_busy: Default::default(), twoway_ring_said: Default::default(), raw_anchors: Default::default(), inst_reads: Default::default(), reach_memo: Default::default(), dm_by_shape: Default::default(), via: Vec::new(), shader_serials: Default::default() }
    }

    /// Whether run() does the pass `stage`: always, unless --dump-stage stops it earlier.
    fn upto(&self, stage: &str) -> bool {
        self.opt.stop_after.is_empty() || stage_index(stage) <= stage_index(&self.opt.stop_after)
    }

    pub fn run(&mut self, f: &mut File, out: &mut Vec<Info>) -> bool {
        self.prop_index.clear(); // a run before's components are gone
        if self.upto("check_written_names") {
            self.check_written_names(f); // before sema makes any name of its own
        }
        if self.upto("native_elements") {
            self.native_elements(f);
        }
        // ColumnLayout and RowLayout become the classes they name before anything reads a
        // kind
        for ci in 0..f.components.len() {
            if self.upto("canonical_kinds")
                && let Some(k) = synonym_of(&f.components[ci].base)
            {
                f.components[ci].base = k.into();
            }
            if let Some(r) = f.components[ci].root
                && self.upto("canonical_kinds")
            {
                canonical_kinds(f, r);
            }
        }
        // a state's Material.* on an element: before the states are lowered
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("material_state_changes") {
                self.material_state_changes(f, ci);
            }
        }
        // what is drawn inside a view goes in a box with it
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("view_extras") {
                super::lower::view_extras(f, ci);
            }
        }
        // States on any element
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("element_states") {
                super::lower::element_states(f, ci);
            }
        }
        // Settings: persist properties of the component --
        // unless the app declares a component of that name, which is then what it is
        let own_settings = f.components.iter().any(|c| c.name == "Settings");
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && !own_settings && self.upto("settings_elements") {
                self.settings_elements(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("window_connections") {
                self.window_connections(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("window_closing") {
                super::lower_compat::window_closing(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("alias_identities") {
                super::lower_compat::alias_identities(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("layout_fill_defaults") {
                super::lower_compat::layout_fill_defaults(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("mouse_event_params") {
                super::lower_events::mouse_event_params(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("drop_event_params") {
                super::lower_events::drop_event_params(f, ci);
            }
        }
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("lift_timers") {
                super::lower_events::lift_timers(f, ci);
            }
        }
        type Pass<'s> = fn(&mut Sema<'s>, &mut File, usize);
        let passes: [(&str, Pass<'a>); 6] = [
            ("instance_item_changed", Sema::instance_item_changed),
            ("popup_xy_writes", Sema::popup_xy_writes),
            ("handler_events", Sema::handler_events),
            ("spinbox_validators", Sema::spinbox_validators),
            ("root_function_values", Sema::root_function_values),
            ("function_refs", Sema::function_refs),
        ];
        for (name, pass) in passes {
            for ci in 0..f.components.len() {
                if f.components[ci].root.is_some() && self.upto(name) {
                    pass(self, f, ci);
                }
            }
        }
        // ScrollBar written as an element, before a view is told
        // what its children are
        for ci in 0..f.components.len() {
            if f.components[ci].root.is_some() && self.upto("scroll_bar_elements") {
                super::lower_bars::scroll_bar_elements(f, ci);
            }
        }
        // a Repeater is a repeated block written as an element, and a ListModel's rows are a
        // struct dilc makes from its ListElements: per component, in this order
        for ci in 0..f.components.len() {
            let Some(root) = f.components[ci].root else { continue };
            if self.upto("calendars") {
                self.calendars(f, root);
            }
            if self.upto("delegate_choosers") {
                self.delegate_choosers(f, root);
            }
            let mut inline_models = 0;
            if self.upto("delegate_models") {
                self.delegate_models(f, ci, &mut inline_models);
            }
            if self.upto("views") {
                self.views(f, ci, root, &mut inline_models);
            }
            if self.upto("repeaters") {
                self.repeaters(f, root, &mut inline_models);
            }
            if self.upto("loaders") {
                self.loaders(f, root);
            }
            if self.upto("twoway_links") {
                self.twoway_links(f, ci);
            }
            if self.upto("popup_visible_bindings") {
                self.popup_visible_bindings(f, ci);
            }
            if self.upto("root_connections_in_blocks") {
                self.root_connections_in_blocks(f, ci);
            }
            if self.upto("own_prop_bindings") {
                super::lower_popups::own_prop_bindings(f, ci);
            }
            if self.upto("builtin_watches") {
                self.builtin_watches(f, ci);
            }
            // a template is compiled where it is used, which holds a copy of it: its own
            // ListModel would be a second row struct of one name (dilc review 2026-10-19 S2-14)
            fn models(f: &File, e: ElemId, out: &mut Vec<ElemId>) {
                let el = f.elem(e);
                if el.kind == "Component" {
                    return;
                }
                if el.kind == "ListModel" {
                    out.push(e);
                }
                for &ch in &el.children {
                    models(f, ch, out);
                }
            }
            if self.upto("list_model_struct") {
                let mut lms = Vec::new();
                models(f, root, &mut lms);
                for lm in lms {
                    self.list_model_struct(f, ci, lm);
                }
            }
        }
        // A component with states -- its own, in `states [ ]` or `states: [ State { } ]`,
        // and each StateGroup's -- gets an enum of the state names, so `state` is typed like
        // any other enum. `base` is 0: the state with none of them active. A repeated or
        // unusable name is left out and reported with the component.
        for ci in 0..f.components.len() {
            let Some(root) = f.components[ci].root else { continue };
            if !self.upto("state_enums") {
                continue;
            }
            let mut groups = 0;
            state_enums_walk(f, ci, root, root, &mut groups);
        }
        if self.upto("declare_types") {
            self.declare_types(f);
        }
        if self.upto("check_reserved") {
            self.check_reserved(f);
        }
        // Every component the file can name, so an instance of one declared later can say so
        // rather than reporting an unknown element.
        self.decl.all_components.clear();
        self.decl.components.clear();
        for c in &f.components {
            self.decl.all_components.insert(c.name.clone());
        }
        // Imported components come first, so a summary of one exists before anything
        // instantiates it.
        for ci in 0..f.components.len() {
            let c = CompId(ci as u32);
            let mut info = Info { comp: Some(c), ..Info::default() };
            if self.upto("component") {
                self.current_info = Some(info);
                self.component(f, c);
                info = self.current_info.take().expect("component() keeps it");
            }
            self.decl.components.insert(f.components[ci].name.clone(), c);
            out.push(info);
        }
        !self.d.failed()
    }

    // ---- names as the file writes them ----

    /// The two rules about how a name is spelled: a property is stored as `<name>_`, and
    /// dil_* is what dilc calls the members and locals it makes.
    fn written_name(&mut self, loc: Loc, n: &str, what: &str, storage: bool) {
        if storage && n.ends_with('_') {
            self.d.error(
                loc,
                format!(
                    "'{n}' cannot be the name of {what}: a name ending in '_' is what dilc stores a property as ({}'s), and the generated C++ would not compile; call it something else",
                    &n[..n.len() - 1]
                ),
            );
        } else if !self.opt.dil_names && n.starts_with("dil_") {
            self.d.error(
                loc,
                format!("'{n}' cannot be the name of {what}: names starting with dil_ are the ones dilc gives its own members and locals; call it something else"),
            );
        }
    }

    fn check_written_names(&mut self, f: &File) {
        for e in f.enums.iter().filter(|e| !e.imported && !e.builtin) {
            self.written_name(e.loc, &e.name, "an enum", false);
        }
        for s in f.structs.iter().filter(|s| !s.imported && !s.builtin) {
            self.written_name(s.loc, &s.name, "a struct", false);
        }
        for g in f.globals.iter().filter(|g| !g.imported) {
            self.written_name(g.loc, &g.name, "a global", false);
            for p in &g.props {
                self.written_name(p.loc, &p.name, "a property", true);
            }
        }
        for c in f.components.iter().filter(|c| !c.imported) {
            self.written_name(c.loc, &c.name, "a component", false);
            for p in c.props.iter().filter(|p| !p.from_base && !p.hidden) {
                self.written_name(p.loc, &p.name, "a property", true);
            }
            if let Some(r) = c.root {
                self.written_names_in(f, c, r);
            }
        }
    }

    fn written_names_in(&mut self, f: &File, c: &crate::ast::Component, id: ElemId) {
        let e = f.elem(id);
        if !e.from_base {
            // (dil_submenu_<n> is the parser's, for a Menu inside a Menu.)
            if !e.id.is_empty() && !e.made_id && !e.id.starts_with("dil_submenu_") {
                self.written_name(e.loc, &e.id, "an id", false);
                // an id is an accessor of its own name: `count_` beside a property `count`
                if c.root != Some(id)
                    && e.id.len() > 1
                    && e.id.ends_with('_')
                    && let Some(p) = c.props.iter().find(|p| p.name.len() + 1 == e.id.len() && e.id.starts_with(p.name.as_str()))
                {
                    self.d.error(
                        e.loc,
                        format!(
                            "'{}' cannot be the name of an id here: it is what dilc stores the property '{}' as, and the generated C++ would not compile; call it something else",
                            e.id, p.name
                        ),
                    );
                }
            }
            for p in &e.block_props {
                self.written_name(p.loc, &p.name, "a property", true);
            }
        }
        for &ch in &e.children {
            self.written_names_in(f, c, ch);
        }
    }

    // ---- native elements ----

    /// A name the file (or an import) declared `native type`: that type.
    pub fn resolve_native(f: &File, t: &mut Type) -> bool {
        if t.kind != TypeKind::Named {
            return false;
        }
        if let Some(i) = f.native_types.iter().position(|d| d.name == t.name) {
            *t = Type { kind: TypeKind::Native, name: f.native_types[i].name.clone(), nt: Some(NativeTypeId(i as u32)), ..Type::default() };
            return true;
        }
        false
    }

    /// The file's `native element` declarations and its imports', checked and registered
    /// before any element is looked at.
    fn native_elements(&mut self, f: &mut File) {
        reset_native_registry();
        // (dilc also clears dm_item_cache() here: with DelegateModel.)

        // each `native object` is a native type too, declared before any type is resolved
        let objects: Vec<NativeTypeDecl> = f
            .native_elements
            .iter()
            .filter(|d| d.object && !d.name.is_empty())
            .map(|d| NativeTypeDecl {
                loc: d.loc,
                name: d.name.clone(),
                cls: d.cls.clone(),
                header: d.header.clone(),
                imported: d.imported,
                object: true,
                base: d.base.clone(),
                ..NativeTypeDecl::default()
            })
            .collect();
        f.native_types.extend(objects);
        for ti in 0..f.native_types.len() {
            if f.native_types[ti].base.is_empty() {
                continue;
            }
            let base = f.native_types[ti].base.clone();
            // the last of that name, as dilc's loop keeps overwriting
            if let Some(bi) = (0..f.native_types.len()).rev().find(|&b| b != ti && f.native_types[b].name == base) {
                f.native_types[ti].base_nt = Some(NativeTypeId(bi as u32));
            }
            let t = &f.native_types[ti];
            self.d.mute(t.imported);
            if t.base_nt.is_none() {
                self.d.error(t.loc, format!("native object {} derives from '{}', which is no native type or native object here", t.name, t.base));
            }
            self.d.mute(false);
        }

        // `native type`s, checked once: a name, a class, a header, each name once
        {
            let mut seen = BTreeSet::new();
            for t in &f.native_types {
                self.d.mute(t.imported);
                if !t.name.is_empty() && !seen.insert(t.name.clone()) {
                    self.d.error(t.loc, format!("native type '{}' is declared twice", t.name));
                } else if !t.name.is_empty() && runtime_class(&t.name).is_some() {
                    self.d.error(t.loc, format!("'{}' is an element; a native type needs a name of its own", t.name));
                }
            }
            self.d.mute(false);
        }

        let scalar = |f: &File, t: &mut Type| {
            Self::resolve_native(f, t);
            matches!(t.kind, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color | TypeKind::Native)
        };
        let list_of_values = |t: &Type| {
            t.kind == TypeKind::List && t.elem.as_ref().is_some_and(|e| matches!(e.kind, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color))
        };
        const TYPES: &str = "int, real, bool, string, color or native type";

        let mut decls = std::mem::take(&mut f.native_elements);
        for d in decls.iter_mut() {
            self.d.mute(d.imported);
            if d.name.is_empty() {
                continue;
            }
            if runtime_class(&d.name).is_some() {
                self.d.error(d.loc, format!("'{}' is already an element; a native element needs a name of its own", d.name));
                continue;
            }
            if native_kind(&d.name).is_some() {
                self.d.error(d.loc, format!("native element '{}' is declared twice", d.name));
                continue;
            }
            if !d.object && d.base != "PaintedItem" {
                self.d.error(
                    d.loc,
                    format!("a native element is a PaintedItem, which the app's class draws: write `native element {} : PaintedItem ...`", d.name),
                );
                continue;
            }
            if d.cls.is_empty() || d.header.is_empty() {
                continue; // the parser said so
            }
            let what = if d.object { "native object" } else { "native element" };
            let mut props: Vec<SpecRef> = Vec::new();
            let mut sigs: Vec<&'static SignalSpec> = Vec::new();
            let mut names = BTreeSet::new();
            let mut fresh = |dd: &mut Diags, n: &str, loc: Loc| {
                if !names.insert(n.to_string()) {
                    dd.error(loc, format!("'{n}' is declared twice in {what} {}", d.name));
                    return false;
                }
                true
            };

            let spec = |name: &str, p: &crate::ast::PropDecl, elem: TypeKind| -> SpecRef {
                Box::leak(Box::new(PropSpec {
                    name: keep(name.to_string()),
                    ty: p.ty.kind,
                    length: false, // dp, as the Painter draws
                    geometry: false,
                    // read through the getter every frame it is read; written, when it can
                    // be, through the setter. A readonly one is the class's to set.
                    sink: if p.readonly { Sink::Poll } else { Sink::Accessor },
                    field: keep(format!("{name}()")),
                    elem,
                    enum_type: None,
                    native: p.ty.nt,
                }))
            };

            for pi in 0..d.props.len() {
                let (pname, ploc) = (d.props[pi].name.clone(), d.props[pi].loc);
                if !fresh(self.d, &pname, ploc) {
                    continue;
                }
                let p = &mut d.props[pi];
                if d.object {
                    let acc = d.access.get(pi).cloned().unwrap_or_default();
                    if p.is_alias || p.is_default || p.persist || p.required || !p.dotted.is_empty() || p.init.is_some() {
                        self.d.error(
                            p.loc,
                            format!("a native object's property is its class's: `property T {} read getter [write setter]`, with no value, alias, default, persist or required", p.name),
                        );
                        continue;
                    }
                    if acc.getter.is_empty() {
                        self.d.error(p.loc, format!("a native object's property names the member that reads it: `property ... {} read get{}`", p.name, p.name));
                        continue;
                    }
                    if !p.readonly && acc.setter.is_empty() {
                        self.d.error(p.loc, format!("'{}' can be written, so it names the member that writes it (`write set...`), or is `readonly`", p.name));
                        continue;
                    }
                    if p.readonly && !acc.setter.is_empty() {
                        self.d.error(p.loc, "a readonly property has no `write`");
                    }
                    if look(kCommon, &p.name).is_some() {
                        self.d.error(p.loc, format!("'{}' is every element's already; a native object's properties need names of their own", p.name));
                        continue;
                    }
                    // a list of int, real, bool, string or color too, read only
                    let lv = list_of_values(&p.ty);
                    if lv && !p.readonly {
                        self.d.error(p.loc, "a native object's list property is readonly: the class's to set");
                        continue;
                    }
                    if !scalar(f, &mut p.ty) && !lv {
                        self.d.error(p.loc, format!("a native object's property is an {TYPES}, or a readonly list of int, real, bool, string or color"));
                        continue;
                    }
                    let elem = if lv { p.ty.elem.as_ref().map_or(TypeKind::Unknown, |e| e.kind) } else { TypeKind::Unknown };
                    props.push(spec(&pname, p, elem));
                    continue;
                }
                if p.is_alias || p.is_default || p.persist || p.required || !p.dotted.is_empty() {
                    self.d.error(p.loc, "a native element's property is plain storage the class keeps: no alias, default, persist or required");
                    continue;
                }
                if look(kCommon, &p.name).is_some() {
                    self.d.error(p.loc, format!("'{}' is every element's already; a native element's own properties need names of their own", p.name));
                    continue;
                }
                if !scalar(f, &mut p.ty) {
                    self.d.error(p.loc, format!("a native element's property is an {TYPES}"));
                    continue;
                }
                if let Some(init) = &p.init {
                    let neg = init.kind == ExprKind::Unary && init.op == "-" && init.a.len() == 1;
                    let v: &Expr = if neg { &init.a[0] } else { init };
                    let ok = match p.ty.kind {
                        TypeKind::Int | TypeKind::Real => v.kind == ExprKind::Number && v.unit == Unit::None && (p.ty.kind == TypeKind::Real || v.is_int),
                        TypeKind::Bool => !neg && v.kind == ExprKind::BoolLit,
                        TypeKind::String => !neg && v.kind == ExprKind::StringLit,
                        TypeKind::Color => !neg && v.kind == ExprKind::StringLit && (parse_color(&v.text, v.css_color).is_some() || parse_color_name(&v.text).is_some()),
                        _ => false,
                    };
                    if !ok {
                        self.d.error(init.loc, "a native element's property starts at a literal of its type; bind it where the element is written");
                        continue;
                    }
                    if p.ty.kind == TypeKind::Native {
                        self.d.error(init.loc, "a native type starts null; bind it where the element is written");
                        continue;
                    }
                }
                props.push(spec(&pname, p, TypeKind::Unknown));
            }

            for sg in d.signals.iter_mut() {
                if !fresh(self.d, &sg.name, sg.loc) {
                    continue;
                }
                let mut ps: Vec<SigParam> = Vec::new();
                let mut ok = true;
                for prm in sg.params.iter_mut() {
                    // in place, as a property's and a function's are (review 2026-11-14d)
                    let t = &mut prm.ty;
                    let lv = d.object && list_of_values(t);
                    if !scalar(f, t) && !lv {
                        let more = if d.object { ", or a list of int, real, bool, string or color" } else { "" };
                        self.d.error(sg.loc, format!("a {what}'s signal carries an {TYPES}{more}"));
                        ok = false;
                    }
                    let name = keep(prm.name.clone());
                    let ty = if lv {
                        SigType::ListOf(t.elem.as_ref().map_or(TypeKind::Unknown, |e| e.kind))
                    } else if t.kind == TypeKind::Native {
                        SigType::Native(t.nt.unwrap_or(NativeTypeId(0)), keep(t.name.clone()))
                    } else {
                        SigType::Kind(t.kind)
                    };
                    ps.push(SigParam { name, ty });
                }
                if !ok {
                    continue;
                }
                let params: &'static [SigParam] = Box::leak(ps.into_boxed_slice());
                sigs.push(Box::leak(Box::new(SignalSpec {
                    name: keep(sg.name.clone()),
                    field: keep(format!("on_{}", sg.name)),
                    ctx: keep(format!("{}_ctx", sg.name)),
                    params,
                })));
            }

            for fi in 0..d.funcs.len() {
                let (fname, floc) = (d.funcs[fi].name.clone(), d.funcs[fi].loc);
                if !fresh(self.d, &fname, floc) {
                    continue;
                }
                // a function also takes and returns a list of int, real, bool, string or color
                let value = |f: &File, t: &mut Type| if t.kind == TypeKind::List && t.elem.is_some() { list_of_values(t) } else { scalar(f, t) };
                let func = &mut d.funcs[fi];
                for pm in func.params.iter_mut() {
                    if !value(f, &mut pm.ty) {
                        self.d.error(func.loc, format!("a {what}'s function takes an {TYPES}, or a list of int, real, bool, string or color"));
                    }
                }
                if func.ret.kind != TypeKind::Void && !value(f, &mut func.ret) {
                    self.d.error(func.loc, format!("a {what}'s function returns nothing, an {TYPES}, or a list of int, real, bool, string or color"));
                }
                if func.has_reads && !d.object {
                    self.d.error(func.loc, "`reads()` marks a native object's function a binding may call; a native element's are called from handlers");
                }
            }

            let base_cls = format!("{}{}", d.name, if d.object { "Object" } else { "Base" });
            register_native_kind(&d.name, NativeKind { decl: d.clone(), base_cls, props, chain: Vec::new(), sigs });
        }
        self.d.mute(false);
        f.native_elements = decls;

        // a native object derived from another takes its members: the chain of
        // declarations, and the base's properties and signals after its own
        for d in f.native_elements.iter().filter(|d| d.object) {
            let Some(k) = native_kind(&d.name) else { continue };
            let mut k = k.clone();
            k.chain.clear();
            let mut at = Some(d.clone());
            let mut guard = 0;
            while let Some(a) = at
                && guard < 32
            {
                let b = if a.base.is_empty() { None } else { native_kind(&a.base) };
                k.chain.push(a);
                at = b.filter(|b| b.decl.object).map(|b| b.decl.clone());
                guard += 1;
            }
            for ci in 1..k.chain.len() {
                let Some(b) = native_kind(&k.chain[ci].name) else { continue };
                for &ps in &b.props {
                    if !k.props.iter().any(|own| own.name == ps.name) {
                        k.props.push(ps);
                    }
                }
                for &ss in &b.sigs {
                    if !k.sigs.iter().any(|own| own.name == ss.name) {
                        k.sigs.push(ss);
                    }
                }
            }
            register_native_kind(&d.name, k);
        }
    }
}

// ---- kinds as sema reads them ----

thread_local! {
    /// effect_kind()'s numbering, for the process as dilc's static is
    static EFFECT_SERIAL: Cell<u32> = const { Cell::new(0) };
}

/// A ShaderEffect's kind of its own: `ShaderEffect#<n>`, with its shader's uniforms and
/// samplers as properties, and its text what the GL backend compiles.
fn effect_kind(f: &mut File, id: ElemId) {
    let serial = EFFECT_SERIAL.with(|s| {
        let v = s.get();
        s.set(v + 1);
        v
    });
    let kind = format!("ShaderEffect#{serial}");
    let mut k = EffectKindInfo::default();
    let e = f.elem_mut(id);
    let frag = e.props.iter().rposition(|a| a.name == "fragmentShader" && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::StringLit));
    if let Some(fi) = frag {
        let v = e.props[fi].value.as_mut().expect("checked");
        match glsl::effect_interface(&v.text, &mut k.iface) {
            Err(err) => {
                k.error = err;
                k.error_loc = v.loc;
            }
            Ok(stripped) => {
                v.text = glsl::effect_gl_text(&k.iface, &stripped);
                k.stripped = stripped;
            }
        }
    }
    // its vertex stage: laid out with the fragment's
    for a in e.props.iter_mut() {
        if a.name == "vertexShader"
            && let Some(v) = a.value.as_mut()
            && v.kind == ExprKind::StringLit
            && k.error.is_empty()
        {
            match glsl::effect_interface_vertex(&v.text, &mut k.iface) {
                Err(err) => {
                    k.error = err;
                    k.error_loc = v.loc;
                }
                Ok(stripped) => {
                    v.text = glsl::effect_gl_text(&k.iface, &stripped);
                    k.vstripped = stripped;
                }
            }
        }
    }
    // how many floats an EffectValue writes, as a digit
    const N: [&str; 5] = ["0", "1", "2", "3", "4"];
    for u in &k.iface.uniforms {
        k.specs.push(Box::leak(Box::new(PropSpec {
            name: keep(u.name.clone()),
            ty: if u.n == 1 { TypeKind::Real } else { TypeKind::Unknown },
            length: false,
            geometry: false,
            sink: if u.n == 1 { Sink::Field } else { Sink::EffectValue },
            field: keep(format!("u[{}]", u.offset)),
            elem: TypeKind::Unknown,
            enum_type: if u.n == 1 { None } else { Some(N[u.n as usize]) },
            native: None,
        })));
    }
    for sm in &k.iface.samplers {
        k.specs.push(Box::leak(Box::new(PropSpec {
            name: keep(sm.name.clone()),
            ty: TypeKind::Unknown,
            length: false,
            geometry: false,
            sink: Sink::EffectSource,
            field: keep(format!("src[{}]", sm.slot - 1)),
            elem: TypeKind::Unknown,
            enum_type: None,
            native: None,
        })));
    }
    register_effect_kind(&kind, k);
    e.spelled = std::mem::replace(&mut e.kind, kind);
}

fn number(loc: Loc, n: f64) -> Box<Expr> {
    let mut v = Expr::new(ExprKind::Number, loc);
    v.num = n;
    v.is_int = true;
    Box::new(v)
}

/// What a RowLayout lays out: not a Component, a Timer, a Shortcut, an animation or
/// anything attached; a block's copies are laid out, so they take it, not the block.
fn gather_laid(f: &File, p: ElemId, laid: &mut Vec<ElemId>) {
    for &ch in &f.elem(p).children {
        let c = f.elem(ch);
        if c.kind == "Repeater" || c.kind == "Instantiator" || !c.attached_as.is_empty() || !c.slot_name.is_empty() {
            continue;
        }
        if c.repeat {
            gather_laid(f, ch, laid);
            continue;
        }
        let ck = synonym_of(&c.kind).unwrap_or(&c.kind);
        if c.kind == "Component" || (runtime_class(ck).is_some() && find_spec(ck, "Layout.alignment").is_none()) {
            continue;
        }
        laid.push(ch);
    }
}

fn canonical_kinds(f: &mut File, id: ElemId) {
    {
        let e = f.elem_mut(id);
        // `layer.effect: ShaderEffect { }` is the ShaderEffect written inside the item;
        // `layer.effect: MultiEffect { }` the item's MultiEffect
        if e.attached_as == "layer.effect" && e.kind == "ShaderEffect" {
            e.attached_as.clear();
        }
        if e.attached_as == "layer.effect" && e.kind == "MultiEffect" {
            e.spelled = std::mem::replace(&mut e.kind, "LayerMultiEffect".into());
        }
    }
    if f.elem(id).kind == "ShaderEffect" {
        effect_kind(f, id);
    }
    {
        let e = f.elem_mut(id);
        // `fillGradient: LinearGradient { }` is ShapeGradient
        if e.attached_as == "fillGradient" && matches!(e.kind.as_str(), "LinearGradient" | "RadialGradient" | "ConicalGradient") {
            let k = format!("Shape{}", e.kind);
            e.spelled = std::mem::replace(&mut e.kind, k);
        }
    }
    if let Some(k) = synonym_of(&f.elem(id).kind) {
        let kind = f.elem(id).kind.clone();
        // written with this name, it has its spacing: 5 between children unless told
        if kind == "RowLayout" || kind == "ColumnLayout" {
            let e = f.elem_mut(id);
            if !e.props.iter().any(|a| a.name == "spacing") {
                let loc = e.loc;
                e.props.push(Assignment::new(loc, "spacing", Some(number(loc, 5.0))));
            }
        }
        // ...and the placing across a row: RowLayout centres a child vertically unless it
        // says otherwise or fills the height
        if kind == "RowLayout" {
            let mut laid = Vec::new();
            gather_laid(f, id, &mut laid);
            for ch in laid {
                let c = f.elem_mut(ch);
                if c.props.iter().any(|a| a.name == "Layout.alignment" || a.name == "Layout.fillHeight") {
                    continue;
                }
                let loc = c.loc;
                let mut v = Expr::new(ExprKind::Member, loc);
                v.text = "AlignVCenter".into();
                let mut q = Expr::new(ExprKind::Ident, loc);
                q.text = "Dil".into();
                v.a.push(q);
                c.props.push(Assignment::new(loc, "Layout.alignment", Some(Box::new(v))));
            }
        }
        let e = f.elem_mut(id);
        e.spelled = std::mem::replace(&mut e.kind, k.into());
    }
    for ch in f.elem(id).children.clone() {
        canonical_kinds(f, ch);
    }
}
