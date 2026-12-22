//! What sema asks of an element and of the words its values are written in
//! (dil_sema.cpp 3863..4723, between find_spec and builtin_structs). In dilc's order.
//!
//! dilc's helpers read through pointers (`e.instance_of->base`, `child.parent`); here an
//! element is an id into the compile's arena and a component an id into `File::components`,
//! so the helpers that follow either one take the `File`.

use super::element_tables::find_spec;
use super::tables::*;
use super::*;
use super::tail::enum_family;
use crate::ast::{Assignment, ElemId, Element, Expr, ExprKind, File, PropDecl, Type, Unit};

pub fn flick_kind(kind: &str) -> bool {
    super::element_tables::flick_kind(kind)
}

/// ListView, GridView or MasonryView, which the compiler treats alike.
pub fn view_kind(kind: &str) -> bool {
    matches!(kind, "ListView" | "GridView" | "MasonryView")
}

/// TableView, and the header views that head one.
pub fn table_kind(kind: &str) -> bool {
    matches!(kind, "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView")
}

/// A view whose rows are copies of a delegate it makes and drops.
pub fn delegate_view_kind(kind: &str) -> bool {
    view_kind(kind) || kind == "PathView" || table_kind(kind)
}

pub fn is_container(kind: &str) -> bool {
    matches!(
        kind,
        "MouseArea"
            | "MultiPointTouchArea"
            | "DropArea"
            | "Flickable"
            | "ListView"
            | "GridView"
            | "MasonryView"
            | "PathView"
            | "TableView"
            | "HorizontalHeaderView"
            | "VerticalHeaderView"
            | "TreeView"
            | "Loader"
            | "VerticalLayout"
            | "HorizontalLayout"
            | "GridLayout"
            | "ScrollView"
            | "Item"
            | "Rectangle"
            | "Row"
            | "Column"
            | "Flow"
            | "Grid"
            | "StackLayout"
            | "Image"
            // a Canvas holds what is drawn over it,
            | "Canvas"
            // a TestCase's root is an ordinary ItemContainer
            | "TestCase"
    )
}

/// The positioners: children at their own sizes, never stretched.
pub fn is_positioner(kind: &str) -> bool {
    matches!(kind, "Row" | "Column" | "Flow" | "Grid")
}

/// `Q.Name` with Q a bare identifier: (Q, Name).
fn qualified(v: &Expr) -> Option<(&str, &str)> {
    if v.kind != ExprKind::Member || v.a.is_empty() || v.a[0].kind != ExprKind::Ident {
        return None;
    }
    Some((&v.a[0].text, &v.text))
}

/// A literal-only value as one word: the string DIL has always taken, or the constant
/// for it. `family`: 'h' horizontal alignment, 'v' vertical, 'e' either axis's, 'd' a
/// direction, 'f' a flow. "" when it is neither, or a word for the other axis.
pub fn enum_word(v: &Expr, family: u8) -> String {
    if v.kind == ExprKind::StringLit {
        let t = v.text.as_str();
        let ok = match family {
            b'd' => t == "leftToRight" || t == "rightToLeft",
            b'f' => t == "leftToRight" || t == "topToBottom",
            _ => matches!(t, "start" | "center" | "end" | "stretch") || (family == b'h' && t == "justify"),
        };
        return if ok { t.to_string() } else { String::new() };
    }
    let Some((q, n)) = qualified(v) else { return String::new() };
    let w = |s: &str| s.to_string();
    if family == b'd' {
        return match (q, n) {
            ("Dil", "LeftToRight") => w("leftToRight"),
            ("Dil", "RightToLeft") => w("rightToLeft"),
            _ => String::new(),
        };
    }
    if family == b'f' {
        if q != "Flow" && q != "Grid" {
            return String::new();
        }
        return match n {
            "LeftToRight" => w("leftToRight"),
            "TopToBottom" => w("topToBottom"),
            _ => String::new(),
        };
    }
    // each type that has the alignment properties has the words too
    if !matches!(q, "Dil" | "Text" | "Grid" | "Image" | "AnimatedImage" | "TextInput" | "TextEdit") {
        return String::new();
    }
    let h = family == b'h' || family == b'e';
    let vv = family == b'v' || family == b'e';
    match n {
        "AlignCenter" => w("center"),
        "AlignLeft" if h => w("start"),
        "AlignHCenter" if h => w("center"),
        "AlignRight" if h => w("end"),
        "AlignJustify" if family == b'h' => w("justify"),
        "AlignTop" if vv => w("start"),
        "AlignVCenter" if vv => w("center"),
        "AlignBottom" if vv => w("end"),
        _ => String::new(),
    }
}

