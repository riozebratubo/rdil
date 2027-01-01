//! Material's attached properties and ComboBox roles (dil_sema.cpp 15177..15500):
//! material_name(), material_provider(), material_palette_colour(), material_pre_pass(),
//! bar_ink(), material_read(), roles_project().
//!
//! `Material.accent`, `.foreground`, `.background`, `.primary`, `.theme` and
//! `.elevation` are attached properties that inherit down the item tree. Here that is worked
//! out at compile time, within one file (a component boundary is crossed only when the
//! component declares the property and forwards it):
//!   * a write on an element that has no such property of its own is kept in
//!     Element::material and built as nothing;
//!   * an instance of a component that declares the property, and does not write it, is
//!     handed the value written nearest above it;
//!   * a read is the value written nearest above it, else the component's own property, else
//!     the Theme's.

use super::blocks::clone_expr;
use super::declare::{find_field, struct_decl};
use super::did_you_mean::did_you_mean;
use super::elements::{find_assignment, instance_prop};
use super::env::Env;
use super::member::material_attached;
use super::lower::declares_overlay;
use super::models::model_rev_deps;
use super::run::Sema;
use super::slots::theme_read;
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;

pub fn material_name(n: &str) -> Option<String> {
    let what = n.strip_prefix("Material.")?;
    (n.len() > 9 && material_attached(what)).then(|| what.to_string())
}

/// The write of `Material.<what>` nearest above `from`, itself included.
pub fn material_provider(f: &File, from: Option<ElemId>, what: &str) -> Option<(ElemId, usize)> {
    let name = format!("Material.{what}");
    let mut el = from;
    while let Some(x) = el {
        if let Some(i) = f.elem(x).material.iter().position(|a| a.name == name) {
            return Some((x, i));
        }
        if what == "elevation" {
            break; // not inherited (see material_pre_pass)
        }
        el = f.elem(x).parent;
    }
    None
}

fn ident(loc: Loc, name: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = name.into();
    x
}

fn member(loc: Loc, base: &str, name: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Member, loc);
    x.text = name.into();
    x.a.push(ident(loc, base));
    x
}

/// `Material.accent: Material.Teal`: a palette entry stands for its colour at the theme's
/// shade, which is what material makes of one -- 200 in a dark theme, 500 in a light one -- so it
/// becomes Material.color(Material.Teal, that).
pub fn material_palette_colour(v: &mut Expr) {
    const PALETTE: &[&str] = &[
        "Red",
        "Pink",
        "Purple",
        "DeepPurple",
        "Indigo",
        "Blue",
        "LightBlue",
        "Cyan",
        "Teal",
        "Green",
        "LightGreen",
        "Lime",
        "Yellow",
        "Amber",
        "Orange",
        "DeepOrange",
        "Brown",
        "Grey",
        "BlueGrey",
    ];
    if v.kind != ExprKind::Member || v.a.len() != 1 || v.a[0].kind != ExprKind::Ident || v.a[0].text != "Material" {
        return;
    }
    if !PALETTE.contains(&v.text.as_str()) {
        return;
    }
    let loc = v.loc;
    let mut shade = Expr::new(ExprKind::Ternary, loc);
    shade.a.push(member(loc, "Theme", "dark"));
    shade.a.push(member(loc, "Material", "Shade200"));
    shade.a.push(member(loc, "Material", "Shade500"));
    let mut call = Expr::new(ExprKind::Call, loc);
    call.text = "color".into();
    call.qual = "Material".into();
    call.object = Some(Box::new(ident(loc, "Material")));
    call.a.push(clone_expr(v));
    call.a.push(shade);
    *v = call;
}

