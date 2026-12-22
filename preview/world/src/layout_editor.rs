//! The preview's layout editor (DIL's dil/preview/layout_editor.cpp):
//! `--edit-layout doc.json` shows a data layout in the device's place and edits it -- from
//! the panel (outline, inspector, palette, store data, actions, problems, save and sign) and
//! on the canvas (select, drop from the palette, move between containers, resize).
//!
//! The document is held as JSON, the way it is saved: every edit changes the JSON and builds
//! it again with the real builder (rdil_ui::dynamic::build_value) into the Host on the
//! canvas, so the editor can never show something the app would not.
//!
//! A node is named by its path: the indices that lead to it through "children" from the
//! root. The builder makes one node of the tree for each document node, depth first, and
//! none for a repeat (its copies are trees of their own), so the tree's node i and the
//! document's i-th node in that order are one node -- which is how a click on the canvas
//! finds its path.

#![cfg_attr(not(rdil_dynamic), allow(dead_code))] // no canvas without the dynamic module

use rdil_json::Value as Json;
use rdil_ui::dynamic::{self as dyn_, BuildLimits, BuildReport, VType};
use rdil_ui::{Cx, ItemId, Rect};
use std::cell::RefCell;

pub type Path = Vec<i32>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drag {
    #[default]
    None,
    Pending,
    Move,
    Resize,
}

#[derive(Default)]
pub struct Editor {
    pub on: bool,
    pub file: String,
    pub data_file: String,
    pub key_file: String,
    pub doc: Json,
    /// the store's test values, as --layout-data holds them
    pub data: Json,
    /// the document as text, before each edit
    pub undo: Vec<String>,
    pub redo: Vec<String>,
    pub dirty: bool,
    pub status: String,
    /// the selected node; the root when empty
    pub sel: Path,
    /// the canvas's Host, once the world made it
    pub host: Option<ItemId>,
    pub report: BuildReport,
    /// the tree's node i is document node node_paths[i]
    pub node_paths: Vec<Path>,
    pub rebuild: bool,
    /// taps go to the document instead of the editor
    pub interact: bool,
    /// a palette kind pressed and not yet dropped
    pub armed: String,
    pub drag: Drag,
    pub drag_from: (f32, f32),
    pub start_w: f32,
    pub start_h: f32,
    pub drop_target: Path,
    pub has_drop: bool,
    /// newest first
    pub actions: Vec<String>,
}

thread_local! {
    static ED: RefCell<Editor> = RefCell::new(Editor::default());
}

pub fn with<R>(f: impl FnOnce(&mut Editor) -> R) -> R {
    ED.with_borrow_mut(f)
}

// ---- the document ----

pub fn node_at<'a>(doc: &'a mut Json, p: &[i32]) -> Option<&'a mut Json> {
    node_ref(doc, p)?; // (entry() would make what is not there)
    let mut n = doc;
    for &i in p {
        n = n.entry("children").entry_at(i as usize);
    }
    Some(n)
}

fn node_ref<'a>(doc: &'a Json, p: &[i32]) -> Option<&'a Json> {
    let mut n = doc;
    for &i in p {
        let kids = n.get("children");
        if !kids.is_array() || i < 0 || i as usize >= kids.size() {
            return None;
        }
        n = kids.at(i as usize);
    }
    Some(n)
}

pub fn kind_of(node: &Json) -> Option<&'static dyn_::KindDef> {
    let t = node.get("type");
    if t.is_string() { dyn_::find_kind(t.str()) } else { None }
}

pub fn is_container(node: &Json) -> bool {
    kind_of(node).is_some_and(|k| k.container)
}

/// The children array of `node`, rebuilt with `f` deciding its new contents.
pub fn rewrite_children(node: &mut Json, f: impl FnOnce(&mut Vec<Json>)) {
    let mut kids: Vec<Json> = node.get("children").elements().to_vec();
    f(&mut kids);
    if kids.is_empty() {
        node.remove("children");
        return;
    }
    node.set("children", Json::Array(kids));
}

fn is_handler(k: &str) -> bool {
    k.len() > 2 && k.starts_with("on") && k.as_bytes()[2].is_ascii_uppercase()
}

