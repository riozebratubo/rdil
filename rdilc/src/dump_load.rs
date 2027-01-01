//! `rdilc --dump-load <file.dil>`: the File load_file() made -- imports followed, controls
//! loaded, bases merged -- as text, before sema reads any of it. The twin of dilc's
//! dil_dump_load.cpp, line for line: `parse_diff.py --mode load` compares the two
//! (DECISIONS.md D14).

use crate::ast::*;
use crate::diag::{Loc, loc_file_name};
use crate::loader::source_bytes;
use crate::parser::type_name;

struct Dump<'a> {
    out: String,
    a: &'a [Element],
    file: &'a File,
}

impl Dump<'_> {
    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn str(&mut self, s: &str) {
        self.out.push('"');
        for c in s.chars() {
            match c {
                '\n' => self.w("\\n"),
                '\r' => self.w("\\r"),
                '\t' => self.w("\\t"),
                '\\' => self.w("\\\\"),
                '"' => self.w("\\\""),
                _ => self.out.push(c),
            }
        }
        self.out.push('"');
    }

    fn loc(&mut self, l: Loc) {
        let f = if l.file == 0 { ".".to_string() } else { loc_file_name(l.file).unwrap_or_else(|| "?".into()) };
        self.w(&format!(" @{f}:{}:{}", l.line, l.col));
    }

    fn ind(&mut self, d: usize) {
        for _ in 0..d {
            self.w("  ");
        }
    }

    fn names(&mut self, what: &str, v: &[String]) {
        if v.is_empty() {
            return;
        }
        self.w(&format!(" {what}=["));
        for (i, s) in v.iter().enumerate() {
            if i > 0 {
                self.w(",");
            }
            self.str(s);
        }
        self.w("]");
    }

    fn expr(&mut self, e: Option<&Expr>) {
        let Some(e) = e else {
            self.w("()");
            return;
        };
        self.w(&format!("({:?}", e.kind));
        if e.kind == ExprKind::Number {
            self.w(&format!(" n={:016x} u={}{}", e.num.to_bits(), e.unit as i32, if e.is_int { " int" } else { "" }));
        }
        if e.kind == ExprKind::BoolLit {
            self.w(if e.bval { " true" } else { " false" });
        }
        if !e.text.is_empty() {
            self.w(" t=");
            self.str(&e.text);
        }
        if !e.qual.is_empty() {
            self.w(" q=");
            self.str(&e.qual);
        }
        if !e.op.is_empty() {
            self.w(" op=");
            self.str(&e.op);
        }
        if e.css_color {
            self.w(" css");
        }
        if e.inline_fn {
            self.w(" inline");
        }
        self.names("f", &e.fields);
        if let Some(o) = &e.object {
            self.w(" obj=");
            self.expr(Some(o));
        }
        for x in &e.a {
            self.w(" ");
            self.expr(Some(x));
        }
        for p in &e.parts {
            if p.is_expr {
                self.w(" $");
                self.expr(p.expr.as_deref());
            } else {
                self.w(" ");
                self.str(&p.literal);
            }
        }
        if let Some(b) = &e.block {
            self.w(" ");
            self.block(&b.borrow().stmts);
        }
        self.w(")");
    }

    fn block(&mut self, b: &Block) {
        self.w("{");
        for s in b {
            self.w(&format!("[{:?}", s.kind));
            if !s.name.is_empty() {
                self.w(" n=");
                self.str(&s.name);
            }
            if !s.op.is_empty() {
                self.w(" op=");
                self.str(&s.op);
            }
            if s.is_const {
                self.w(" const");
            }
            if s.handler_part {
                let params = s.handler_params.clone();
                self.names("part", &params);
            }
            if s.is_native {
                self.w(" native=");
                self.str(&s.native);
            }
            if s.decl.kind != TypeKind::Unknown {
                self.w(&format!(" decl={}", type_name(&s.decl)));
            }
            if let Some(x) = &s.target {
                self.w(" tg=");
                self.expr(Some(x));
            }
            if let Some(x) = &s.value {
                self.w(" v=");
                self.expr(Some(x));
            }
            if let Some(x) = &s.end {
                self.w(" e=");
                self.expr(Some(x));
            }
            if !s.body.is_empty() {
                self.w(" b=");
                self.block(&s.body);
            }
            if !s.else_body.is_empty() {
                self.w(" else=");
                self.block(&s.else_body);
            }
            self.w("]");
        }
        self.w("}");
    }

    fn params(&mut self, ps: &[Param]) {
        self.w("(");
        for (i, p) in ps.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.w(&format!("{}:{}", p.name, type_name(&p.ty)));
            if p.inferred {
                self.w(" inferred");
            }
            if p.writable {
                self.w(" writable");
            }
            if p.by_ref {
                self.w(" by_ref");
            }
            if let Some(d) = &p.def {
                self.w(" = ");
                self.expr(Some(d));
            }
        }
        self.w(")");
    }

    fn prop(&mut self, d: usize, p: &PropDecl) {
        self.ind(d);
        self.w(&format!("prop {}", p.name));
        if !p.dotted.is_empty() {
            self.w(&format!(" dotted={}", p.dotted));
        }
        self.w(&format!(" : {}", type_name(&p.ty)));
        for (on, word) in [(p.readonly, " readonly"), (p.required, " required"), (p.is_default, " default"), (p.is_state, " state"), (p.persist, " persist")] {
            if on {
                self.w(word);
            }
        }
        if !p.persist_key.is_empty() {
            self.w(" key=");
            self.str(&p.persist_key);
        }
        if !p.persist_cat.is_empty() {
            self.w(&format!(" cat={}", p.persist_cat));
        }
        if p.is_alias {
            self.w(&format!(" alias={}.{}", p.alias_obj, p.alias_prop));
        }
        if p.from_base {
            self.w(" from_base");
        }
        if let Some(l) = p.linked {
            let name = match l.owner {
                Owner::Comp(c) => self.file.components[c.idx()].props[l.index as usize].name.clone(),
                Owner::Global(g) => self.file.globals[g.idx()].props[l.index as usize].name.clone(),
                Owner::NativeElem(n) => self.file.native_elements[n.idx()].props[l.index as usize].name.clone(),
                Owner::Elem(e) => self.a[e.idx()].block_props[l.index as usize].name.clone(),
                Owner::BuiltinSignal => unreachable!("a built-in signal is no property"),
            };
            self.w(&format!(" linked={name}"));
        }
        if p.twoway_first {
            self.w(" twoway_first");
        }
        if p.hidden {
            self.w(" hidden");
        }
        if !p.bind_native.is_empty() {
            self.w(" bind_native=");
            self.str(&p.bind_native);
        }
        if !p.native_get.is_empty() {
            self.w(" native_get=");
            self.str(&p.native_get);
        }
        if !p.native_set.is_empty() {
            self.w(" native_set=");
            self.str(&p.native_set);
        }
        self.loc(p.loc);
        for (what, x) in [(" init=", &p.init), (" twoway=", &p.twoway), (" persist_by=", &p.persist_by)] {
            if let Some(x) = x {
                self.w(what);
                self.expr(Some(x));
            }
        }
        self.w("\n");
    }

    fn signal(&mut self, d: usize, k: &CallbackDecl) {
        self.ind(d);
        self.w(&format!("signal {}", k.name));
        self.params(&k.params);
        if k.from_base {
            self.w(" from_base");
        }
        self.loc(k.loc);
        self.w("\n");
    }

    fn func(&mut self, d: usize, f: &FuncDecl) {
        self.ind(d);
        self.w(&format!("func {}", f.name));
        self.params(&f.params);
        self.w(&format!(" -> {}", type_name(&f.ret)));
        for (on, word) in [
            (f.ret_declared, " declared"),
            (f.is_override, " override"),
            (f.replaceable, " replaceable"),
            (f.nullable, " nullable"),
            (f.from_base, " from_base"),
        ] {
            if on {
                self.w(word);
            }
        }
        if f.is_native {
            self.w(" native=");
            self.str(&f.native);
        }
        self.loc(f.loc);
        for r in &f.reads {
            self.w(" reads=");
            self.expr(Some(r));
        }
        self.w(" ");
        self.block(&f.body.stmts);
        self.w("\n");
    }

    fn assignment(&mut self, d: usize, what: &str, x: &Assignment) {
        self.ind(d);
        self.w(&format!("{what} {}", x.name));
        if x.twoway {
            self.w(" twoway");
        }
        if x.from_derived {
            self.w(" from_derived");
        }
        self.loc(x.loc);
        // What a ShaderEffect's translators left on it (--spirv-embed, --msl-embed,
        // --hlsl-fxc): length and FNV-1a of the bytes.
        let hash = |tag: &str, b: &[u8]| {
            let mut h = 1469598103934665603u64;
            for &c in b {
                h ^= c as u64;
                h = h.wrapping_mul(1099511628211);
            }
            format!(" {tag}={}:{h:016x}", b.len())
        };
        if !x.spirv_words.is_empty() {
            let b: Vec<u8> = x.spirv_words.iter().flat_map(|w| w.to_le_bytes()).collect();
            self.w(&hash("spirv", &b));
        }
        if !x.msl_source.is_empty() {
            self.w(&hash("msl", &crate::loader::source_bytes(&x.msl_source)));
        }
        if !x.hlsl_bytecode.is_empty() {
            self.w(&hash("hlsl", &x.hlsl_bytecode));
        }
        self.w(" = ");
        self.expr(x.value.as_deref());
        self.w("\n");
    }

    fn paths(&mut self, ts: &[AnimTarget]) {
        for t in ts {
            self.w(&format!(" {}", t.path.join(".")));
        }
    }

    fn element(&mut self, d: usize, id: ElemId) {
        let a = self.a;
        let e = &a[id.idx()];
        self.ind(d);
        self.w(&format!("E {}", e.kind));
        if !e.id.is_empty() {
            self.w(&format!(" #{}", e.id));
        }
        if !e.spelled.is_empty() {
            self.w(&format!(" spelled={}", e.spelled));
        }
        self.names("aliases", &e.id_aliases);
        for (on, word) in [
            (e.from_base, " from_base"),
            (e.derived_root, " derived_root"),
            (e.stripped_accessible, " stripped_a11y"),
            (e.has_states, " has_states"),
            (e.element_states, " element_states"),
            (e.repeat, " repeat"),
            (e.repeat_element, " repeat_element"),
            (e.detached, " detached"),
        ] {
            if on {
                self.w(word);
            }
        }
        if e.branch >= 0 {
            self.w(&format!(" branch={}", e.branch));
        }
        if e.if_chain {
            self.w(" if_chain");
        }
        if e.loader_choice {
            self.w(" loader_choice");
        }
        if e.in_menu {
            self.w(" in_menu");
        }
        if e.repeat_var_made {
            self.w(" var_made");
        }
        if !e.row_struct_name.is_empty() {
            self.w(&format!(" rows={}", e.row_struct_name));
        }
        if !e.state_enum.is_empty() {
            self.w(&format!(" state_enum={}", e.state_enum));
        }
        for (what, v) in [(" var=", &e.repeat_var), (" slot=", &e.slot_name), (" attached=", &e.attached_as), (" on=", &e.on_prop)] {
            if !v.is_empty() {
                self.w(&format!("{what}{v}"));
            }
        }
        if !e.bar_part.is_empty() {
            self.w(&format!(" bar_part={}", e.bar_part));
        }
        if !e.from_component.is_empty() {
            self.w(&format!(" from_component={}", e.from_component));
        }
        if let Some(fl) = e.bar_flick {
            self.w(" bar_flick");
            self.loc(a[fl.idx()].loc);
        }
        if e.bar_vertical {
            self.w(" bar_vertical");
        }
        self.loc(e.loc);
        self.w("\n");
        if e.repeat_from.is_some() || e.repeat_to.is_some() || e.repeat_model.is_some() {
            self.ind(d + 1);
            self.w("range ");
            self.expr(e.repeat_from.as_deref());
            self.w(" ");
            self.expr(e.repeat_to.as_deref());
            self.w(" ");
            self.expr(e.repeat_model.as_deref());
            self.loc(e.repeat_model_loc);
            self.w("\n");
        }
        if let Some(x) = &e.repeat_cond {
            self.ind(d + 1);
            self.w("cond ");
            self.expr(Some(x));
            self.w("\n");
        }
        if let Some(x) = &e.repeat_active {
            self.ind(d + 1);
            self.w("active ");
            self.expr(Some(x));
            self.w("\n");
        }
        if e.in_view
            || e.view_section
            || e.overlay_written_in.is_some()
            || !e.tree_rows_name.is_empty()
            || !e.object_model_name.is_empty()
            || !e.section_role.is_empty()
            || e.section_first
            || e.section_labels != 0
            || e.table_columns_given
            || !e.sync_name.is_empty()
            || !e.col_provider_name.is_empty()
            || !e.row_provider_name.is_empty()
        {
            self.ind(d + 1);
            self.w("view");
            if e.in_view {
                self.w(" in_view");
            }
            if e.view_section {
                self.w(" section_block");
            }
            if let Some(o) = e.overlay_written_in {
                self.w(" overlay_in");
                self.loc(a[o.idx()].loc);
            }
            self.w(&format!(" tree={} om={}", e.tree_rows_name, e.object_model_name));
            self.loc(e.object_model_loc);
            self.w(&format!(" section={}", e.section_role));
            self.loc(e.section_loc);
            self.w(&format!(" first={} labels={} cols={}", e.section_first as i32, e.section_labels, e.table_columns_given as i32));
            self.names("names", &e.table_column_names);
            self.loc(e.table_columns_loc);
            self.w(&format!(" sync={}", e.sync_name));
            self.loc(e.sync_loc);
            self.w(&format!(" colp={}", e.col_provider_name));
            self.loc(e.col_provider_loc);
            self.w(&format!(" rowp={}", e.row_provider_name));
            self.loc(e.row_provider_loc);
            self.w("\n");
        }
        if e.cal_month.is_some() || e.cal_year.is_some() {
            self.ind(d + 1);
            self.w("cal ");
            self.expr(e.cal_month.as_deref());
            self.w(" ");
            self.expr(e.cal_year.as_deref());
            self.w("\n");
        }
        for x in &e.props {
            self.assignment(d + 1, "p", x);
        }
        for x in &e.material {
            self.assignment(d + 1, "m", x);
        }
        for h in &e.handlers {
            self.ind(d + 1);
            self.w(&format!("h {}", h.name));
            if h.has_param_list {
                self.names("params", &h.param_names);
            }
            if h.from_derived {
                self.w(" from_derived");
            }
            if h.function_value {
                self.w(" function_value");
            }
            if h.link_watch {
                self.w(" link_watch");
            }
            if h.merged {
                self.w(" merged");
            }
            if !h.watch_prop.is_empty() {
                self.w(&format!(" watch={}", h.watch_prop));
            }
            if h.is_native {
                self.w(" native=");
                self.str(&h.native);
            }
            self.loc(h.loc);
            self.w(" ");
            self.block(&h.body.stmts);
            self.w("\n");
        }
        for p in &e.block_props {
            self.prop(d + 1, p);
        }
        for f in &e.local_func_decls {
            self.func(d + 1, f);
        }
        for s in &e.states {
            self.ind(d + 1);
            self.w(&format!("state {}", s.name));
            if let Some(w) = &s.when {
                self.w(" when=");
                self.expr(Some(w));
            }
            for c in &s.changes {
                self.w(&format!(" {}=", c.path.join(".")));
                self.expr(c.value.as_deref());
            }
            for an in &s.r#in {
                self.w(" in:");
                self.paths(&an.targets);
            }
            for an in &s.out {
                self.w(" out:");
                self.paths(&an.targets);
            }
            self.w("\n");
        }
        for an in &e.animates {
            self.ind(d + 1);
            self.w("animate");
            self.paths(&an.targets);
            self.w("\n");
        }
        for &c in &e.children {
            self.element(d + 1, c);
        }
    }

    fn component(&mut self, c: &Component) {
        self.w(&format!("component {} : {}", c.name, c.base));
        if c.imported {
            self.w(" imported");
        }
        if !c.state_enum.is_empty() {
            self.w(&format!(" state_enum={}", c.state_enum));
        }
        self.w(&format!(" header={} dir=", c.header));
        self.str(&c.dir);
        self.names("ancestors", &c.ancestors);
        self.loc(c.loc);
        self.w("\n");
        for p in &c.props {
            self.prop(1, p);
        }
        for k in &c.callbacks {
            self.signal(1, k);
        }
        for f in &c.funcs {
            self.func(1, f);
        }
        for s in &c.slots {
            self.w(&format!("  slot {} holder={} click={}\n", s.name, s.holder, s.click_fn));
        }
        for i in &c.consts {
            let v = if i.has_value { i.value.to_string() } else { "-".into() };
            self.w(&format!("  const {}={v}\n", i.name));
        }
        if let Some(r) = c.root {
            self.element(1, r);
        }
    }

    fn file(&mut self, f: &File) {
        self.w("headers");
        for h in &f.headers {
            self.w(&format!(" {h}"));
        }
        self.w("\n");
        for b in &f.natives {
            self.w(&format!("native {} ", b.line));
            self.str(&b.text);
            self.w("\n");
        }
        self.w("native-text ");
        self.str(&f.native);
        self.w("\n");
        for u in &f.unused_components {
            self.w(&format!("unused {}", u.id));
            self.loc(u.begin);
            self.loc(u.end);
            self.w("\n");
        }
        for e in &f.enums {
            self.w(&format!("enum {}{}{}", e.name, if e.imported { " imported" } else { "" }, if e.states { " states" } else { "" }));
            for i in &e.items {
                self.w(&format!(" {}", i.name));
            }
            self.w("\n");
        }
        for s in &f.structs {
            self.w(&format!("struct {}{}", s.name, if s.imported { " imported" } else { "" }));
            for x in &s.fields {
                self.w(&format!(" {}:{}", x.name, type_name(&x.ty)));
            }
            self.w("\n");
        }
        for g in &f.globals {
            self.w(&format!("global {}{}", g.name, if g.imported { " imported" } else { "" }));
            if let Some(to) = &g.native_to {
                self.w(" native_to=");
                self.str(to);
            }
            self.w("\n");
            for p in &g.props {
                self.prop(1, p);
            }
            for k in &g.signals {
                self.signal(1, k);
            }
            for func in &g.funcs {
                self.func(1, func);
            }
        }
        for n in &f.native_types {
            let base = if n.base.is_empty() { String::new() } else { format!(" base={}", n.base) };
            self.w(&format!("native-type {}{}{}{base}\n", n.name, if n.imported { " imported" } else { "" }, if n.object { " object" } else { "" }));
        }
        for n in &f.native_elements {
            self.w(&format!("native-element {} : {}{}\n", n.name, n.base, if n.imported { " imported" } else { "" }));
        }
        for c in &f.components {
            self.component(c);
        }
    }
}