/// `e` rewritten into the string literal `word`.
fn into_string(e: &mut Expr, word: &str) -> bool {
    e.kind = ExprKind::StringLit;
    e.text = word.to_string();
    e.a.clear();
    true
}

/// `Text.ElideRight`, `Label.WordWrap`, `Text.AlignHCenter`, where a string is wanted:
/// rewrites the expression into the string a control that forwards these takes. False,
/// untouched, for anything else.
pub fn text_enum_as_string(e: &mut Expr) -> bool {
    if e.kind != ExprKind::Member || e.a.len() != 1 || e.a[0].kind != ExprKind::Ident {
        return false;
    }
    let q = e.a[0].text.clone();
    let n = e.text.clone();
    let (q, n) = (q.as_str(), n.as_str());
    // a TextField's echoMode
    if (q == "TextInput" || q == "TextField") && matches!(n, "Normal" | "Password" | "NoEcho" | "PasswordEchoOnEdit") {
        return into_string(e, n);
    }
    // a control's font.capitalization
    if q == "Font" && matches!(n, "MixedCase" | "AllUppercase" | "AllLowercase" | "Capitalize" | "SmallCaps") {
        return into_string(e, n);
    }
    // what an Image's fillMode reads as (dilc review 2026-10-21b)
    if q == "Image" || q == "AnimatedImage" {
        if matches!(n, "Stretch" | "PreserveAspectFit" | "PreserveAspectCrop" | "Tile" | "TileVertically" | "TileHorizontally" | "Pad") {
            return into_string(e, n);
        }
        return false;
    }
    // what Accessible.role reads as (dilc review 2026-10-21c #4)
    if q == "Accessible" {
        if enum_family(Sink::RoleEnum).is_some_and(|f| f.names.contains(&n)) {
            return into_string(e, n);
        }
        return false;
    }
    // Text.Normal, a Text's style
    if (q == "Text" || q == "Label") && n == "Normal" {
        return into_string(e, n);
    }
    if !matches!(q, "Text" | "Label" | "Dil" | "TextArea" | "TextEdit") {
        return false;
    }
    let mut word = "";
    const WORDS: [&str; 13] = [
        "NoWrap",
        "WordWrap",
        "WrapAnywhere",
        "Wrap",
        "ElideNone",
        "ElideLeft",
        "ElideMiddle",
        "ElideRight",
        "ElideMiddleStart",
        "ElideMiddleEnd",
        "Outline",
        "Raised",
        "Sunken",
    ];
    if let Some(w) = WORDS.iter().find(|w| **w == n) {
        word = w;
    }
    if n == "WrapAtWordBoundaryOrAnywhere" {
        word = "Wrap";
    }
    match n {
        "AlignLeft" | "AlignTop" => word = "start",
        "AlignHCenter" | "AlignVCenter" | "AlignCenter" => word = "center",
        "AlignRight" | "AlignBottom" => word = "end",
        "AlignJustify" => word = "justify",
        _ => {}
    }
    if word.is_empty() {
        return false;
    }
    into_string(e, word)
}

/// A word from `known`, written as a string or as `Q.Word` (Q one of `scopes`) with its
/// first letter lowered.
fn lowered_word(v: &Expr, scopes: &[&str], known: impl Fn(&str) -> bool) -> String {
    if v.kind == ExprKind::StringLit {
        return if known(&v.text) { v.text.clone() } else { String::new() };
    }
    let Some((q, n)) = qualified(v) else { return String::new() };
    if !scopes.contains(&q) || n.is_empty() {
        return String::new();
    }
    let mut n = n.to_string();
    n[..1].make_ascii_lowercase();
    if known(&n) { n } else { String::new() }
}

/// `transformOrigin`: Item.TopLeft and the rest, or the same words as strings.
pub fn origin_word(v: &Expr) -> String {
    lowered_word(v, &["Item"], |t| matches!(t, "topLeft" | "top" | "topRight" | "left" | "center" | "right" | "bottomLeft" | "bottom" | "bottomRight"))
}

/// `boundsBehavior`: Flickable.StopAtBounds and the rest, or the same words as strings.
pub fn bounds_word(v: &Expr) -> String {
    lowered_word(v, &["Flickable"], |t| matches!(t, "stopAtBounds" | "dragOverBounds" | "overshootBounds" | "dragAndOvershootBounds"))
}