/// Keys in the order a person reads a node: its type and id, its properties as they were,
/// its handlers, then what it holds.
fn canonical(n: &Json) -> Json {
    if n.is_array() {
        return Json::Array(n.elements().iter().map(canonical).collect());
    }
    if !n.is_object() {
        return n.clone();
    }
    let mut o = Json::Object(Default::default());
    for first in ["type", "id", "repeat"] {
        if n.has(first) {
            o.set(first, n.get(first).clone());
        }
    }
    for (k, v) in n.members() {
        if !matches!(k.as_str(), "type" | "id" | "repeat" | "children" | "template") && !k.starts_with("on") {
            o.set(k, canonical(v));
        }
    }
    for (k, v) in n.members() {
        if is_handler(k) {
            o.set(k, v.clone());
        }
    }
    for (k, v) in n.members() {
        if k.starts_with("on") && !is_handler(k) && k != "type" && k != "id" {
            o.set(k, canonical(v)); // a property that happens to start "on"
        }
    }
    if n.has("template") {
        o.set("template", canonical(n.get("template")));
    }
    if n.has("children") {
        o.set("children", canonical(n.get("children")));
    }
    o
}

pub fn text_of(doc: &Json) -> String {
    canonical(doc).dump_indented(2) + "\n"
}

pub fn edited(e: &mut Editor, what: &str) {
    e.dirty = true;
    e.rebuild = true;
    e.status = what.to_string();
}

/// Before every edit: what undo goes back to.
pub fn remember(e: &mut Editor) {
    e.undo.push(e.doc.dump());
    if e.undo.len() > 200 {
        e.undo.remove(0);
    }
    e.redo.clear();
}

fn parse_doc(text: &[u8]) -> Option<Json> {
    rdil_json::parse_with(text, rdil_json::Options { comments: true, trailing_commas: true, ..rdil_json::Options::default() }).ok()
}

/// The tree's nodes in the builder's order, as document paths.
pub fn walk_paths(n: &Json, p: &Path, out: &mut Vec<Path>) {
    out.push(p.clone());
    if !n.is_object() || !n.get("type").is_string() {
        return;
    }
    let kids = n.get("children");
    if !kids.is_array() {
        return;
    }
    for (i, k) in kids.elements().iter().enumerate() {
        if k.is_object() && k.has("repeat") {
            continue;
        }
        let mut c = p.clone();
        c.push(i as i32);
        walk_paths(k, &c, out);
    }
}

pub fn describe(n: &Json) -> String {
    let mut s = if n.get("type").is_string() { n.get("type").str().to_string() } else { "?".into() };
    if n.get("id").is_string() && !n.get("id").str().is_empty() {
        s += &format!("  #{}", n.get("id").str());
    }
    if n.has("repeat") {
        s = format!("repeat {}", n.get("repeat").to_string_or(""));
    }
    s
}

pub fn path_text(p: &[i32]) -> String {
    if p.is_empty() {
        return "(root)".into();
    }
    p.iter().map(|i| format!("children[{i}]")).collect::<Vec<_>>().join(".")
}

/// The document built into the canvas's Host when it changed.
pub fn build_canvas(cx: &mut Cx) {
    let Some((host, doc)) = with(|e| if e.rebuild { e.host.map(|h| (h, e.doc.clone())) } else { None }) else { return };
    let mut report = BuildReport::default();
    let t = dyn_::build_value(&doc, &mut report, Some(dyn_::store()), &BuildLimits::default());
    cx.tree.set_host_content(host, t);
    with(|e| {
        e.rebuild = false;
        e.report = report;
        e.node_paths.clear();
        let mut paths = Vec::new();
        walk_paths(&e.doc, &Path::new(), &mut paths);
        e.node_paths = paths;
        if node_ref(&e.doc, &e.sel).is_none() {
            e.sel.clear();
        }
    });
}

fn load_data(e: &Editor) {
    if !e.data.is_object() {
        return;
    }
    let st = dyn_::store();
    let mut st = st.borrow_mut();
    for (k, v) in e.data.members() {
        if v.is_array() {
            let l = st.list(k);
            let n = l.count();
            l.remove(0, n);
            for r in v.elements() {
                l.append(r.clone());
            }
        } else {
            st.set(k, v.clone());
        }
    }
}

// ---- the canvas ----

