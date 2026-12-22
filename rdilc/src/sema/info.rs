//! What sema hands the emitter (dil_sema.h: GeoRead, Slot, AnimInfo, StateOverride,
//! AnchorOverride, ParentOverride, StateMachine, TransInfo, Connection, Info, SemaOptions).
//!
//! dilc's pointers into the File become ids (DECISIONS.md D14): an element is an `ElemId`,
//! a declaration a `MemberRef`, a state a `StateRef`. An `Expr*` that dilc keeps to emit
//! later (a polled member's base, a keyed call's argument) is kept as its own copy.

use super::*;
use crate::ast::{AnchorEdge, CompId, ElemId, Expr, FuncRef, GlobalId, MemberRef, PropRef, StateRef, Type};
use std::collections::{BTreeMap, HashMap};

/// An animation declaration: an element's own `animate`, or one in a state's `in` / `out`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnimRef {
    Own { elem: ElemId, index: u32 },
    In { state: StateRef, index: u32 },
    Out { state: StateRef, index: u32 },
}

/// One change a state makes (`StateChange*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChangeRef {
    pub state: StateRef,
    pub index: u32,
}

/// A read of a layout result, recorded while checking and turned by the layout model into
/// the geometry bindings that can change it.
#[derive(Clone, Debug, Default)]
pub struct GeoRead {
    pub elem: Option<ElemId>,
    /// 'x' 'y' 'w' 'h': resolved rect; 'W' 'H': a ScrollView's content size
    pub what: u8,
    /// not the element's rect but that of what holds it while it runs
    pub of_parent: bool,
    /// only polled once a frame, never a layout dependency (measures_instance)
    pub watch_only: bool,
}

/// A member read through an element value, polled (Slot::ThroughRead).
#[derive(Clone, Debug, Default)]
pub struct ThroughRead {
    /// what the base is, for sharing one poll
    pub key: String,
    pub base: Option<Box<Expr>>,
    pub what: u8,
    pub window: bool,
    /// what 'N'
    pub getter: String,
    pub ty: Type,
}

/// One reactive slot: something that can be dirty.
#[derive(Clone, Debug)]
pub struct Slot {
    pub index: i32,
    /// slot 0: the display scale
    pub is_scale: bool,
    /// slot 1: the host bounds the root is laid out into
    pub is_bounds: bool,
    /// a ScrollView's scroll position, polled after tick()
    pub is_scroll: bool,
    /// an element's effective `enabled`, polled after tick()
    pub is_enabled: bool,
    /// ...and its effective `visible`
    pub is_shown: bool,
    /// what a pointer handler reports, polled after tick()
    pub is_poll: bool,
    /// ...or, is_poll too, a member read through an element value
    pub through_base: Option<Box<Expr>>,
    pub through_what: u8,
    pub through_window: bool,
    /// ...or a native object's property through a pointer ('N')
    pub through_getter: String,
    pub through_type: Type,
    pub is_prop: bool,
    /// the binding reads the very value it gives: a cycle of one
    pub self_read: bool,
    /// has a binding that must be recomputed
    pub derived: bool,
    /// writing it invalidates the layout
    pub geometry: bool,
    /// an element property with no binding, written by a handler
    pub source: bool,
    /// an element binding a handler can replace
    pub breakable: bool,
    /// one global property, as this component sees it
    pub is_global: bool,
    /// F4: one keyed native global function call
    pub is_keyed: bool,
    pub keyed_global: Option<GlobalId>,
    pub keyed_func: Option<FuncRef>,
    pub keyed_key_expr: Option<Box<Expr>>,
    /// the active language, read by a dTr()/dTranslate()
    pub is_language: bool,
    /// one platform fact, as this component sees it
    pub is_platform: bool,
    /// is_platform: the row of kPlatform
    pub platform_prop: i32,
    /// a `Binding` element: elem is the Binding
    pub is_bind: bool,
    /// a repeated block's count: elem is the block
    pub is_count: bool,
    /// a repeated block's loop variable, one per instance
    pub is_index: bool,
    /// the state a handler last assigned
    pub is_state_set: bool,
    /// a positioner's transitions moving its children: elem
    pub is_motion: bool,
    /// a copy's row, or one field of it (row_field, -1 for the whole row)
    pub is_row: bool,
    pub row_field: i32,
    /// a property of the element a block makes: elem, prop the declaration
    pub is_block_prop: bool,
    /// a model's contents, as a revision
    pub is_model_rev: bool,
    /// what was created into a container, elem: polled
    pub is_created: bool,
    /// a SortFilterModel's 'm' 's' 'f'; a DelegateModel's 'm' 'g' 'r'
    pub sf_what: u8,
    /// a property states change: index into Info::overrides
    pub state_ov: i32,
    /// is_state_set: which state machine
    pub machine: i32,
    /// is_state_set: the machine's member prefix; a component property's override: its name
    pub name: String,
    /// the anchors states change: index into Info::anchor_ovs
    pub anchor_ov: i32,
    /// the parent states change: index into Info::parent_ovs
    pub parent_ov: i32,

