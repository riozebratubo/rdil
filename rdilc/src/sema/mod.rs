//! Name resolution, type checking, the layout model, and the dependency graph (dilc's
//! dil_sema.h and dil_sema.cpp).
//!
//! dil_sema.cpp is one 41,000-line file; here it is split at its own section headers into
//! one module each, in its order (one Rust file that size is too much for the toolchain).
//! Every name is dilc's. The data tables of its "element property tables" section are
//! generated into `tables.rs` (tools/rdilc-port/gen_sema_tables.py).


// dilc's signatures, mirrored (D2), with the File, the expression and the Env that its
// members and pointers reach added in front: more than seven is the rule, not a smell. Its
// index loops stay index loops, as it writes them (a loop body that also writes the vector
// by index is the usual reason), and its else-if chains keep one comment per case even where
// two cases do the same.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop, clippy::if_same_then_else)]

pub mod affine;
pub mod anim_states;
pub mod alias;
pub mod anchors;
pub mod animations;
pub mod assign;
pub mod assignment;
pub mod bindings;
pub mod blocks;
pub mod builtin_call;
pub mod builtin_names;
pub mod builtins;
pub mod call;
pub mod canvas;
pub mod cfmt;
pub mod check;
pub mod component;
pub mod component_shape;
pub mod declare;
pub mod deferred_reads;
pub mod delegate_model;
pub mod did_you_mean;
pub mod effects;
pub mod element_tables;
pub mod element_refs;
pub mod elements;
pub mod ident;
pub mod env;
pub mod functions;
pub mod handlers;
pub mod handles;
pub mod images;
pub mod info;
pub mod list_model;
pub mod layout_model;
pub mod levels;
pub mod literal_value;
pub mod lookup;
pub mod lower;
pub mod lower_bars;
pub mod lower_events;
pub mod lower_items;
pub mod lower_more;
pub mod lower_popups;
pub mod lower_compat;
pub mod material;
pub mod member;
pub mod method;
pub mod members;
pub mod methods;
pub mod models;
pub mod native_methods;
pub mod ops;
pub mod translate_shader;
pub mod read_element;
pub mod requests;
pub mod queries;
pub mod reserved;
pub mod regexes;
pub mod rich_text;
pub mod run;
pub mod shader_errors;
pub mod slots;
pub mod statements;
pub mod states;
pub mod states_change;
pub mod state_machines;
pub mod states_element;
pub mod summarise;
pub mod table_views;
pub mod tables;
pub mod tail;
pub mod testcase;
pub mod transitions;
pub mod twoway;
pub mod types;
pub mod views;
pub mod watches;
pub use tail::enum_family;

use crate::ast::*;

/// An element kind DIL has, and the runtime class it becomes (kElementKinds).
#[derive(Clone, Copy, Debug)]
pub struct ElementKind {
    pub name: &'static str,
    pub cls: &'static str,
}

/// The handlers for one key each: Keys.onLeftPressed and the rest.
#[derive(Clone, Copy, Debug)]
pub struct KeySignal {
    pub handler: &'static str,
    pub key: i32,
}

/// StandardKey, as each is bound on Windows and on Linux: the combinations DIL can
/// name. Two where there are two.
#[derive(Clone, Copy, Debug)]
pub struct StandardKeySpec {
    pub name: &'static str,
    pub key1: i32,
    pub mods1: i32,
    pub key2: i32,
    pub mods2: i32,
}