/// The deepest node whose box holds `p`; `containers` asks for one that holds children.
pub fn node_at_point(cx: &mut Cx, p: (f32, f32), containers: bool, not_inside: Option<&Path>) -> Option<usize> {
    let (host, paths) = with(|e| (e.host, e.node_paths.clone()));
    let host = host?;
    let items: Vec<(usize, ItemId, bool)> = {
        let t = cx.tree.host(host).content()?;
        (0..(t.size() as usize).min(paths.len())).filter_map(|i| Some((i, t.item(i)?, t.kind(i).is_some_and(|k| k.container)))).collect()
    };
    let mut best = None;
    for (i, it, container) in items {
        let f = cx.tree.frame(it);
        if !(p.0 >= f.x && p.0 < f.x + f.w && p.1 >= f.y && p.1 < f.y + f.h) {
            continue;
        }
        if containers && !container {
            continue;
        }
        if let Some(q) = not_inside
            && paths[i].len() >= q.len()
            && paths[i][..q.len()] == q[..]
        {
            continue; // the node itself, or inside it
        }
        best = Some(i); // later is deeper (or drawn later): it wins
    }
    best
}

pub fn selected_item(cx: &mut Cx) -> Option<ItemId> {
    let (host, paths, sel) = with(|e| (e.host, e.node_paths.clone(), e.sel.clone()));
    let t = cx.tree.host(host?).content()?;
    paths.iter().position(|p| *p == sel).and_then(|i| t.item(i))
}

pub fn handle_rect(f: Rect) -> Rect {
    let s = 10.0;
    Rect::new(f.x + f.w - s * 0.5, f.y + f.h - s * 0.5, s, s)
}

/// `from` moved to be the last child of the container at `into`.
pub fn move_into(e: &mut Editor, from: &Path, mut into: Path) -> bool {
    if from.is_empty() || (into.len() >= from.len() && into[..from.len()] == from[..]) {
        return false; // into itself or something inside it
    }
    let ok = node_ref(&e.doc, from).is_some() && node_ref(&e.doc, &into).is_some_and(is_container);
    if !ok {
        return false;
    }
    remember(e);
    let moving = node_ref(&e.doc, from).cloned().unwrap_or_default();
    let parent: Path = from[..from.len() - 1].to_vec();
    let idx = *from.last().unwrap_or(&0);
    if let Some(p) = node_at(&mut e.doc, &parent) {
        rewrite_children(p, |k| {
            k.remove(idx as usize);
        });
    }
    // removing it moved its later siblings up one: the target's path too
    if into.len() >= from.len() && into[..parent.len()] == parent[..] && into[parent.len()] > idx {
        into[parent.len()] -= 1;
    }
    let mut at = 0;
    if let Some(t) = node_at(&mut e.doc, &into) {
        rewrite_children(t, |k| {
            k.push(moving);
            at = k.len() as i32 - 1;
        });
    }
    let what = node_ref(&e.doc, &into).map(describe).unwrap_or_default();
    e.sel = into;
    e.sel.push(at);
    edited(e, &format!("moved into {what}"));
    true
}

pub fn new_node(kind: &str) -> Json {
    let mut n = Json::Object(Default::default());
    n.set("type", Json::String(kind.into()));
    match kind {
        "Text" | "Label" => {
            n.set("text", Json::String("Text".into()));
        }
        "Button" => {
            n.set("text", Json::String("Button".into()));
        }
        "Rectangle" => {
            n.set("width", Json::Int(80));
            n.set("height", Json::Int(40));
            n.set("color", Json::String("#d0d0d8".into()));
        }
        _ => {}
    }
    n
}

/// A new node: into `container` (appended), or after the selection when that holds nothing.
pub fn insert_kind(e: &mut Editor, kind: &str, at_container: &Path) {
    if dyn_::find_kind(kind).is_none() {
        return;
    }
    let mut into = at_container.clone();
    let mut pos: i32 = -1;
    if !node_ref(&e.doc, &into).is_some_and(is_container) {
        if into.is_empty() {
            e.status = "the root holds nothing; a document's root has to be a container to add to it".into();
            return;
        }
        pos = into.last().copied().unwrap_or(0) + 1;
        into.pop();
        if !node_ref(&e.doc, &into).is_some_and(is_container) {
            return;
        }
    }
    remember(e);
    let mut placed = 0;
    if let Some(c) = node_at(&mut e.doc, &into) {
        rewrite_children(c, |k| {
            if pos < 0 || pos as usize > k.len() {
                pos = k.len() as i32;
            }
            k.insert(pos as usize, new_node(kind));
            placed = pos;
        });
    }
    e.sel = into;
    e.sel.push(placed);
    edited(e, &format!("added a {kind}"));
}

