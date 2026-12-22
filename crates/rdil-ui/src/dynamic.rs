//! Dynamic layouts from data (DIL's dil/dyn: dil_dyn.h, dil_dyn.cpp, dil_dyn_doc.cpp):
//! trees whose structure is not known when the app is built, made of the runtime primitives
//! (Rectangle, Text, Column, ...) looked up by name. Values come from data; logic never
//! does: there is no expression here, only literals, store keys and named actions.
//!
//! ```text
//! { "type": "Column", "spacing": 8, "children": [
//!     { "type": "Text", "text": "{@count} items" },
//!     { "repeat": "@rows", "template": { "type": "Text", "text": "@.title" } } ] }
//! ```
//!
//! The kinds and their properties come from one table rdilc writes from the same property
//! specifications it checks a .dil against (`rdilc --dyn-primitives`, dynamic_kinds.rs), so
//! a data-built tree and a compiled one cannot disagree about what a property is.
//!
//! **Where it differs from DIL (D74).** A [`Tree`] is data until it is shown: its items are
//! made when a Host attaches it (rdil's items live in the frame's tree, which a document
//! built off the frame cannot reach), and taken down when it is put away. The store's keys
//! and lists are followed at the top of the frame, as every model is in rdil (D34): a
//! binding re-reads its key, and a repeat applies its list's notices, when the Host showing
//! it next ticks.

use crate::generated::Color;
use crate::item::{ItemId, Tree as UiTree};
use crate::model::{ModelLog, ModelOpKind, VecModel};
use rdil_json::Value as Json;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Values and the kinds' tables
// ---------------------------------------------------------------------------

/// What a property takes. A length is a Real written in dp and scaled when set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VType {
    #[default]
    Real,
    Int,
    Bool,
    String,
    Color,
    /// width / height: a number of dp, "fill", "content", or "100% - 16"
    Size,
    /// one of the property's names
    Enum,
    /// an Image's source
    Image,
}

/// One value, already of the type the property takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub ty: VType,
    pub num: f64,
    pub b: bool,
    /// Real: `num` is device pixels ("12px"), not dp
    pub px: bool,
    pub color: Color,
    /// String, Enum (the name), Image
    pub str: String,
    /// Size: 0 fill, 1 content, 2 affine (frac * available + off dp)
    pub mode: i32,
    pub frac: f32,
    pub off: f32,
}

impl Default for Value {
    fn default() -> Self {
        Value { ty: VType::Real, num: 0.0, b: false, px: false, color: Color::default(), str: String::new(), mode: 2, frac: 0.0, off: 0.0 }
    }
}

impl Value {
    pub fn real(v: f64) -> Value {
        Value { ty: VType::Real, num: v, ..Value::default() }
    }
    pub fn integer(v: i32) -> Value {
        Value { ty: VType::Int, num: v as f64, ..Value::default() }
    }
    pub fn boolean(v: bool) -> Value {
        Value { ty: VType::Bool, b: v, ..Value::default() }
    }
    pub fn string(s: &str) -> Value {
        Value { ty: VType::String, str: s.to_string(), ..Value::default() }
    }
    pub fn color_of(c: Color) -> Value {
        Value { ty: VType::Color, color: c, ..Value::default() }
    }
    pub fn size(frac: f32, off_dp: f32) -> Value {
        Value { ty: VType::Size, mode: 2, frac, off: off_dp, ..Value::default() }
    }
    pub fn size_fill() -> Value {
        Value { ty: VType::Size, mode: 0, ..Value::default() }
    }
    pub fn size_content() -> Value {
        Value { ty: VType::Size, mode: 1, ..Value::default() }
    }
    pub fn enumerated(name: &str) -> Value {
        Value { ty: VType::Enum, str: name.to_string(), ..Value::default() }
    }
    pub fn image(src: &str) -> Value {
        Value { ty: VType::Image, str: src.to_string(), ..Value::default() }
    }
}

/// What a setter writes into: a primitive's item.
pub struct Target<'a> {
    pub tree: &'a mut UiTree,
    pub item: ItemId,
}

pub type Setter = fn(&mut Target, &Value, f32);

/// A bool as the field holds it: a bool, or a tri-state i8 (-1 not written).
pub trait BoolField {
    fn from_bool(b: bool) -> Self;
}
impl BoolField for bool {
    fn from_bool(b: bool) -> bool {
        b
    }
}
impl BoolField for i8 {
    fn from_bool(b: bool) -> i8 {
        b as i8
    }
}
pub fn dyn_bool<T: BoolField>(b: bool) -> T {
    T::from_bool(b)
}

#[derive(Clone, Copy)]
pub struct PropDef {
    pub name: &'static str,
    pub ty: VType,
    /// dp, scaled by the frame's scale when set
    pub length: bool,
    /// writing it lays the tree out again
    pub geometry: bool,
    pub set: Setter,
    /// Enum: what it takes
    pub enum_names: &'static [&'static str],
}

impl std::fmt::Debug for PropDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PropDef({})", self.name)
    }
}

#[derive(Debug)]
pub struct KindDef {
    pub name: &'static str,
    /// holds children
    pub container: bool,
    /// makes its item; None: "(common)", which is no element
    pub make: Option<fn(&mut UiTree) -> ItemId>,
    pub props: &'static [PropDef],
    /// the properties every element has ("(common)"'s) are searched after its own
    pub common_base: bool,
}

thread_local! {
    /// moved by every store write, list change and tree write: what wakes a screen whose
    /// Host shows something that follows them (content_revision() adds it)
    static REVISION: Cell<u32> = const { Cell::new(0) };
    static KINDS: RefCell<Vec<&'static KindDef>> = RefCell::new(crate::dynamic_kinds::KINDS.iter().collect());
    static ACTIONS: RefCell<HashMap<String, Rc<dyn Fn(&str)>>> = RefCell::new(HashMap::new());
    static STORE: Rc<RefCell<Store>> = Rc::new(RefCell::new(Store::default()));
}

// A Host's side entry is what makes the dynamic runtime used (rdil_core::used): an app that
// never makes a Host reaches none of this module.
rdil_core::optional!(Box<Host>);

/// Whether the app has made a Host (rdil_core::used); what is always there asks this first.
#[inline(always)]
pub(crate) fn in_use() -> bool {
    <Box<Host> as rdil_core::used::Optional>::used().on()
}

/// See REVISION.
pub(crate) fn revision() -> u32 {
    REVISION.with(Cell::get)
}

fn moved() {
    REVISION.with(|r| r.set(r.get().wrapping_add(1)));
}