/// `flickableDirection`: Flickable.AutoFlickDirection and the rest, or "auto",
/// "horizontal", "vertical", "horizontalAndVertical" and "autoIfNeeded".
pub fn flick_dir_word(v: &Expr) -> String {
    if v.kind == ExprKind::StringLit {
        return if matches!(v.text.as_str(), "auto" | "horizontal" | "vertical" | "horizontalAndVertical" | "autoIfNeeded") { v.text.clone() } else { String::new() };
    }
    let Some((q, n)) = qualified(v) else { return String::new() };
    if q != "Flickable" {
        return String::new();
    }
    match n {
        "AutoFlickDirection" => "auto",
        "HorizontalFlick" => "horizontal",
        "VerticalFlick" => "vertical",
        "HorizontalAndVerticalFlick" => "horizontalAndVertical",
        "AutoFlickIfNeeded" => "autoIfNeeded",
        _ => "",
    }
    .to_string()
}

/// A scroll bar's `policy`: ScrollBar.AsNeeded, AlwaysOff or AlwaysOn, or the same words.
pub fn bar_policy_word(v: &Expr) -> String {
    lowered_word(v, &["ScrollBar", "ScrollIndicator"], |t| matches!(t, "asNeeded" | "alwaysOff" | "alwaysOn"))
}

/// `gesturePolicy`, as a word: TapHandler.DragThreshold, or the same as a string.
pub fn policy_word(v: &Expr) -> String {
    lowered_word(v, &["TapHandler"], |t| matches!(t, "dragThreshold" | "withinBounds" | "releaseWithinBounds" | "dragWithinBounds"))
}

/// `orientation`: Dil.Vertical, Dil.Horizontal, or the same as strings.
pub fn vert_word(v: &Expr) -> String {
    if v.kind == ExprKind::StringLit {
        return if v.text == "vertical" || v.text == "horizontal" { v.text.clone() } else { String::new() };
    }
    let Some((q, n)) = qualified(v) else { return String::new() };
    if q != "Dil" && q != "ListView" {
        return String::new();
    }
    match n {
        "Vertical" => "vertical",
        "Horizontal" => "horizontal",
        _ => "",
    }
    .to_string()
}

/// One of `acceptedButtons`: Dil.LeftButton, or "left".
pub fn button_word(v: &Expr) -> String {
    if v.kind == ExprKind::StringLit {
        return if matches!(v.text.as_str(), "left" | "right" | "middle" | "all") { v.text.clone() } else { String::new() };
    }
    let Some((q, n)) = qualified(v) else { return String::new() };
    if q != "Dil" {
        return String::new();
    }
    match n {
        "LeftButton" => "left",
        "RightButton" => "right",
        "MiddleButton" => "middle",
        "AllButtons" => "all",
        _ => "",
    }
    .to_string()
}

/// Places each child where the child says, rather than deciding for it.
pub fn is_free(kind: &str) -> bool {
    matches!(kind, "Item" | "Rectangle" | "MouseArea" | "MultiPointTouchArea" | "DropArea" | "Flickable" | "Loader" | "Image" | "Canvas")
}

/// A property that says where an element goes or how big it is, rather than how it draws:
/// the only kind an instance can be given from outside. By identity, as dilc compares
/// pointers into its tables.
pub fn placement_spec(spec: SpecRef) -> bool {
    [kCommon, kAttached, kAnchors, kMirroring, kAccessible, kToolTip, kToolPiece, kKeys, kKeyNavigation]
        .iter()
        .any(|t| t.iter().any(|p| core::ptr::eq(p, spec)))
}

pub use super::element_tables::synonym_of;

/// What an element behaves as: an instance of a component behaves as that component's
/// root element.
pub fn kind_of<'f>(f: &'f File, e: &'f Element) -> &'f str {
    match e.instance_of {
        Some(c) => &f.components[c.idx()].base,
        None => &e.kind,
    }
}

/// What an element behaves as *to its children*: an instance's `default property`
/// container's rules.
pub fn parent_kind<'f>(f: &'f File, e: &'f Element) -> &'f str {
    if let Some(c) = e.instance_of {
        let c = &f.components[c.idx()];
        if c.default_container.is_some() {
            return &c.default_kind;
        }
    }
    kind_of(f, e)
}