/// Starts editing `doc` (made, as an empty Column, if it does not exist), with `data` the
/// store's test values ("" for none).
pub fn start(doc: &str, data: &str) -> Result<(), String> {
    let text = std::fs::read(doc);
    let mut e = Editor { file: doc.to_string(), data_file: data.to_string(), rebuild: true, ..Editor::default() };
    match text {
        Err(_) => {
            // a new document: an empty Column to build in
            let mut d = Json::Object(Default::default());
            d.set("type", Json::String("Column".into()));
            d.set("spacing", Json::Int(8));
            e.doc = d;
            e.dirty = true;
            e.status = format!("a new document; save writes {doc}");
        }
        Ok(t) => match parse_doc(&t).filter(Json::is_object) {
            Some(d) => e.doc = d,
            None => return Err(format!("{doc} is not a JSON object")),
        },
    }
    if !data.is_empty()
        && let Ok(t) = std::fs::read(data)
    {
        e.data = parse_doc(&t).ok_or_else(|| format!("{data} is not JSON"))?;
    }
    if !e.data.is_object() {
        e.data = Json::Object(Default::default());
    }
    load_data(&e);
    e.on = true;
    with(|x| *x = e);
    Ok(())
}

pub fn active() -> bool {
    with(|e| e.on)
}

/// Whether the editor takes the device's mouse (false while "try it" lets taps through).
pub fn takes_mouse() -> bool {
    with(|e| e.on && !e.interact)
}

pub fn press(cx: &mut Cx, p: (f32, f32), scale: f32) {
    with(|e| {
        e.drag_from = p;
        e.has_drop = false;
    });
    if let Some(it) = selected_item(cx) {
        let f = cx.tree.frame(it);
        let h = handle_rect(f);
        if p.0 >= h.x && p.0 < h.x + h.w && p.1 >= h.y && p.1 < h.y + h.h {
            with(|e| {
                remember(e);
                e.start_w = f.w / scale;
                e.start_h = f.h / scale;
                e.drag = Drag::Resize;
            });
            return;
        }
    }
    if let Some(hit) = node_at_point(cx, p, false, None) {
        with(|e| e.sel = e.node_paths[hit].clone());
    }
    with(|e| e.drag = Drag::Pending);
}

pub fn move_to(cx: &mut Cx, p: (f32, f32), scale: f32) {
    let (drag, from, sel) = with(|e| (e.drag, e.drag_from, e.sel.clone()));
    let mut drag = drag;
    if drag == Drag::Pending && (p.0 - from.0).abs() + (p.1 - from.1).abs() > 6.0 && !sel.is_empty() {
        drag = Drag::Move;
        with(|e| e.drag = Drag::Move);
    }
    if drag == Drag::Resize {
        with(|e| {
            let (w, h) = (((e.start_w + (p.0 - from.0) / scale).round() as i64).max(1), ((e.start_h + (p.1 - from.1) / scale).round() as i64).max(1));
            let sel = e.sel.clone();
            if let Some(n) = node_at(&mut e.doc, &sel) {
                n.set("width", Json::Int(w));
                n.set("height", Json::Int(h));
                e.dirty = true;
                e.rebuild = true;
                e.status = format!("size {w} x {h} dp");
            }
        });
    }
    if drag == Drag::Move {
        let t = node_at_point(cx, p, true, Some(&sel));
        with(|e| {
            e.has_drop = t.is_some();
            if let Some(t) = t {
                e.drop_target = e.node_paths[t].clone();
            }
        });
    }
}

pub fn release(cx: &mut Cx, p: (f32, f32), scale: f32) {
    move_to(cx, p, scale);
    with(|e| {
        if e.drag == Drag::Move && e.has_drop {
            let (sel, to) = (e.sel.clone(), e.drop_target.clone());
            move_into(e, &sel, to);
        }
        e.drag = Drag::None;
        e.has_drop = false;
    });
}