/// More kinds (a component's, generated): replacing one of the same name.
pub fn add_kinds(kinds: &'static [KindDef]) {
    KINDS.with_borrow_mut(|all| {
        for k in kinds {
            match all.iter().position(|x| x.name == k.name) {
                Some(i) => all[i] = k,
                None => all.push(k),
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Compiled components a document may name (DIL's dil_app DYNAMIC)
// ---------------------------------------------------------------------------

/// A compiled component a document may name: rdilc writes one for each DYNAMIC name,
/// registered as the program starts. A node of it is a slot item when the tree is shown;
/// the component the Host is written in makes the instance into it, through its created
/// list ([`adopt_components`]), which then drives it like anything created into it.
pub struct ComponentDef {
    pub name: &'static str,
    /// The instance, made into `into` through `created`: its root, and the component as
    /// reflection reaches it (DYNAMIC components are compiled with reflection).
    pub make: fn(&mut crate::Cx, &crate::values::Ctx, &mut crate::created::Created, ItemId) -> Option<(ItemId, crate::reflect::CompRef)>,
    /// What a document may write (each setter calls [`component_write`]).
    pub props: &'static [PropDef],
    /// Its callbacks without parameters: what a document's handlers may name.
    pub signals: &'static [&'static str],
}

thread_local! {
    static COMPONENTS: RefCell<Vec<&'static ComponentDef>> = const { RefCell::new(Vec::new()) };
    /// What a document wrote to a component node, until its instance takes it: by slot item.
    static WRITES: RefCell<HashMap<ItemId, Vec<(&'static str, Value)>>> = RefCell::new(HashMap::new());
    /// What a component's handler asked for, until its Host's tick says so: (host, action, node id).
    static RAISED: RefCell<Vec<(ItemId, String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Registers a compiled component (replacing one of the same name): rdilc's DYNAMIC entry.
pub fn add_component(d: &'static ComponentDef) {
    COMPONENTS.with_borrow_mut(|all| match all.iter().position(|x| x.name == d.name) {
        Some(i) => all[i] = d,
        None => all.push(d),
    });
    let k: &'static [KindDef] = Box::leak(Box::new([KindDef { name: d.name, container: false, make: Some(component_slot), props: d.props, common_base: true }]));
    add_kinds(k);
}

pub fn find_component(name: &str) -> Option<&'static ComponentDef> {
    COMPONENTS.with_borrow(|all| all.iter().copied().find(|c| c.name == name))
}

/// Where a component node's instance goes: an item as big as what it holds.
fn component_slot(ui: &mut UiTree) -> ItemId {
    let id = ui.create_item();
    if let Some(n) = ui.get_mut(id) {
        n.w_mode = crate::values::SizeMode::Content;
        n.h_mode = crate::values::SizeMode::Content;
    }
    ui.want_next_frame(); // its Host's owner makes the instance at its next sync
    id
}

/// A component's property, written by a document (the setter rdilc writes for it):
/// kept until the instance takes it, at its owner's next sync.
pub fn component_write(t: &mut Target, name: &'static str, v: &Value) {
    WRITES.with_borrow_mut(|w| {
        let list = w.entry(t.item).or_default();
        match list.iter_mut().find(|(n, _)| *n == name) {
            Some(kv) => kv.1 = v.clone(),
            None => list.push((name, v.clone())),
        }
    });
    t.tree.want_next_frame();
}

/// A document's value as reflection takes it, by the property's type.
fn reflect_value(p: Option<&PropDef>, v: &Value) -> Option<crate::reflect::Value> {
    use crate::reflect::Value as R;
    Some(match p.map_or(v.ty, |p| p.ty) {
        VType::Int => R::Int(v.num as i32),
        VType::Real => R::Real(v.num),
        VType::Bool => R::Bool(v.b),
        VType::String => R::String(v.str.clone()),
        VType::Color => R::Color(v.color),
        _ => return None,
    })
}

/// The component nodes a Host shows, its repeats' copies included: (path, node).
fn component_nodes(t: &Tree, path: &mut Vec<(usize, usize)>, out: &mut Vec<(Vec<(usize, usize)>, usize)>) {
    for (i, n) in t.nodes.iter().enumerate() {
        if n.item.is_some() && find_component(n.kind.name).is_some() {
            out.push((path.clone(), i));
        }
    }
    for (ri, r) in t.repeats.iter().enumerate() {
        for (ci, c) in r.copies.iter().enumerate() {
            path.push((ri, ci));
            component_nodes(c, path, out);
            path.pop();
        }
    }
}

fn tree_at<'t>(t: &'t mut Tree, path: &[(usize, usize)]) -> Option<&'t mut Tree> {
    let mut at = t;
    for &(ri, ci) in path {
        at = at.repeats.get_mut(ri)?.copies.get_mut(ci)?;
    }
    Some(at)
}

/// The Host's owner, at its sync (rdilc writes the call): the component nodes its Host
/// shows are made into its created list, and what documents wrote to them since is
/// written to the instances. The instance's root goes into the node's slot.
pub fn adopt_components(cx: &mut crate::Cx, c: &crate::values::Ctx, created: &mut crate::created::Created, host: ItemId) {
    if !cx.tree.hosts.contains_key(&host) {
        return;
    }
    let mut nodes = Vec::new();
    match cx.tree.host(host).tree.as_ref() {
        Some(t) => component_nodes(t, &mut Vec::new(), &mut nodes),
        None => return,
    }
    for (path, i) in nodes {
        let (kind, slot, made, node_id, wires) = {
            let Some(t) = cx.tree.host(host).tree.as_mut().and_then(|t| tree_at(t, &path)) else { continue };
            let n = &t.nodes[i];
            (n.kind.name, n.item, n.inst.clone(), n.id.clone(), n.wires.clone())
        };
        let Some(slot) = slot else { continue };
        let inst = match made {
            Some(inst) => inst,
            None => {
                let Some(def) = find_component(kind) else { continue };
                let Some((root, comp)) = (def.make)(cx, c, created, slot) else { continue };
                // its handlers: the app's action first, then the Host's onAction (at the
                // Host's tick)
                if !wires.is_empty() {
                    let sink: crate::reflect::SignalSink = Rc::new(move |name: &str, _args: &[crate::reflect::Value]| {
                        for (sig, action) in &wires {
                            if sig == name {
                                RAISED.with_borrow_mut(|r| r.push((host, action.clone(), node_id.clone())));
                            }
                        }
                    });
                    comp.with(cx, |k, _| k.attach(sink));
                }
                if let Some(t) = cx.tree.host(host).tree.as_mut().and_then(|t| tree_at(t, &path)) {
                    t.nodes[i].inst = Some((root, comp.clone()));
                }
                cx.tree.relayout(slot);
                cx.tree.bump_content_revision();
                (root, comp)
            }
        };
        let writes = WRITES.with_borrow_mut(|w| w.remove(&slot)).unwrap_or_default();
        if writes.is_empty() {
            continue;
        }
        let props = find_component(kind).map_or(&[][..], |d| d.props);
        inst.1.with(cx, |k, cx| {
            for (name, v) in &writes {
                if let Some(rv) = reflect_value(props.iter().find(|p| p.name == *name), v) {
                    k.set_prop(cx, c, name, &rv);
                }
            }
        });
        cx.tree.relayout(slot);
    }
}

/// The Host's tick: what its components' handlers raised -- the app's action, then the
/// Host's onAction with the action and the node's id.
pub(crate) fn host_actions(cx: &mut crate::Cx, host: ItemId, d: crate::input::Dispatch<'_>) {
    let mine: Vec<(String, String)> = RAISED.with_borrow_mut(|r| {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(r).into_iter().partition(|(h, _, _)| *h == host);
        *r = rest;
        mine.into_iter().map(|(_, a, id)| (a, id)).collect()
    });
    for (action, id) in mine {
        let ran = call_action(&action, &id);
        let fire = match cx.tree.get(host).map(|n| &n.kind) {
            Some(crate::item::Kind::Loader(_, l)) => l.on_action,
            _ => None,
        };
        match fire {
            Some(f) => d(cx, f, &mut crate::input::Args::Names(action.clone(), id.clone())),
            None if !ran => rdil_core::log::warning("dil", &format!("dyn: no action '{action}' (node '{id}')")),
            None => {}
        }
    }
}

pub fn find_kind(name: &str) -> Option<&'static KindDef> {
    KINDS.with_borrow(|all| all.iter().copied().find(|k| k.name == name && k.make.is_some()))
}

fn common() -> Option<&'static KindDef> {
    KINDS.with_borrow(|all| all.iter().copied().find(|k| k.name == "(common)"))
}

pub fn find_prop(kind: &'static KindDef, name: &str) -> Option<&'static PropDef> {
    kind.props.iter().find(|p| p.name == name).or_else(|| if kind.common_base { common().and_then(|c| c.props.iter().find(|p| p.name == name)) } else { None })
}

/// Every kind there is, "(common)" first.
pub fn kinds() -> Vec<&'static KindDef> {
    KINDS.with_borrow(|all| all.clone())
}

/// Named actions a document's handlers call ("onClicked": "save"): given the id of the node
/// it was written on ("" when it has none). None removes it.
pub fn set_action(name: &str, f: Option<Rc<dyn Fn(&str)>>) {
    ACTIONS.with_borrow_mut(|a| match f {
        Some(f) => {
            a.insert(name.to_string(), f);
        }
        None => {
            a.remove(name);
        }
    });
}

pub fn call_action(name: &str, node_id: &str) -> bool {
    // a copy: the action may register or remove actions, this one included
    let Some(f) = ACTIONS.with_borrow(|a| a.get(name).cloned()) else { return false };
    f(node_id);
    true
}

pub fn run_action(name: &str, node_id: &str) -> bool {
    if call_action(name, node_id) {
        return true;
    }
    eprintln!("dil: dyn: no action '{name}' (node '{node_id}')");
    false
}

// ---------------------------------------------------------------------------
// The store
// ---------------------------------------------------------------------------

/// A list a document repeats over: JSON rows, kept with append/remove/set as any model.
#[derive(Default)]
pub struct List {
    pub model: VecModel<Json>,
    pub log: ModelLog,
}

impl List {
    pub fn count(&self) -> i32 {
        self.model.rows().len() as i32
    }
    pub fn row(&self, i: i32) -> Json {
        self.model.rows().get(i as usize).cloned().unwrap_or_default()
    }
    pub fn append(&mut self, r: Json) {
        moved();
        self.model.append(r, &mut self.log);
    }
    pub fn insert(&mut self, at: i32, r: Json) {
        moved();
        self.model.insert(at, r, &mut self.log);
    }
    pub fn remove(&mut self, at: i32, n: i32) {
        moved();
        self.model.remove(at, n, &mut self.log);
    }
    pub fn set(&mut self, i: i32, r: Json) {
        moved();
        self.model.set(i, r, crate::model::ALL_FIELDS, &mut self.log);
    }
    pub fn clear(&mut self) {
        moved();
        self.model.clear(&mut self.log);
    }
}

/// What a document's values read: keys the app writes, and lists. A key is a name
/// ("user.name" is one name, not a path). Values are looked up, never computed.
#[derive(Default)]
pub struct Store {
    values: BTreeMap<String, Json>,
    lists: BTreeMap<String, List>,
    /// each key's number of sets, which a binding compares with what it last read
    revs: HashMap<String, u64>,
    /// subscriptions: id -> key, and per key how many
    key_of: HashMap<u32, String>,
    per_key: HashMap<String, u32>,
    next: u32,
    notified: u64,
}

impl Store {
    pub fn set(&mut self, key: &str, v: Json) {
        moved();
        self.values.insert(key.to_string(), v);
        *self.revs.entry(key.to_string()).or_default() += 1;
        self.notified += *self.per_key.get(key).unwrap_or(&0) as u64;
    }
    pub fn get(&self, key: &str) -> Json {
        self.values.get(key).cloned().unwrap_or_default()
    }
    pub fn has(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }
    /// Made empty on first use.
    pub fn list(&mut self, key: &str) -> &mut List {
        self.lists.entry(key.to_string()).or_default()
    }
    fn rev(&self, key: &str) -> u64 {
        self.revs.get(key).copied().unwrap_or(0)
    }
    fn subscribe(&mut self, key: &str) -> u32 {
        self.next += 1;
        self.key_of.insert(self.next, key.to_string());
        *self.per_key.entry(key.to_string()).or_default() += 1;
        self.next
    }
    fn unsubscribe(&mut self, id: u32) {
        if let Some(k) = self.key_of.remove(&id)
            && let Some(n) = self.per_key.get_mut(&k)
        {
            *n -= 1;
            if *n == 0 {
                self.per_key.remove(&k);
            }
        }
    }
    /// How many subscriptions there are, and how many were told of a set: what a test
    /// reads to see that one key dirties only what reads it.
    pub fn subscriptions(&self) -> usize {
        self.key_of.len()
    }
    pub fn notified(&self) -> u64 {
        self.notified
    }
}

/// The store documents read when none is named.
pub fn store() -> Rc<RefCell<Store>> {
    STORE.with(Rc::clone)
}

// ---------------------------------------------------------------------------
// Converting a document's values
// ---------------------------------------------------------------------------

/// "12", "12dp", "12px": the number, and whether it was pixels.
fn parse_length(text: &str) -> Option<(f64, bool)> {
    let s = text.trim();
    let end = s.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+') || ((c == 'e' || c == 'E') && i > 0))).map_or(s.len(), |(i, _)| i);
    let v: f64 = s[..end].parse().ok()?;
    let unit = s[end..].trim();
    let px = unit == "px";
    if !px && !unit.is_empty() && unit != "dp" {
        return None;
    }
    Some((v, px))
}

/// "50%", "100% - 16", "100% + 8px", "16", "fill", "content".
fn parse_size(text: &str) -> Option<Value> {
    let s = text.trim();
    match s {
        "fill" => return Some(Value::size_fill()),
        "content" => return Some(Value::size_content()),
        _ => {}
    }
    let Some(pct) = s.find('%') else {
        let (v, px) = parse_length(s)?;
        return Some(Value { px, ..Value::size(0.0, v as f32) });
    };
    let frac: f64 = s[..pct].trim().parse().ok()?;
    let rest = s[pct + 1..].trim();
    let (mut off, mut px) = (0.0, false);
    if !rest.is_empty() {
        let sign = rest.as_bytes()[0];
        if sign != b'+' && sign != b'-' {
            return None;
        }
        (off, px) = parse_length(&rest[1..])?;
        if sign == b'-' {
            off = -off;
        }
    }
    Some(Value { px, ..Value::size((frac / 100.0) as f32, off as f32) })
}

fn what_is(v: &Json) -> String {
    if v.is_string() { format!("'{}'", v.str()) } else { format!("a {}", v.type_name()) }
}

/// A JSON value as `prop` takes it -- a number of dp or "12px", "fill", "100% - 16",
/// "#3366ff", an enum's name. The error says why it does not fit.
pub fn convert(input: &Json, prop: &PropDef) -> Result<Value, String> {
    match prop.ty {
        VType::Real | VType::Int => {
            if input.is_number() {
                // an int property's number held to an int
                return Ok(if prop.ty == VType::Int { Value::integer(input.to_int(0).clamp(i32::MIN as i64, i32::MAX as i64) as i32) } else { Value::real(input.to_double(0.0)) });
            }
            if input.is_string()
                && prop.length
                && let Some((v, px)) = parse_length(input.str())
            {
                return Ok(Value { px, ..Value::real(v) });
            }
            Err(format!("{} is not {}", what_is(input), if prop.length { "a length" } else { "a number" }))
        }
        VType::Bool => {
            if input.is_bool() {
                Ok(Value::boolean(input.to_bool(false)))
            } else {
                Err(format!("{} is not true or false", what_is(input)))
            }
        }
        VType::String => {
            if input.is_string() || input.is_number() || input.is_bool() {
                Ok(Value::string(&if input.is_string() { input.str().to_string() } else { input.dump() }))
            } else {
                Err(format!("{} is not text", what_is(input)))
            }
        }
        VType::Color => match input.is_string().then(|| crate::canvas::color_from_string(input.str(), crate::canvas::HexOrder::ArgbFirst)).flatten() {
            Some(c) => Ok(Value::color_of(c)),
            None => Err(format!("{} is not a colour", what_is(input))),
        },
        VType::Size => {
            if input.is_number() {
                return Ok(Value::size(0.0, input.to_double(0.0) as f32));
            }
            if input.is_string()
                && let Some(v) = parse_size(input.str())
            {
                return Ok(v);
            }
            Err(format!("{} is not a size (a number of dp, \"12px\", \"fill\", \"content\", \"100% - 16\")", what_is(input)))
        }
        VType::Enum => {
            if input.is_string() {
                let w = input.str().rsplit('.').next().unwrap_or("");
                if prop.enum_names.contains(&w) {
                    return Ok(Value::enumerated(w));
                }
            }
            let mut e = format!("{} is not one of", what_is(input));
            for (i, n) in prop.enum_names.iter().take(12).enumerate() {
                e.push_str(if i == 0 { " " } else { ", " });
                e.push_str(n);
            }
            Err(e)
        }
        VType::Image => {
            if input.is_string() {
                Ok(Value::image(input.str()))
            } else {
                Err(format!("{} is not an image's source", what_is(input)))
            }
        }
    }
}

/// What a template substitutes for a key.
fn text_of(v: &Json) -> String {
    if v.is_string() {
        v.str().to_string()
    } else if v.is_int() {
        v.to_int(0).to_string()
    } else if v.is_double() {
        // 15 significant digits: 1234567.5 reads 1234567.5, 0.1 stays 0.1
        format_g15(v.to_double(0.0))
    } else if v.is_bool() {
        (if v.to_bool(false) { "true" } else { "false" }).to_string()
    } else {
        String::new()
    }
}

/// printf's %.15g.
fn format_g15(v: f64) -> String {
    if !v.is_finite() {
        return if v.is_nan() { "nan".into() } else if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if v == 0.0 {
        return "0".into();
    }
    let exp = v.abs().log10().floor() as i32;
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if !(-4..15).contains(&exp) {
        let s = format!("{v:.14e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{}e{}{:02}", trim(m.to_string()), if e < 0 { '-' } else { '+' }, e.abs());
    }
    trim(format!("{v:.*}", (14 - exp).max(0) as usize))
}

// ---------------------------------------------------------------------------
// Trees
// ---------------------------------------------------------------------------

static PLACEHOLDER: KindDef = KindDef { name: "Placeholder", container: false, make: None, props: &[], common_base: false };

struct Node {
    kind: &'static KindDef,
    /// nested this deep, a repeat's copies counted from where it sits
    depth: i32,
    id: String,
    /// once shown
    item: Option<ItemId>,
    values: Vec<(&'static PropDef, Value)>,
    /// a placeholder's text
    placeholder: Option<String>,
    /// a compiled component's (DYNAMIC): its root and the component, once its Host's owner
    /// has made it into its created list
    inst: Option<(ItemId, crate::reflect::CompRef)>,
    /// a compiled component's handlers: (callback, action)
    wires: Vec<(String, String)>,
}

struct Binding {
    node: usize,
    prop: &'static PropDef,
    /// literal text and keys, alternately: (is_key, text)
    parts: Vec<(bool, String)>,
    /// "@key" alone
    whole: bool,
    /// the store's number of sets of each key, as last read
    seen: Vec<(String, u64)>,
}

struct Repeat {
    parent: usize,
    key: String,
    tmpl: Json,
    copies: Vec<Tree>,
    /// the list's next notice to read
    next: u64,
    warned: bool,
    capped: bool,
}

/// A tree under construction, then shown by a Host.
pub struct Tree {
    nodes: Vec<Node>,
    /// each container's children as written: (false, node) or (true, repeat)
    slots: BTreeMap<usize, Vec<(bool, usize)>>,
    bindings: Vec<Binding>,
    subs: Vec<u32>,
    repeats: Vec<Repeat>,
    store: Rc<RefCell<Store>>,
    /// a repeat's copy: its row, and the enclosing copy's
    row: Json,
    outer_row: Json,
    /// how deep its repeat's container is
    base_depth: i32,
    /// nodes in the top tree and every copy
    live: Rc<Cell<i32>>,
    scale: f32,
    into: Option<ItemId>,
    /// a value was put that the items do not have yet
    dirty: Cell<bool>,
    pub max_nodes: i32,
    pub max_depth: i32,
}

impl Tree {
    pub fn new(store: Option<Rc<RefCell<Store>>>) -> Tree {
        Tree { nodes: Vec::new(), slots: BTreeMap::new(), bindings: Vec::new(), subs: Vec::new(), repeats: Vec::new(), store: store.unwrap_or_else(self::store), row: Json::default(), outer_row: Json::default(), base_depth: 0, live: Rc::new(Cell::new(0)), scale: 0.0, into: None, dirty: Cell::new(false), max_nodes: 100_000, max_depth: 64 }
    }

    pub fn size(&self) -> i32 {
        self.nodes.len() as i32
    }

    /// With every repeat's copies, nested ones included.
    pub fn total_nodes(&self) -> i32 {
        self.live.get()
    }

    /// A node of `kind` under `parent` (-1: the root; only one).
    pub fn add(&mut self, kind_name: &str, parent: i32) -> Result<usize, String> {
        let k = find_kind(kind_name).ok_or_else(|| format!("no element '{kind_name}' (a primitive, or a component the app's DYNAMIC names)"))?;
        if parent < 0 && !self.nodes.is_empty() {
            return Err("a tree has one root".into());
        }
        if parent >= self.nodes.len() as i32 || (parent >= 0 && !self.nodes[parent as usize].kind.container) {
            let n = if parent >= 0 && (parent as usize) < self.nodes.len() { self.nodes[parent as usize].kind.name } else { "?" };
            return Err(format!("'{n}' holds no children"));
        }
        if self.total_nodes() >= self.max_nodes {
            return Err(format!("more than {} nodes", self.max_nodes));
        }
        Ok(self.push(k, parent, None))
    }

    fn push(&mut self, kind: &'static KindDef, parent: i32, placeholder: Option<String>) -> usize {
        let depth = if parent >= 0 { self.nodes[parent as usize].depth + 1 } else { self.base_depth + 1 };
        self.nodes.push(Node { kind, depth, id: String::new(), item: None, values: Vec::new(), placeholder, inst: None, wires: Vec::new() });
        self.live.set(self.live.get() + 1);
        let idx = self.nodes.len() - 1;
        if parent >= 0 {
            self.slots.entry(parent as usize).or_default().push((false, idx));
        }
        idx
    }

    /// A placeholder in a node's place: what the builder puts where a document named
    /// something it could not make, so the rest of the tree still shows.
    pub fn add_placeholder(&mut self, what: &str, parent: i32) -> Option<usize> {
        let parent = if parent >= self.nodes.len() as i32 || (parent >= 0 && !self.nodes[parent as usize].kind.container) { -1 } else { parent };
        if (parent < 0 && !self.nodes.is_empty()) || self.total_nodes() >= self.max_nodes {
            return None;
        }
        Some(self.push(&PLACEHOLDER, parent, Some(format!("[{what}]"))))
    }

    pub fn set(&mut self, node: usize, prop: &str, v: &Value) -> Result<(), String> {
        let n = self.nodes.get(node).ok_or("no such node")?;
        let p = find_prop(n.kind, prop).ok_or_else(|| format!("'{}' has no property '{prop}'", n.kind.name))?;
        if p.ty != v.ty && !(p.ty == VType::Real && v.ty == VType::Int) && !(p.ty == VType::Int && v.ty == VType::Real) && !(p.ty == VType::Size && v.ty == VType::Real) {
            return Err(format!("'{prop}' of '{}' takes another type", n.kind.name));
        }
        let mut val = v.clone();
        // a real for an int property: a whole number in range (NaN 0)
        if p.ty == VType::Int && v.ty == VType::Real {
            let d = v.num;
            val = Value { px: v.px, ..Value::integer(if d.is_nan() { 0 } else { d.clamp(i32::MIN as f64, i32::MAX as f64) as i32 }) };
        }
        if p.ty == VType::Size && v.ty == VType::Real {
            val = Value { px: v.px, ..Value::size(0.0, v.num as f32) };
        }
        if p.ty == VType::Enum {
            // "Text.WordWrap" or "WordWrap"
            val.str = val.str.rsplit('.').next().unwrap_or("").to_string();
            if !p.enum_names.contains(&val.str.as_str()) {
                return Err(format!("'{prop}' takes no '{}'", v.str));
            }
        }
        self.put(node, p, val);
        Ok(())
    }

    fn put(&mut self, node: usize, p: &'static PropDef, v: Value) {
        let n = &mut self.nodes[node];
        match n.values.iter_mut().find(|kv| std::ptr::eq(kv.0, p)) {
            Some(kv) => kv.1 = v,
            None => n.values.push((p, v)),
        }
        self.dirty.set(true);
        moved();
    }

    pub fn set_id(&mut self, node: usize, id: &str) {
        if let Some(n) = self.nodes.get_mut(node) {
            n.id = id.to_string();
        }
    }

    /// A handler: `signal` ("clicked") on the node runs the named action. The primitives
    /// have none (a component's come with DYNAMIC components).
    pub fn on(&mut self, node: usize, signal: &str, action: &str) -> Result<(), String> {
        let n = self.nodes.get_mut(node).ok_or("no such node")?;
        // a compiled component's callback without parameters (DYNAMIC)
        if find_component(n.kind.name).is_some_and(|c| c.signals.contains(&signal)) {
            n.wires.push((signal.to_string(), action.to_string()));
            return Ok(());
        }
        Err(format!("'{}' has no '{signal}' to handle", n.kind.name))
    }

    fn read(&self, key: &str) -> Json {
        // "@.field": the row's -- this copy's, or the nearest enclosing copy's
        if let Some(f) = key.strip_prefix('.') {
            let row = if self.row.is_null() { &self.outer_row } else { &self.row };
            return if f.is_empty() { row.clone() } else { row.get(f).clone() };
        }
        self.store.borrow().get(key)
    }

    /// A property read from the store: "@key" (the value, as the property takes it), or a
    /// template "{@count} of {@total}" (a string). Inside a repeat, "@.field" is the row's.
    pub fn bind(&mut self, node: usize, prop: &str, text: &str) -> Result<(), String> {
        let n = self.nodes.get(node).ok_or("no such node")?;
        let p = find_prop(n.kind, prop).ok_or_else(|| format!("'{}' has no property '{prop}'", n.kind.name))?;
        let mut b = Binding { node, prop: p, parts: Vec::new(), whole: false, seen: Vec::new() };
        if text.len() > 1 && text.starts_with('@') && !text.contains("{@") {
            b.whole = true;
            b.parts.push((true, text[1..].to_string()));
        } else {
            if p.ty != VType::String {
                return Err(format!("'{prop}' takes no template: a template is text"));
            }
            let mut at = 0;
            while at < text.len() {
                let Some(open) = text[at..].find("{@").map(|o| at + o) else {
                    b.parts.push((false, text[at..].to_string()));
                    break;
                };
                let close = text[open..].find('}').map(|c| open + c).ok_or_else(|| format!("'{prop}': '{{@' without '}}'"))?;
                if open > at {
                    b.parts.push((false, text[at..open].to_string()));
                }
                b.parts.push((true, text[open + 2..close].to_string()));
                at = close + 1;
            }
        }
        // a row's field changes with the row (the repeat re-reads); a key, when set
        let mut keys: Vec<String> = Vec::new();
        for (is_key, k) in &b.parts {
            if *is_key && !k.is_empty() && !k.starts_with('.') && !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        for k in &keys {
            self.subs.push(self.store.borrow_mut().subscribe(k));
            b.seen.push((k.clone(), u64::MAX));
        }
        self.bindings.push(b);
        let i = self.bindings.len() - 1;
        self.evaluate(i);
        Ok(())
    }

    fn evaluate(&mut self, i: usize) {
        let b = &self.bindings[i];
        let v = if b.whole {
            let j = self.read(&b.parts[0].1);
            if j.is_null() {
                return; // nothing there yet: the property keeps what it has
            }
            match convert(&j, b.prop) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("dil: dyn: @{}: {e}", b.parts[0].1);
                    return;
                }
            }
        } else {
            let mut s = String::new();
            for (is_key, t) in &b.parts {
                if *is_key {
                    s.push_str(&text_of(&self.read(t)));
                } else {
                    s.push_str(t);
                }
            }
            Value::string(&s)
        };
        let (node, prop) = (b.node, b.prop);
        let store = self.store.borrow();
        for (k, rev) in &mut self.bindings[i].seen {
            *rev = store.rev(k);
        }
        drop(store);
        self.put(node, prop, v);
    }

    /// A template repeated over the list `key` under `parent`, one copy per row, following
    /// the list as it changes. `tmpl` is a document node.
    pub fn repeat(&mut self, parent: usize, key: &str, tmpl: &Json) -> Result<(), String> {
        if parent >= self.nodes.len() || !self.nodes[parent].kind.container {
            return Err("a repeat goes inside a container".into());
        }
        if !tmpl.is_object() {
            return Err("a repeat needs a \"template\" node".into());
        }
        let r = Repeat { parent, key: key.to_string(), tmpl: tmpl.clone(), copies: Vec::new(), next: 0, warned: false, capped: false };
        self.repeats.push(r);
        let ri = self.repeats.len() - 1;
        self.slots.entry(parent).or_default().push((true, ri));
        let (n, end) = {
            let mut st = self.store.borrow_mut();
            let l = st.list(key);
            (l.count(), l.log.end())
        };
        for i in 0..n {
            let c = self.make_copy(ri, i);
            self.repeats[ri].copies.push(c);
        }
        self.repeats[ri].next = end;
        self.dirty.set(true);
        Ok(())
    }

    fn make_copy(&mut self, ri: usize, row: i32) -> Tree {
        let (key, tmpl, parent) = (self.repeats[ri].key.clone(), self.repeats[ri].tmpl.clone(), self.repeats[ri].parent);
        let mut c = Tree::new(Some(self.store.clone()));
        c.row = self.store.borrow_mut().list(&key).row(row);
        c.outer_row = if self.row.is_null() { self.outer_row.clone() } else { self.row.clone() };
        c.max_nodes = self.max_nodes;
        c.max_depth = self.max_depth;
        c.base_depth = self.nodes[parent].depth;
        c.live = self.live.clone();
        if self.total_nodes() >= self.max_nodes {
            if !self.repeats[ri].capped {
                eprintln!("dil: dyn: @{key} stops at row {row}: the document's node limit");
            }
            self.repeats[ri].capped = true;
            return c;
        }
        // the document's own limits, and its depth counted on from the container
        let mut rep = BuildReport::default();
        let lim = BuildLimits { max_nodes: self.max_nodes, max_depth: self.max_depth, ..BuildLimits::default() };
        let base = c.base_depth;
        build_node(&mut c, &tmpl, -1, &format!("@{key}[{row}]"), &mut rep, base + 1, &lim);
        // the template is the same for every row: what is wrong with it is said once
        if !self.repeats[ri].warned {
            for e in &rep.errors {
                eprintln!("dil: dyn: {e}");
            }
        }
        self.repeats[ri].warned |= !rep.errors.is_empty();
        c
    }

    /// The copies a repeat made (the repeat's index, by the order repeat() was called).
    pub fn copies(&self, repeat_index: usize) -> i32 {
        self.repeats.get(repeat_index).map_or(0, |r| r.copies.len() as i32)
    }

    pub fn copy(&self, repeat_index: usize, row: usize) -> Option<&Tree> {
        self.repeats.get(repeat_index)?.copies.get(row)
    }

    /// A node's index by id.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Its item, once shown.
    pub fn item(&self, node: usize) -> Option<ItemId> {
        self.nodes.get(node)?.item
    }

    pub fn kind(&self, node: usize) -> Option<&'static KindDef> {
        self.nodes.get(node).map(|n| n.kind)
    }

    pub fn data(&self) -> Rc<RefCell<Store>> {
        self.store.clone()
    }

    pub fn attached(&self) -> bool {
        self.into.is_some()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if let Ok(mut st) = self.store.try_borrow_mut() {
            for id in self.subs.drain(..) {
                st.unsubscribe(id);
            }
        }
        self.live.set(self.live.get() - self.nodes.len() as i32);
    }
}

// ---------------------------------------------------------------------------
// Documents
// ---------------------------------------------------------------------------

/// A document, built: a node of the tree for every node it names, a placeholder where one
/// could not be made, and what went wrong said with the path to it.
#[derive(Clone, Debug, Default)]
pub struct BuildReport {
    /// "children[2].color: '#zz' is not a colour"
    pub errors: Vec<String>,
    pub nodes: i32,
}

impl BuildReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
    pub fn summary(&self) -> String {
        let mut s = format!("{} node{}", self.nodes, if self.nodes == 1 { "" } else { "s" });
        if self.errors.is_empty() {
            return s;
        }
        // nothing built (the network, the signature, not JSON): the reason alone
        if self.nodes == 0 && self.errors.len() == 1 {
            return self.errors[0].clone();
        }
        s += &format!(", {} error{}:", self.errors.len(), if self.errors.len() == 1 { "" } else { "s" });
        for e in &self.errors {
            s += &format!("\n  {e}");
        }
        s
    }
}

/// What an untrusted document is held to.
#[derive(Clone, Copy, Debug)]
pub struct BuildLimits {
    /// the text
    pub max_bytes: usize,
    /// nested nodes
    pub max_depth: i32,
    /// nodes, repeats' copies included
    pub max_nodes: i32,
}

impl Default for BuildLimits {
    fn default() -> Self {
        BuildLimits { max_bytes: 4 << 20, max_depth: 64, max_nodes: 20000 }
    }
}

fn is_handler(key: &str) -> bool {
    let b = key.as_bytes();
    b.len() > 2 && b[0] == b'o' && b[1] == b'n' && b[2].is_ascii_uppercase()
}

fn at(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_string() } else { format!("{path}.{key}") }
}

fn fail(report: &mut BuildReport, where_: &str, msg: &str) {
    report.errors.push(format!("{}: {msg}", if where_.is_empty() { "(root)" } else { where_ }));
}

fn build_prop(tree: &mut Tree, idx: usize, path: &str, report: &mut BuildReport, name: &str, v: &Json) {
    // a group: "font": { "pixelSize": 14 } is "font.pixelSize"
    if v.is_object() {
        for (k, m) in v.members() {
            build_prop(tree, idx, path, report, &format!("{name}.{k}"), m);
        }
        return;
    }
    if v.is_string() && v.str().len() > 1 && v.str().starts_with("@@") {
        build_set(tree, idx, path, report, name, &Json::from(v.str()[1..].to_string()));
        return;
    }
    if v.is_string() && ((v.str().len() > 1 && v.str().starts_with('@')) || v.str().contains("{@")) {
        if let Err(e) = tree.bind(idx, name, v.str()) {
            fail(report, &at(path, name), &e);
        }
        return;
    }
    build_set(tree, idx, path, report, name, v);
}

fn build_set(tree: &mut Tree, idx: usize, path: &str, report: &mut BuildReport, name: &str, v: &Json) {
    let Some(kind) = tree.kind(idx) else { return };
    let Some(p) = find_prop(kind, name) else {
        fail(report, &at(path, name), &format!("'{}' has no property '{name}'", kind.name));
        return;
    };
    if let Err(e) = convert(v, p).and_then(|val| tree.set(idx, name, &val)) {
        fail(report, &at(path, name), &e);
    }
}

/// Builds `node` (a document node) under `parent` in `tree`: what repeat() does for each
/// row, and the builder for each child. -1 when nothing was made.
pub fn build_node(tree: &mut Tree, node: &Json, parent: i32, path: &str, report: &mut BuildReport, depth: i32, limits: &BuildLimits) -> i32 {
    if depth > limits.max_depth {
        fail(report, path, &format!("nested deeper than {}", limits.max_depth));
        return -1;
    }
    if !node.is_object() {
        fail(report, path, &format!("a node is an object, not {}", what_is(node)));
        return tree.add_placeholder("?", parent).map_or(-1, |i| i as i32);
    }
    let ty = node.get("type");
    if !ty.is_string() {
        fail(report, path, "a node needs a \"type\"");
        return tree.add_placeholder("?", parent).map_or(-1, |i| i as i32);
    }
    let idx = match tree.add(ty.str(), parent) {
        Ok(i) => i,
        Err(err) => {
            if err.starts_with("more than ") {
                if !report.errors.iter().any(|e| e.contains(&err)) {
                    fail(report, path, &err);
                }
                return -1;
            }
            fail(report, &if path.is_empty() { "type".to_string() } else { format!("{path}.type") }, &err);
            return tree.add_placeholder(ty.str(), parent).map_or(-1, |i| i as i32);
        }
    };
    report.nodes += 1;
    for (key, v) in node.members() {
        match key.as_str() {
            "type" | "children" => {}
            "id" => {
                if v.is_string() {
                    tree.set_id(idx, v.str());
                } else {
                    fail(report, &at(path, "id"), "an id is text");
                }
            }
            k if is_handler(k) => {
                let signal = format!("{}{}", k[2..3].to_ascii_lowercase(), &k[3..]);
                if !v.is_string() {
                    fail(report, &at(path, k), &format!("a handler names an action: \"{k}\": \"save\""));
                } else if let Err(e) = tree.on(idx, &signal, v.str()) {
                    fail(report, &at(path, k), &e);
                }
            }
            k => build_prop(tree, idx, path, report, k, v),
        }
    }
    let kids = node.get("children");
    if kids.is_null() {
        return idx as i32;
    }
    if !kids.is_array() {
        fail(report, &at(path, "children"), "children are an array");
        return idx as i32;
    }
    if !tree.nodes[idx].kind.container {
        fail(report, &at(path, "children"), &format!("'{}' holds no children", ty.str()));
        return idx as i32;
    }
    for (i, c) in kids.elements().iter().enumerate() {
        let cpath = at(path, &format!("children[{i}]"));
        if c.is_object() && c.has("repeat") {
            let key = c.get("repeat");
            if !key.is_string() || key.str().len() < 2 || !key.str().starts_with('@') {
                fail(report, &format!("{cpath}.repeat"), "a repeat names a list: \"repeat\": \"@rows\"");
            } else if let Err(e) = tree.repeat(idx, &key.str()[1..], c.get("template")) {
                fail(report, &cpath, &e);
            }
            continue;
        }
        if build_node(tree, c, idx as i32, &cpath, report, depth + 1, limits) < 0 && tree.total_nodes() >= tree.max_nodes {
            break;
        }
    }
    idx as i32
}

/// A parsed document built. None only when it is not one node (an object).
pub fn build_value(doc: &Json, report: &mut BuildReport, store: Option<Rc<RefCell<Store>>>, limits: &BuildLimits) -> Option<Tree> {
    if !doc.is_object() {
        report.errors.push("(root): a document is one node, an object".into());
        return None;
    }
    let mut tree = Tree::new(store);
    tree.max_nodes = limits.max_nodes;
    tree.max_depth = limits.max_depth;
    build_node(&mut tree, doc, -1, "", report, 1, limits);
    if tree.size() == 0 {
        tree.add_placeholder("document", -1);
    }
    Some(tree)
}

/// None only when the text is not JSON at all, or is over the limits; anything else builds,
/// with placeholders and errors in the report.
pub fn build(text: &[u8], report: &mut BuildReport, store: Option<Rc<RefCell<Store>>>, limits: &BuildLimits) -> Option<Tree> {
    if text.len() > limits.max_bytes {
        report.errors.push(format!("(document): {} bytes, over the limit of {}", text.len(), limits.max_bytes));
        return None;
    }
    // a node, its children, a group
    let opt = rdil_json::Options { comments: true, trailing_commas: true, max_depth: (limits.max_depth * 3 + 8).max(128) };
    match rdil_json::parse_with(text, opt) {
        Ok(doc) => build_value(&doc, report, store, limits),
        Err(e) => {
            report.errors.push(format!("(document): line {}, column {}: {}", e.line, e.column, e.message));
            None
        }
    }
}

/// A document bundled with the app (an APK asset; a file under the asset root on a desktop).
pub fn load_asset(path: &str, report: &mut BuildReport, store: Option<Rc<RefCell<Store>>>, limits: &BuildLimits) -> Option<Tree> {
    let Some(bytes) = crate::pictures::read_asset(path) else {
        report.errors.push(format!("(document): no asset '{path}'"));
        return None;
    };
    build(&bytes, report, store, limits)
}

// ---------------------------------------------------------------------------
// Showing a tree: its items, made under a Host
// ---------------------------------------------------------------------------

impl Tree {
    fn make_items(&mut self, ui: &mut UiTree) {
        for i in 0..self.nodes.len() {
            if self.nodes[i].item.is_some() {
                continue;
            }
            let id = match (self.nodes[i].kind.make, &self.nodes[i].placeholder) {
                (Some(make), _) => make(ui),
                (None, ph) => {
                    // a primitive standing in: what the document wanted, in a colour that says so
                    let mut t = crate::text::Text::default();
                    t.text = ph.clone().unwrap_or_default();
                    t.color = Color::rgba(200, 40, 40, 255);
                    let id = ui.create_text(t);
                    if let Some(n) = ui.get_mut(id) {
                        n.w_mode = crate::values::SizeMode::Content;
                        n.h_mode = crate::values::SizeMode::Content;
                    }
                    id
                }
            };
            self.nodes[i].item = Some(id);
        }
    }

    /// Shown under `into` (a Host, or a repeat's container). `place_root` false: the caller
    /// puts the root in its place (a repeat, among its container's other children).
    pub fn attach(&mut self, ui: &mut UiTree, into: ItemId, scale: f32, place_root: bool) {
        self.into = Some(into);
        self.scale = scale;
        self.make_items(ui);
        for r in &mut self.repeats {
            let container = self.nodes[r.parent].item.expect("made");
            for c in &mut r.copies {
                if !c.attached() && !c.nodes.is_empty() {
                    c.attach(ui, container, scale, false);
                }
            }
        }
        if place_root && let Some(root) = self.nodes.first().and_then(|n| n.item) {
            ui.add(into, root);
        }
        let containers: Vec<usize> = self.slots.keys().copied().collect();
        for n in containers {
            self.order(ui, n);
        }
        self.apply_all(ui, scale);
    }

    /// Put away: every item it made goes.
    pub fn detach(&mut self, ui: &mut UiTree) {
        if self.into.is_none() {
            return;
        }
        for r in &mut self.repeats {
            for c in &mut r.copies {
                c.detach(ui);
            }
        }
        if let Some(root) = self.nodes.first().and_then(|n| n.item) {
            ui.take_out(root);
        }
        for n in self.nodes.iter_mut().rev() {
            if let Some(id) = n.item.take() {
                ui.destroy(id);
            }
        }
        self.into = None;
    }

    /// A container's children in the document's order: its nodes, and each repeat's copies
    /// where the repeat was written.
    fn order(&mut self, ui: &mut UiTree, node: usize) {
        if self.into.is_none() {
            return;
        }
        let Some(at) = self.nodes.get(node).and_then(|n| n.item) else { return };
        let Some(slots) = self.slots.get(&node) else { return };
        let mut want = Vec::new();
        for &(is_repeat, i) in slots {
            if !is_repeat {
                want.extend(self.nodes[i].item);
            } else {
                for c in &self.repeats[i].copies {
                    if c.attached() {
                        want.extend(c.nodes.first().and_then(|n| n.item));
                    }
                }
            }
        }
        ui.clear_children(at);
        for it in want {
            ui.add(at, it);
        }
        ui.bump_content_revision();
    }

    fn apply_value(&self, ui: &mut UiTree, node: usize, p: &PropDef, v: &Value) {
        if self.scale <= 0.0 {
            return; // kept, and written when the tree is shown
        }
        let Some(item) = self.nodes[node].item else { return };
        let mut t = Target { tree: ui, item };
        if v.px {
            // the setter scales a dp; a px is one already
            let dp = Value { num: v.num / self.scale as f64, off: v.off / self.scale, ..v.clone() };
            (p.set)(&mut t, &dp, self.scale);
        } else {
            (p.set)(&mut t, v, self.scale);
        }
        // no binding names it: a text, a font, a size may each move the layout
        ui.relayout(item);
        ui.bump_content_revision();
    }

    /// Writes every property again: the scale changed, so every length does.
    pub fn apply_all(&mut self, ui: &mut UiTree, scale: f32) {
        self.scale = scale;
        for i in 0..self.nodes.len() {
            for (p, v) in self.nodes[i].values.clone() {
                self.apply_value(ui, i, p, &v);
            }
        }
        for r in &mut self.repeats {
            for c in &mut r.copies {
                c.apply_all(ui, scale);
            }
        }
        self.dirty.set(false);
        ui.bump_content_revision();
    }

    /// The top of the frame: the store's keys re-read and the lists' notices applied, then
    /// what changed written to the items.
    pub fn refresh(&mut self, ui: &mut UiTree) {
        // bindings whose keys were set
        for i in 0..self.bindings.len() {
            let stale = {
                let st = self.store.borrow();
                self.bindings[i].seen.iter().any(|(k, r)| st.rev(k) != *r)
            };
            if stale {
                self.evaluate(i);
            }
        }
        for ri in 0..self.repeats.len() {
            self.follow(ui, ri);
        }
        for r in &mut self.repeats {
            for c in &mut r.copies {
                c.refresh(ui);
            }
        }
        if self.dirty.get() && self.into.is_some() {
            let scale = self.scale;
            for i in 0..self.nodes.len() {
                for (p, v) in self.nodes[i].values.clone() {
                    self.apply_value(ui, i, p, &v);
                }
            }
            let _ = scale;
            self.dirty.set(false);
        }
    }

    /// A repeat's list, its notices since it last looked.
    fn follow(&mut self, ui: &mut UiTree, ri: usize) {
        let key = self.repeats[ri].key.clone();
        let (ops, end) = {
            let mut st = self.store.borrow_mut();
            let l = st.list(&key);
            (l.log.since(self.repeats[ri].next).map(<[_]>::to_vec), l.log.end())
        };
        if end == self.repeats[ri].next {
            return;
        }
        self.repeats[ri].next = end;
        let container = self.repeats[ri].parent;
        let Some(ops) = ops else {
            self.reset_repeat(ui, ri);
            return;
        };
        for op in ops {
            match op.kind {
                ModelOpKind::Insert => {
                    for i in op.first..=op.last {
                        let mut c = self.make_copy(ri, i);
                        if let (Some(into), true) = (self.nodes[container].item, self.into.is_some()) {
                            c.attach(ui, into, self.scale, false);
                        }
                        let at = (i as usize).min(self.repeats[ri].copies.len());
                        self.repeats[ri].copies.insert(at, c);
                    }
                }
                ModelOpKind::Remove => {
                    for i in (op.first..=op.last).rev() {
                        if (i as usize) < self.repeats[ri].copies.len() {
                            let mut c = self.repeats[ri].copies.remove(i as usize);
                            c.detach(ui);
                        }
                    }
                }
                ModelOpKind::Change => {
                    // the same nodes, reading the new row
                    for i in op.first..=op.last {
                        let row = self.store.borrow_mut().list(&key).row(i);
                        if let Some(c) = self.repeats[ri].copies.get_mut(i as usize) {
                            c.row = row;
                            for b in 0..c.bindings.len() {
                                c.evaluate(b);
                            }
                        }
                    }
                }
                _ => {
                    self.reset_repeat(ui, ri);
                    return;
                }
            }
        }
        self.order(ui, container);
    }

    fn reset_repeat(&mut self, ui: &mut UiTree, ri: usize) {
        for mut c in std::mem::take(&mut self.repeats[ri].copies) {
            c.detach(ui);
        }
        let n = self.store.borrow_mut().list(&self.repeats[ri].key).count();
        let container = self.repeats[ri].parent;
        for i in 0..n {
            let mut c = self.make_copy(ri, i);
            if let (Some(into), true) = (self.nodes[container].item, self.into.is_some()) {
                c.attach(ui, into, self.scale, false);
            }
            self.repeats[ri].copies.push(c);
        }
        self.order(ui, container);
    }
}

// ---------------------------------------------------------------------------
// Host: where a data-built tree is shown inside a compiled screen
// ---------------------------------------------------------------------------

/// Loader.status, and Host's two more.
pub const STATUS_NULL: i32 = 0;
pub const STATUS_READY: i32 = 1;
pub const STATUS_LOADING: i32 = 2;
pub const STATUS_ERROR: i32 = 3;

/// What fetches an https `source` (rdil-dyn's net.rs installs it with allow_host_network()):
/// given the url and the load's number, it answers later through [`finish_load`]. Started
/// from the Host's tick, where the frame's Cx is.
pub type Fetcher = fn(cx: &mut crate::Cx, host: ItemId, url: &str, seq: u32);

/// A Host's data (DIL's dil::Host): a Loader underneath, sized by what it shows.
#[derive(Default)]
pub struct Host {
    // (Debug below: the tree it shows is not)
    tree: Option<Tree>,
    /// replaced: freed at the next tick
    gone: Vec<Tree>,
    scale: f32,
    rev: u32,
    source: String,
    error: String,
    status: i32,
    source_dirty: bool,
    fire_loaded: bool,
    load_seq: u32,
    fetcher: Option<Fetcher>,
    /// a fetch the load asked for, started at the tick: (url, seq)
    to_fetch: Option<(String, u32)>,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Host({:?}, status {})", self.source, self.status)
    }
}

