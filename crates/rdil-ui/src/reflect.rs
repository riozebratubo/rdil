//! Reflection (dil_reflect.h / dil_reflect.cpp): a component's properties, signals and
//! elements by name, for a host that did not compile the screen -- the test framework's
//! selectors and spies now, the preview's panel later.
//!
//! rdilc writes the per-screen part only when asked (`--test-hooks`): a [`TypeInfo`] and an
//! `impl Reflect`. The element tables here belong to the runtime's own kinds, identical for
//! every screen ever compiled, so they are written once.
//!
//! Writes go through the generated `set_<name>()`, never at the field, so a write dirties
//! exactly the slots rdilc worked out it should.
//!
//! The value types: int, real, bool, string, color, and the .dil's own enums (by name and
//! number) and structs (their fields by name), D83. Lists are not here yet.

use crate::generated::append;
use crate::item::{ItemId, Kind, Node, Tree};
use crate::layouts::Axis;
use crate::values::{Align, Color, SizeMode, bounded};
use crate::{Cx, Panel};
use rdil_core::Handle;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Int,
    Real,
    Bool,
    String,
    Color,
    /// one of the .dil's enums: a value's name and number (D83)
    Enum,
    /// one of the .dil's structs: its fields by name, in the order declared (D83)
    Struct,
}

impl ValueType {
    /// Spelled as the .dil spells them.
    pub fn name(self) -> &'static str {
        match self {
            ValueType::Int => "int",
            ValueType::Real => "real",
            ValueType::Bool => "bool",
            ValueType::String => "string",
            ValueType::Color => "color",
            ValueType::Enum => "enum",
            ValueType::Struct => "struct",
        }
    }
}

/// A property's value, tagged.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i32),
    /// a .dil's real is a double
    Real(f64),
    Bool(bool),
    String(String),
    Color(Color),
    /// an enum's value: its name in the .dil, and its number
    Enum { name: &'static str, value: i32 },
    /// a struct: each field by its name in the .dil, in the order declared
    Struct(Vec<(&'static str, Value)>),
}

impl Value {
    pub fn ty(&self) -> ValueType {
        match self {
            Value::Int(_) => ValueType::Int,
            Value::Real(_) => ValueType::Real,
            Value::Bool(_) => ValueType::Bool,
            Value::String(_) => ValueType::String,
            Value::Color(_) => ValueType::Color,
            Value::Enum { .. } => ValueType::Enum,
            Value::Struct(_) => ValueType::Struct,
        }
    }
    /// A struct's field by its .dil name (DIL's `dil::field_of`); None for no such field, or
    /// a value that is not a struct.
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Struct(fs) => fs.iter().find(|(n, _)| *n == name).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Value> {
        match self {
            Value::Struct(fs) => fs.iter_mut().find(|(n, _)| *n == name).map(|(_, v)| v),
            _ => None,
        }
    }
    /// An enum value's name (DIL's `dil::enum_name_of`); "" for anything else.
    pub fn enum_name(&self) -> &'static str {
        match self {
            Value::Enum { name, .. } => name,
            _ => "",
        }
    }
    // Deliberately lenient: a panel that edits an int should still be able to hand it back
    // to a real property without the caller checking first.
    pub fn as_int(&self) -> i32 {
        match self {
            Value::Int(i) => *i,
            Value::Real(r) => *r as i32,
            Value::Enum { value, .. } => *value,
            _ => 0,
        }
    }
    pub fn as_real(&self) -> f64 {
        match self {
            Value::Int(i) => *i as f64,
            Value::Real(r) => *r,
            _ => 0.0,
        }
    }
    pub fn as_bool(&self) -> bool {
        matches!(self, Value::Bool(true))
    }
    pub fn as_color(&self) -> Color {
        match self {
            Value::Color(c) => *c,
            _ => Color::default(),
        }
    }
    pub fn as_string(&self) -> &str {
        match self {
            Value::String(s) => s,
            _ => "",
        }
    }
}

// ---- between Rust values and Values ----
//
// Coming back, a Value of the wrong type leaves the target as it was, except that an int
// and a real go into each other, as the panel's number editors need.

pub trait Reflected: Sized {
    fn to_value(&self) -> Value;
    /// None: a value of another type.
    fn from_value(v: &Value) -> Option<Self>;
}

impl Reflected for i32 {
    fn to_value(&self) -> Value {
        Value::Int(*self)
    }
    fn from_value(v: &Value) -> Option<i32> {
        matches!(v, Value::Int(_) | Value::Real(_)).then(|| v.as_int())
    }
}

impl Reflected for f64 {
    fn to_value(&self) -> Value {
        Value::Real(*self)
    }
    fn from_value(v: &Value) -> Option<f64> {
        matches!(v, Value::Int(_) | Value::Real(_)).then(|| v.as_real())
    }
}

impl Reflected for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
    fn from_value(v: &Value) -> Option<bool> {
        matches!(v, Value::Bool(_)).then(|| v.as_bool())
    }
}