/// A press that started in the panel let go over the device: a palette kind armed by that
/// press is dropped there.
pub fn drop_from_panel(cx: &mut Cx, p: (f32, f32)) -> bool {
    let Some(kind) = with(|e| (e.on && !e.armed.is_empty()).then(|| std::mem::take(&mut e.armed))) else { return false };
    let t = node_at_point(cx, p, true, None);
    with(|e| {
        let into = t.map(|t| e.node_paths[t].clone()).unwrap_or_default();
        insert_kind(e, &kind, &into);
    });
    true
}

/// Drawn over the device once it is built: the hovered node, a drop target, the selection
/// and its resize handle.
pub fn draw_overlay(cx: &mut Cx, dl: &mut rdil_render::draw::DrawList, mouse: (f32, f32), mouse_in_device: bool) {
    use rdil_render::draw::{Corners, Flush, Vec2};
    if !active() {
        return;
    }
    let accent = 0xFFE8_A040;
    let (drag, interact, has_drop, drop_target, paths, host) = with(|e| (e.drag, e.interact, e.has_drop, e.drop_target.clone(), e.node_paths.clone(), e.host));
    let Some(host) = host else { return };
    if mouse_in_device
        && drag == Drag::None
        && !interact
        && let Some(h) = node_at_point(cx, mouse, false, None)
        && let Some(it) = cx.tree.host(host).content().and_then(|t| t.item(h))
    {
        let f = cx.tree.frame(it);
        dl.add_rect(Vec2::new(f.x, f.y), Vec2::new(f.x + f.w, f.y + f.h), 0x80E8_A040, Corners::default(), 1.0);
    }
    if has_drop
        && let Some(i) = paths.iter().position(|p| *p == drop_target)
        && let Some(it) = cx.tree.host(host).content().and_then(|t| t.item(i))
    {
        let f = cx.tree.frame(it);
        dl.add_rect_filled(Vec2::new(f.x, f.y), Vec2::new(f.x + f.w, f.y + f.h), 0x3040_C060, Corners::default(), Flush::default());
    }
    if let Some(it) = selected_item(cx) {
        let f = cx.tree.frame(it);
        dl.add_rect(Vec2::new(f.x, f.y), Vec2::new(f.x + f.w, f.y + f.h), accent, Corners::default(), 2.0);
        let h = handle_rect(f);
        dl.add_rect_filled(Vec2::new(h.x, h.y), Vec2::new(h.x + h.w, h.y + h.h), accent, Corners::default(), Flush::default());
    }
}

// ---- the panel's side ----

/// What a field typed into the inspector becomes in the document: a number where the
/// property takes one and the text is one, true/false for a bool, text otherwise.
pub fn value_from(def: Option<&dyn_::PropDef>, text: &str) -> Json {
    let num: Option<f64> = text.parse().ok().filter(|_| !text.is_empty());
    if def.is_some_and(|d| d.ty == VType::Bool) && (text == "true" || text == "false") {
        return Json::Bool(text == "true");
    }
    if let (Some(d), Some(def)) = (num, def)
        && matches!(def.ty, VType::Real | VType::Int | VType::Size)
    {
        return if d == d.floor() && d.abs() < 1e15 { Json::Int(d as i64) } else { Json::Double(d) };
    }
    Json::String(text.into())
}

pub fn vtype_name(t: VType) -> &'static str {
    match t {
        VType::Real => "real",
        VType::Int => "int",
        VType::Bool => "bool",
        VType::String => "string",
        VType::Color => "color",
        VType::Size => "size",
        VType::Enum => "enum",
        VType::Image => "image",
    }
}

/// The outline's rows: (depth, label, selected).
pub fn node_rows() -> Vec<(i32, String, bool)> {
    with(|e| {
        let mut rows = Vec::new();
        if e.on {
            fn walk(n: &Json, p: &Path, sel: &Path, rows: &mut Vec<(i32, String, bool)>) {
                rows.push((p.len() as i32, describe(n), p == sel));
                for (i, k) in n.get("children").elements().iter().enumerate() {
                    let mut c = p.clone();
                    c.push(i as i32);
                    walk(k, &c, sel, rows);
                }
            }
            walk(&e.doc, &Path::new(), &e.sel, &mut rows);
        }
        rows
    })
}