impl Host {
    pub fn source(&self) -> &str {
        &self.source
    }
    /// Null, Ready, Loading, Error.
    pub fn status(&self) -> i32 {
        self.status
    }
    /// The report's summary on an Error, and on a Ready whose document had placeholders.
    pub fn error_string(&self) -> &str {
        &self.error
    }
    /// Moves every time the content is replaced.
    pub fn revision(&self) -> u32 {
        self.rev
    }
    pub fn content(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }
    pub fn content_mut(&mut self) -> Option<&mut Tree> {
        self.tree.as_mut()
    }
}

impl UiTree {
    /// A Host, in no container yet.
    pub fn new_host(&mut self) -> ItemId {
        let id = self.new_loader();
        self.hosts.insert(id, Box::new(Host { rev: 1, ..Host::default() }));
        id
    }

    /// Whether the item is a Host (the preview's --layout looks for the first one).
    pub fn is_host(&self, id: ItemId) -> bool {
        self.hosts.contains_key(&id)
    }

    pub fn host(&mut self, id: ItemId) -> &mut Host {
        self.hosts.get_mut(&id).expect("a Host")
    }

    pub(crate) fn host_forget(&mut self, id: ItemId) {
        if let Some(mut h) = self.hosts.remove(&id)
            && let Some(mut t) = h.tree.take()
        {
            t.detach(self);
        }
    }