/// The literal a property is written as, by name, among an element's states and props:
/// Some(true/false) when written, None when not.
fn written_word(e: &Element, name: &str, is_default: impl Fn(&str) -> bool) -> Option<bool> {
    if e.state_slots.iter().any(|st| st.0.name == name) {
        return Some(true); // driven by something other than a literal: assume it could
    }
    let a = e.props.iter().find(|a| a.name == name)?;
    let Some(v) = &a.value else { return Some(true) };
    if v.kind == ExprKind::StringLit || v.kind == ExprKind::Member {
        return Some(!is_default(&v.text));
    }
    Some(true)
}

/// Whether a Text may wrap: a wrapMode other than NoWrap, or something other than a
/// literal decides it.
pub fn text_may_wrap(el: &Element) -> bool {
    written_word(el, "wrapMode", |t| t == "NoWrap").unwrap_or(false)
}

/// Whether a Flow wraps left to right (its own default).
pub fn flow_wraps_at_width(f: &File, el: &Element) -> bool {
    if kind_of(f, el) != "Flow" {
        return false;
    }
    if el.state_slots.iter().any(|st| st.0.name == "flow") {
        return true;
    }
    for a in &el.props {
        if a.name != "flow" {
            continue;
        }
        let Some(v) = &a.value else { return true };
        if v.kind == ExprKind::StringLit {
            return v.text != "topToBottom";
        }
        if v.kind == ExprKind::Member {
            return v.text != "TopToBottom";
        }
        return true;
    }
    true // no `flow:` written: a Flow wraps left to right by default
}

/// The other way round: a Flow that may run top to bottom wraps its columns at its height
/// (review 2026-11-21d).
pub fn flow_wraps_at_height(f: &File, el: &Element) -> bool {
    if kind_of(f, el) != "Flow" {
        return false;
    }
    if el.state_slots.iter().any(|st| st.0.name == "flow") {
        return true;
    }
    for a in &el.props {
        if a.name != "flow" {
            continue;
        }
        let Some(v) = &a.value else { return true };
        if v.kind == ExprKind::StringLit {
            return v.text == "topToBottom";
        }
        if v.kind == ExprKind::Member {
            return v.text == "TopToBottom";
        }
        return true;
    }
    false // no `flow:` written: left to right
}

/// Whether a Text that may wrap, or a Flow that wraps at its width, is inside the element
/// (not the element itself).
pub fn holds_wrapping_text(f: &File, el: &Element) -> bool {
    el.children.iter().any(|&c| {
        let ch = f.elem(c);
        !ch.repeat && ((kind_of(f, ch) == "Text" && text_may_wrap(ch)) || flow_wraps_at_width(f, ch) || holds_wrapping_text(f, ch))
    })
}

/// ...and to one child in particular: an element given to a slot is placed by the slot's
/// holder.
pub fn parent_kind_for<'f>(f: &'f File, e: ElemId, child: &'f Element) -> &'f str {
    let el = f.elem(e);
    if child.parent == Some(e)
        && !child.slot_name.is_empty()
        && let Some(c) = el.instance_of
        && let Some(s) = f.components[c.idx()].find_slot(&child.slot_name)
        && s.holder_elem.is_some()
    {
        return &s.holder_kind;
    }
    parent_kind(f, el)
}

/// A component's property, when the element is an instance of one.
pub fn instance_prop<'f>(f: &'f File, e: &Element, name: &str) -> Option<&'f PropDecl> {
    let c = &f.components[e.instance_of?.idx()];
    c.props.iter().find(|p| p.name == name || (!p.dotted.is_empty() && p.dotted == name))
}

/// The properties that decide an element's own extent, as opposed to what its content
/// measures to.
pub fn is_size_input(n: &str) -> bool {
    matches!(
        n,
        "x" | "y" | "width" | "height" | "minWidth" | "maxWidth" | "minHeight" | "maxHeight" | "stretch" | "alignment" | "visible" | "columnSpan" | "rowSpan"
    ) || n.starts_with("Layout.")
        || n.starts_with("anchors.")
        || n.starts_with("LayoutMirroring.")
}

pub fn is_layout(kind: &str) -> bool {
    matches!(kind, "VerticalLayout" | "HorizontalLayout" | "GridLayout")
}

pub fn hex_digit(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        _ => -1,
    }
}

/// `width: content` / `fill`.
fn is_size_keyword(v: &Expr, words: &[&str]) -> bool {
    v.kind == ExprKind::Ident && words.contains(&v.text.as_str())
}