impl Sema<'_> {
    pub fn material_pre_pass(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let mut i = 0;
            while i < f.elem(e).props.len() {
                let a = &f.elem(e).props[i];
                let what = material_name(&a.name);
                let (Some(what), true) = (what, a.value.is_some()) else {
                    i += 1;
                    continue;
                };
                let name = a.name.clone();
                if what != "theme" && what != "elevation" {
                    material_palette_colour(f.elem_mut(e).props[i].value.as_deref_mut().expect("checked"));
                }
                let a = &f.elem(e).props[i];
                let keep = Assignment { loc: a.loc, name: name.clone(), value: Some(Box::new(clone_expr(a.value.as_deref().expect("checked")))), ..Assignment::default() };
                f.elem_mut(e).material.push(keep);

                if f.elem(e).instance_of.is_some() && instance_prop(f, f.elem(e), &name).is_some() {
                    i += 1;
                    continue;
                }
                f.elem_mut(e).props.remove(i);
            }
        }

        // Then what each instance inherits, once every element's own writes are in place:
        // `info.elements` does not list a parent before its children, so doing both in one
        // walk lost a ToolBar's Material.foreground on the ToolButtons inside it whenever
        // they came first.
        for e in self.info().elements.clone() {
            let Some(ic) = f.elem(e).instance_of else { continue };
            let mut add = Vec::new();
            for p in &f.components[ic.idx()].props {
                // A component keeps its `property color Material.foreground` as
                // Material_foreground; the attached name is the dotted one.
                let mut dotted = p.name.clone();
                if dotted.starts_with("Material_") {
                    dotted.replace_range(8..9, ".");
                }
                // Elevation is the one attached value that is not inherited: a dialog
                // raised 24 does not raise the buttons in it.
                let Some(what) = material_name(&dotted) else { continue };
                if what == "elevation" || find_assignment(f.elem(e), &p.name).is_some() || find_assignment(f.elem(e), &dotted).is_some() {
                    continue;
                }
                if let Some((up, ui)) = material_provider(f, f.elem(e).parent, &what) {
                    let w = &f.elem(up).material[ui];
                    add.push(Assignment { loc: w.loc, name: dotted, value: Some(Box::new(clone_expr(w.value.as_deref().expect("a write's value")))), ..Assignment::default() });
                } else if what == "foreground"
                    && let Some(token) = self.bar_ink(f, e)
                {
                    // Nobody above wrote one: a Label or a ToolButton on a tool bar is drawn
                    // in the bar's own ink, where the style has one.
                    let loc = f.elem(e).loc;
                    add.push(Assignment { loc, name: dotted, value: Some(Box::new(theme_read(loc, token))), ..Assignment::default() });
                }
            }
            f.elem_mut(e).props.extend(add);
        }
    }

    /// The Theme colour a Label or a ToolButton standing on a ToolBar (or a LargeTopAppBar)
    /// is drawn in when no Material.foreground is written on it or above it:
    /// Theme.toolBarLabelColor, Theme.toolBarButtonColor. A style whose bars are not the
    /// page's colour (a primary-coloured bar) says there what reads on them; the bar's
    /// children had the page's ink, dark on indigo (controls audit 2026-12-31). None for
    /// anything else, for what stands in a popup written inside the bar (a Dialog under a
    /// ToolButton is its own surface), and for a style whose Theme has no such colour.
    fn bar_ink(&self, f: &File, e: ElemId) -> Option<&'static str> {
        const POPUPS: &[&str] = &["Menu", "Dialog", "MessageDialog", "Popup", "Drawer", "FileDialog", "FolderDialog", "ColorDialog", "Window", "ToolTip", "BottomSheet"];
        let of = f.elem(e).instance_of;
        let token = if self.based_on(f, of, "Label") {
            "toolBarLabelColor"
        } else if self.based_on(f, of, "ToolButton") || self.based_on(f, of, "DelayToolButton") {
            "toolBarButtonColor"
        } else {
            return None;
        };
        if !self.theme_has(f, token) {
            return None;
        }
        let mut up = f.elem(e).parent;
        while let Some(x) = up {
            let c = self.decl.components.get(&f.elem(x).kind).copied();
            if let Some(ci) = c {
                // An EditableToolBar too: its pieces had the page's ink, black on a
                // primary-coloured bar (controls audit 2027-01-01).
                if self.based_on(f, c, "ToolBar") || self.based_on(f, c, "LargeTopAppBar") || self.based_on(f, c, "EditableToolBar") {
                    return Some(token);
                }
                if declares_overlay(f, &f.components[ci.idx()]) || POPUPS.iter().any(|p| self.based_on(f, c, p)) {
                    return None;
                }
            }
            up = f.elem(x).parent;
        }
        None
    }

    /// A read of `Material.<what>`, from `from` up.
    pub fn material_read(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, from: Option<ElemId>) -> Type {
        let from = from.or_else(|| env.comp.and_then(|c| f.components[c.idx()].root));

        self.fncheck.material_depth += 1;
        if self.fncheck.material_depth > 16 {
            self.fncheck.material_depth -= 1;
            self.d.error(e.loc, format!("'Material.{}' is written in terms of itself", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }

        let result;
        if let Some((w, wi)) = material_provider(f, from, &e.text) {
            let c = clone_expr(f.elem(w).material[wi].value.as_deref().expect("a write's value"));
            let loc = e.loc;
            *e = c;
            e.loc = loc;
            result = self.check(f, e, env, Type::default());
        } else if env.comp.is_some() && self.component_prop(f, e, env, &format!("Material.{}", e.text)) {
            result = e.ty.clone();
        } else if matches!(e.text.as_str(), "accent" | "primary" | "foreground" | "background") {
            let theme = match e.text.as_str() {
                "accent" => "accentColor".to_string(),
                "primary" => "primaryColor".to_string(),
                t => t.to_string(),
            };
            let id = ident(e.loc, "Theme");
            e.a.clear();
            e.a.push(id);
            e.text = theme;
            result = self.check(f, e, env, Type::default());
        } else if e.text == "theme" {
            // Inherited from the window, as an attached property is: the theme in effect,
            // Material.Dark (1) or Material.Light (0), which ApplicationWindow's
            // Material.theme put into Theme.dark.
            let loc = e.loc;
            let mut one = Expr::new(ExprKind::Number, loc);
            one.num = 1.0;
            one.is_int = true;
            let mut zero = Expr::new(ExprKind::Number, loc);
            zero.num = 0.0;
            zero.is_int = true;
            let mut t = Expr::new(ExprKind::Ternary, loc);
            t.a.push(member(loc, "Theme", "dark"));
            t.a.push(one);
            t.a.push(zero);
            *e = t;
            result = self.check(f, e, env, Type::of(TypeKind::Int));
        } else {
            self.d.error(e.loc, format!("'Material.{}' is read where something wrote it, or where the component declares it; nothing did here", e.text));
            e.ty = Type::default();
            result = e.ty.clone();
        }
        self.fncheck.material_depth -= 1;
        result
    }

    pub fn roles_project(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        e.callee = Callee::Builtin;
        e.builtin = Builtin::Project;
        // valueRole's copy of a model textRole projects too: what is wrong with the model was
        // said for that one.
        let quiet = e.op == "quiet";
        let say = |s: &mut Sema, loc: Loc, m: String| {
            if !quiet {
                s.d.error(loc, m);
            }
        };

        let mut sub = env.clone();
        sub.length = false;
        let mt = self.check(f, &mut e.a[0], &mut sub, Type::default());
        if mt.kind == TypeKind::Unknown {
            e.ty = Type::default();
            return e.ty.clone();
        }

        // A list of rows, or a model of them -- a ListModel, the usual ComboBox model --
        // projected through the same field (a model's revision is what the binding follows,
        // as count and get do).
        if (mt.kind == TypeKind::List || mt.kind == TypeKind::Model)
            && let Some(row) = mt.elem.as_deref()
        {
            if mt.kind == TypeKind::Model {
                let mut revs = Vec::new();
                model_rev_deps(f, &e.a[0], env, &mut revs);
                if revs.is_empty() {
                    say(
                        self,
                        e.a[0].loc,
                        "a ComboBox's textRole and valueRole read a model<T> property or a ListModel of this component, whose changes they can hear".into(),
                    );
                    e.ty = Type::default();
                    return e.ty.clone();
                }
                if let Some(at) = env.slot {
                    self.slot_mut(at).deps.extend(revs);
                }
            }
            if row.kind == TypeKind::String && mt.kind == TypeKind::List {
                e.ty = mt.clone();
                return e.ty.clone();
            }
            if row.kind == TypeKind::Struct
                && let Some(st) = row.st
            {
                let sd = struct_decl(f, st);
                let fname = e.a[1].text.clone();
                if let Some(fd) = find_field(sd, &fname) {
                    if fd.ty.kind == TypeKind::Struct || fd.ty.kind == TypeKind::List {
                        let m = format!("'{}.{}' is a {}, which has no text", row.name, fd.name, type_name(&fd.ty));
                        say(self, e.a[1].loc, m);
                        e.ty = Type::default();
                        return e.ty.clone();
                    }
                    let index = sd.fields.iter().position(|x| x.name == fname).expect("found");
                    e.field = Some(FieldRef { st, index: index as u32 });
                    e.ty = Type::list_of(Type::of(TypeKind::String));
                    return e.ty.clone();
                }
                let names: Vec<String> = sd.fields.iter().map(|x| x.name.clone()).collect();
                let m = format!("'{}' has no field '{fname}'{}", row.name, did_you_mean(&fname, &names));
                self.d.error(e.a[1].loc, m);
                e.ty = Type::default();
                return e.ty.clone();
            }
        }
        say(
            self,
            e.a[0].loc,
            format!("a role picks a field of each row, so the model is a list of structs (or of strings), a ListModel or a model<T>, not {}", type_name(&mt)),
        );
        e.ty = Type::default();
        e.ty.clone()
    }
}