    /// What it shows from now on; None empties it. Status becomes Ready, or Null for None;
    /// a `source` still loading is forgotten.
    pub fn set_host_content(&mut self, id: ItemId, tree: Option<Tree>) {
        let h = self.host(id);
        h.load_seq += 1;
        h.source_dirty = false;
        h.status = if tree.is_some() { STATUS_READY } else { STATUS_NULL };
        h.error.clear();
        self.host_show(id, tree);
    }

    fn host_show(&mut self, id: ItemId, tree: Option<Tree>) {
        let old = self.host(id).tree.take();
        if let Some(mut t) = old {
            t.detach(self);
            self.host(id).gone.push(t);
        }
        let scale = self.host(id).scale;
        let mut tree = tree;
        if let Some(t) = tree.as_mut()
            && scale > 0.0
        {
            t.attach(self, id, scale, true);
        }
        let h = self.host(id);
        h.tree = tree;
        h.rev += 1;
        self.relayout(id);
        self.bump_content_revision(); // the screen around the Host lays out again
        self.want_next_frame();
    }

    /// A document to show: an asset's path, or an https address when the Host may use the
    /// network (allow_network()). Loaded in the next tick; "" empties the Host.
    pub fn set_host_source(&mut self, id: ItemId, s: &str) {
        let h = self.host(id);
        if h.source == s {
            return;
        }
        h.source = s.to_string();
        h.source_dirty = true;
        moved();
        if !self.loaders_waiting.contains(&id) {
            self.loaders_waiting.push(id);
        }
        self.want_next_frame();
    }