// ---- --dump-sema: what sema's checker decided, after the File's dump ----
// A pointer prints as what it points to: {e3} f.enums[3], {s1} f.structs[1], {b2} a value
// type, {r0} a regex struct, {c4} f.components[4], {n0} f.native_types[0], {g1}
// f.globals[1]; an element as its place. Grows with each slice of the checker rdilc ports
// (DECISIONS.md D14). The twin of dil_dump_load.cpp's sema().

/// What only check() decides (a global's derived and inputs, a function's reads),
/// printed: check() is ported (slice 2, 2026-12-06).
const CHECKED: bool = true;

impl Dump<'_> {
    fn ty(&mut self, t: &Type) {
        fn inner(d: &mut Dump, what: &str, e: &Option<std::rc::Rc<Type>>) {
            d.w(&format!("{what}<"));
            match e {
                Some(e) => d.ty(e),
                None => d.w("?"),
            }
            d.w(">");
        }
        let idx = |i: Option<usize>| i.map_or(-1, |i| i as i64);
        match t.kind {
            TypeKind::List => inner(self, "list", &t.elem),
            TypeKind::Model => inner(self, "model", &t.elem),
            TypeKind::Table => inner(self, "table", &t.elem),
            TypeKind::Tree => inner(self, "tree", &t.elem),
            TypeKind::Map => {
                self.w("map<");
                match &t.key {
                    Some(k) => self.ty(k),
                    None => self.w("?"),
                }
                self.w(",");
                match &t.elem {
                    Some(e) => self.ty(e),
                    None => self.w("?"),
                }
                self.w(">");
            }
            TypeKind::Named => self.w(&format!("named:{}", t.name)),
            TypeKind::Element => self.w(&format!("element:{}", t.name)),
            TypeKind::Enum => self.w(&format!("{}{{e{}}}", t.name, idx(t.en.map(|e| e.idx())))),
            TypeKind::Struct => {
                use crate::sema::builtins::{BUILTIN_BASE, DM_ITEM_BASE, REGEX_BASE};
                let at = match t.st {
                    None => "-".to_string(),
                    Some(s) if s.0 >= BUILTIN_BASE => format!("b{}", s.0 - BUILTIN_BASE),
                    // dilc's live in a cache of its own, which its dump names as none of these
                    Some(s) if s.0 >= DM_ITEM_BASE => "-".to_string(),
                    Some(s) if s.0 >= REGEX_BASE => format!("r{}", s.0 - REGEX_BASE),
                    Some(s) => format!("s{}", s.0),
                };
                self.w(&format!("{}{{{at}}}", t.name));
            }
            TypeKind::Native => self.w(&format!("{}{{n{}}}", t.name, idx(t.nt.map(|n| n.idx())))),
            TypeKind::Handle => {
                self.w(&format!("{}{{", t.name));
                if let Some(c) = t.comp {
                    self.w(&format!("c{}", c.0));
                } else if let Some(b) = t.tmpl {
                    self.w("t");
                    self.loc(self.a[b.idx()].loc);
                    self.w(&format!(" o{}", idx(t.owner.map(|c| c.idx()))));
                } else {
                    self.w("item");
                }
                self.w("}");
            }
            _ => self.w(&type_name(t)),
        }
    }

    fn global_ref(&mut self, g: (GlobalId, i32)) {
        self.w(&format!("g{}.{}", g.0.0, g.1));
    }

    fn sema_params(&mut self, ps: &[Param]) {
        self.w("(");
        for (i, p) in ps.iter().enumerate() {
            if i > 0 {
                self.w(",");
            }
            self.w(&format!("{}:", p.name));
            self.ty(&p.ty);
        }
        self.w(")");
    }

    fn sema(&mut self, f: &File, infos: &[crate::sema::info::Info]) {
        self.w("sema\n");
        for (i, e) in f.enums.iter().enumerate() {
            self.w(&format!("s-enum {i} {}{}", e.name, if e.builtin { " builtin" } else { "" }));
            for it in &e.items {
                self.w(&format!(" {}={}", it.name, it.value));
            }
            self.w("\n");
        }
        for (i, s) in f.structs.iter().enumerate() {
            self.w(&format!("s-struct {i} {}", s.name));
            for x in &s.fields {
                self.w(&format!(" {}:", x.name));
                self.ty(&x.ty);
            }
            self.w("\n");
        }
        for (i, g) in f.globals.iter().enumerate() {
            self.w(&format!("s-global {i} {}\n", g.name));
            for (k, p) in g.props.iter().enumerate() {
                self.w(&format!("  prop {}:", p.name));
                self.ty(&p.ty);
                if CHECKED && p.derived {
                    self.w(" derived");
                }
                if CHECKED && k < g.inputs.len() && !g.inputs[k].is_empty() {
                    self.w(" in=[");
                    for (j, &x) in g.inputs[k].iter().enumerate() {
                        if j > 0 {
                            self.w(",");
                        }
                        self.global_ref(x);
                    }
                    self.w("]");
                }
                if CHECKED && k < g.platform_inputs.len() && !g.platform_inputs[k].is_empty() {
                    let v: Vec<String> = g.platform_inputs[k].iter().map(|x| x.to_string()).collect();
                    self.w(&format!(" plat=[{}]", v.join(",")));
                }
                self.w("\n");
            }
            for k in &g.signals {
                self.w(&format!("  signal {}", k.name));
                self.sema_params(&k.params);
                self.w("\n");
            }
            for func in &g.funcs {
                self.w(&format!("  fn {}", func.name));
                self.sema_params(&func.params);
                self.w(" -> ");
                self.ty(&func.ret);
                if !func.param_used.is_empty() {
                    self.w(" used=");
                    for &u in &func.param_used {
                        self.w(if u { "1" } else { "0" });
                    }
                }
                if func.key_reads {
                    let n = func.notify_signal.map_or_else(|| "-".to_string(), |k| g.signals[k.index as usize].name.clone());
                    self.w(&format!(" key={} notify={n}", func.key_param));
                }
                if CHECKED && !func.global_inputs.is_empty() {
                    self.w(" gin=[");
                    for (j, &x) in func.global_inputs.iter().enumerate() {
                        if j > 0 {
                            self.w(",");
                        }
                        self.global_ref(x);
                    }
                    self.w("]");
                }
                self.w("\n");
            }
        }
            for info in infos {
            self.info(f, info);
        }
    }

    // ---- each component's Info: what the checker decided for the emitter ----
    // A pointer prints as dilc's dump prints it: an element as x<i> (its place in
    // Info::elements), r<i> (a repeated block) or ?<kind>@line:col; a declaration by its
    // name and line:col; a global as g<i>, a component as c<i>.

    fn at(&mut self, l: Loc) {
        self.w(&format!("@{}:{}", l.line, l.col));
    }

    fn eref(&mut self, info: &crate::sema::info::Info, e: Option<ElemId>) {
        let Some(e) = e else {
            self.w("-");
            return;
        };
        if let Some(i) = info.elements.iter().position(|&x| x == e) {
            self.w(&format!("x{i}"));
            return;
        }
        if let Some(i) = info.repeats.iter().position(|&x| x == e) {
            self.w(&format!("r{i}"));
            return;
        }
        let el = &self.a[e.idx()];
        let (k, l) = (el.kind.clone(), el.loc);
        self.w(&format!("?{k}"));
        self.at(l);
    }

    fn erefs(&mut self, info: &crate::sema::info::Info, v: &[ElemId]) {
        self.w("[");
        for (i, &e) in v.iter().enumerate() {
            if i > 0 {
                self.w(",");
            }
            self.eref(info, Some(e));
        }
        self.w("]");
    }

    fn pref(&mut self, f: &File, p: Option<PropRef>) {
        let Some(p) = p else {
            self.w("-");
            return;
        };
        let d = crate::sema::members::prop_decl(f, p);
        let (n, l) = (d.name.clone(), d.loc);
        self.w(&n);
        self.at(l);
    }

    fn sref(&mut self, s: Option<crate::sema::SpecRef>) {
        self.w(s.map_or("-", |s| s.name));
    }

    fn fref(&mut self, f: &File, r: Option<FuncRef>) {
        let n = r.map_or("-".to_string(), |r| crate::sema::members::func_decl(f, r).name.clone());
        self.w(&n);
    }

    fn gref(&mut self, g: Option<GlobalId>) {
        match g {
            Some(g) => self.w(&format!("g{}", g.idx())),
            None => self.w("-"),
        }
    }

    fn stref(&mut self, f: &File, st: StateRef) {
        let d = &f.elem(st.elem).states[st.index as usize];
        let (n, l) = (d.name.clone(), d.loc);
        self.w(&n);
        self.at(l);
    }

    fn ints(&mut self, v: &[i32]) {
        let t: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        self.w(&format!("[{}]", t.join(",")));
    }

    fn words(&mut self, v: &[u64]) {
        let t: Vec<String> = v.iter().map(|x| format!("{x:x}")).collect();
        self.w(&format!("[{}]", t.join(",")));
    }

    fn flag(&mut self, b: bool, w: &str) {
        if b {
            self.w(&format!(" {w}"));
        }
    }

    fn num(&mut self, v: i32, dflt: i32, w: &str) {
        if v != dflt {
            self.w(&format!(" {w}={v}"));
        }
    }

    fn slot(&mut self, f: &File, info: &crate::sema::info::Info, i: usize, s: &crate::sema::info::Slot) {
        self.w(&format!("  slot {i} index={} level={}", s.index, s.level));
        self.flag(s.is_scale, "scale");
        self.flag(s.is_bounds, "bounds");
        self.flag(s.is_scroll, "scroll");
        self.flag(s.is_enabled, "enabled");
        self.flag(s.is_shown, "shown");
        self.flag(s.is_poll, "poll");
        if let Some(b) = &s.through_base {
            self.w(" through_base=");
            self.expr(Some(b));
        }
        self.num(s.through_what as i32, 0, "through_what");
        self.flag(s.through_window, "through_window");
        if !s.through_getter.is_empty() {
            self.w(" through_getter=");
            self.str(&s.through_getter);
        }
        if s.through_base.is_some() {
            self.w(" through_type=");
            self.ty(&s.through_type);
        }
        self.flag(s.is_prop, "prop");
        self.flag(s.self_read, "self_read");
        self.flag(s.derived, "derived");
        self.flag(s.geometry, "geometry");
        self.flag(s.source, "source");
        self.flag(s.breakable, "breakable");
        self.flag(s.is_global, "global");
        self.flag(s.is_keyed, "keyed");
        if s.keyed_global.is_some() {
            self.w(" keyed_global=");
            self.gref(s.keyed_global);
        }
        if s.keyed_func.is_some() {
            self.w(" keyed_func=");
            self.fref(f, s.keyed_func);
        }
        if let Some(k) = &s.keyed_key_expr {
            self.w(" keyed_key=");
            self.expr(Some(k));
        }
        self.flag(s.is_language, "language");
        self.flag(s.is_platform, "platform");
        self.num(s.platform_prop, -1, "platform_prop");
        self.flag(s.is_bind, "bind");
        self.flag(s.is_count, "count");
        self.flag(s.is_index, "index");
        self.flag(s.is_state_set, "state_set");
        self.flag(s.is_motion, "motion");
        self.flag(s.is_row, "row");
        self.num(s.row_field, -1, "row_field");
        self.flag(s.is_block_prop, "block_prop");
        self.flag(s.is_model_rev, "model_rev");
        self.flag(s.is_created, "created");
        self.num(s.sf_what as i32, 0, "sf_what");
        self.num(s.state_ov, -1, "state_ov");
        self.num(s.machine, -1, "machine");
        if !s.name.is_empty() {
            self.w(" name=");
            self.str(&s.name);
        }
        self.num(s.anchor_ov, -1, "anchor_ov");
        self.num(s.parent_ov, -1, "parent_ov");
        if s.prop.is_some() {
            self.w(" p=");
            self.pref(f, s.prop);
        }
        if s.elem.is_some() {
            self.w(" e=");
            self.eref(info, s.elem);
        }
        if let Some((e, k)) = s.assign {
            self.w(" a=");
            match info.elements.iter().position(|&x| x == e) {
                Some(i) => self.w(&format!("x{i}.p{k}")),
                None => {
                    let n = self.a[e.idx()].props[k as usize].name.clone();
                    self.w(&format!("?{n}"));
                }
            }
        }
        if s.global.is_some() {
            self.w(" g=");
            self.gref(s.global);
        }
        if s.poll_spec.is_some() {
            self.w(" poll_spec=");
            self.sref(s.poll_spec);
        }
        if s.poll_prop.is_some() {
            self.w(" poll_prop=");
            self.pref(f, s.poll_prop);
        }
        if !s.changed_handlers.is_empty() {
            self.w(" changed=");
            self.ints(&s.changed_handlers);
        }
        self.num(s.global_prop, -1, "global_prop");
        if !s.deps.is_empty() {
            self.w(" deps=");
            self.ints(&s.deps);
        }
        if !s.geo_reads.is_empty() {
            self.w(" geo=[");
            for (k, g) in s.geo_reads.iter().enumerate() {
                if k > 0 {
                    self.w(",");
                }
                self.eref(info, g.elem);
                self.w(&format!(":{}{}{}", g.what as i32, if g.of_parent { "P" } else { "" }, if g.watch_only { "W" } else { "" }));
            }
            self.w("]");
        }
        if !s.geo_deps.is_empty() {
            self.w(" geo_deps=");
            self.ints(&s.geo_deps);
        }
        if !s.prop_reads.is_empty() {
            self.w(" prop_reads=[");
            for (k, (e, n)) in s.prop_reads.iter().enumerate() {
                if k > 0 {
                    self.w(",");
                }
                self.eref(info, Some(*e));
                self.w(&format!(".{n}"));
            }
            self.w("]");
        }
        if !s.implicit_reads.is_empty() {
            self.w(" implicit=");
            self.erefs(info, &s.implicit_reads);
        }
        if !s.enabled_reads.is_empty() {
            self.w(" enabled_reads=");
            self.erefs(info, &s.enabled_reads);
        }
        if !s.shown_reads.is_empty() {
            self.w(" shown_reads=");
            self.erefs(info, &s.shown_reads);
        }
        if !s.poll_reads.is_empty() {
            self.w(" poll_reads=[");
            for (k, (e, sp)) in s.poll_reads.iter().enumerate() {
                if k > 0 {
                    self.w(",");
                }
                self.eref(info, Some(*e));
                self.w(".");
                self.sref(Some(*sp));
            }
            self.w("]");
        }
        if !s.created_reads.is_empty() {
            self.w(" created_reads=");
            self.erefs(info, &s.created_reads);
        }
        for t in &s.through_reads {
            self.w(" through{");
            self.str(&t.key);
            self.w(" ");
            match &t.base {
                Some(b) => self.expr(Some(b)),
                None => self.w("-"),
            }
            self.w(&format!(" {}{} ", t.what as i32, if t.window { " window" } else { "" }));
            self.str(&t.getter);
            self.w(" ");
            self.ty(&t.ty);
            self.w("}");
        }
        self.w("\n");
    }

    fn info(&mut self, f: &File, info: &crate::sema::info::Info) {
        let (ci, cname) = match info.comp {
            Some(c) => (c.idx() as i64, f.components[c.idx()].name.clone()),
            None => (-1, "-".into()),
        };
        self.w(&format!(
            "info c{ci} {cname} words={} passes={} bounds={} a11y={} state_set={} transitions={} language={}",
            info.words,
            info.passes,
            info.bounds_slot,
            info.any_a11y_name as i32,
            info.state_set_slot,
            info.transitions as i32,
            info.language_slot
        ));
        if info.state_prop.is_some() {
            self.w(" state_prop=");
            self.pref(f, info.state_prop);
        }
        self.w("\n");
        for (i, &e) in info.elements.iter().enumerate() {
            let el = &self.a[e.idx()];
            let id = if el.id.is_empty() { String::new() } else { format!(" #{}", el.id) };
            let (line, l) = (format!("  x{i} {}{id} var={} index={}", el.kind, el.var, el.index), el.loc);
            self.w(&line);
            self.loc(l);
            self.w("\n");
        }
        for (i, &e) in info.repeats.iter().enumerate() {
            let el = &self.a[e.idx()];
            let (line, l) = (format!("  r{i} {}", el.kind), el.loc);
            self.w(&line);
            self.loc(l);
            self.w("\n");
        }
        for (i, s) in info.slots.iter().enumerate() {
            self.slot(f, info, i, s);
        }
        self.w("  order=");
        self.ints(&info.order);
        self.w("\n");
        for (i, m) in info.masks.iter().enumerate() {
            self.w(&format!("  mask {i}="));
            self.words(m);
            self.w("\n");
        }
        self.w("  layout_mask=");
        self.words(&info.layout_mask);
        self.w(" geom_read_mask=");
        self.words(&info.geom_read_mask);
        self.w(" a11y_name_mask=");
        self.words(&info.a11y_name_mask);
        self.w("\n");
        for (i, m) in info.level_masks.iter().enumerate() {
            self.w(&format!("  level_mask {i}="));
            self.words(m);
            self.w("\n");
        }
        for m in &info.measure_watch {
            self.w("  measure ");
            self.eref(info, m.elem);
            self.w(" readers=");
            self.ints(&m.readers);
            self.w("\n");
        }
        for &func in &info.later {
            self.w("  later ");
            self.fref(f, Some(func));
            self.w("\n");
        }
        for (i, a) in info.anims.iter().enumerate() {
            self.w(&format!("  anim {i} e="));
            self.eref(info, a.elem);
            self.w(" spec=");
            self.sref(a.spec);
            self.w(" p=");
            self.pref(f, a.prop);
            self.w(" own=");
            match a.own {
                Some(r) => self.at(crate::sema::anim_states::anim_decl_loc(f, r)),
                None => self.w("-"),
            }
            for &(st, r) in &a.ins {
                self.w(" in=");
                self.stref(f, st);
                self.w("/");
                self.at(crate::sema::anim_states::anim_decl_loc(f, r));
            }
            for &(st, r) in &a.outs {
                self.w(" out=");
                self.stref(f, st);
                self.w("/");
                self.at(crate::sema::anim_states::anim_decl_loc(f, r));
            }
            self.w(&format!(" ov={} var={} behavior=", a.ov, a.var));
            self.eref(info, a.behavior);
            self.w(" inst=");
            self.pref(f, a.inst);
            self.w(" held_by=");
            self.ints(&a.held_by);
            self.w("\n");
        }
        for (i, o) in info.overrides.iter().enumerate() {
            self.w(&format!("  ov {i} e="));
            self.eref(info, o.elem);
            self.w(" spec=");
            self.sref(o.spec);
            self.w(" p=");
            self.pref(f, o.prop);
            self.w(" inst=");
            self.pref(f, o.inst);
            self.w(&format!(" machine={}", o.machine));
            for &(st, ch) in &o.values {
                self.w(" v=");
                self.stref(f, st);
                self.w("/");
                let l = f.elem(ch.state.elem).states[ch.state.index as usize].changes[ch.index as usize].loc;
                self.at(l);
            }
            self.w(&format!(" slot={} anim={} own_slot={}", o.slot, o.anim, o.own_slot));
            self.flag(o.rest_bound, "rest_bound");
            if !o.rest_var.is_empty() {
                self.w(&format!(" rest_var={}", o.rest_var));
            }
            self.flag(o.snapshot, "snapshot");
            self.flag(o.leave_keep, "leave_keep");
            self.flag(o.deferred, "deferred");
            self.w("\n");
        }
        for (i, o) in info.anchor_ovs.iter().enumerate() {
            self.w(&format!("  aov {i} e="));
            self.eref(info, o.elem);
            self.w(&format!(" machine={} slot={}", o.machine, o.slot));
            for (st, edges) in &o.sets {
                self.w(" set=");
                self.stref(f, *st);
                self.w("[");
                for (k, ed) in edges.iter().enumerate() {
                    if k > 0 {
                        self.w(",");
                    }
                    self.eref(info, ed.target);
                    self.w(&format!(":{}", ed.line as i32));
                }
                self.w("]");
            }
            self.w("\n");
        }
        for (i, o) in info.parent_ovs.iter().enumerate() {
            self.w(&format!("  pov {i} e="));
            self.eref(info, o.elem);
            self.w(&format!(" machine={} slot={}", o.machine, o.slot));
            for &(st, e) in &o.parents {
                self.w(" parent=");
                self.stref(f, st);
                self.w("/");
                self.eref(info, Some(e));
            }
            for &(n, e) in &o.routes {
                self.w(&format!(" route={n}/"));
                self.eref(info, Some(e));
            }
            self.w("\n");
        }
        for (i, m) in info.machines.iter().enumerate() {
            self.w(&format!("  machine {i} owner="));
            self.eref(info, m.owner);
            self.w(&format!(" enum={} prefix={} prop_index={} p=", m.enum_name, m.prefix, m.prop_index));
            self.pref(f, m.prop);
            self.w(&format!(" set_slot={}", m.set_slot));
            self.flag(m.track, "track");
            self.flag(m.scripts, "scripts");
            self.w(" transitions=");
            self.erefs(info, &m.transitions);
            self.w(" trans=");
            self.ints(&m.trans);
            self.w(" initial=[");
            for (k, s) in m.initial.iter().enumerate() {
                if k > 0 {
                    self.w(",");
                }
                self.str(s);
            }
            self.w("]\n");
        }
        for (i, t) in info.trans.iter().enumerate() {
            self.w(&format!("  trans {i} e="));
            self.eref(info, t.elem);
            self.w(&format!(" machine={} from=", t.machine));
            self.ints(&t.from);
            self.w(" to=");
            self.ints(&t.to);
            self.flag(t.from_any, "from_any");
            self.flag(t.to_any, "to_any");
            self.w(" held=");
            self.ints(&t.held);
            self.w(" deferred=");
            self.ints(&t.deferred);
            for sc in &t.scripts {
                self.w(&format!(" script={sc}"));
            }
            self.w("\n");
        }
        for (i, c) in info.connections.iter().enumerate() {
            self.w(&format!("  conn {i} sender={} from=", c.sender as i32));
            match c.from {
                Some(x) => self.w(&format!("c{}", x.idx())),
                None => self.w("-"),
            }
            self.w(" e=");
            self.eref(info, c.elem);
            self.w(" g=");
            self.gref(c.global);
            self.w(&format!(" signal={} fn=", c.signal));
            self.fref(f, c.r#fn);
            self.flag(c.with_sender, "with_sender");
            self.w(&format!(" fwd_own={} fwd_global=", c.fwd_own));
            self.gref(c.fwd_global);
            self.w(&format!(" fwd_global_sig={}\n", c.fwd_global_sig));
        }
        let mut gs: Vec<i32> = info.global_slots.values().copied().collect();
        let mut ks: Vec<i32> = info.keyed_slots.values().copied().collect();
        gs.sort();
        ks.sort();
        self.w("  global_slots=");
        self.ints(&gs);
        self.w(" keyed_slots=");
        self.ints(&ks);
        let ps: Vec<String> = info.platform_slots.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        self.w(&format!(" platform_slots=[{}]\n", ps.join(",")));
    }

}

/// `--dump-sema`: what sema's checker decided, as the bytes dilc would print.
pub fn dump_sema(file: &File, infos: &[crate::sema::info::Info]) -> Vec<u8> {
    let mut d = Dump { out: String::new(), a: &file.elements, file };
    d.sema(file, infos);
    source_bytes(&d.out)
}

/// The dump of `file`, as the bytes dilc would print (a stand-in back as its byte).
pub fn dump_load(file: &File) -> Vec<u8> {
    let mut d = Dump { out: String::new(), a: &file.elements, file };
    d.file(file);
    source_bytes(&d.out)
}