/// Where a bound value ends up in the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sink {
    /// n.<field> = value
    Field,
    /// width:/height: -> <f>_mode, <f>_frac, <f>_off
    Size,
    /// a string literal -> Align
    AlignEnum,
    /// a string literal -> Axis
    AxisEnum,
    /// n.set_source(value), or pixels dilc embedded for a literal
    ImageSrc,
    /// `decode:`, which tells dilc how to embed and emits nothing
    ImageDecode,
    /// a property DIL already does: read and checked, then dropped
    Accepted,
    /// ToolTip.*: into a TipAttached
    Tip,
    /// EditableToolBar.*: into a ToolPieceAttached
    Piece,
    /// what a pointer handler reports: read back each frame, never written
    Poll,
    /// Drag.active: the drag starts at once
    DragActive,
    /// focus: n.set_focus(value); read back polled, as has_focus()
    Focus,
    /// KeyNavigation.left and the rest: an element's id, wired in the constructor
    ItemRef,
    /// a MouseArea's drag.target: an element's id, wired in the constructor
    DragTarget,
    /// a Shortcut's sequence and sequences: literals dilc reads into key combinations
    Sequence,
    /// a setter and a getter: n.set_text(value), read back polled as text()
    Accessor,
    /// echoMode: TextInput.Password ... -> TextInput::EchoMode
    EchoEnum,
    /// inputMethodHints: Dil.Imh* joined with '|' -> a mask
    ImhFlags,
    /// a DoubleValidator's notation
    NotationEnum,
    /// regularExpression: a pattern dilc compiles into a RegexProgram
    Regex,
    /// a TextEdit's wrapMode
    WrapEnum,
    /// gesturePolicy: a literal -> TapHandler::Policy
    PolicyEnum,
    /// acceptedButtons: button flags -> a mask
    ButtonsEnum,
    /// orientation: Dil.Vertical / Dil.Horizontal -> a bool
    VertEnum,
    /// a scroll bar's policy
    BarPolicyEnum,
    /// boundsBehavior
    BoundsEnum,
    /// flickableDirection
    FlickDirEnum,
    /// transformOrigin: Item.TopLeft ...
    OriginEnum,
    /// a Gradient's orientation -> an angle
    GradEnum,
    /// a Text's wrapMode -> font::Wrap
    TWrapEnum,
    /// a Text's elide -> font::Elide
    ElideEnum,
    /// lineHeightMode: Text.FixedHeight -> line_height_fixed
    LineModeEnum,
    /// fontSizeMode: Text.Fit ... -> font_size_mode, its number
    SizeModeEnum,
    /// textFormat: Text.RichText ... -> how dilc emits the text
    FormatEnum,
    /// an Image's fillMode -> FillMode
    FillEnum,
    /// a BorderImage's tile mode -> a flag
    TileEnum,
    /// a ShapePath's capStyle
    CapEnum,
    /// a ShapePath's joinStyle
    JoinEnum,
    /// a ShapePath's fillRule
    RuleEnum,
    /// a ShapePath's strokeStyle: ShapePath.DashLine -> dashed, and the dasher linked
    DashEnum,
    /// a Shape's containsMode: Shape.FillContains -> the fill hit test linked
    ContainsEnum,
    /// a ShapeGradient's spread
    SpreadEnum,
    /// layer.blendMode
    BlendEnum,
    /// a ShaderEffect's vec2..vec4 uniform
    EffectValue,
    /// a ShaderEffect's sampler: an Image, an item or a ShaderEffectSource
    EffectSource,
    /// layer.effect: Layer.Blur ... -> EffectKind
    FxEnum,
    /// layer.color: a colour, written into an EffectParams as a uint32
    FxColor,
    /// layer.maskSource, MultiEffect.maskSource and .source: an item's id
    MaskSource,
    /// layoutDirection: Dil.LeftToRight / Dil.RightToLeft -> a bool
    DirEnum,
    /// flow: Flow.LeftToRight / Flow.TopToBottom -> a bool
    FlowEnum,
    /// anchors.left and the rest, fill and centerIn: dilc resolves the line, the
    /// constructor wires it, and nothing recomputes it
    Anchor,

    // the animation elements
    /// target and targets: element ids dilc resolves
    AnimTarget,
    /// property and properties: names dilc resolves to typed writes
    AnimProperty,
    /// easing.type: Easing.OutBounce ... -> Easing
    EasingEnum,
    /// easing.bezierCurve: a literal list of numbers, six a segment
    BezierCurve,
    /// a RotationAnimation's direction
    RotDirEnum,
    /// a PropertyAction's value, evaluated when the action runs
    ActionValue,
    /// a Transition's from and to: state names dilc reads now
    StateNames,
    /// a ScriptAction's scriptName: a StateChangeScript dilc finds
    ScriptName,
    /// a SmoothedAnimation's reversingMode
    ReversingEnum,

    /// Accessible.role: Accessible.Button ... -> AccessibleRole
    RoleEnum,
    /// font.capitalization: Font.AllUppercase ... -> Capitalization
    CaseEnum,
    /// a Text's style: Text.Outline ... -> TextStyle
    TStyleEnum,
    /// a Text's renderType, written out
    RenderEnum,
}