/// How a read of `el.width` ('w') or `el.height` ('h') is answered, 
/// 'b' its own binding's value, 'i' its implicit size, 'o' (an
/// instance) what its component's root gives itself, 0 what layout made of it.
pub fn size_as_property(f: &File, id: ElemId, axis: u8) -> u8 {
    let el = f.elem(id);
    let Some(parent) = el.parent else { return 0 };
    let side = if axis == b'w' { "width" } else { "height" };
    // a popup is as big as it says it is, open or not
    if el.overlay {
        if el.instance_of.is_none() {
            return 0;
        }
        // not a Window: the person resizes that one
        let a = if el.kind == "Window" { None } else { find_assignment(el, side) };
        if let Some(v) = a.and_then(|a| a.value.as_deref())
            && !is_size_keyword(v, &["content", "fill"])
            && v.unit != Unit::Percent
        {
            return b'b';
        }
        return b'i';
    }
    // sized from outside: a layout that stretches what it holds, or anchors
    let pk = parent_kind_for(f, parent, el);
    if matches!(pk, "VerticalLayout" | "HorizontalLayout" | "GridLayout" | "StackLayout" | "SwipeView") {
        return 0;
    }
    let has = |n: &str| find_assignment(el, n).is_some();
    if has("anchors.fill") {
        return 0;
    }
    if axis == b'w' && has("anchors.left") && has("anchors.right") {
        return 0;
    }
    if axis == b'h' && has("anchors.top") && has("anchors.bottom") {
        return 0;
    }
    if let Some(v) = find_assignment(el, side).and_then(|a| a.value.as_deref()) {
        if is_size_keyword(v, &["content", "fill"]) || v.unit == Unit::Percent {
            return 0;
        }
        return b'b';
    }
    // not an Image: its implicit size is its picture's
    if matches!(el.kind.as_str(), "Text" | "Row" | "Column" | "Flow" | "Grid") {
        return b'i';
    }
    // an instance nothing sizes is as big as it says it is, unless its component's root
    // fills what holds it on that axis
    if let Some(c) = el.instance_of
        && let Some(root) = f.components[c.idx()].root
    {
        if let Some(v) = find_assignment(f.elem(root), side).and_then(|a| a.value.as_deref()) {
            if is_size_keyword(v, &["fill"]) || v.unit == Unit::Percent {
                return 0;
            }
            // the root sizes itself (SyncBanner's `height: col.height + 24`)
            if !is_size_keyword(v, &["content"]) {
                return b'o';
            }
        }
        return b'i';
    }
    0
}

/// Whether an anchor decides the element's position on the axis of `geo` ('x' or 'y').
pub fn has_anchor_on(e: &Element, geo: u8) -> bool {
    const X: [&str; 5] = ["anchors.left", "anchors.right", "anchors.horizontalCenter", "anchors.fill", "anchors.centerIn"];
    const Y: [&str; 6] = ["anchors.top", "anchors.bottom", "anchors.verticalCenter", "anchors.baseline", "anchors.fill", "anchors.centerIn"];
    let names: &[&str] = if geo == b'x' { &X } else { &Y };
    e.props.iter().any(|a| names.contains(&a.name.as_str()))
}

pub fn find_assignment<'e>(e: &'e Element, name: &str) -> Option<&'e Assignment> {
    e.props.iter().find(|a| a.name == name)
}

pub fn slot_of(e: &Element, name: &str) -> i32 {
    find_assignment(e, name).filter(|a| a.slot >= 0).map_or(-1, |a| a.slot)
}

/// The slot a state writes `name` of `e` through, or -1. By field, since a grouped and a
/// flat name can spell the same one.
pub fn state_slot_of(f: &File, e: &Element, name: &str) -> i32 {
    if e.state_slots.is_empty() {
        return -1;
    }
    let Some(spec) = find_spec(kind_of(f, e), name) else { return -1 };
    e.state_slots.iter().find(|st| st.0.field == spec.field).map_or(-1, |st| st.1)
}

/// The flags of `Dil.AlignRight | Dil.AlignVCenter`, left to right.
pub fn alignment_flags<'e>(v: &'e Expr, out: &mut Vec<&'e Expr>) {
    if v.kind == ExprKind::Binary && v.op == "|" && v.a.len() == 2 {
        alignment_flags(&v.a[0], out);
        alignment_flags(&v.a[1], out);
        return;
    }
    out.push(v);
}