    /// Lets an https `source` be fetched (rdil-dyn's net.rs).
    pub fn allow_host_network(&mut self, id: ItemId, fetcher: Fetcher) {
        self.host(id).fetcher = Some(fetcher);
    }

    fn host_finish(&mut self, id: ItemId, tree: Option<Tree>, report: &BuildReport, seq: u32) {
        let h = self.host(id);
        if seq != h.load_seq {
            return; // another source, or set_content(), since
        }
        h.error = if report.ok() { String::new() } else { report.summary() };
        if tree.is_none() {
            h.status = STATUS_ERROR; // what was shown stays
            eprintln!("dil: Host: {}: {}", h.source, h.error);
            self.want_next_frame();
            return;
        }
        h.status = STATUS_READY;
        h.fire_loaded = true;
        self.host_show(id, tree);
    }

    fn host_load(&mut self, id: ItemId) {
        let h = self.host(id);
        h.source_dirty = false;
        h.load_seq += 1;
        let (seq, source, fetcher) = (h.load_seq, h.source.clone(), h.fetcher);
        if source.is_empty() {
            let h = self.host(id);
            h.status = STATUS_NULL;
            h.error.clear();
            self.host_show(id, None);
            return;
        }
        if source.starts_with("https://") || source.starts_with("http://") {
            let Some(fetch) = fetcher else {
                let r = BuildReport { errors: vec!["(network): this Host may not fetch: its source was a literal path when rdilc compiled it (call allow_host_network())".into()], nodes: 0 };
                self.host_finish(id, None, &r, seq);
                return;
            };
            let _ = fetch;
            let h = self.host(id);
            h.status = STATUS_LOADING;
            h.to_fetch = Some((source, seq));
            self.want_next_frame();
            return;
        }
        let mut r = BuildReport::default();
        let t = load_asset(&source, &mut r, None, &BuildLimits::default());
        self.host_finish(id, t, &r, seq);
    }
}