/// One property of a built-in element kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropSpec {
    /// as written in DIL
    pub name: &'static str,
    /// a kind, not a Type: these tables are made before anything runs
    pub ty: TypeKind,
    /// the value is a length, evaluated in dp and scaled once
    pub length: bool,
    /// writing it invalidates the layout
    pub geometry: bool,
    pub sink: Sink,
    /// the runtime field, for Sink::Field
    pub field: &'static str,
    /// a list's element type, for the few properties that take one
    pub elem: TypeKind,
    /// the DIL enum this property reads as, when a kind alone cannot say it
    pub enum_type: Option<&'static str>,
    /// a native element's property of a `native type`: which one
    pub native: Option<NativeTypeId>,
}

/// dilc's `const PropSpec*`: the tables are static; a native element's specs are made
/// when sema registers it, and kept for the run as dilc keeps its registry.
pub type SpecRef = &'static PropSpec;

/// Whether two specs write the same thing (`field` alone does not say: an anchor line's
/// is its edge's letter, and anchors.horizontalCenter's "h" is also height's).
pub fn same_field(a: &PropSpec, b: &PropSpec) -> bool {
    a.sink == b.sink && a.field == b.field
}

/// One of the numbers for an enum's word: Text.ElideRight is 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumNum {
    pub n: i32,
    pub word: &'static str,
}

/// An enum whose value can be worked out while running as well as written literally.
#[derive(Clone, Copy, Debug)]
pub struct EnumFamily {
    pub sink: Sink,
    /// what its names are written under, "" for bare words
    pub scope: &'static str,
    /// the mapper dilc writes into the generated file
    pub r#fn: &'static str,
    /// what that mapper gives back
    pub ty: &'static str,
    pub names: &'static [&'static str],
    /// The numbers, each to one of `names`
    pub nums: &'static [EnumNum],
}

/// One platform fact -- `Screen.width`, `Application.state`, `Clipboard.text` -- by its
/// row in dilc's own table (kPlatform).
#[derive(Clone, Copy, Debug)]
pub struct PlatformProp {
    /// "Screen", "Application", "Clipboard"
    pub ns: &'static str,
    pub name: &'static str,
    pub ty: TypeKind,
    /// it changing invalidates the layout
    pub geometry: bool,
    /// the code that reads it (dilc's C++ spelling, kept for the emitter's mapping)
    pub read: &'static str,
    /// the counter a component compares against
    pub version: &'static str,
    /// a List's element (Clipboard.files)
    pub elem: TypeKind,
    /// a builtin value type it is, or a list of
    pub value_type: Option<&'static str>,
}

/// A global's input that is the active language rather than a platform fact.
pub const LANGUAGE_INPUT: i32 = -2;

/// Names with their numbers: what `Dil.AlignRight` is as a value.
#[derive(Clone, Copy, Debug)]
pub struct DilNumber {
    pub name: &'static str,
    pub value: i32,
}

/// An input method hint by name.
#[derive(Clone, Copy, Debug)]
pub struct ImhName {
    pub name: &'static str,
    pub value: i32,
}

/// A signal parameter's type: a kind, a list of one, or a list of one of sema's built-in
/// value types (MultiPointTouchArea's `list<TouchPoint>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigType {
    Kind(TypeKind),
    ListOf(TypeKind),
    ListOfBuiltin(&'static str),
    /// a native element's, of a `native type`: its declaration and name (SigParam::native)
    Native(crate::ast::NativeTypeId, &'static str),
}

impl SigType {
    pub fn ty(self) -> Type {
        match self {
            SigType::Kind(k) => Type::of(k),
            SigType::ListOf(k) => Type::list_of(Type::of(k)),
            SigType::ListOfBuiltin(name) => Type::list_of(builtins::builtin_type(name)),
            SigType::Native(nt, name) => Type { kind: TypeKind::Native, name: name.into(), nt: Some(nt), ..Type::default() },
        }
    }
}

/// A signal of a built-in element: its parameter.
#[derive(Clone, Copy, Debug)]
pub struct SigParam {
    pub name: &'static str,
    pub ty: SigType,
}

/// The signals a built-in element emits, and the two runtime fields each one's listener
/// goes into.
#[derive(Clone, Copy, Debug)]
pub struct SignalSpec {
    /// as DIL writes it after `on`, lower-cased first letter
    pub name: &'static str,
    pub field: &'static str,
    pub ctx: &'static str,
    pub params: &'static [SigParam],
}