    /// is_prop
    pub prop: Option<PropRef>,
    /// element binding, or the ScrollView of is_scroll
    pub elem: Option<ElemId>,
    /// the assignment: its element and its index in `props`
    pub assign: Option<(ElemId, u32)>,
    /// is_global
    pub global: Option<GlobalId>,
    /// is_poll: which of the element's it reads
    pub poll_spec: Option<SpecRef>,
    /// ...or which of an instance's properties
    pub poll_prop: Option<PropRef>,

    /// `on<Prop>Changed` written on an instance: the handlers this poll runs
    pub changed_handlers: Vec<i32>,
    /// which of its properties
    pub global_prop: i32,

    /// slots read directly
    pub deps: Vec<i32>,
    /// layout results read
    pub geo_reads: Vec<GeoRead>,
    /// the geometry slots behind those results
    pub geo_deps: Vec<i32>,
    /// layout passes that must run before evaluating it
    pub level: i32,

    // Reads whose slots may not exist yet while checking; resolved into deps once every
    // binding has one.
    pub prop_reads: Vec<(ElemId, String)>,
    pub implicit_reads: Vec<ElemId>,
    pub enabled_reads: Vec<ElemId>,
    pub shown_reads: Vec<ElemId>,
    pub poll_reads: Vec<(ElemId, SpecRef)>,
    pub created_reads: Vec<ElemId>,
    pub through_reads: Vec<ThroughRead>,
}

impl Default for Slot {
    /// dilc's defaults: the indexes into other lists at -1.
    fn default() -> Self {
        Slot {
            index: 0,
            is_scale: false,
            is_bounds: false,
            is_scroll: false,
            is_enabled: false,
            is_shown: false,
            is_poll: false,
            through_base: None,
            through_what: 0,
            through_window: false,
            through_getter: String::new(),
            through_type: Type::default(),
            is_prop: false,
            self_read: false,
            derived: false,
            geometry: false,
            source: false,
            breakable: false,
            is_global: false,
            is_keyed: false,
            keyed_global: None,
            keyed_func: None,
            keyed_key_expr: None,
            is_language: false,
            is_platform: false,
            platform_prop: -1,
            is_bind: false,
            is_count: false,
            is_index: false,
            is_state_set: false,
            is_motion: false,
            is_row: false,
            row_field: -1,
            is_block_prop: false,
            is_model_rev: false,
            is_created: false,
            sf_what: 0,
            state_ov: -1,
            machine: -1,
            name: String::new(),
            anchor_ov: -1,
            parent_ov: -1,
            prop: None,
            elem: None,
            assign: None,
            global: None,
            poll_spec: None,
            poll_prop: None,
            changed_handlers: Vec::new(),
            global_prop: -1,
            deps: Vec::new(),
            geo_reads: Vec::new(),
            geo_deps: Vec::new(),
            level: 0,
            prop_reads: Vec::new(),
            implicit_reads: Vec::new(),
            enabled_reads: Vec::new(),
            shown_reads: Vec::new(),
            poll_reads: Vec::new(),
            created_reads: Vec::new(),
            through_reads: Vec::new(),
        }
    }
}

impl Slot {
    /// dilc's defaults: the -1s.
    pub fn new() -> Slot {
        Slot::default()
    }
}

/// One property something animates: an element's, or the component's own. `ov` starts at
/// -1, as dilc's does.
#[derive(Clone, Debug)]
pub struct AnimInfo {
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    pub prop: Option<PropRef>,
    pub own: Option<AnimRef>,
    pub ins: Vec<(StateRef, AnimRef)>,
    pub outs: Vec<(StateRef, AnimRef)>,
    /// the state override that writes it, if one does
    pub ov: i32,
    /// its C++ member
    pub var: String,
    /// a Behavior whose animation tree moves it: the member is then a dil::AnimTree
    pub behavior: Option<ElemId>,
    /// an instance's declared property a state changes, moved by a transition
    pub inst: Option<PropRef>,
    /// moved by transitions: which of Info::trans hold it
    pub held_by: Vec<i32>,
}

