//! `property alias` (dil_emit.cpp's alias_read and the alias setters). Inside its own
//! component an alias is already the thing it names (sema reads straight through), so what
//! is emitted is the getter and the setter a holder uses. An alias has no storage; its
//! getter reads the target, so unlike a property's it takes the context.

use super::{Emitter, snake};
use crate::ast::{PropDecl, TypeKind};
use crate::sema::Sink;
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// The alias an instance's property of that name is, if it is one.
    pub(super) fn inst_alias(&self, e: &crate::ast::Element, name: &str) -> bool {
        e.instance_of.is_some_and(|c| self.f.components[c.idx()].props.iter().any(|p| p.is_alias && p.name == name))
    }

    /// A holder's read of an instance's alias.
    pub(super) fn alias_read_of(&self, e: &crate::ast::Element, name: &str) -> String {
        let (v, get) = (format!("{}{}", self.scope_path(e), self.var(e)), snake(name));
        let stored = format!("{v}.try_update(cx, |k, cx| k.{get}(cx, c)).unwrap_or_default()");
        stored
    }

    pub(super) fn alias_methods(&self, o: &mut String, info: &'a Info, p: &PropDecl) {
        if p.is_default {
            return;
        }
        let f = self.prop_field(&p.name);
        let n = f.trim_start_matches("r#");
        let ty = self.rust_type(&p.ty);
        let Some(target) = p.alias_elem else {
            self.todo("an alias of nothing");
            return;
        };
        let e = self.el(target);
        let (get, set) = match (p.alias_inst, p.alias_spec) {
            (Some(inner), _) => {
                let decl = crate::sema::members::prop_decl(self.f, inner);
                let (v, name) = (self.var(e), snake(&decl.name));
                let name = name.trim_start_matches("r#");
                let read = if decl.is_alias {
                    format!("self.{v}.try_update(cx, |k, cx| k.{name}(cx, c)).unwrap_or_default()")
                } else {
                    let owned = match decl.ty.kind {
                        TypeKind::String => ".to_string()",
                        TypeKind::List | TypeKind::Map | TypeKind::Struct => ".clone()",
                        _ => "",
                    };
                    format!("self.{v}.read(cx).map(|k| k.{name}(){owned}).unwrap_or_default()")
                };
                (read, format!("        let dil_h = self.{v};\n        dil_h.try_update(cx, |k, cx| k.set_{name}(cx, c, v));\n"))
            }
            (None, Some(spec)) if p.alias_geom == 0 => {
                let it = self.item(e);
                let read = if Self::is_object(e) {
                    self.object_read(e, spec.name)
                } else if let Some(v) = self.text_input_get(e, spec).or_else(|| self.sink_read(e, spec)) {
                    v
                } else if spec.sink == Sink::ImageSrc {
                    format!("cx.tree.image({it}).map(|dil_i| dil_i.source().to_string()).unwrap_or_default()")
                } else if spec.sink == Sink::Focus {
                    format!("cx.tree.has_focus({it})")
                } else if spec.sink == Sink::Field {
                    let v = match spec.field {
                        // how big a Flickable's content is: the field holds what was written
                        "content_width" | "content_height" if matches!(self.item_kind(e), "Flickable" | "ScrollView" | "ListView" | "GridView" | "MasonryView") => format!("cx.tree.flk({it}).content_size().{}", if spec.field == "content_width" { "w" } else { "h" }),
                        f => self.side_read(e, spec).unwrap_or_else(|| self.place(e, f)),
                    };
                    match (spec.length, spec.ty) {
                        (true, _) => format!("(({v} / c.scale) as f64)"),
                        (false, TypeKind::Real) => format!("({v} as f64)"),
                        (false, TypeKind::List) if spec.elem == TypeKind::Real => format!("{v}.iter().map(|&dil_x| f64::from(dil_x)).collect::<Vec<f64>>()"),
                        (false, TypeKind::String) => format!("{v}.clone()"),
                        _ => v,
                    }
                } else if let Some(v) = Some(spec).filter(|sp| sp.sink == Sink::Poll).and_then(|sp| self.poll_place(e, sp)) {
                    // what the runtime works out and nothing writes: an editor's selection,
                    // what it can undo, how big its text is (a TextField's own are these)
                    match (spec.length, spec.ty) {
                        (true, _) => format!("((({v}) / c.scale) as f64)"),
                        (false, TypeKind::Real) => format!("(({v}) as f64)"),
                        (false, TypeKind::String) => format!("({v}).to_string()"),
                        _ => v,
                    }
                } else {
                    self.todo(&format!("an alias of `{}` ({:?})", spec.name, spec.sink))
                };
                // an enum's word as the runtime keeps it
                let word = self.enum_run_of(spec, TypeKind::String, "v".to_string());
                let mut write = if p.readonly {
                    // (no setter is written)
                    String::new()
                } else if Self::is_object(e) {
                    format!("        {}\n", self.object_write(e, spec.name, "v".to_string()))
                } else if let Some(w) = &word {
                    format!("        {{ let dil_v = {w}; {} = dil_v; }}\n", self.place(e, spec.field))
                } else if spec.sink == Sink::FxColor {
                    format!("        {} = v.u32();\n", self.place(e, spec.field))
                } else if spec.sink == Sink::ImageSrc {
                    // (reads the file; nothing when the path is the one it has)
                    format!("        cx.tree.set_image_source({it}, &v);\n")
                } else if spec.sink == Sink::Focus {
                    format!("        cx.tree.set_focus({it}, v);\n")
                } else if spec.sink == Sink::DragActive {
                    format!("        cx.tree.drag_set_active({it}, v);\n")
                } else if let Some(st) = self.text_input_write_value(e, spec) {
                    format!("        {st}\n")
                } else if spec.sink == Sink::Poll {
                    // (read only: no setter is written)
                    String::new()
                } else if spec.sink != Sink::Field {
                    format!("        {}\n", self.todo(&format!("writing an alias of `{}` ({:?})", spec.name, spec.sink)))
                } else {
                    let place = self.place(e, spec.field);
                    match (spec.length, spec.ty) {
                        (true, _) => format!("        {place} = (v as f32) * c.scale;\n"),
                        (false, TypeKind::Real) => format!("        {place} = v as f32;\n"),
                        // (kept as yes, no, or not written)
                        _ if Self::tri_state(spec) => format!("        {place} = v as i8;\n"),
                        _ => match self.value_for_field(spec, "v") {
                            Some(held) => format!("        {place} = {held};\n"),
                            None => format!("        {place} = v;\n"),
                        },
                    }
                };
                // One a state changes: the write lands in what the property goes back to, and
                // the states' slot decides what shows. One an animation moves: it heads there.
                let moved = info.overrides.iter().enumerate().find(|(_, ov)| ov.elem == Some(target) && ov.spec.is_some_and(|sp| crate::sema::same_field(sp, spec)));
                if let Some((i, ov)) = moved {
                    let g = format!("{}_g", snake(&self.comp_of(info).name));
                    let v = match &word {
                        Some(w) => w.as_str(),
                        None if spec.length => "((v as f32) * c.scale) as f64",
                        None => "v",
                    };
                    write = format!("        self.dil_rest{i} = {v};
        self.dirty.or_sparse({g}::MASKS[{g}::{}]);
", self.slot_id(&info.slots[ov.slot as usize], info));
                    let _ = writeln!(o, "    #[allow(unused_variables, clippy::all)]
    pub fn {f}(&self, cx: &mut Cx, c: &Ctx) -> {ty} {{
        {read}
    }}");
                    if !p.readonly {
                        let _ = writeln!(o, "    #[allow(unused_variables, clippy::all)]
    pub fn set_{n}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{
{write}    }}");
                    }
                    return;
                }
                if let Some(a) = self.anim_of(info, target, spec) {
                    let (av, place) = (Self::anim_var(a), self.place(e, spec.field));
                    let now = match (spec.length, spec.ty) {
                        (true, _) => format!("({av}.value() as f32) * c.scale"),
                        (false, TypeKind::Real) => format!("{av}.value() as f32"),
                        _ => format!("{av}.value()"),
                    };
                    write = format!("        {av}.to(&mut cx.tree, c, v, {});
        {place} = {now};
", self.first_value_jumps(info, self.anim_spec(a)));
                }
                // what reads the property hears of the write, and a binding it replaces is
                // not worked out again
                let g = format!("{}_g", snake(&self.comp_of(info).name));
                for a in &e.props {
                    let same = a.name == spec.name || a.spec.is_some_and(|sp| sp.sink == spec.sink && sp.field == spec.field);
                    if !same || a.slot < 0 {
                        continue;
                    }
                    let sl = &info.slots[a.slot as usize];
                    let id = self.slot_id(sl, info);
                    if sl.breakable {
                        let _ = writeln!(write, "        self.broken.set({g}::{id});");
                    }
                    let _ = writeln!(write, "        self.dirty.or_sparse({g}::MASKS[{g}::{id}]);");
                    break;
                }
                let mark = if spec.geometry { "relayout" } else { "repaint" };
                let _ = writeln!(write, "        cx.tree.{mark}({it});");
                if spec.geometry {
                    write.push_str("        self.st.layout_dirty.set(true);
");
                }
                (read, write)
            }
            // a ScrollView's offset, or what layout worked out (read only)
            (None, _) if matches!(p.alias_geom, b'o' | b'w' | b'h' | b'x' | b'y') => {
                let it = self.item(e);
                let dp = |px: String| format!("((({px}) / c.scale) as f64)");
                let frame = format!("cx.tree.frame({it})");
                let of_parent = |axis: &str| match e.parent {
                    Some(par) => format!("cx.tree.frame({}).{axis}", self.item(self.el(par))),
                    None => format!("self.st.last_bounds.{axis}"),
                };
                let read = match p.alias_geom {
                    b'o' => dp(format!("cx.tree.flk({it}).offset()")),
                    b'w' => dp(format!("{frame}.w")),
                    b'h' => dp(format!("{frame}.h")),
                    b'x' => dp(format!("{frame}.x - {}", of_parent("x"))),
                    _ => dp(format!("{frame}.y - {}", of_parent("y"))),
                };
                let write = if p.alias_geom == b'o' { format!("        cx.tree.set_scroll_offset({it}, (v as f32) * c.scale);
") } else { String::new() };
                (read, write)
            }
            _ => {
                self.todo("an alias of an element or of its geometry");
                return;
            }
        };
        let _ = writeln!(o, "    #[allow(unused_variables, clippy::all)]\n    pub fn {f}(&self, cx: &mut Cx, c: &Ctx) -> {ty} {{\n        {get}\n    }}");
        if !p.readonly && !set.is_empty() {
            let _ = writeln!(o, "    #[allow(unused_variables, clippy::all)]\n    pub fn set_{n}(&mut self, cx: &mut Cx, c: &Ctx, v: {ty}) {{\n{set}    }}");
        }
    }

    /// An editor's accessor written from a value in hand.
    fn text_input_write_value(&self, e: &'a crate::ast::Element, spec: &crate::sema::PropSpec) -> Option<String> {
        if spec.sink != Sink::Accessor || !self.is_editor(e) {
            return None;
        }
        let call = match spec.field {
            "text()" => "set_text(&v)",
            "cursor_position()" => "set_cursor_position(v)",
            "input_mask()" => "set_input_mask(&v)",
            _ => return None,
        };
        Some(format!("cx.tree.text_input_do({}, |dil_t| dil_t.{call});", self.item(e)))
    }

}