/// The outline's row `row`, as a path: the same walk.
pub fn row_path(row: i32) -> Option<Path> {
    with(|e| {
        let mut n = 0;
        fn walk(node: &Json, p: &Path, row: i32, n: &mut i32) -> Option<Path> {
            if *n == row {
                return Some(p.clone());
            }
            *n += 1;
            for (i, k) in node.get("children").elements().iter().enumerate() {
                let mut c = p.clone();
                c.push(i as i32);
                if let Some(f) = walk(k, &c, row, n) {
                    return Some(f);
                }
            }
            None
        }
        walk(&e.doc, &Path::new(), row, &mut n)
    })
}

/// The inspector's rows for the selected node: (name, kind, value, hint, set), what it sets
/// first.
pub fn prop_rows() -> Vec<(String, String, String, String, bool)> {
    with(|e| {
        let mut rows = Vec::new();
        let Some(n) = (if e.on { node_ref(&e.doc, &e.sel) } else { None }) else { return rows };
        let Some(k) = kind_of(n) else { return rows };
        let mut seen: Vec<&str> = Vec::new();
        let common = dyn_::kinds().into_iter().find(|x| x.make.is_none());
        let tables: Vec<&'static [dyn_::PropDef]> = std::iter::once(k.props).chain(if k.common_base { common.map(|c| c.props) } else { None }).collect();
        for props in tables {
            for p in props {
                if seen.contains(&p.name) {
                    continue;
                }
                seen.push(p.name);
                let hint = match p.ty {
                    VType::Enum => p.enum_names.join(" | "),
                    VType::Size => "dp, fill, content, 50% - 8".into(),
                    VType::Color => "#rrggbb".into(),
                    _ => String::new(),
                };
                let v = n.get(p.name);
                let value = if v.is_null() { String::new() } else if v.is_string() { v.str().to_string() } else { v.dump() };
                rows.push((p.name.to_string(), vtype_name(p.ty).to_string(), value, hint, !v.is_null()));
            }
        }
        // what the node sets first, then what it could: a kind has dozens
        let (mut set, unset): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.4);
        set.extend(unset);
        set
    })
}

pub fn selected_text() -> String {
    with(|e| if e.on { node_ref(&e.doc, &e.sel).map(|n| format!("{}   {}", describe(n), path_text(&e.sel))).unwrap_or_default() } else { String::new() })
}

pub fn node_id() -> String {
    with(|e| node_ref(&e.doc, &e.sel).filter(|n| n.get("id").is_string()).map(|n| n.get("id").str().to_string()).unwrap_or_default())
}

pub fn select(row: i32) {
    if let Some(p) = row_path(row) {
        with(|e| e.sel = p);
    }
}

pub fn set_prop(name: &str, value: &str) {
    with(|e| {
        let sel = e.sel.clone();
        let Some(n) = node_ref(&e.doc, &sel) else { return };
        let def = kind_of(n).and_then(|k| dyn_::find_prop(k, name));
        let v = value_from(def, value);
        remember(e);
        if let Some(n) = node_at(&mut e.doc, &sel) {
            if value.is_empty() {
                n.remove(name);
            } else {
                n.set(name, v);
            }
        }
        edited(e, &format!("{name}{}", if value.is_empty() { " cleared" } else { " set" }));
    });
}

pub fn set_id(id: &str) {
    with(|e| {
        let sel = e.sel.clone();
        if node_ref(&e.doc, &sel).is_none() {
            return;
        }
        remember(e);
        if let Some(n) = node_at(&mut e.doc, &sel) {
            if id.is_empty() {
                n.remove("id");
            } else {
                n.set("id", Json::String(id.into()));
            }
        }
        edited(e, if id.is_empty() { "id cleared" } else { "id set" });
    });
}

pub fn add(kind: &str) {
    with(|e| {
        e.armed.clear();
        let sel = e.sel.clone();
        insert_kind(e, kind, &sel);
    });
}

pub fn delete() {
    with(|e| {
        if e.sel.is_empty() {
            e.status = "the root cannot be deleted".into();
            return;
        }
        remember(e);
        let parent: Path = e.sel[..e.sel.len() - 1].to_vec();
        let idx = *e.sel.last().unwrap_or(&0) as usize;
        if let Some(p) = node_at(&mut e.doc, &parent) {
            rewrite_children(p, |k| {
                k.remove(idx);
            });
        }
        e.sel = parent;
        edited(e, "deleted");
    });
}