impl Default for AnimInfo {
    fn default() -> Self {
        AnimInfo { elem: None, spec: None, prop: None, own: None, ins: Vec::new(), outs: Vec::new(), ov: -1, var: String::new(), behavior: None, inst: None, held_by: Vec::new() }
    }
}

/// Every value the states give one element property, and what it goes back to.
#[derive(Clone, Debug, Default)]
pub struct StateOverride {
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    pub prop: Option<PropRef>,
    pub inst: Option<PropRef>,
    pub machine: i32,
    pub values: Vec<(StateRef, ChangeRef)>,
    pub slot: i32,
    pub anim: i32,
    /// the element's own binding, if it has one
    pub own_slot: i32,
    /// go back by recomputing that binding
    pub rest_bound: bool,
    /// ...or to this, captured at construction
    pub rest_var: String,
    /// some state's value is worked out once, on entry
    pub snapshot: bool,
    /// some state's value outlives it (restoreEntryValues: false)
    pub leave_keep: bool,
    /// a transition's PropertyAction lets its value go
    pub deferred: bool,
}

/// The anchors states give one element.
#[derive(Clone, Debug, Default)]
pub struct AnchorOverride {
    pub elem: Option<ElemId>,
    pub machine: i32,
    pub sets: Vec<(StateRef, Vec<AnchorEdge>)>,
    pub slot: i32,
}

/// The parent states give one element.
#[derive(Clone, Debug, Default)]
pub struct ParentOverride {
    pub elem: Option<ElemId>,
    pub machine: i32,
    pub parents: Vec<(StateRef, ElemId)>,
    pub slot: i32,
    /// the transitions with a ParentAnimation that takes the element through its `via`
    pub routes: Vec<(i32, ElemId)>,
}

/// One set of states: a component's own, or a StateGroup's.
#[derive(Clone, Debug, Default)]
pub struct StateMachine {
    pub owner: Option<ElemId>,
    pub enum_name: String,
    /// the members: dil_state, dil_<id>_state
    pub prefix: String,
    pub prop_index: i32,
    pub prop: Option<PropRef>,
    pub set_slot: i32,
    /// keeps where it came from and a serial
    pub track: bool,
    /// some state has a StateChangeScript
    pub scripts: bool,
    /// Transition elements
    pub transitions: Vec<ElemId>,
    /// ...as Info::trans indices
    pub trans: Vec<i32>,
    /// `state: "open"` on the owner
    pub initial: Vec<String>,
}

/// One Transition: which changes it answers, and what it moves.
#[derive(Clone, Debug, Default)]
pub struct TransInfo {
    pub elem: Option<ElemId>,
    pub machine: i32,
    pub from: Vec<i32>,
    pub to: Vec<i32>,
    pub from_any: bool,
    pub to_any: bool,
    /// overrides whose followers it moves
    pub held: Vec<i32>,
    /// overrides whose values it lets go
    pub deferred: Vec<i32>,
    /// StateChangeScripts it runs itself
    pub scripts: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sender {
    /// a handle, as created
    #[default]
    ViaHandle,
    /// the component itself: `picked`, `root.picked`
    ViaSelf,
    /// an instance written in the file, by its id
    ViaElement,
    /// a global's signal
    ViaGlobal,
}

/// `x.sig.connect(f)`: a signal delivered to a function of this component, or forwarded to
/// a signal of its own or a global's. One per what it joins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub sender: Sender,
    /// the sending component (not for a global)
    pub from: Option<CompId>,
    /// ViaElement: which
    pub elem: Option<ElemId>,
    /// ViaGlobal: whose
    pub global: Option<GlobalId>,
    pub signal: i32,
    /// what it calls; None when it forwards
    pub r#fn: Option<FuncRef>,
    /// fn takes the sender's handle first
    pub with_sender: bool,
    /// forwards: emits this component's signal number
    pub fwd_own: i32,
    /// ...or this global's
    pub fwd_global: Option<GlobalId>,
    pub fwd_global_sig: i32,
}