/// Whether a layout child may take a share of room along its layout.
pub fn fills_along(e: &Element, horizontal: bool) -> bool {
    let fill = find_assignment(e, if horizontal { "Layout.fillWidth" } else { "Layout.fillHeight" });
    if let Some(fl) = fill
        && let Some(v) = &fl.value
        && !fl.written
        && v.kind == ExprKind::BoolLit
    {
        return v.bval;
    }
    if fill.is_some() {
        return true;
    }
    stretches(e)
}

/// How a layout child sits across its layout: "stretch", "start", "center" or "end", or
/// "any" when a binding decides.
pub fn across_mode(e: &Element, horizontal: bool) -> String {
    let mut word = String::new();
    if let Some(la) = find_assignment(e, "Layout.alignment") {
        word = la.literal.split('|').next().unwrap_or("").to_string();
    }
    if word.is_empty() {
        word = literal_of(e, "alignment", "stretch");
    }
    let Some(fill) = find_assignment(e, if horizontal { "Layout.fillWidth" } else { "Layout.fillHeight" }) else { return word };
    match &fill.value {
        Some(v) if !fill.written && v.kind == ExprKind::BoolLit => {
            if v.bval {
                "stretch".into()
            } else if word == "stretch" {
                "start".into()
            } else {
                word
            }
        }
        _ => "any".into(),
    }
}

pub fn literal_of(e: &Element, name: &str, fallback: &str) -> String {
    let a = find_assignment(e, name);
    if let Some(a) = a
        && !a.literal.is_empty()
    {
        return a.literal.clone();
    }
    match a.and_then(|a| a.value.as_deref()) {
        Some(v) if v.kind == ExprKind::StringLit => v.text.clone(),
        _ => fallback.to_string(),
    }
}

pub fn stretches(e: &Element) -> bool {
    let Some(a) = find_assignment(e, "stretch") else { return false };
    // a handler can set it, so it may stretch whatever the .dil says
    let Some(v) = &a.value else { return true };
    if a.written {
        return true;
    }
    !(v.kind == ExprKind::Number && v.num == 0.0)
}

pub fn scroll_vertical(e: &Element) -> bool {
    literal_of(e, "orientation", "vertical") != "horizontal"
}

/// Whether a string expression can produce a newline. Conservative.
pub fn may_newline(e: &Expr) -> bool {
    match e.kind {
        ExprKind::StringLit => e.text.contains('\n'),
        ExprKind::Interp => e.parts.iter().any(|p| {
            if !p.is_expr {
                p.literal.contains('\n')
            } else {
                p.expr.as_ref().is_some_and(|x| x.ty == Type::of(crate::ast::TypeKind::String) || x.ty == Type::default())
            }
        }),
        ExprKind::Ternary => may_newline(&e.a[1]) || may_newline(&e.a[2]),
        ExprKind::Number | ExprKind::BoolLit => false,
        _ => true,
    }
}

/// A Text's height changes with its string only if it wraps or the string can hold a
/// newline.
pub fn text_height_varies(e: &Element) -> bool {
    if let Some(w) = find_assignment(e, "wrap")
        && (w.written || !w.value.as_ref().is_some_and(|v| v.kind == ExprKind::BoolLit && !v.bval))
    {
        return true;
    }
    find_assignment(e, "text").is_some_and(|t| t.written || t.value.as_ref().is_none_or(|v| may_newline(v)))
}

pub fn element_name(e: &Element) -> String {
    if !e.id.is_empty() {
        e.id.clone()
    } else if e.spelled.is_empty() {
        e.kind.clone()
    } else {
        e.spelled.clone()
    }
}

/// The kind as the .dil wrote it, for messages.
pub fn written_kind(e: &Element) -> String {
    if e.spelled.is_empty() { e.kind.clone() } else { e.spelled.clone() }
}

/// What DIL's items have and others do not: a component may declare a property by one of
/// these names.
pub fn dil_only_name(n: &str) -> bool {
    matches!(n, "minWidth" | "maxWidth" | "minHeight" | "maxHeight" | "stretch" | "alignment")
}

/// Every name that can be read on `el`, whether or not anything assigns it.
pub fn readable_name(f: &File, el: &Element, n: &str) -> bool {
    if matches!(n, "x" | "y" | "width" | "height" | "implicitWidth" | "implicitHeight") {
        return true;
    }
    let k = kind_of(f, el);
    if k == "ScrollView" && matches!(n, "offset" | "contentWidth" | "contentHeight") {
        return true;
    }
    if flick_kind(k) && (n == "contentX" || n == "contentY") {
        return true;
    }
    if instance_prop(f, el, n).is_some() {
        return true;
    }
    find_spec(k, n).is_some()
}