pub fn shift(by: i32) {
    with(|e| {
        if e.sel.is_empty() {
            return;
        }
        let parent: Path = e.sel[..e.sel.len() - 1].to_vec();
        let idx = *e.sel.last().unwrap_or(&0);
        let to = idx + by;
        let n = node_ref(&e.doc, &parent).map_or(0, |p| p.get("children").size() as i32);
        if to < 0 || to >= n {
            return;
        }
        remember(e);
        if let Some(p) = node_at(&mut e.doc, &parent) {
            rewrite_children(p, |k| k.swap(idx as usize, to as usize));
        }
        if let Some(l) = e.sel.last_mut() {
            *l = to;
        }
        edited(e, if by < 0 { "moved up" } else { "moved down" });
    });
}

pub fn indent() {
    with(|e| {
        if e.sel.is_empty() || e.sel.last() == Some(&0) {
            return;
        }
        let mut into = e.sel.clone();
        if let Some(l) = into.last_mut() {
            *l -= 1; // the sibling before it
        }
        if !node_ref(&e.doc, &into).is_some_and(is_container) {
            e.status = "the node before it holds nothing".into();
            return;
        }
        let sel = e.sel.clone();
        move_into(e, &sel, into);
    });
}

pub fn outdent() {
    with(|e| {
        if e.sel.len() < 2 {
            return;
        }
        let parent: Path = e.sel[..e.sel.len() - 1].to_vec();
        let grand: Path = parent[..parent.len() - 1].to_vec();
        let after = *parent.last().unwrap_or(&0) + 1;
        let idx = *e.sel.last().unwrap_or(&0) as usize;
        let Some(moving) = node_ref(&e.doc, &e.sel).cloned() else { return };
        remember(e);
        if let Some(p) = node_at(&mut e.doc, &parent) {
            rewrite_children(p, |k| {
                k.remove(idx);
            });
        }
        if let Some(g) = node_at(&mut e.doc, &grand) {
            rewrite_children(g, |k| k.insert((after as usize).min(k.len()), moving));
        }
        e.sel = grand;
        e.sel.push(after);
        edited(e, "moved out");
    });
}

pub fn undo() {
    with(|e| {
        let Some(prev) = e.undo.pop() else { return };
        e.redo.push(e.doc.dump());
        if let Some(d) = parse_doc(prev.as_bytes()) {
            e.doc = d;
        }
        edited(e, "undone");
    });
}

pub fn redo() {
    with(|e| {
        let Some(next) = e.redo.pop() else { return };
        e.undo.push(e.doc.dump());
        if let Some(d) = parse_doc(next.as_bytes()) {
            e.doc = d;
        }
        edited(e, "redone");
    });
}

pub fn save() {
    with(|e| {
        let text = text_of(&e.doc);
        if std::fs::write(&e.file, &text).is_err() {
            e.status = format!("cannot write {}", e.file);
            return;
        }
        e.dirty = false;
        // the store's values beside it, when there are any and a file to put them in
        if !e.data_file.is_empty() {
            let _ = std::fs::write(&e.data_file, e.data.dump_indented(2) + "\n");
        }
        e.status = format!("saved {} bytes", text.len());
    });
}

/// Saves, then signs what was saved with the key file: `<doc>.sig` beside it, and the
/// public key the app trusts said in the status.
pub fn sign() {
    if with(|e| e.key_file.is_empty()) {
        with(|e| e.status = "name the private key's file first".into());
        return;
    }
    save();
    with(|e| {
        let Ok(key) = std::fs::read_to_string(&e.key_file) else {
            e.status = format!("cannot read {}", e.key_file);
            return;
        };
        let Ok(bytes) = std::fs::read(&e.file) else {
            e.status = format!("cannot read {}", e.file);
            return;
        };
        match rdil_dyn::sign_document(&bytes, &key) {
            Ok((sig, public)) => match std::fs::write(format!("{}.sig", e.file), format!("{sig}\n")) {
                Ok(()) => {
                    e.status = format!("signed: {}.sig. The app trusts it with rdil_dyn::set_trusted_key(\"{public}\")", e.file);
                    println!("dil-preview: {}", e.status);
                }
                Err(x) => e.status = format!("cannot write {}.sig: {x}", e.file),
            },
            Err(x) => e.status = format!("not signed: {x}"),
        }
    });
}

