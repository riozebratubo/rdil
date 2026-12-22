//! `property alias caption: heading.text` (dil_sema.cpp 22597..22737): resolve_alias().

use super::assignment::instance_prop_at;
use super::element_tables::find_spec;
use super::elements::{is_container, kind_of};
use super::functions::Written;
use super::lookup::find_id;
use super::members::comp_prop;
use super::run::Sema;
use super::tail::unreadable_sink;
use super::Sink;
use crate::ast::*;

impl Sema<'_> {
    /// Works out what an alias points at, what type that makes it, and whether it can be
    /// written: an element's own property and an instance's can, resolved geometry cannot,
    /// because layout decides that.
    pub fn resolve_alias(&mut self, f: &mut File, c: CompId, pi: usize) {
        let ci = c.idx();
        let root = f.components[ci].root;
        let (obj, name, loc) = {
            let p = &f.components[ci].props[pi];
            (p.alias_obj.clone(), p.name.clone(), p.loc)
        };
        let on = if obj == f.components[ci].name || root.is_some_and(|r| f.elem(r).has_id(&obj)) { root } else { find_id(f, self.info(), &obj, None) };
        let Some(on) = on else {
            self.d.error(loc, format!("no element with id '{obj}' for alias '{name}'"));
            return;
        };
        if f.elem(on).owning_repeat.is_some() {
            self.d.error(loc, format!("'{obj}' is inside a repeated block, and there is one of it per copy, so a single alias cannot name it"));
            return;
        }
        f.components[ci].props[pi].alias_elem = Some(on);
        let (is_default, n) = {
            let p = &f.components[ci].props[pi];
            (p.is_default, p.alias_prop.clone())
        };
        let kind = kind_of(f, f.elem(on)).to_string();

        // `default property alias content: body.children`: not a value, but the place an
        // instance's children go.
        if is_default || n == "children" {
            if !is_default {
                self.d.error(loc, "'children' is not a value; only `default property alias` names it, to say where an instance's children go");
                return;
            }
            if n != "children" {
                self.d.error(loc, "a `default property alias` points at a container's children, as in default property alias content: body.children");
                return;
            }
            if f.elem(on).instance_of.is_some() || !is_container(&kind) {
                self.d.error(loc, format!("'{obj}' is not a container, so children cannot be put in it"));
                return;
            }
            if kind == "ScrollView" {
                self.d.error(loc, "a ScrollView holds exactly one child, so it cannot be where an instance's children go; put a layout inside it");
                return;
            }
            if f.components[ci].default_container.is_some() {
                self.d.error(loc, format!("'{}' already has a default property", f.components[ci].name));
                return;
            }
            let comp = &mut f.components[ci];
            comp.default_container = Some(on);
            comp.default_kind = kind;
            let p = &mut comp.props[pi];
            p.readonly = true;
            p.ty = Type::default();
            return;
        }

        // An instance's own property.
        if let Some(ic) = f.elem(on).instance_of
            && let Some(ipi) = instance_prop_at(f, on, &n)
        {
            let ip = &f.components[ic.idx()].props[ipi];
            let (ty, readonly) = (ip.ty.clone(), ip.readonly || (ip.derived && ip.linked.is_none()));
            let p = &mut f.components[ci].props[pi];
            p.alias_inst = Some(comp_prop(ic, ipi));
            p.ty = ty;
            // (One side of a `<=>` inside the instance is a binding too, but its setter gives
            // the value to the other side, as `id.v = 1` does.)
            p.readonly = p.readonly || readonly;
            return;
        }

        // Resolved geometry and content size: readable, never writable.
        if n == "implicitWidth" || n == "implicitHeight" {
            // Content size is measured on demand and needs the frame to measure in, which an
            // accessor called from outside has no way to have.
            self.d.error(loc, format!("'{n}' is measured when something asks for it, so it cannot be aliased; read {obj}.{n} in a binding"));
            return;
        }
        let geom = match n.as_str() {
            "x" => b'x',
            "y" => b'y',
            "width" => b'w',
            "height" => b'h',
            _ => 0,
        };
        if geom != 0 {
            let p = &mut f.components[ci].props[pi];
            p.alias_geom = geom;
            p.ty = Type::of(TypeKind::Real);
            p.readonly = true;
            return;
        }
        if f.elem(on).instance_of.is_none() && kind == "ScrollView" && n == "offset" {
            let p = &mut f.components[ci].props[pi];
            p.alias_geom = b'o';
            p.ty = Type::of(TypeKind::Real);
            return;
        }

        let Some(spec) = find_spec(&kind, &n) else {
            self.d.error(loc, format!("'{obj}' has no property '{n}' to alias"));
            return;
        };
        // What a read or a handler's write refuses, an alias refuses too: its getter and
        // setter are a read and a write (dilc review 2026-10-21c #1). An enum with a family
        // is aliased as its word, as it is read.
        if spec.sink == Sink::Accepted || spec.sink == Sink::ImageDecode {
            self.d.error(loc, format!("'{n}' cannot be aliased: DIL accepts it as written on the element, but keeps no value for it while running"));
            return;
        }
        if unreadable_sink(spec.sink) {
            self.d.error(loc, format!("'{n}' only takes a literal, so it cannot be aliased"));
            return;
        }
        if spec.sink == Sink::Size {
            self.d.error(
                loc,
                format!("'{n}' is a size, which is a fraction and an offset rather than one value; alias what feeds it, or read {obj}.{n} directly"),
            );
            return;
        }
        let p = &mut f.components[ci].props[pi];
        p.alias_spec = Some(spec);
        p.ty = Type::of(spec.ty);
        // Writing it replaces whatever binding it has, exactly as a handler's assignment does,
        // so it needs the same slot and the same broken bit.
        if !p.readonly {
            self.written.push(Written { stmt_loc: None, elem: on, spec });
        }
    }
}