thread_local! {
    /// documents fetched off the frame, for the Hosts that asked
    static ARRIVED: RefCell<Vec<(ItemId, u32, Option<Tree>, BuildReport)>> = const { RefCell::new(Vec::new()) };
}

/// A fetch done (on the frame thread, as a fetch's answer is delivered): shown at the
/// Host's next tick when `seq` is still its latest load.
pub fn finish_load(host: ItemId, tree: Option<Tree>, report: BuildReport, seq: u32) {
    ARRIVED.with_borrow_mut(|a| a.push((host, seq, tree, report)));
    moved();
}

/// Every Host's content, at the start of a layout pass: what loaded, the scale it shows
/// at, and its tree following the store -- so the pass lays out what they show now.
pub(crate) fn hosts_before_layout(tree: &mut UiTree, scale: f32) {
    let ids: Vec<ItemId> = tree.hosts.keys().copied().collect();
    let arrived: Vec<_> = ARRIVED.with_borrow_mut(std::mem::take);
    for (id, seq, t, r) in arrived {
        if tree.hosts.contains_key(&id) {
            tree.host_finish(id, t, &r, seq);
        }
    }
    for id in ids {
        if tree.host(id).source_dirty {
            tree.host_load(id);
        }
        tree.host(id).scale = scale;
        let Some(mut t) = tree.host(id).tree.take() else { continue };
        if !t.attached() {
            t.attach(tree, id, scale, true);
        } else if t.scale != scale {
            t.apply_all(tree, scale);
        }
        t.refresh(tree);
        tree.host(id).tree = Some(t);
    }
}

/// The Host's part of a frame's tick: the trees it replaced let go of, and onLoaded.
pub(crate) fn host_tick(cx: &mut crate::Cx, id: ItemId, _c: &crate::values::Ctx) {
    let tree = &mut cx.tree;
    tree.host(id).gone.clear();
    if std::mem::take(&mut tree.host(id).fire_loaded) {
        tree.set_loaded(id, true, true);
    }
    let h = tree.host(id);
    if let (Some((url, seq)), Some(fetch)) = (h.to_fetch.take(), h.fetcher) {
        fetch(cx, id, &url, seq);
    }
}