impl Default for Connection {
    fn default() -> Self {
        Connection {
            sender: Sender::ViaHandle,
            from: None,
            elem: None,
            global: None,
            signal: -1,
            r#fn: None,
            with_sender: false,
            fwd_own: -1,
            fwd_global: None,
            fwd_global_sig: -1,
        }
    }
}

impl Connection {
    pub fn same(&self, o: &Connection) -> bool {
        self == o
    }
}

/// An element whose implicit size a slot reads, and which holds an instance or a block's
/// copies: measured again once those have flushed (dilc review 2026-11-11).
#[derive(Clone, Debug, Default)]
pub struct MeasureWatch {
    pub elem: Option<ElemId>,
    pub readers: Vec<i32>,
}

/// What sema learnt of one component.
#[derive(Clone, Debug)]
pub struct Info {
    pub comp: Option<CompId>,
    /// flattened, parents before children
    pub elements: Vec<ElemId>,
    /// the elements by each id they answer to, in the order of `elements` (find_id);
    /// made again when the elements or any id have changed (by_id_size, by_id_gen)
    pub by_id: std::cell::RefCell<HashMap<String, Vec<ElemId>>>,
    pub by_id_size: std::cell::Cell<usize>,
    pub by_id_gen: std::cell::Cell<u32>,
    /// ...and the blocks by their id (find_block)
    pub block_by_id: std::cell::RefCell<HashMap<String, ElemId>>,
    pub block_by_id_size: std::cell::Cell<usize>,
    pub block_by_id_gen: std::cell::Cell<u32>,
    /// the `for` blocks, which are not elements
    pub repeats: Vec<ElemId>,
    pub slots: Vec<Slot>,
    /// topological: dependencies first
    pub order: Vec<i32>,
    /// masks[i]: the transitive set of slots invalidated by writing slot i
    pub masks: Vec<Vec<u64>>,
    pub layout_mask: Vec<u64>,
    /// the slots that read resolved geometry (dil::content_revision())
    pub geom_read_mask: Vec<u64>,
    pub measure_watch: Vec<MeasureWatch>,
    /// the slots that write Accessible.name or .description (dil::a11y::names_wanted())
    pub a11y_name_mask: Vec<u64>,
    pub any_a11y_name: bool,
    /// level_masks[n]: the slots evaluated once n layout passes have run
    pub level_masks: Vec<Vec<u64>>,
    /// functions passed to Dil.callLater(), in the order first seen
    pub later: Vec<FuncRef>,
    pub words: i32,
    /// layout passes an update may need
    pub passes: i32,
    pub bounds_slot: i32,
    pub anims: Vec<AnimInfo>,
    pub overrides: Vec<StateOverride>,
    pub anchor_ovs: Vec<AnchorOverride>,
    pub parent_ovs: Vec<ParentOverride>,
    pub machines: Vec<StateMachine>,
    pub trans: Vec<TransInfo>,
    /// what connect() names, each once
    pub connections: Vec<Connection>,
    /// the component's own `state`, with states
    pub state_prop: Option<PropRef>,
    pub state_set_slot: i32,
    /// some DIL state has in or out
    pub transitions: bool,
    /// the slots made on a first read, by what they stand for (dilc review 2026-10-19)
    pub global_slots: BTreeMap<(MemberKey, i32), i32>,
    pub keyed_slots: BTreeMap<(MemberKey, MemberKey), i32>,
    pub platform_slots: BTreeMap<i32, i32>,
    pub language_slot: i32,
}

/// What dilc's `const void*` keys of global_slots / keyed_slots point at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemberKey {
    Global(u32),
    Member(MemberRef),
    /// an argument expression, by where it was written (file, line, col)
    At(i32, i32, i32),
}

impl PartialOrd for MemberRef {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for MemberRef {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        let key = |m: &MemberRef| {
            let (k, i) = match m.owner {
                crate::ast::Owner::Comp(c) => (0, c.0),
                crate::ast::Owner::Global(g) => (1, g.0),
                crate::ast::Owner::NativeElem(n) => (2, n.0),
                crate::ast::Owner::Elem(e) => (3, e.0),
                crate::ast::Owner::BuiltinSignal => (4, 0),
            };
            (k, i, m.list, m.index)
        };
        key(self).cmp(&key(o))
    }
}