impl Reflected for Color {
    fn to_value(&self) -> Value {
        Value::Color(*self)
    }
    fn from_value(v: &Value) -> Option<Color> {
        matches!(v, Value::Color(_)).then(|| v.as_color())
    }
}

impl Reflected for String {
    fn to_value(&self) -> Value {
        Value::String(self.clone())
    }
    fn from_value(v: &Value) -> Option<String> {
        matches!(v, Value::String(_)).then(|| v.as_string().to_string())
    }
}

/// C's `%g`: six significant digits, the zeros at the end dropped, an exponent when the
/// number is very large or very small.
pub fn format_g(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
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

/// A value as text, the way a selector's `{prop='v'}` and the inspector write it: 3, 0.5,
/// true, #RRGGBB, a string as it is (no quotes).
pub fn value_text(v: &Value) -> String {
    match v {
        Value::Int(i) => i.to_string(),
        Value::Real(r) => format_g(*r),
        Value::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
        Value::Color(c) => {
            let mut out = String::new();
            append(&mut out, c); // as the app's own String(color) writes it
            out
        }
        Value::String(s) => s.clone(),
        Value::Enum { name, .. } => name.to_string(),
        Value::Struct(fs) => {
            let parts: Vec<String> = fs.iter().map(|(n, v)| format!("{n}: {}", value_text(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

// ---- what rdilc writes for a component ----

/// One declared property. Not `settable` when the property is derived -- it has a binding
/// of its own, so writing it would only be overwritten at the next recompute.
#[derive(Clone, Copy, Debug)]
pub struct PropInfo {
    pub name: &'static str,
    pub ty: ValueType,
    pub readonly: bool,
    pub settable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CallbackInfo {
    pub name: &'static str,
    pub param_count: usize,
}

/// One element of the component's tree, in the order rdilc flattened it: parents before
/// children. `id` is what the .dil called it, or "" when it went unnamed.
#[derive(Clone, Copy, Debug)]
pub struct ElementInfo {
    pub id: &'static str,
    /// "Rectangle", "ScrollView", ... as written in the .dil
    pub kind: &'static str,
    /// index into the table; -1 for the root
    pub parent: i32,
}

#[derive(Debug)]
pub struct TypeInfo {
    pub name: &'static str,
    /// What the component is built on, as written after its colon ("Button", "Item",
    /// "TestCase"), for selectors that match a type or what derives it.
    pub base: &'static str,
    pub props: &'static [PropInfo],
    pub callbacks: &'static [CallbackInfo],
    pub elements: &'static [ElementInfo],
}

impl TypeInfo {
    pub fn find_prop(&self, n: &str) -> Option<&'static PropInfo> {
        self.props.iter().find(|p| p.name == n)
    }
    pub fn find_callback(&self, n: &str) -> Option<&'static CallbackInfo> {
        self.callbacks.iter().find(|c| c.name == n)
    }
    /// An element by its .dil id: what the test framework's `#id` selector resolves
    /// against.
    pub fn find_element(&self, id: &str) -> Option<usize> {
        if id.is_empty() {
            return None;
        }
        self.elements.iter().position(|e| e.id == id)
    }
}

/// Hears a component's signals: its name and what it carried.
pub type SignalSink = Rc<dyn Fn(&str, &[Value])>;

/// A generated component as a host that never saw its type works with it.
pub trait Reflect {
    fn type_info(&self) -> &'static TypeInfo;
    /// A declared property, by name.
    fn prop(&self, name: &str) -> Option<Value>;
    /// Through the generated setter, which takes the tree and the frame's context as every
    /// setter does (D30). False: no such property, not settable, or a value of another type.
    fn set_prop(&mut self, cx: &mut crate::Cx, c: &crate::values::Ctx, name: &str, v: &Value) -> bool;
    /// The element at that index of the type's table.
    fn element_at(&self, index: usize) -> Option<ItemId>;
    /// The component an element of this one is an instance of, or None for a plain
    /// element: how `#card/save` reaches into it.
    fn instance_at(&self, index: usize) -> Option<CompRef>;
    /// Adds a listener to every signal this component emits, beside its holder's handlers:
    /// the test framework's SignalSpy. Returns what [`Reflect::detach`] takes.
    fn attach(&mut self, sink: SignalSink) -> u32;
    fn detach(&mut self, listener: u32);
    /// The component as its own type, for what knows it (a suite reading a held control's
    /// alias -- an editor's text, which prop() cannot reach without the tree).
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// What a [`CompRef`] runs on its component.
type Visit<'a> = &'a mut dyn FnMut(&mut dyn Reflect, &mut Cx);
/// ...and how it reaches it: leased from the store for the call.
type Reach = dyn Fn(&mut Cx, Visit<'_>) -> bool;

/// A component in the context's store, its type forgotten.
#[derive(Clone)]
pub struct CompRef {
    with: Rc<Reach>,
}

impl CompRef {
    pub fn of<T: Reflect + 'static>(h: Handle<T>) -> CompRef {
        CompRef {
            with: Rc::new(move |cx, f| h.try_update(cx, |k, cx| f(k, cx)).is_some()),
        }
    }

    /// Runs `f` on the component. None when it is gone, or running further up the stack.
    pub fn with<R>(&self, cx: &mut Cx, f: impl FnOnce(&mut dyn Reflect, &mut Cx) -> R) -> Option<R> {
        let (mut f, mut out) = (Some(f), None);
        (self.with)(cx, &mut |k, cx| {
            if let Some(f) = f.take() {
                out = Some(f(k, cx));
            }
        });
        out
    }
}

impl std::fmt::Debug for CompRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompRef")
    }
}

/// The listeners a generated component keeps for [`Reflect::attach`].
#[derive(Default)]
pub struct Listeners {
    next: u32,
    list: Vec<(u32, SignalSink)>,
}

impl Listeners {
    pub fn attach(&mut self, sink: SignalSink) -> u32 {
        self.next += 1;
        self.list.push((self.next, sink));
        self.next
    }
    pub fn detach(&mut self, listener: u32) {
        self.list.retain(|(id, _)| *id != listener);
    }
    pub fn emit(&self, name: &str, args: &[Value]) {
        // (a listener may detach itself while it is told)
        let now: Vec<SignalSink> = self.list.iter().map(|(_, s)| s.clone()).collect();
        for s in now {
            s(name, args);
        }
    }
}

// ---- type names of live items ----
//
// Generated constructors tag each element's item with its kind and, for a component's
// root, the component's name and what it is built on, so a `Button{text='OK'}` selector
// matches a Button and anything built on one.

/// The tree's reflection tables (DIL's kinds_table and comps_table).
#[derive(Debug, Default)]
pub(crate) struct Tags {
    kinds: crate::side::ByItem<Vec<&'static str>>,
    comps: crate::side::ByItem<CompRef>,
}

impl Tree {
    pub fn tag_kind(&mut self, it: ItemId, kind: &'static str) {
        if kind.is_empty() || self.get(it).is_none() {
            return;
        }
        let v = self.tags.kinds.or_insert_with(it, Vec::new);
        if v.contains(&kind) {
            return;
        }
        // An outer tag (the instance's own type) comes after the root's (its base), and is
        // the more derived: it goes first.
        v.insert(0, kind);
    }

    /// The names `it` answers to, most derived first.
    pub fn kinds_of(&self, it: ItemId) -> &[&'static str] {
        self.tags.kinds.get(&it).map_or(&[], |v| v.as_slice())
    }

    pub fn has_kind(&self, it: ItemId, kind: &str) -> bool {
        self.kinds_of(it).contains(&kind)
    }

    /// `root` is that component's (the outer one tags last: it wins).
    pub fn tag_component(&mut self, root: ItemId, comp: CompRef) {
        if self.get(root).is_some() {
            self.tags.comps.insert(root, comp);
        }
    }

    /// The component whose root `it` is (the outermost one, when an instance's root is
    /// also its holder's root): how a selector's `{prop=}` reaches a component's declared
    /// properties.
    pub fn component_of(&self, it: ItemId) -> Option<CompRef> {
        self.tags.comps.get(&it).cloned()
    }

    pub(crate) fn kinds_forget(&mut self, it: ItemId) {
        self.tags.kinds.remove(&it);
        self.tags.comps.remove(&it);
    }
}

// ---- the runtime's own fields ----

/// One field of an element, as the runtime holds it. Mostly read-only: most of them are
/// written by a binding, or by the layout pass, whenever something they depend on changes,
/// so a value typed in here would be gone at the next recompute.
#[derive(Clone, Copy)]
pub struct ItemPropInfo {
    pub name: &'static str,
    pub ty: ValueType,
    /// stored in surface pixels; divide by the scale for dp
    pub length: bool,
    /// None: the item is not of the kind this field belongs to
    pub get: fn(&Tree, &Node) -> Option<Value>,
    pub set: Option<fn(&mut Tree, ItemId, &Value)>,
}

const fn ro(name: &'static str, ty: ValueType, length: bool, get: fn(&Tree, &Node) -> Option<Value>) -> ItemPropInfo {
    ItemPropInfo { name, ty, length, get, set: None }
}

const fn rw(name: &'static str, ty: ValueType, get: fn(&Tree, &Node) -> Option<Value>, set: fn(&mut Tree, ItemId, &Value)) -> ItemPropInfo {
    ItemPropInfo { name, ty, length: false, get, set: Some(set) }
}

fn f(v: f32) -> Option<Value> {
    Some(Value::Real(v as f64))
}

fn text(s: &str) -> Option<Value> {
    Some(Value::String(s.to_string()))
}

fn align_name(a: Align) -> &'static str {
    match a {
        Align::Start | Align::Implicit => "start",
        Align::Center => "center",
        Align::End => "end",
        Align::Justify => "justify",
        _ => "stretch",
    }
}

fn align_from_name(s: &str) -> Align {
    match s {
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        "justify" => Align::Justify,
        _ => Align::Stretch,
    }
}

fn size_mode_name(m: SizeMode) -> &'static str {
    match m {
        SizeMode::Fill => "fill",
        SizeMode::Content => "content",
        _ => "affine",
    }
}

/// Which lines an item follows, e.g. "left top", or "" when it is placed by x and y.
fn anchored(n: &Node) -> String {
    const NAMES: [&str; 7] = ["left", "right", "horizontalCenter", "top", "bottom", "verticalCenter", "baseline"];
    let mut s = String::new();
    for (i, name) in NAMES.iter().enumerate() {
        if n.anchored_edge(i) {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(name);
        }
    }
    s
}

/// The fields every element has whatever its kind.
pub fn common_props() -> &'static [ItemPropInfo] {
    use ValueType::*;
    static COMMON: [ItemPropInfo; 28] = [
        ro("visible", Bool, false, |_, n| Some(Value::Bool(n.visible))),
        // Interaction-only, not geometry: nothing else writes this once assigned, so an
        // edit here sticks.
        rw("enabled", Bool, |_, n| Some(Value::Bool(n.enabled)), |t, id, v| {
            if let Some(n) = t.get_mut(id) {
                n.enabled = v.as_bool();
            }
        }),
        ro("stretch", Real, false, |_, n| f(n.stretch)),
        ro("alignment", String, false, |_, n| text(align_name(n.align))),
        ro("widthMode", String, false, |_, n| text(size_mode_name(n.w_mode))),
        ro("heightMode", String, false, |_, n| text(size_mode_name(n.h_mode))),
        ro("minWidth", Real, true, |_, n| f(n.min_w)),
        ro("minHeight", Real, true, |_, n| f(n.min_h)),
        ro("maxWidth", Real, true, |_, n| f(if bounded(n.max_w) { n.max_w } else { 0.0 })),
        ro("maxHeight", Real, true, |_, n| f(if bounded(n.max_h) { n.max_h } else { 0.0 })),
        ro("columnSpan", Int, false, |_, n| Some(Value::Int(n.column_span))),
        ro("rowSpan", Int, false, |_, n| Some(Value::Int(n.row_span))),
        ro("x", Real, true, |_, n| f(n.x)),
        ro("y", Real, true, |_, n| f(n.y)),
        ro("z", Real, false, |_, n| f(n.z)),
        // < 0 when nothing overrides what the content measures to
        ro("implicitWidth", Real, false, |_, n| f(n.implicit_w)),
        ro("implicitHeight", Real, false, |_, n| f(n.implicit_h)),
        ro("anchored", String, false, |_, n| Some(Value::String(anchored(n)))),
        ro("anchors.margins", Real, true, |_, n| f(n.anchors.as_ref().map_or(0.0, |a| a.margins))),
        // Layout.*, when the item wrote any: -1 is "not written" for fill, and < 0 is "not
        // given" for a preferred size.
        ro("Layout.fillWidth", Int, false, |_, n| Some(Value::Int(n.layout.as_ref().map_or(-1, |l| l.fill_w as i32)))),
        ro("Layout.fillHeight", Int, false, |_, n| Some(Value::Int(n.layout.as_ref().map_or(-1, |l| l.fill_h as i32)))),
        ro("Layout.preferredWidth", Real, false, |_, n| f(n.layout.as_ref().map_or(-1.0, |l| l.pref_w))),
        ro("Layout.preferredHeight", Real, false, |_, n| f(n.layout.as_ref().map_or(-1.0, |l| l.pref_h))),
        ro("Layout.margins", Real, true, |_, n| f(n.layout.as_ref().map_or(0.0, |l| l.margins))),
        ro("Layout.horizontalStretchFactor", Int, false, |_, n| Some(Value::Int(n.layout.as_ref().map_or(-1, |l| l.stretch_h)))),
        ro("Layout.verticalStretchFactor", Int, false, |_, n| Some(Value::Int(n.layout.as_ref().map_or(-1, |l| l.stretch_v)))),
        ro("LayoutMirroring.enabled", Int, false, |_, n| Some(Value::Int(n.mirror as i32))),
        ro("mirrored", Bool, false, |_, n| Some(Value::Bool(n.mirrored()))),
    ];
    &COMMON
}

/// The box of whatever kind has one.
fn panel_of(n: &Node) -> Option<&Panel> {
    match &n.kind {
        Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => Some(&k.panel),
        Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => Some(&b.panel),
        Kind::GridLayout(g) => Some(&g.panel),
        Kind::Row(p) | Kind::Column(p) => Some(&p.panel),
        Kind::Flow(fl) => Some(&fl.pos.panel),
        Kind::Grid(g) => Some(&g.pos.panel),
        Kind::StackLayout(s) => Some(&s.panel),
        Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => None,
    }
}

fn panel_mut(t: &mut Tree, id: ItemId) -> Option<&mut Panel> {
    match &mut t.get_mut(id)?.kind {
        Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => Some(&mut k.panel),
        Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => Some(&mut b.panel),
        Kind::GridLayout(g) => Some(&mut g.panel),
        Kind::Row(p) | Kind::Column(p) => Some(&mut p.panel),
        Kind::Flow(fl) => Some(&mut fl.pos.panel),
        Kind::Grid(g) => Some(&mut g.pos.panel),
        Kind::StackLayout(s) => Some(&mut s.panel),
        Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => None,
    }
}

// radius and border are lengths (dp, scaled) -- not editable here, to keep the inspector's
// writes in the same units it reads.
const PANEL: [ItemPropInfo; 4] = [
    rw("color", ValueType::Color, |_, n| panel_of(n).map(|p| Value::Color(p.color)), |t, id, v| {
        if let Some(p) = panel_mut(t, id) {
            p.color = v.as_color();
        }
    }),
    ro("radius", ValueType::Real, true, |_, n| panel_of(n).and_then(|p| f(p.radius))),
    ro("border", ValueType::Real, true, |_, n| panel_of(n).and_then(|p| f(p.border))),
    rw("borderColor", ValueType::Color, |_, n| panel_of(n).map(|p| Value::Color(p.border_color)), |t, id, v| {
        if let Some(p) = panel_mut(t, id) {
            p.border_color = v.as_color();
        }
    }),
];

const CLIP: ItemPropInfo = rw(
    "clip",
    ValueType::Bool,
    |_, n| match &n.kind {
        Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => Some(Value::Bool(k.clip)),
        Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => Some(Value::Bool(b.clip)),
        Kind::GridLayout(g) => Some(Value::Bool(g.clip)),
        Kind::StackLayout(s) => Some(Value::Bool(s.clip)),
        _ => None,
    },
    |t, id, v| {
        let on = v.as_bool();
        match t.get_mut(id).map(|n| &mut n.kind) {
            Some(Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _)) => k.clip = on,
            Some(Kind::VerticalLayout(b) | Kind::HorizontalLayout(b)) => b.clip = on,
            Some(Kind::GridLayout(g)) => g.clip = on,
            _ => {}
        }
    },
);

fn positioner(n: &Node) -> Option<&crate::Positioner> {
    match &n.kind {
        Kind::Row(p) | Kind::Column(p) => Some(p),
        Kind::Flow(fl) => Some(&fl.pos),
        Kind::Grid(g) => Some(&g.pos),
        _ => None,
    }
}

const POSITIONER: [ItemPropInfo; 3] = [
    ro("spacing", ValueType::Real, true, |_, n| positioner(n).and_then(|p| f(p.spacing))),
    ro("padding", ValueType::Real, true, |_, n| positioner(n).and_then(|p| f(p.padding))),
    ro("layoutDirection", ValueType::String, false, |_, n| positioner(n).and_then(|p| text(if p.right_to_left { "rightToLeft" } else { "leftToRight" }))),
];

fn flow_name(top_to_bottom: bool) -> Option<Value> {
    text(if top_to_bottom { "topToBottom" } else { "leftToRight" })
}

/// The fields of that kind of element ("Rectangle", "Text", ...).
pub fn element_props(kind: &str) -> &'static [ItemPropInfo] {
    use ValueType::*;
    static ITEM: [ItemPropInfo; 1] = [CLIP];
    static RECTANGLE: [ItemPropInfo; 5] = [CLIP, PANEL[0], PANEL[1], PANEL[2], PANEL[3]];
    static TEXT: [ItemPropInfo; 5] = [
        rw("text", String, |t, n| text_of(t, n).map(|x| Value::String(x.text.clone())), |t, id, v| {
            if let Some(x) = t.text_mut(id) {
                x.text = v.as_string().to_string();
            }
        }),
        rw("color", Color, |t, n| text_of(t, n).map(|x| Value::Color(x.color)), |t, id, v| {
            if let Some(x) = t.text_mut(id) {
                x.color = v.as_color();
            }
        }),
        ro("pixelSize", Real, true, |t, n| text_of(t, n).and_then(|x| f(x.pixel_size))),
        rw("wrap", Bool, |t, n| text_of(t, n).map(|x| Value::Bool(x.wrap)), |t, id, v| {
            if let Some(x) = t.text_mut(id) {
                x.wrap = v.as_bool();
            }
        }),
        rw("horizontalAlignment", String, |t, n| text_of(t, n).and_then(|x| text(align_name(x.h_align))), |t, id, v| {
            if let Some(x) = t.text_mut(id) {
                x.h_align = align_from_name(v.as_string());
            }
        }),
    ];
    static BOX: [ItemPropInfo; 8] = [
        rw(
            "orientation",
            String,
            |_, n| match &n.kind {
                Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => text(if b.axis == Axis::Horizontal { "horizontal" } else { "vertical" }),
                _ => None,
            },
            |t, id, v| {
                if let Some(Kind::VerticalLayout(b) | Kind::HorizontalLayout(b)) = t.get_mut(id).map(|n| &mut n.kind) {
                    b.axis = if v.as_string() == "horizontal" { Axis::Horizontal } else { Axis::Vertical };
                }
            },
        ),
        ro("spacing", Real, true, |_, n| match &n.kind {
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => f(b.spacing),
            _ => None,
        }),
        ro("padding", Real, true, |_, n| match &n.kind {
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => f(b.padding),
            _ => None,
        }),
        CLIP,
        PANEL[0],
        PANEL[1],
        PANEL[2],
        PANEL[3],
    ];
    static GRID: [ItemPropInfo; 9] = [
        rw(
            "columns",
            Int,
            |_, n| match &n.kind {
                Kind::GridLayout(g) => Some(Value::Int(g.columns)),
                _ => None,
            },
            |t, id, v| {
                if let Some(Kind::GridLayout(g)) = t.get_mut(id).map(|n| &mut n.kind) {
                    g.columns = v.as_int();
                }
            },
        ),
        ro("spacing", Real, true, |_, n| match &n.kind {
            Kind::GridLayout(g) => f(g.spacing),
            _ => None,
        }),
        ro("rowSpacing", Real, true, |_, n| match &n.kind {
            Kind::GridLayout(g) => f(g.row_spacing),
            _ => None,
        }),
        ro("padding", Real, true, |_, n| match &n.kind {
            Kind::GridLayout(g) => f(g.padding),
            _ => None,
        }),
        CLIP,
        PANEL[0],
        PANEL[1],
        PANEL[2],
        PANEL[3],
    ];
    static LINE: [ItemPropInfo; 7] = [POSITIONER[0], POSITIONER[1], POSITIONER[2], PANEL[0], PANEL[1], PANEL[2], PANEL[3]];
    static FLOW: [ItemPropInfo; 8] = [
        POSITIONER[0],
        POSITIONER[1],
        POSITIONER[2],
        ro("flow", String, false, |_, n| match &n.kind {
            Kind::Flow(fl) => flow_name(fl.top_to_bottom),
            _ => None,
        }),
        PANEL[0],
        PANEL[1],
        PANEL[2],
        PANEL[3],
    ];
    static GRID_POS: [ItemPropInfo; 10] = [
        POSITIONER[0],
        POSITIONER[1],
        POSITIONER[2],
        ro("columns", Int, false, |_, n| match &n.kind {
            Kind::Grid(g) => Some(Value::Int(g.columns)),
            _ => None,
        }),
        ro("rows", Int, false, |_, n| match &n.kind {
            Kind::Grid(g) => Some(Value::Int(g.rows)),
            _ => None,
        }),
        ro("flow", String, false, |_, n| match &n.kind {
            Kind::Grid(g) => flow_name(g.top_to_bottom),
            _ => None,
        }),
        PANEL[0],
        PANEL[1],
        PANEL[2],
        PANEL[3],
    ];
    static STACK: [ItemPropInfo; 6] = [
        ro("currentIndex", Int, false, |_, n| match &n.kind {
            Kind::StackLayout(s) => Some(Value::Int(s.current_index)),
            _ => None,
        }),
        CLIP,
        PANEL[0],
        PANEL[1],
        PANEL[2],
        PANEL[3],
    ];
    match kind {
        "Item" => &ITEM,
        "Rectangle" => &RECTANGLE,
        "Text" => &TEXT,
        "VerticalLayout" | "HorizontalLayout" => &BOX,
        "GridLayout" => &GRID,
        "Row" | "Column" => &LINE,
        "Flow" => &FLOW,
        "Grid" => &GRID_POS,
        "StackLayout" => &STACK,
        _ => &[],
    }
}

fn text_of<'a>(t: &'a Tree, n: &Node) -> Option<&'a crate::Text> {
    match n.kind {
        Kind::Text(id) => t.texts.get(id.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_g() {
        for (v, want) in [(0.0, "0"), (3.0, "3"), (0.5, "0.5"), (-2.25, "-2.25"), (100000.0, "100000"), (1000000.0, "1e+06"), (1234567.0, "1.23457e+06"), (0.0001, "0.0001"), (0.00001, "1e-05"), (1.0 / 3.0, "0.333333"), (999999.5, "1e+06"), (33.3, "33.3"), (1e100, "1e+100")] {
            assert_eq!(format_g(v), want, "{v}");
        }
    }

    #[test]
    fn values_go_back() {
        assert_eq!(i32::from_value(&Value::Real(3.9)), Some(3));
        assert_eq!(f64::from_value(&Value::Int(2)), Some(2.0));
        assert_eq!(bool::from_value(&Value::Int(1)), None);
        assert_eq!(value_text(&Value::Bool(true)), "true");
        assert_eq!(value_text(&Value::Real(0.5)), "0.5");
    }
}