pub fn set_data(key: &str, value: &str) {
    if key.is_empty() {
        return;
    }
    with(|e| {
        let v = parse_doc(value.as_bytes()).unwrap_or_else(|| Json::String(value.into())); // not JSON: the text itself
        if !e.data.is_object() {
            e.data = Json::Object(Default::default());
        }
        e.data.set(key, v);
        load_data(e);
        e.status = format!("@{key} set");
    });
}

pub fn toggle_interact() {
    with(|e| {
        e.interact = !e.interact;
        e.status = if e.interact { "taps reach the document; its actions are logged" } else { "editing" }.into();
    });
}

/// A node's handler named an action while taps reach the document: logged, newest first.
pub fn action(name: &str, node_id: &str) {
    with(|e| {
        let line = if node_id.is_empty() { name.to_string() } else { format!("{name}   from #{node_id}") };
        println!("dil-preview: action {line}");
        e.actions.insert(0, line);
        e.actions.truncate(100);
    });
}

// ---- scripted commands (--edit-do) ----

thread_local! {
    static SCRIPT: RefCell<(Vec<String>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

/// "add Text; set text=Hi; click 300,400; drag ...; save": run one a frame, as a check
/// drives the editor. Coordinates are device pixels.
pub fn script(commands: &str) {
    let cmds: Vec<String> = commands.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    SCRIPT.with_borrow_mut(|s| *s = (cmds, 0));
}

/// Runs the next command, if there is one; false once there are none left. `to_window`
/// turns device pixels into the window's.
pub fn script_step(cx: &mut Cx, scale: f32, to_window: &dyn Fn(f32, f32) -> (f32, f32)) -> bool {
    let Some(cmd) = SCRIPT.with_borrow_mut(|s| {
        let c = s.0.get(s.1).cloned();
        s.1 += 1;
        c
    }) else {
        return false;
    };
    let (verb, arg) = cmd.split_once(' ').map_or((cmd.as_str(), ""), |(v, a)| (v, a.trim()));
    let kv = || arg.split_once('=').map_or((arg.trim().to_string(), String::new()), |(k, v)| (k.trim().to_string(), v.trim().to_string()));
    let nums = |s: &str| s.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect::<Vec<_>>();
    println!("dil-preview: edit-do: {cmd}");
    match verb {
        "select" => select(arg.parse().unwrap_or(0)),
        "add" => add(arg),
        "set" => {
            let (k, v) = kv();
            set_prop(&k, &v);
        }
        "id" => set_id(arg),
        "data" => {
            let (k, v) = kv();
            set_data(&k, &v);
        }
        "delete" => delete(),
        "up" => shift(-1),
        "down" => shift(1),
        "in" => indent(),
        "out" => outdent(),
        "undo" => undo(),
        "redo" => redo(),
        "save" => save(),
        "interact" => toggle_interact(),
        "sign" => {
            with(|e| e.key_file = arg.to_string());
            sign();
        }
        "click" | "drag" => {
            let n = nums(arg);
            if n.len() >= 2 {
                let a = to_window(n[0], n[1]);
                let b = if n.len() >= 4 { to_window(n[2], n[3]) } else { a };
                if with(|e| e.interact) {
                    println!("dil-preview: edit-do: {verb} is the editor's; turn `interact` off first");
                } else {
                    press(cx, a, scale);
                    if verb == "drag" {
                        for k in 1..=8 {
                            move_to(cx, (a.0 + (b.0 - a.0) * k as f32 / 8.0, a.1 + (b.1 - a.1) * k as f32 / 8.0), scale);
                        }
                    }
                    release(cx, b, scale);
                }
            }
        }
        "drop" => {
            // drop Text@300,400
            if let Some((kind, at)) = arg.split_once('@') {
                let n = nums(at);
                if n.len() >= 2 {
                    with(|e| e.armed = kind.to_string());
                    drop_from_panel(cx, to_window(n[0], n[1]));
                }
            }
        }
        _ => println!("dil-preview: edit-do: unknown command '{verb}'"),
    }
    let status = with(|e| e.status.clone());
    if !status.is_empty() {
        println!("dil-preview: editor: {status}");
    }
    // what a check reads: the document's problems after the command, as the panel lists them
    build_canvas(cx);
    for p in with(|e| e.report.errors.clone()) {
        println!("dil-preview: problem: {p}");
    }
    true
}