impl Default for Info {
    fn default() -> Self {
        Info {
            comp: None,
            elements: Vec::new(),
            by_id: Default::default(),
            by_id_size: std::cell::Cell::new(usize::MAX),
            by_id_gen: Default::default(),
            block_by_id: Default::default(),
            block_by_id_size: std::cell::Cell::new(usize::MAX),
            block_by_id_gen: Default::default(),
            repeats: Vec::new(),
            slots: Vec::new(),
            order: Vec::new(),
            masks: Vec::new(),
            layout_mask: Vec::new(),
            geom_read_mask: Vec::new(),
            measure_watch: Vec::new(),
            a11y_name_mask: Vec::new(),
            any_a11y_name: false,
            level_masks: Vec::new(),
            later: Vec::new(),
            words: 1,
            passes: 1,
            bounds_slot: 1,
            anims: Vec::new(),
            overrides: Vec::new(),
            anchor_ovs: Vec::new(),
            parent_ovs: Vec::new(),
            machines: Vec::new(),
            trans: Vec::new(),
            connections: Vec::new(),
            state_prop: None,
            state_set_slot: -1,
            transitions: false,
            global_slots: BTreeMap::new(),
            keyed_slots: BTreeMap::new(),
            platform_slots: BTreeMap::new(),
            language_slot: -1,
        }
    }
}

/// How sema runs (dilc's SemaOptions).
#[derive(Clone, Debug)]
pub struct SemaOptions {
    /// needing more is a compile error
    pub max_layout_passes: i32,
    /// every control the chosen style ships: what a misspelled element is measured against
    pub control_names: Vec<String>,
    /// `--requests`: the .req blocks a `Request` may name
    pub requests: Option<std::rc::Rc<crate::req::ast::ReqCatalog>>,
    /// `--queries`: the .qry blocks a `Query` may name
    pub queries: Option<std::rc::Rc<crate::qry::ast::QryCatalog>>,
    /// `--regex`: RegExp() may take a pattern made while running
    pub regex_runtime: bool,
    /// `--argb-colors`: "#aarrggbb" and "#argb", for the app's own files
    pub argb_colors: bool,
    /// whether this file may declare names that start with dil_
    pub dil_names: bool,
    /// `--hlsl-fxc`: ShaderEffect GLSL translated to HLSL and compiled
    pub hlsl: bool,
    pub hlsl_fxc: String,
    /// `--hlsl-dump <dir>`
    pub hlsl_dump: String,
    /// `--spirv <dir>`
    pub spirv_dir: String,
    /// `--spirv-embed`
    pub spirv_embed: bool,
    /// `--msl <dir>` and `--msl-embed`
    pub msl_dir: String,
    pub msl_embed: bool,
    /// `--dump-stage <pass>`: run() does the passes up to and including this one (run.rs)
    pub stop_after: String,
}

impl Default for SemaOptions {
    fn default() -> Self {
        SemaOptions {
            max_layout_passes: 3,
            control_names: Vec::new(),
            requests: None,
            queries: None,
            regex_runtime: false,
            argb_colors: false,
            dil_names: false,
            hlsl: false,
            hlsl_fxc: String::new(),
            hlsl_dump: String::new(),
            spirv_dir: String::new(),
            spirv_embed: false,
            msl_dir: String::new(),
            msl_embed: false,
            stop_after: String::new(),
        }
    }
}

/// Whether the slot is an element's own Accessible.name or .description binding: a plain
/// field write that dilc leaves out while no screen reader runs.
pub fn is_a11y_name_slot(f: &crate::ast::File, s: &Slot) -> bool {
    let Some((e, i)) = s.assign else { return false };
    let Some(spec) = f.elem(e).props[i as usize].spec else { return false };
    if spec.field.is_empty() || s.is_bind || s.state_ov >= 0 || s.anchor_ov >= 0 || s.parent_ov >= 0 {
        return false;
    }
    spec.field == "accessible->name" || spec.field == "accessible->description"
}

impl StateOverride {
    /// dilc's defaults: slot, anim and own_slot at -1.
    pub fn new() -> Self {
        StateOverride { slot: -1, anim: -1, own_slot: -1, ..StateOverride::default() }
    }
}

impl AnchorOverride {
    /// dilc's defaults: slot at -1.
    pub fn new() -> Self {
        AnchorOverride { slot: -1, ..AnchorOverride::default() }
    }
}

impl ParentOverride {
    /// dilc's defaults: slot at -1.
    pub fn new() -> Self {
        ParentOverride { slot: -1, ..ParentOverride::default() }
    }
}
