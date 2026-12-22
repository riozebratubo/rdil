//! The inspector's side of the preview (dil_preview.cpp's format/parse_value, the panel's
//! rows, set_property and friends, --dump-a11y, the reload snapshot): a screen's
//! properties, the globals and the picked element's fields by name, through the tables
//! rdilc wrote with --hooks, so the preview edits a screen it was never compiled against
//! -- which is also what lets a reload put the values back.

use crate::preview_panel::{AccessRow, PanelRow};
use rdil_ui::a11y::{A11yTree, Node};
use rdil_ui::reflect::{self, Value, ValueType};
use rdil_ui::registry::{AnyComponent, GlobalEntry};
use rdil_ui::values::{Color, Ctx};
use rdil_ui::{Cx, ItemId};

/// A value as the panel shows it, ready to be edited and handed back.
pub fn edit_text(v: &Value) -> String {
    reflect::value_text(v)
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`, as a .dil writes them.
pub fn parse_color(text: &str) -> Option<Color> {
    let h = text.trim().strip_prefix('#').unwrap_or(text.trim());
    let n = u32::from_str_radix(h, 16).ok()?;
    let (r, g, b, a) = match h.len() {
        3 => (((n >> 8) & 0xF) * 17, ((n >> 4) & 0xF) * 17, (n & 0xF) * 17, 255),
        6 => ((n >> 16) & 0xFF, (n >> 8) & 0xFF, n & 0xFF, 255),
        8 => ((n >> 24) & 0xFF, (n >> 16) & 0xFF, (n >> 8) & 0xFF, n & 0xFF),
        _ => return None,
    };
    Some(Color::rgba(r as u8, g as u8, b as u8, a as u8))
}

/// Text typed in for a value of type `ty`; what it was when the text does not read.
pub fn parse_value(ty: ValueType, text: &str, prev: Option<&Value>) -> Value {
    let t = text.trim();
    let keep = || prev.cloned();
    match ty {
        ValueType::Int => t.parse::<i32>().ok().map(Value::Int).or_else(|| t.parse::<f64>().ok().map(|f| Value::Int(f as i32))).or_else(keep).unwrap_or(Value::Int(0)),
        ValueType::Real => t.parse::<f64>().ok().map(Value::Real).or_else(keep).unwrap_or(Value::Real(0.0)),
        ValueType::Bool => Value::Bool(matches!(t, "true" | "1" | "yes")),
        ValueType::Color => parse_color(t).map(Value::Color).or_else(keep).unwrap_or(Value::Color(Color::default())),
        ValueType::String => Value::String(text.to_string()),
        // the panel has no editor for these yet (D83): what it showed stays
        ValueType::Enum | ValueType::Struct => keep().unwrap_or(Value::Int(0)),
    }
}

/// The screen's properties.
pub fn property_rows(screen: Option<&dyn AnyComponent>) -> Vec<PanelRow> {
    let Some(r) = screen.and_then(|s| s.reflect()) else { return Vec::new() };
    r.type_info().props.iter().filter_map(|p| r.prop(p.name).map(|v| PanelRow { name: p.name.to_string(), value: edit_text(&v), editable: p.settable })).collect()
}

pub fn set_property(cx: &mut Cx, c: &Ctx, screen: Option<&mut Box<dyn AnyComponent>>, name: &str, text: &str) -> bool {
    let Some(r) = screen.and_then(|s| s.reflect_mut()) else { return false };
    let Some(p) = r.type_info().find_prop(name) else { return false };
    if !p.settable {
        return false;
    }
    let v = parse_value(p.ty, text, r.prop(name).as_ref());
    r.set_prop(cx, c, name, &v)
}

/// Every `global X reflect`'s properties, as `X.name`.
pub fn global_rows(cx: &Cx, globals: &[GlobalEntry]) -> Vec<PanelRow> {
    let mut rows = Vec::new();
    for g in globals {
        for p in g.props {
            if let Some(v) = (g.get)(cx, p.name) {
                rows.push(PanelRow { name: format!("{}.{}", g.name, p.name), value: edit_text(&v), editable: p.settable });
            }
        }
    }
    rows
}

pub fn set_global(cx: &mut Cx, globals: &[GlobalEntry], name: &str, text: &str) -> bool {
    let Some((gname, pname)) = name.split_once('.') else { return false };
    let Some(g) = globals.iter().find(|g| g.name == gname) else { return false };
    let Some(p) = g.props.iter().find(|p| p.name == pname && p.settable) else { return false };
    let v = parse_value(p.ty, text, (g.get)(cx, pname).as_ref());
    (g.set)(cx, pname, &v)
}

/// The element at `i` of the screen's table, and what the .dil called it.
pub fn element(screen: Option<&dyn AnyComponent>, i: i32) -> Option<(ItemId, &'static str, &'static str)> {
    let r = screen.and_then(|s| s.reflect())?;
    let e = r.type_info().elements.get(usize::try_from(i).ok()?)?;
    Some((r.element_at(i as usize)?, e.kind, e.id))
}

/// The deepest element under `at`: parents come before children in the table, so the
/// last that contains the point is on top of the rest.
pub fn pick_element(cx: &Cx, screen: Option<&dyn AnyComponent>, at: (f32, f32)) -> i32 {
    let Some(r) = screen.and_then(|s| s.reflect()) else { return -1 };
    let mut found = -1;
    for i in 0..r.type_info().elements.len() {
        let Some(n) = r.element_at(i).and_then(|it| cx.tree.get(it)) else { continue };
        let f = n.frame;
        if n.visible && at.0 >= f.x && at.0 < f.x + f.w && at.1 >= f.y && at.1 < f.y + f.h {
            found = i as i32;
        }
    }
    found
}

/// The picked element's own fields: every element's, then its kind's.
pub fn picked_rows(cx: &Cx, screen: Option<&dyn AnyComponent>, picked: i32) -> Vec<PanelRow> {
    let Some((it, kind, _)) = element(screen, picked) else { return Vec::new() };
    let Some(n) = cx.tree.get(it) else { return Vec::new() };
    let mut rows = Vec::new();
    for f in reflect::common_props().iter().chain(reflect::element_props(kind)) {
        if let Some(v) = (f.get)(&cx.tree, n) {
            let v = match (f.length, v) {
                (true, Value::Real(px)) if cx.scale() > 0.0 => Value::Real(px / cx.scale() as f64),
                (_, v) => v,
            };
            rows.push(PanelRow { name: f.name.to_string(), value: edit_text(&v), editable: f.set.is_some() });
        }
    }
    rows
}

pub fn set_picked_field(cx: &mut Cx, screen: Option<&dyn AnyComponent>, picked: i32, name: &str, text: &str) -> bool {
    let Some((it, kind, _)) = element(screen, picked) else { return false };
    for f in reflect::common_props().iter().chain(reflect::element_props(kind)) {
        let Some(set) = f.set.filter(|_| f.name == name) else { continue };
        let prev = cx.tree.get(it).and_then(|n| (f.get)(&cx.tree, n));
        let v = parse_value(f.ty, text, prev.as_ref());
        set(&mut cx.tree, it, &v);
        // written from outside: no recording knows
        cx.tree.repaint_all();
        return true;
    }
    false
}

/// "Rectangle #card  120.0 x 48.0 dp"
pub fn picked_info(cx: &Cx, screen: Option<&dyn AnyComponent>, picked: i32) -> String {
    let Some((it, kind, id)) = element(screen, picked) else { return String::new() };
    let Some(n) = cx.tree.get(it) else { return String::new() };
    let sc = cx.scale();
    let (w, h) = if sc > 0.0 { (n.frame.w / sc, n.frame.h / sc) } else { (0.0, 0.0) };
    format!("{kind}{}{id}  {w:.1} x {h:.1} dp", if id.is_empty() { "" } else { " #" })
}

// ---- the accessibility tree ----

fn depth_of(nodes: &[Node], i: usize) -> i32 {
    let mut d = 0;
    let mut p = nodes[i].parent;
    while let Some(x) = p {
        d += 1;
        p = nodes[x].parent;
    }
    d
}

fn state_of(n: &Node) -> String {
    let mut s = Vec::new();
    if !n.enabled {
        s.push("disabled");
    }
    if n.checkable {
        s.push(if n.checked { "checked" } else { "unchecked" });
    }
    if n.clickable {
        s.push("clickable");
    }
    if n.adjustable {
        s.push("adjustable");
    }
    s.join(" ")
}

/// What a phone's screen reader would be told of the screen.
pub fn a11y_nodes(cx: &mut Cx, root: Option<ItemId>) -> Vec<Node> {
    let Some(root) = root else { return Vec::new() };
    let layers = rdil_ui::popup::overlay::a11y_layers(cx, root);
    let mut t = A11yTree::default();
    t.rebuild(&mut cx.tree, root, &layers);
    t.nodes
}

pub fn access_rows(nodes: &[Node]) -> Vec<AccessRow> {
    (0..nodes.len()).map(|i| AccessRow { depth: depth_of(nodes, i), role: nodes[i].role.name().to_string(), name: nodes[i].name.clone(), description: nodes[i].description.clone(), state: state_of(&nodes[i]) }).collect()
}

/// --dump-a11y: one line a node, its box in dp from the device's top left.
pub fn a11y_text(nodes: &[Node], device: (f32, f32), dens: f32) -> String {
    let mut out = String::from("# depth role x y w h (dp) name\n");
    for (i, n) in nodes.iter().enumerate() {
        let b = n.bounds;
        out.push_str(&format!("{} {} {:.1} {:.1} {:.1} {:.1} {}\n", depth_of(nodes, i), n.role.name(), (b.x - device.0) / dens, (b.y - device.1) / dens, b.w / dens, b.h / dens, n.name));
    }
    out
}

// ---- what a reload carries across ----

/// Every settable property and global, and the offset of every ScrollView with an id, as
/// `kind\tname\ttype\tvalue` lines (D68: text across the boundary).
pub fn snapshot(cx: &Cx, screen: Option<&dyn AnyComponent>, globals: &[GlobalEntry]) -> String {
    let mut out = String::new();
    let line = |out: &mut String, kind: &str, name: &str, v: &Value| {
        let text = edit_text(v).replace(['\t', '\n'], " ");
        out.push_str(&format!("{kind}\t{name}\t{}\t{text}\n", v.ty().name()));
    };
    for g in globals {
        for p in g.props.iter().filter(|p| p.settable) {
            if let Some(v) = (g.get)(cx, p.name) {
                line(&mut out, "global", &format!("{}.{}", g.name, p.name), &v);
            }
        }
    }
    let Some(r) = screen.and_then(|s| s.reflect()) else { return out };
    for p in r.type_info().props.iter().filter(|p| p.settable && !p.readonly) {
        if let Some(v) = r.prop(p.name) {
            line(&mut out, "prop", p.name, &v);
        }
    }
    for (i, e) in r.type_info().elements.iter().enumerate() {
        if e.id.is_empty() || e.kind != "ScrollView" {
            continue;
        }
        if let Some(f) = r.element_at(i).and_then(|it| cx.tree.flickable(it)) {
            line(&mut out, "scroll", e.id, &Value::Real(f.offset() as f64));
        }
    }
    out
}

fn type_named(s: &str) -> Option<ValueType> {
    [ValueType::Int, ValueType::Real, ValueType::Bool, ValueType::String, ValueType::Color].into_iter().find(|t| t.name() == s)
}

/// The snapshot put back on the new screen: "3 properties kept, 1 dropped, 2 scroll
/// positions".
pub fn restore(cx: &mut Cx, c: &Ctx, screen: Option<&mut Box<dyn AnyComponent>>, globals: &[GlobalEntry], text: &str) -> String {
    let (mut kept, mut dropped, mut scrolled) = (0, 0, 0);
    let mut screen = screen;
    for l in text.lines() {
        let f: Vec<&str> = l.splitn(4, '\t').collect();
        let [kind, name, ty, value] = f[..] else { continue };
        let Some(ty) = type_named(ty) else { continue };
        match kind {
            "global" => {
                let Some((gname, pname)) = name.split_once('.') else { continue };
                if let Some(g) = globals.iter().find(|g| g.name == gname)
                    && g.props.iter().any(|p| p.name == pname && p.settable && p.ty == ty)
                {
                    (g.set)(cx, pname, &parse_value(ty, value, None));
                }
            }
            "prop" => {
                let r = screen.as_mut().and_then(|s| s.reflect_mut());
                let ok = r.is_some_and(|r| r.type_info().find_prop(name).is_some_and(|p| p.settable && !p.readonly && p.ty == ty) && r.set_prop(cx, c, name, &parse_value(ty, value, None)));
                if ok {
                    kept += 1;
                } else {
                    dropped += 1; // gone, renamed, or of another type now
                }
            }
            "scroll" => {
                let Some(r) = screen.as_ref().and_then(|s| s.reflect()) else { continue };
                if let Some(it) = r.type_info().find_element(name).and_then(|i| r.element_at(i)) {
                    // clamped on the next tick against what the content is now
                    cx.tree.set_scroll_offset(it, value.parse().unwrap_or(0.0));
                    scrolled += 1;
                }
            }
            _ => {}
        }
    }
    format!("{kept} propert{} kept, {dropped} dropped, {scrolled} scroll position{}", if kept == 1 { "y" } else { "ies" }, if scrolled == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_back() {
        assert_eq!(parse_value(ValueType::Int, "42", None), Value::Int(42));
        assert_eq!(parse_value(ValueType::Int, "x", Some(&Value::Int(7))), Value::Int(7));
        assert_eq!(parse_value(ValueType::Real, "0.5", None), Value::Real(0.5));
        assert_eq!(parse_value(ValueType::Bool, "yes", None), Value::Bool(true));
        assert_eq!(parse_value(ValueType::String, " a ", None), Value::String(" a ".to_string()));
        assert_eq!(parse_color("#f00"), Some(Color::rgba(255, 0, 0, 255)));
        assert_eq!(parse_color("#11223344"), Some(Color::rgba(0x11, 0x22, 0x33, 0x44)));
        assert_eq!(parse_color("#12345"), None);
    }
}
