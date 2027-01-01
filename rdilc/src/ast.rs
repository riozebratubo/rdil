//! The AST (dilc's dil_ast.h): types, expressions, statements, declarations.
//!
//! Shaped as dilc's (DECISIONS.md D14): one struct per node with a `kind` and dilc's field
//! names, so the parser and sema port nearly line for line. dilc's pointers become typed
//! ids (D3): elements live in the file's arena (`ElemId`), components and file-scope
//! declarations in the file's lists, and a member of one (a property, a function, a
//! signal) is its owner and index. Fields marked "sema" are filled in by sema.

use crate::diag::{Diags, Loc};
use crate::sema::SpecRef;
use std::collections::BTreeMap;
use std::rc::Rc;

// ---- ids ---------------------------------------------------------------------------------

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);
        impl $name {
            pub fn idx(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id!(/// An element: an index into `File::elements`.
    ElemId);
id!(/// A component: an index into `File::components`.
    CompId);
id!(/// A file-scope enum: `File::enums`.
    EnumId);
id!(/// A struct: `File::structs`, `File::regex_structs` (from `REGEX_BASE`) or sema's value
    /// types (from `BUILTIN_BASE`).
    StructId);
id!(/// A global: `File::globals`.
    GlobalId);
id!(/// A native type: `File::native_types`.
    NativeTypeId);
id!(/// A native element: `File::native_elements`.
    NativeElemId);
id!(/// A request block in the `--requests` catalog (R2's .req front end).
    ReqEntryId);
id!(/// A query block in the `--queries` catalog (R2's .qry front end).
    QryEntryId);

/// Where a member declaration lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Comp(CompId),
    Global(GlobalId),
    NativeElem(NativeElemId),
    /// an element's own: `block_props`, `local_func_decls` or `repeat_funcs` (list says which)
    Elem(ElemId),
    /// a built-in signal's declaration (sema's run-long registry, builtin_signal_ref())
    BuiltinSignal,
}

/// A member of a declaration: its owner, which of the owner's lists, and the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemberRef {
    pub owner: Owner,
    /// 0 the owner's main list (props, funcs, callbacks/signals); for an element, 0
    /// `block_props`, 1 `local_func_decls`, 2 `repeat_funcs`
    pub list: u8,
    pub index: u32,
}

/// A property declaration (dilc's `PropDecl*`).
pub type PropRef = MemberRef;
/// A function declaration (`FuncDecl*`).
pub type FuncRef = MemberRef;
/// A signal or callback (`CallbackDecl*`); a handler's own declaration is `Handler::own_decl`.
pub type CallbackRef = MemberRef;

/// A struct's field (`FieldDecl*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldRef {
    pub st: StructId,
    pub index: u32,
}

/// A component's slot (`SlotDecl*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotRef {
    pub comp: CompId,
    pub index: u32,
}

/// A handler on an element (`Handler*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HandlerRef {
    pub elem: ElemId,
    pub index: u32,
}

/// A state on an element (`StateDecl*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StateRef {
    pub elem: ElemId,
    pub index: u32,
}

/// A parameter (`Param*`): a function's or a callback's, by declaration and index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParamRef {
    pub decl: MemberRef,
    pub index: u32,
}

/// A field of a request (`ReqField*`) or a property of a query (`QryProp*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CatalogField {
    pub entry: u32,
    pub index: u32,
}

// ---- types -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TypeKind {
    #[default]
    Unknown,
    /// what a function without `-> type`, or a callback, returns
    Void,
    Int,
    Real,
    Bool,
    String,
    Color,
    /// a name the parser cannot place; sema makes it an Enum or a Struct
    Named,
    Enum,
    /// a `struct`, or a value type: point, size, rect, font, image
    Struct,
    List,
    /// map<K, V>: key is K, elem is V
    Map,
    /// model<T>: rows a repeated block or a view is made from; elem is T
    Model,
    /// table<T>: rows and columns of T a TableView shows; elem is T
    Table,
    /// tree<T>: nodes of T a TreeView shows; elem is T
    Tree,
    /// an instance created while running, named by its type: `Card`, or `Item` for any;
    /// comp is the component, None for Item
    Handle,
    /// an element of the screen, named by its id
    Element,
    /// an object the app owns, declared `native type X class "ns::X"`
    Native,
}

/// A DIL type. A primitive is its kind alone; an enum or a struct is named and, once sema
/// has resolved it, names its declaration; a list has its element.
#[derive(Clone, Debug, Default)]
pub struct Type {
    pub kind: TypeKind,
    /// Named, Enum, Struct
    pub name: String,
    /// List, Model; Map's value
    pub elem: Option<Rc<Type>>,
    /// Map's key only
    pub key: Option<Rc<Type>>,
    /// sema: Enum, once resolved
    pub en: Option<EnumId>,
    /// sema: Struct, once resolved
    pub st: Option<StructId>,
    /// sema: Handle's component; None for Item
    pub comp: Option<CompId>,
    /// sema: Handle of an inline Component's block, instead
    pub tmpl: Option<ElemId>,
    /// ...and the component it is written in
    pub owner: Option<CompId>,
    /// sema: Native, once resolved
    pub nt: Option<NativeTypeId>,
}

impl From<TypeKind> for Type {
    fn from(kind: TypeKind) -> Type {
        Type { kind, ..Type::default() }
    }
}

impl Type {
    pub fn of(kind: TypeKind) -> Type {
        kind.into()
    }
    pub fn named(n: &str) -> Type {
        Type { kind: TypeKind::Named, name: n.to_string(), ..Type::default() }
    }
    pub fn list_of(element: Type) -> Type {
        Type { kind: TypeKind::List, elem: Some(Rc::new(element)), ..Type::default() }
    }
    pub fn map_of(key: Type, value: Type) -> Type {
        Type { kind: TypeKind::Map, key: Some(Rc::new(key)), elem: Some(Rc::new(value)), ..Type::default() }
    }
    pub fn model_of(row: Type) -> Type {
        Type { kind: TypeKind::Model, elem: Some(Rc::new(row)), ..Type::default() }
    }
    pub fn table_of(cell: Type) -> Type {
        Type { kind: TypeKind::Table, elem: Some(Rc::new(cell)), ..Type::default() }
    }
    pub fn tree_of(node: Type) -> Type {
        Type { kind: TypeKind::Tree, elem: Some(Rc::new(node)), ..Type::default() }
    }
}

/// A unit suffix on a number literal. `None` is a bare number: dp wherever a length is
/// expected, a plain number elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Unit {
    #[default]
    None,
    Dp,
    Px,
    /// scale-independent, Android's own: 16sp is 16dp times the font-size setting
    Sp,
    Percent,
    /// a duration, 200ms: only an animation's `duration` takes one
    Ms,
    /// 0.3s
    Sec,
}

// ---- expressions -------------------------------------------------------------------------

/// One piece of an interpolated string: a literal run or an expression from a `{...}` hole.
#[derive(Clone, Debug, Default)]
pub struct InterpPart {
    pub is_expr: bool,
    pub literal: String,
    pub expr: Option<Box<Expr>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExprKind {
    #[default]
    Number,
    StringLit,
    BoolLit,
    Ident,
    /// a[0] . text
    Member,
    /// text ( a... )
    Call,
    /// op a[0]
    Unary,
    /// a[0] op a[1]
    Binary,
    /// a[0] ? a[1] : a[2]
    Ternary,
    /// parts
    Interp,
    /// Pair { a: 1 }: text is the type, fields the names, a the values
    StructLit,
    /// [ a... ]
    ListLit,
    /// a[0] [ a[1] ]
    Index,
    /// a binding written as a block, `{ if (x) return 1; return 2 }`: block
    Stmts,
}

/// What an Ident or Member turned out to name (sema). See dilc's dil_ast.h for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ref {
    #[default]
    None,
    Prop,
    Param,
    Keyword,
    ElemProp,
    Geom,
    ParentGeom,
    Implicit,
    BoundSize,
    Scroll,
    Enabled,
    Shown,
    Poll,
    ElemRef,
    Through,
    Local,
    Field,
    Length,
    EnumValue,
    Builtin,
    Global,
    Platform,
    RepeatVar,
    StateSet,
    ViewTransition,
    ModelRow,
    ModelElem,
    ModelCount,
    BlockProp,
    Handle,
    Created,
    ViewCurrent,
    ViewDelay,
    ViewSection,
    DelegateGroup,
    PathPlace,
    TableCell,
    ReqResult,
    QryResult,
    Inner,
}

/// What a Call names (sema).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Callee {
    #[default]
    None,
    Function,
    Callback,
    Builtin,
    ListMethod,
    ElementMethod,
    ModelMethod,
    Create,
    HandleMethod,
    InstanceMethod,
    Connect,
    GlobalFunction,
    GlobalSignal,
    NativeMethod,
}

/// DIL's builtin library, each compiled rather than dispatched (dilc's `Builtin`, in its
/// order).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Builtin {
    #[default]
    None,
    // Math
    Min, Max, Abs, Floor, Ceil, Round, Trunc, Sqrt, Pow, Sin, Cos, Atan2, Log, Exp, PI,
    Infinity, NaN,
    Tan, Asin, Acos, Atan, Log2, Log10, Sign, Hypot, Cbrt, Random,
    // string
    Length, ToUpperCase, ToLowerCase, Trim, StartsWith, EndsWith, Includes, Slice, Arg,
    IsEmpty, CharacterCount, TrimStart, TrimEnd, Substring, CharAt, At, CodePointAt,
    IndexOf, LastIndexOf, Split, Replace, ReplaceAll, PadStart, PadEnd, Repeat,
    ToFloat, IsFloat, ToInt, IsInt, EqualsIgnoreCase, CompareIgnoreCase, LocaleCompare,
    Match, Search,
    ParseInt, ParseFloat,
    Normalize, ToLocaleUpperCase, ToLocaleLowerCase,
    Join,
    ListIndexOf, ListIncludes,
    MapContains, MapKeys,
    FromCodePoint, EncodeUriComponent, DecodeUriComponent, Btoa, Atob, ListConcat, ConsoleLog, StandardLocations,
    RegExp, RegexTest, RegexValid, RegexError, RegexSource, RegexFlags, RegexExec, MatchAll, RegexGroup,
    // number
    ToFixed, ToLocaleString, NumberToString,
    // Dil
    Rgba, Hsla, Darker, Lighter, Tint, Alpha, MakePoint, MakeSize, MakeRect, MakeVector2D, MakeVector3D, MakeVector4D, MakeMatrix4x4, CallLater,
    Hsva, ColorEqual, FormatDateTime,
    Oklch, OklchL, OklchC, OklchH, Luminance, Contrasting,
    OpenUrlExternally,
    ClipboardSetText,
    ClipboardSetImage, ClipboardSaveImage, ClipboardSetFiles,
    ClipboardSetHtml, ClipboardSetData, ClipboardHasFormat, ClipboardData,
    PlatformSetFullScreen, PlatformSetKeepAwake, PlatformSetEdgeToEdge, PlatformSetHideNavigationBar, PlatformSetTopGapColor, PlatformVibrate,
    PlatformHasPermission, PlatformRequestPermission,
    ToastShow,
    SystemToastShow,
    NotificationShow, NotificationSchedule, NotificationScheduleIn, NotificationCancel,
    NotificationCancelAll, NotificationRequestPermission,
    WorkSchedule, WorkSchedulePeriodic, WorkCancel, WorkDownload, WorkSystemDownload, WorkCancelDownload,
    TaskbarAvailable, TaskbarStart, TaskbarSet, TaskbarPause, TaskbarError, TaskbarEnd,
    MaterialColor, MaterialShade,
    MaterialShadowOffset, MaterialShadowBlur, MaterialShadowSpread,
    ColorR, ColorG, ColorB, ColorA,
    Project,
    DateNow, DateYmd, DateMonthName, DateDayName, DateFirstDay, FormatDate, FormatTime, LocaleTimeFormat,
    MakeLocale,
    LocaleDecimalPoint, LocaleGroupSeparator, LocalePercent, LocaleZeroDigit, LocaleExponential,
    LocaleAmText, LocalePmText, LocaleFirstDayOfWeek, LocaleTextDirection, LocaleNameOf,
    LocaleMonthName, LocaleStandaloneMonthName, LocaleDayName, LocaleStandaloneDayName,
    LocaleFromString,
    CalendarDays, CalendarWeekdays,
    DateYear, DateMonth, DateDay, DateWeekday, DateHours, DateMinutes, DateSeconds, DateMillis,
    DateIsValid, DateStartOfDay, DateAddDays, DateAddMonths, DateDaysTo, DateSameDay,
    DateToday, DateFromString, DateFromMs, DateFromSecs, DateInvalid, DateLeapYearOf, DateDaysInMonthOf,
    DateDaysInYearOf, DateWeeksInYearOf, DateLocalZone, DateZones, DateFormatDuration, DateFormatRelative,
    DateGetTime, DateTzOffset, DateUtcOffset, DateIsDst, DateZoneId, DateToZone, DateWithZone, DateToUtc,
    DateToLocal, DateToIsoString,
    DateDayOfYear, DateWeekNumber, DateWeekYear, DateDaysInMonth, DateIsLeapYear,
    DateAddYears, DateAddHours, DateAddMinutes, DateAddSecs, DateAddMSecs, DateWithYear, DateWithMonth,
    DateWithDate, DateWithTime, DateEndOfDay, DateStartOfWeek, DateEndOfWeek, DateStartOfMonth, DateEndOfMonth,
    DateStartOfYear, DateEndOfYear, DateMonthsTo, DateYearsTo, DateSecsTo, DateMSecsTo, DateToRelative,
    DTr, DTranslate,
    TcVerify, TcCompare, TcSkip, TcFail, TcExpectFail,
    TcTryVerify, TcTryCompare, TcWait,
    TcTap, TcLongPress, TcDoubleTap, TcSwipe, TcKeyClick, TcType, TcBack,
    TcFuzzyCompare, TcIgnoreWarning,
    TcMouseClick, TcMousePress, TcMouseRelease, TcMouseMove, TcMouseDoubleClick,
    TcMouseDrag, TcMouseWheel, TcKeyPress, TcKeyRelease, TcKeySequence,
    TcTouchEvent, TcTouchStep,
    TcSpyCount, TcSpyValid, TcSpyClear, TcSpyWait, TcSpyArg, TcSpyName,
    CanvasGetContext,
    CanvasReset, CanvasBeginPath, CanvasClosePath, CanvasMoveTo, CanvasLineTo,
    CanvasBezierCurveTo, CanvasStroke, CanvasFill,
    CanvasMethod,
}

#[derive(Clone, Debug, Default)]
pub struct Expr {
    pub kind: ExprKind,
    pub loc: Loc,

    pub num: f64,
    pub unit: Unit,
    /// the literal was written without a '.'
    pub is_int: bool,
    pub bval: bool,
    /// identifier, member name, call name, string body
    pub text: String,
    /// Call: `Math` in Math.floor(x), `root` in root.f(x)
    pub qual: String,
    pub op: String,

    /// StructLit: the field names, one per value in `a`
    pub fields: Vec<String>,
    /// Call on a value: xs in xs.append(1)
    pub object: Option<Box<Expr>>,

    pub a: Vec<Expr>,
    pub parts: Vec<InterpPart>,

    // sema
    pub ty: Type,
    pub r#ref: Ref,
    pub prop_index: i32,
    pub ref_elem: Option<ElemId>,
    pub ref_spec: Option<SpecRef>,
    pub ref_what: u8,
    /// Ref::Geom through `parent` from a child of an instance whose component has a
    /// default container: that container's rectangle (the contentItem)
    pub ref_content: bool,
    /// Ref::Implicit read as `width`/`height` of an instance whose root sizes itself
    pub ref_own_size: bool,
    /// Ref::Through on a Window
    pub through_window: bool,
    /// Ref::Through 'N': a native object's property read by its getter
    pub through_getter: String,
    /// Ref::Inner: the ids after the first, each with whether it is an instance (read
    /// through its `<id>_handle()`; a plain element stays in the component it is in)
    pub inner_path: Vec<(String, bool)>,
    /// Ref::Inner: the last is an instance and `text` one of its declared properties (else
    /// enabled, visible or opacity, read off the element's node)
    pub inner_decl: bool,
    /// a string literal accepted where a color was wanted
    pub coerced_color: bool,
    /// written in one of DIL's controls: a colour string in it is CSS's "#rrggbbaa"
    pub css_color: bool,
    /// the parsed 0xAABBGGRR, when coerced_color
    pub color_val: u32,
    pub callee: Callee,
    /// Callee::Builtin, and Ref::Builtin
    pub builtin: Builtin,
    /// Callee::Function
    pub func: Option<FuncRef>,
    /// Ref::Local
    pub local: i32,
    /// Ref::Field
    pub field: Option<FieldRef>,
    /// Ref::Global; prop_index says which property
    pub global: Option<GlobalId>,
    /// a string literal accepted where an image was wanted
    pub coerced_image: bool,
    /// Ref::Handle 'p'
    pub handle_prop: Option<PropRef>,
    /// a DelegateModel group
    pub group_bit: i32,
    /// the groups addGroups and the rest name
    pub group_mask: u32,
    /// a compiled pattern: File::regexes' index
    pub regex: i32,

    /// ExprKind::Stmts: the statements, and (sema) the component it is checked in
    pub block: Option<Rc<std::cell::RefCell<Body>>>,
    pub block_info: Option<CompId>,
    /// a function written in a delegate, inlined at this call
    pub inline_fn: bool,
    /// ...whose first `inline_params` statements are the lets that take the arguments
    pub inline_params: i32,
    /// ...and the element the function is written on
    pub inline_body_elem: Option<ElemId>,

    /// a Member, Call or Index written after `?.`
    pub optional_chain: bool,
}

impl Expr {
    pub fn new(kind: ExprKind, loc: Loc) -> Expr {
        Expr { kind, loc, prop_index: -1, local: -1, group_bit: -1, regex: -1, ..Expr::default() }
    }
}

// ---- statements --------------------------------------------------------------------------

pub type Block = Vec<Stmt>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StmtKind {
    /// a call: bump(), root.tapped(taps)
    #[default]
    Expr,
    /// target = value; `x += e` arrives here as `x = x + e`
    Assign,
    /// let name[: type] = value
    Let,
    /// `else if` is one If in else_body
    If,
    /// for name in value..end { body }
    For,
    While,
    /// the body once, then as long as value holds
    DoWhile,
    Return,
    Break,
    Continue,
    Block,
}

/// What an assignment writes (sema).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    None,
    Local,
    Param,
    Prop,
    Scroll,
    ElemProp,
    InstProp,
    Path,
    State,
    BlockProp,
    HandleProp,
    HandleParent,
    ViewDelay,
    DelegateGroup,
    Global,
    Through,
}

/// One step down from a struct, list or map value: a field, or an index (`is_map`: a
/// map's key). `index` is the expression's position in the statement's target, as the
/// emitter walks it.
#[derive(Clone, Debug, Default)]
pub struct PathStep {
    pub field: Option<FieldRef>,
    pub index: Option<Box<Expr>>,
    pub is_map: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Stmt {
    pub kind: StmtKind,
    pub loc: Loc,
    /// Let, For: the variable
    pub name: String,
    /// Let: the type written after ':', if any
    pub decl: Type,
    /// Assign: "=", "+=", "-=", "*=" or "/="
    pub op: String,
    /// Let: written `const`
    pub is_const: bool,
    /// Assign: a name or `<id>.<name>`
    pub target: Option<Box<Expr>>,
    /// Expr, Assign, Let, Return; the condition of If and While; the start of a For range
    pub value: Option<Box<Expr>>,
    /// For: the end of the range, exclusive
    pub end: Option<Box<Expr>>,
    /// Block, If, For, While, DoWhile
    pub body: Block,
    /// If
    pub else_body: Block,

    // sema
    pub local: i32,
    pub tgt: Target,
    pub prop: Option<PropRef>,
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    pub group_bit: i32,
    pub global: Option<GlobalId>,
    /// Target::Path, and a list method's list: the steps from `local` or `prop`
    pub path: Vec<PathStep>,
    /// Path: part of a by-reference parameter rather than of a local or a property -- its
    /// name, all the emitter reads of dilc's `const Param*`
    pub path_param: Option<String>,
    /// For over a list: iterate over a copy (the body may change the list)
    pub copy: bool,

    /// Block: one of the handlers of an event that a base and what is based on it both
    /// handle (inherit.rs). They run one after the other, and a `return` in one leaves that
    /// one only.
    pub handler_part: bool,
    /// ...what it calls the event's parameters, in order; empty for the names the event
    /// gives them
    pub handler_params: Vec<String>,
    /// ...written `native { ... }`: its Rust, and `body` is empty
    pub is_native: bool,
    pub native: String,
    pub native_line: i32,
}

impl Stmt {
    pub fn new(kind: StmtKind, loc: Loc) -> Stmt {
        Stmt { kind, loc, local: -1, group_bit: -1, ..Stmt::default() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    /// a `for` variable
    pub readonly: bool,
    /// `const x = ...`
    pub is_const: bool,
    /// read or assigned somewhere
    pub used: bool,
    /// `var x;`: the type is the first assignment's
    pub inferred: bool,
    /// declared without `: type`, so the type is the first value's
    pub guessed: bool,
    pub warned: bool,
}

/// A function's or a handler's statements, and every local they declare.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub stmts: Block,
    pub locals: Vec<Local>,
}

// ---- declarations ------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    /// a Keys handler's `accepted`: the one parameter a handler may assign
    pub writable: bool,
    /// a MouseEvent, passed by reference
    pub by_ref: bool,
    /// written without a type: the first call's argument says
    pub inferred: bool,
    /// a default argument (a literal); shared, as a Param is copied wherever a signature is
    pub def: Option<Rc<Expr>>,
}

#[derive(Clone, Debug, Default)]
pub struct PropDecl {
    pub loc: Loc,
    pub name: String,
    /// `property string icon.source`: the dotted form; empty unless written in a group
    pub dotted: String,
    pub ty: Type,
    pub init: Option<Box<Expr>>,
    /// verbatim native lvalue from `bind <expr>`, or empty
    pub bind_native: String,
    /// In a `global X native "crate::jobs"`: `property int total read` is what the app's
    /// `crate::jobs::total(cx)` answers, read again by the global's `refresh(cx)` -- this is
    /// that expression. `read name` names the getter, `read "expr"` is the Rust read, as
    /// written; `write` (or `write setName`) names a setter a .dil assignment calls
    /// (`native_set`, called with the context and the value).
    pub native_get: String,
    pub native_set: String,
    /// as written, until the global's pattern makes the two above of them
    pub has_read: bool,
    pub has_write: bool,
    pub read_word: String,
    pub write_word: String,
    /// a quoted one, taken as written
    pub read_whole: bool,
    pub write_whole: bool,
    pub read_loc: Loc,
    pub readonly: bool,
    pub required: bool,
    /// `persist property`
    pub persist: bool,
    /// `persist(key: expr)` on a property of a copy in a repeated block
    pub persist_by: Option<Box<Expr>>,
    pub persist_by_made: bool,
    pub persist_key: String,
    pub persist_cat: String,
    /// `property alias name: target.prop`
    pub is_alias: bool,
    pub alias_obj: String,
    pub alias_prop: String,
    /// `default property alias content: body.children`
    pub is_default: bool,
    /// the `state` sema declares for a component with `states [ ]`
    pub is_state: bool,
    /// `property int page <=> bar.currentIndex`
    pub twoway: Option<Box<Expr>>,
    /// sema: copy the other side in first
    pub twoway_first: bool,
    /// declared on a child element and lowered: the element it was written on
    pub scope_elem: Option<ElemId>,
    /// made by dilc for an `on<Prop>Changed` on a built-in element
    pub hidden: bool,
    /// merged in from the base component
    pub from_base: bool,
    /// `property T p <=> q`, q another property of the same component
    pub linked: Option<PropRef>,

    // sema
    pub slot: i32,
    pub derived: bool,
    pub givable: bool,
    pub inner_changes: bool,
    pub rev_slot: i32,
    pub as_model: bool,
    pub alias_elem: Option<ElemId>,
    pub alias_spec: Option<SpecRef>,
    pub alias_inst: Option<PropRef>,
    pub alias_geom: u8,
}

impl PropDecl {
    pub fn new() -> PropDecl {
        PropDecl { slot: -1, rev_slot: -1, ..PropDecl::default() }
    }
}

/// `signal moved(real x)`, and `callback tapped(int)`, the same under its older name.
#[derive(Clone, Debug, Default)]
pub struct CallbackDecl {
    pub loc: Loc,
    pub name: String,
    pub params: Vec<Param>,
    /// sema: the component handles it itself, on its own root
    pub own_handled: bool,
    /// copied in from the base component
    pub from_base: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FuncDecl {
    pub loc: Loc,
    pub name: String,
    pub params: Vec<Param>,
    /// no `-> type`: it returns nothing (Void)
    pub ret: Type,
    pub body: Body,
    /// `-> type` was written
    pub ret_declared: bool,
    /// sema while inferring: 0 no return seen, 1 a value, 2 a bare return
    pub ret_state: u8,
    /// `property function`
    pub replaceable: bool,
    /// `property function f(): null`
    pub nullable: bool,
    pub from_base: bool,
    /// `override function f() { }`
    pub is_override: bool,
    /// `reads(...) native { ... }`
    pub is_native: bool,
    pub has_reads: bool,
    pub reads: Vec<Expr>,
    pub native: String,
    /// the line its `{` is on
    pub native_line: i32,
    /// a `global X controller`'s function written with no body
    pub dispatched: bool,
    /// a global's function that is one call of the app's own (`native "crate::jobs"`,
    /// parser's bind_native): given the context to write, as a controller's method is,
    /// whether or not a binding may call it
    pub bound: bool,

    // sema
    pub param_used: Vec<bool>,
    pub writes: bool,
    pub binding_calls: std::cell::Cell<bool>,
    pub uses_ctx: bool,
    pub global_inputs: Vec<(GlobalId, i32)>,
    /// `reads(key id) notify paramChanged`
    pub key_reads: bool,
    pub key_param_name: String,
    pub notify_name: String,
    pub key_param: i32,
    pub notify_signal: Option<CallbackRef>,
    /// declared on a child element and lowered onto the component
    pub scope_elem: Option<ElemId>,
}

impl FuncDecl {
    pub fn new() -> FuncDecl {
        FuncDecl { ret: Type::of(TypeKind::Void), key_param: -1, ..FuncDecl::default() }
    }

    /// Every piece of Rust it has: its own, or -- a Window's `dil_closing`, given the bodies of
    /// several onClosing -- those of the handlers merged into it.
    pub fn natives(&self) -> impl Iterator<Item = &str> {
        let own = self.is_native.then_some(self.native.as_str());
        own.into_iter().chain(self.body.stmts.iter().filter(|s| s.handler_part && s.is_native).map(|s| s.native.as_str()))
    }
}

/// `rows test_add { row "zero" { a: 0; want: 1 } ... }` in a TestCase.
#[derive(Clone, Debug, Default)]
pub struct RowField {
    pub loc: Loc,
    pub name: String,
    pub value: Option<Box<Expr>>,
}

#[derive(Clone, Debug, Default)]
pub struct RowEntry {
    pub loc: Loc,
    pub tag: String,
    pub fields: Vec<RowField>,
}

#[derive(Clone, Debug, Default)]
pub struct RowsDecl {
    pub loc: Loc,
    /// the test_* function these rows belong to
    pub func: String,
    pub rows: Vec<RowEntry>,
}

// ---- the element tree --------------------------------------------------------------------

/// How width:/height: resolves: `frac * available + offset`, or content, or fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SizeMode {
    #[default]
    Affine,
    Content,
    Fill,
}

#[derive(Clone, Debug, Default)]
pub struct Assignment {
    pub loc: Loc,
    pub name: String,
    pub value: Option<Box<Expr>>,
    /// `name <=> value`
    pub twoway: bool,
    /// written on a derived component's root, moved onto the base's
    pub from_derived: bool,

    // sema
    pub slot: i32,
    pub spec: Option<SpecRef>,
    pub inst_prop: Option<PropRef>,
    pub count_model: bool,
    pub req_field: Option<CatalogField>,
    pub qry_prop: Option<CatalogField>,
    pub geometry: bool,
    pub literal: String,
    pub hlsl_bytecode: Vec<u8>,
    pub spirv_words: Vec<u32>,
    pub msl_source: String,
    pub enum_expr: bool,
    pub ref_target: Option<ElemId>,
    pub hide_source: bool,
    pub ref_targets: Vec<ElemId>,
    pub size_mode: SizeMode,
    pub size_frac: f32,
    pub size_frac_const: bool,
    pub size_off_zero: bool,
    pub written: bool,
    pub animated: bool,
    pub per_item: bool,
}

impl Assignment {
    pub fn new(loc: Loc, name: &str, value: Option<Box<Expr>>) -> Assignment {
        Assignment { loc, name: name.to_string(), value, slot: -1, size_frac_const: true, ..Assignment::default() }
    }
}

/// What an `on<Something>:` block is (sema).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HandlerKind {
    #[default]
    Clicked,
    Changed,
    Signal,
    Completed,
    Destruction,
    Activated,
    Suspended,
    BackPressed,
    /// onClosing on the app's window: returns whether it refuses the close
    AppClosing,
    Triggered,
    Keys,
    StateScript,
    ViewEvent,
    InstChanged,
    ElemChanged,
    GlobalChanged,
    StackEvent,
    FuncOverride,
}

#[derive(Clone, Debug, Default)]
pub struct Handler {
    pub loc: Loc,
    /// "onClicked"
    pub name: String,
    pub body: Body,
    /// made of a StackView's `initialItem: <Component>`
    pub initial_item: bool,

    // sema
    pub kind: HandlerKind,
    pub prop: Option<PropRef>,
    pub inst_prop: Option<PropRef>,
    pub watched: String,
    pub watch_prop: String,
    pub edge: i32,
    pub watched_global: Option<GlobalId>,
    pub watched_global_prop: i32,
    pub signal_of: Option<CallbackRef>,
    pub signal_global: Option<GlobalId>,
    pub rt_field: String,
    pub rt_ctx: String,
    pub key: i32,
    pub own_decl: Option<Rc<CallbackDecl>>,
    pub from_derived: bool,
    pub own_signal: bool,
    pub synthesized: bool,
    pub link_watch: bool,
    pub function_value: bool,
    pub func_of: Option<FuncRef>,
    /// `function onPicked(index, text) { ... }` in a Connections
    pub has_param_list: bool,
    pub param_names: Vec<String>,
    /// `onClicked: native { ... }`
    pub is_native: bool,
    pub native: String,
    pub native_line: i32,
    /// its body is several handlers' (`Stmt::handler_part`), a base's and its derived's
    pub merged: bool,
    /// The app window's onClosing, which sema calls onAppClosing: that name is the
    /// compiler's, and written in a .dil it is no handler (dilc review 2027-01-01: any
    /// component's root took it, and became the app's close query).
    pub app_closing: bool,
    pub index: i32,
}

impl Handler {
    /// Every piece of Rust it has: its own, or those of the handlers merged into it.
    pub fn natives(&self) -> impl Iterator<Item = &str> {
        let own = self.is_native.then_some(self.native.as_str());
        let parts = self.body.stmts.iter().filter(|s| self.merged && s.handler_part && s.is_native).map(|s| s.native.as_str());
        own.into_iter().chain(parts)
    }

    pub fn has_native(&self) -> bool {
        self.natives().next().is_some()
    }

    pub fn new(loc: Loc, name: &str) -> Handler {
        Handler { loc, name: name.to_string(), watched_global_prop: -1, index: -1, ..Handler::default() }
    }
}

/// Every curve Easing names, as the runtime's Easing enumerator is spelled.
pub fn easing_name_known(n: &str) -> bool {
    const CURVES: &[&str] = &[
        "Linear", "InQuad", "OutQuad", "InOutQuad", "OutInQuad", "InCubic", "OutCubic", "InOutCubic", "OutInCubic", "InQuart",
        "OutQuart", "InOutQuart", "OutInQuart", "InQuint", "OutQuint", "InOutQuint", "OutInQuint", "InSine", "OutSine",
        "InOutSine", "OutInSine", "InExpo", "OutExpo", "InOutExpo", "OutInExpo", "InCirc", "OutCirc", "InOutCirc", "OutInCirc",
        "InElastic", "OutElastic", "InOutElastic", "OutInElastic", "InBack", "OutBack", "InOutBack", "OutInBack", "InBounce",
        "OutBounce", "InOutBounce", "OutInBounce", "InCurve", "OutCurve", "SineCurve", "CosineCurve", "Bezier",
    ];
    CURVES.contains(&n)
}

/// One property named by an `animate`. `anim` starts at -1, as dilc's does.
#[derive(Clone, Debug)]
pub struct AnimTarget {
    pub loc: Loc,
    pub path: Vec<String>,
    // sema
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    pub prop: Option<PropRef>,
    /// index into Info::anims
    pub anim: i32,
}

impl Default for AnimTarget {
    fn default() -> Self {
        AnimTarget { loc: Loc::default(), path: Vec::new(), elem: None, spec: None, prop: None, anim: -1 }
    }
}

/// `animate width, color { duration: 200ms; easing: ease-out }`.
#[derive(Clone, Debug)]
pub struct AnimateDecl {
    pub loc: Loc,
    pub targets: Vec<AnimTarget>,
    pub has_duration: bool,
    pub ms: f64,
    /// the runtime Easing enumerator's name
    pub easing: String,
    pub amplitude: f64,
    pub period: f64,
    pub overshoot: f64,
    pub points: Vec<f64>,
    /// ms
    pub delay: f64,
    /// negative for ever
    pub iterations: i32,
    /// 0 normal, 1 reverse, 2 alternate, 3 alternate-reverse
    pub direction: i32,
}

impl Default for AnimateDecl {
    fn default() -> Self {
        AnimateDecl {
            loc: Loc::default(),
            targets: Vec::new(),
            has_duration: false,
            ms: 0.0,
            easing: "Linear".into(),
            amplitude: 1.0,
            period: 0.3,
            overshoot: 1.70158,
            points: Vec::new(),
            delay: 0.0,
            iterations: 1,
            direction: 0,
        }
    }
}

/// `band.width: 240` inside a state, and what a PropertyChanges says.
#[derive(Clone, Debug, Default)]
pub struct StateChange {
    pub loc: Loc,
    pub path: Vec<String>,
    pub value: Option<Box<Expr>>,
    /// restoreEntryValues (true unless said)
    pub restore: bool,
    /// explicit: worked out once, as the state is entered
    pub expl: bool,
    /// a ParentChange that keeps the item where it is: 'x' or 'y'
    pub keep: u8,
    pub keep_parent: Option<ElemId>,
    // sema
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    /// index into Info::overrides
    pub ov: i32,
}

impl StateChange {
    pub fn new(loc: Loc) -> StateChange {
        StateChange { loc, restore: true, ov: -1, ..StateChange::default() }
    }
}

/// `AnchorChanges { target: tag; anchors.right: parent.right }`: one edge.
#[derive(Clone, Debug)]
pub struct AnchorChangeDecl {
    pub loc: Loc,
    pub target: Option<ElemId>,
    /// 0..6: left, right, hcenter, top, bottom, vcenter, baseline
    pub edge: i32,
    /// what it follows; None for `undefined`
    pub to: Option<ElemId>,
    /// which of its lines
    pub line: u8,
}

impl Default for AnchorChangeDecl {
    fn default() -> Self {
        AnchorChangeDecl { loc: Loc::default(), target: None, edge: -1, to: None, line: 0 }
    }
}

/// `ParentChange { target: card; parent: dock }`.
#[derive(Clone, Debug, Default)]
pub struct ParentChangeDecl {
    pub loc: Loc,
    pub target: Option<ElemId>,
    pub parent: Option<ElemId>,
}

/// `StateChangeScript { name: "log"; script: { ... } }`.
#[derive(Clone, Debug, Default)]
pub struct StateScriptDecl {
    pub loc: Loc,
    pub name: String,
    pub handler: Option<HandlerRef>,
}

/// `open when root.expanded : { band.width: 240; in { animate ... } }`, or a State.
#[derive(Clone, Debug, Default)]
pub struct StateDecl {
    pub loc: Loc,
    pub name: String,
    pub when: Option<Box<Expr>>,
    pub has_when: bool,
    pub changes: Vec<StateChange>,
    pub r#in: Vec<AnimateDecl>,
    pub out: Vec<AnimateDecl>,
    /// in the state enum; `base` is 0
    pub value: i32,
    /// `extend: "lit"` / `open extends lit`
    pub extends: String,
    pub extends_loc: Loc,
    /// sema
    pub base: Option<StateRef>,
    pub anchors: Vec<AnchorChangeDecl>,
    pub parents: Vec<ParentChangeDecl>,
    pub scripts: Vec<StateScriptDecl>,
}

/// One anchor edge sema resolved: the element followed and which of its lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorEdge {
    pub target: Option<ElemId>,
    pub line: u8,
}

/// A property an animation element moves (sema). ov and view start at -1, as dilc's do.
#[derive(Clone, Debug)]
pub struct AnimRef {
    pub loc: Loc,
    pub name: String,
    pub elem: Option<ElemId>,
    pub spec: Option<SpecRef>,
    pub inst: Option<PropRef>,
    pub prop: Option<PropRef>,
    /// 'r' real, 'i' int, 'c' color, 's' anything else
    pub ty: u8,
    pub behavior: Option<ElemId>,
    pub ov: i32,
    /// 'm' move, 'j' jump, 'd' let a deferred value go
    pub how: u8,
    pub view: i32,
}

impl Default for AnimRef {
    fn default() -> Self {
        AnimRef { loc: Loc::default(), name: String::new(), elem: None, spec: None, inst: None, prop: None, ty: 0, behavior: None, ov: -1, how: 0, view: -1 }
    }
}

/// A run of rich text: the shared parser's (rdil_text::rich, DECISIONS D14).
pub use rdil_text::rich::Run as RichRun;


/// An element of a component's tree: what was written, and what sema made of it. See
/// dilc's dil_ast.h `Element` for what each field means; the names are dilc's.
#[derive(Clone, Debug)]
pub struct Element {
    pub loc: Loc,
    /// Rectangle, Text, VerticalLayout, ...
    pub kind: String,
    /// `Material.accent: x` and its kin on an element with no such property
    pub material: Vec<Assignment>,
    /// the kind as written, when that was another name for it (ColumnLayout)
    pub spelled: String,
    /// an Instantiator written in a Menu, or in a component based on one: a Repeater,
    /// whose copies are the menu's rows (sema's handler_events). Set by the loader before
    /// the bases are merged: merged, a component's root is no longer the Menu it was
    /// written as
    pub in_menu: bool,

    // sema: anchors
    pub anchor: [AnchorEdge; 7],
    pub has_anchors: bool,
    pub anchor_choices: [Vec<AnchorEdge>; 7],
    pub anchor_dyn: [bool; 7],
    pub move_target: Option<ElemId>,
    pub root_parent_marker: bool,
    pub bar_flick: Option<ElemId>,
    pub bar_vertical: bool,
    pub bar_part: String,

    pub has_layout: bool,
    pub has_layer: bool,
    pub has_shader: bool,
    pub is_handler: bool,
    pub has_drag: bool,
    pub has_transform: bool,
    pub has_gradient: bool,

    /// a Text's textFormat: 'p' plain, 'r' rich, 'a' auto, 0 not written
    pub text_format: u8,
    pub rich_literal: bool,
    pub rich_plain: String,
    pub rich_runs: Vec<RichRun>,
    pub rich_links: Vec<String>,

    /// the runtime class to emit, when not the one the kind maps to
    pub runtime_override: String,
    pub req: Option<ReqEntryId>,
    pub qry: Option<QryEntryId>,

    pub has_keys: bool,
    pub has_keynav: bool,
    pub implied_nav: Vec<(String, ElemId)>,
    pub has_accessible: bool,
    pub test_read: bool,
    pub stripped_accessible: bool,
    pub has_tip: bool,
    pub has_piece: bool,

    /// `ScrollBar.vertical: ScrollBar { }`: written as an attached property's value
    pub attached_as: String,
    /// `overlay: true`
    pub overlay: bool,
    /// `background: Rectangle { }` on an instance: the slot it goes into
    pub slot_name: String,
    /// `NumberAnimation on x { }`
    pub on_prop: String,
    pub on_loc: Loc,

    pub trans_names: Vec<String>,
    pub trans_targets: Vec<ElemId>,
    pub in_transition: bool,
    pub view_role: u8,
    pub view_moves: u32,
    pub view_top: Option<ElemId>,
    pub motion_slot: i32,
    pub anim_items: Vec<ElemId>,
    pub via: Option<ElemId>,
    pub anim_props: Vec<AnimRef>,
    pub animator: u8,

    pub id: String,
    /// the id is dilc's own
    pub made_id: bool,
    pub from_base: bool,
    pub derived_root: bool,
    pub id_aliases: Vec<String>,

    pub props: Vec<Assignment>,
    pub handlers: Vec<Handler>,
    pub children: Vec<ElemId>,

    pub image_path: String,
    pub image_file: String,
    pub image_data: Vec<u8>,
    pub image_rgba: bool,
    pub image_w: i32,
    pub image_h: i32,
    /// `decode:` -- 'b'uild, 'l'oad, or 0
    pub image_force: u8,
    /// a literal `.svg` source, compiled
    pub image_svg: Option<Rc<crate::svg::SvgIcon>>,

    pub animates: Vec<AnimateDecl>,
    pub states: Vec<StateDecl>,
    pub has_states: bool,
    pub states_loc: Loc,
    pub state_enum: String,
    pub machine: i32,
    pub element_states: bool,

    pub anchor_alts: Vec<Vec<AnchorEdge>>,
    pub alt_parents: Vec<ElemId>,
    pub alt_children: Vec<ElemId>,
    pub home_index: i32,
    pub inst_state_slots: Vec<(String, i32)>,
    pub state_slots: Vec<(SpecRef, i32)>,

    pub cal_month: Option<Box<Expr>>,
    pub cal_year: Option<Box<Expr>>,

    /// a repeated block: `for i in 0..count { ... }`
    pub repeat: bool,
    pub repeat_var: String,
    pub repeat_var_made: bool,
    pub repeat_from: Option<Box<Expr>>,
    pub repeat_to: Option<Box<Expr>>,
    pub repeat_row: String,
    pub repeat_model: Option<Box<Expr>>,
    pub repeat_element: bool,
    pub repeat_model_loc: Loc,
    pub repeat_cond: Option<Box<Expr>>,
    pub branch: i32,
    pub if_chain: bool,
    pub detached: bool,
    pub repeat_active: Option<Box<Expr>>,
    pub in_view: bool,
    pub feed_inst_id: String,
    pub feed_slot_name: String,
    pub feed_inst: Option<ElemId>,
    pub feed_slot: Option<SlotRef>,
    pub view_section: bool,
    pub section_role: String,
    pub section_loc: Loc,
    pub section_first: bool,
    pub section_labels: i32,
    pub loader_choice: bool,
    /// sema: 'r' range, 'i' int, 'l' list property, 'v' other list, 'm' model, 'c' condition
    pub model_kind: u8,
    pub row_type: Type,
    pub list_prop: Option<PropRef>,
    pub row_slots: Vec<(i32, i32)>,

    pub create_target: bool,

    /// a page is pushed onto it by name (`stack.push(Page, {..})`): its component keeps a

    /// list of what it made, as one that creates into a container does

    pub push_target: bool,
    pub created_type: String,
    pub created_mixed: bool,
    pub created_slot: i32,

    pub block_props: Vec<PropDecl>,
    pub local_props: BTreeMap<String, String>,
    pub local_in: Option<ElemId>,
    pub local_func_decls: Vec<FuncDecl>,
    pub local_funcs: BTreeMap<String, String>,
    pub repeat_funcs: Vec<FuncDecl>,
    pub overlay_written_in: Option<ElemId>,

    /// where the element's own tokens start (an inline Component is parsed again)
    pub tok_begin: i32,
    pub from_component: String,
    pub creatable: String,

    pub row_struct_name: String,
    pub row_struct: Option<StructId>,

    pub sf_row: Type,
    pub sf_list: Option<PropRef>,
    pub sf_filter: Option<FuncRef>,
    pub sf_key: i32,
    pub sf_slot: [i32; 3],
    pub sf_state: i32,

    pub dm_groups: Vec<ElemId>,
    pub dm_defaults: u32,
    pub dm_tree: bool,
    pub dm_root_slot: i32,
    pub dm_filter: i32,
    pub dm_name: String,
    pub dm_bit: i32,
    pub dm_model: Option<ElemId>,

    pub path_attrs: Vec<String>,
    pub path_attr: i32,
    pub path_place_slot: i32,

    pub table_column_names: Vec<String>,
    pub table_columns_given: bool,
    pub table_display_read: bool,
    pub table_columns_loc: Loc,
    pub table_fields: Vec<i32>,
    pub sync_name: String,
    pub sync_loc: Loc,
    pub sync_target: Option<ElemId>,
    pub col_provider_name: String,
    pub row_provider_name: String,
    pub col_provider_loc: Loc,
    pub row_provider_loc: Loc,
    pub col_provider: Option<FuncRef>,
    pub row_provider: Option<FuncRef>,
    pub provider_slot: i32,
    pub cell_slot: i32,
    pub table_cells: bool,
    pub edit_delegate: bool,
    pub edit_elem: Option<ElemId>,

    pub object_model_name: String,
    pub object_model_loc: Loc,
    pub object_model: Option<ElemId>,
    pub object_items: Vec<ElemId>,
    pub object_index: i32,
    pub object_view: Option<ElemId>,

    pub tree_rows_name: String,
    pub tree_rows: Option<ElemId>,
    pub tree_children_field: i32,
    pub list_mutated: bool,
    pub list_rev_slot: i32,

    // sema
    pub index: i32,
    /// generated member name, e.g. "n_3_"
    pub var: String,
    /// None for the component's root
    pub parent: Option<ElemId>,
    pub instance_of: Option<CompId>,
    pub inst_written: Vec<PropRef>,
    /// `Connections` and `Binding`: no runtime object
    pub pseudo: bool,
    pub conn_target: Option<ElemId>,
    pub conn_global: Option<GlobalId>,
    pub bind_elem: Option<ElemId>,
    pub bind_spec: Option<SpecRef>,
    pub bind_slot: i32,
    pub bind_prop: Option<PropRef>,
    pub repeat_owner: Option<ElemId>,
    pub owning_repeat: Option<ElemId>,
    pub repeat_index: i32,
    pub repeat_count_slot: i32,
    pub repeat_index_slot: i32,
    /// emission: the top of a subtree drawn from a recording
    pub paint_cache: bool,
}

impl Default for Element {
    fn default() -> Self {
        Element {
            loc: Loc::default(),
            kind: String::new(),
            material: Vec::new(),
            spelled: String::new(),
            in_menu: false,
            anchor: [AnchorEdge::default(); 7],
            has_anchors: false,
            anchor_choices: Default::default(),
            anchor_dyn: [false; 7],
            move_target: None,
            root_parent_marker: false,
            bar_flick: None,
            bar_vertical: true,
            bar_part: String::new(),
            has_layout: false,
            has_layer: false,
            has_shader: false,
            is_handler: false,
            has_drag: false,
            has_transform: false,
            has_gradient: false,
            text_format: 0,
            rich_literal: false,
            rich_plain: String::new(),
            rich_runs: Vec::new(),
            rich_links: Vec::new(),
            runtime_override: String::new(),
            req: None,
            qry: None,
            has_keys: false,
            has_keynav: false,
            implied_nav: Vec::new(),
            has_accessible: false,
            test_read: false,
            stripped_accessible: false,
            has_tip: false,
            has_piece: false,
            attached_as: String::new(),
            overlay: false,
            slot_name: String::new(),
            on_prop: String::new(),
            on_loc: Loc::default(),
            trans_names: Vec::new(),
            trans_targets: Vec::new(),
            in_transition: false,
            view_role: 0,
            view_moves: 0,
            view_top: None,
            motion_slot: -1,
            anim_items: Vec::new(),
            via: None,
            anim_props: Vec::new(),
            animator: 0,
            id: String::new(),
            made_id: false,
            from_base: false,
            derived_root: false,
            id_aliases: Vec::new(),
            props: Vec::new(),
            handlers: Vec::new(),
            children: Vec::new(),
            image_path: String::new(),
            image_file: String::new(),
            image_data: Vec::new(),
            image_rgba: false,
            image_w: 0,
            image_h: 0,
            image_force: 0,
            image_svg: None,
            animates: Vec::new(),
            states: Vec::new(),
            has_states: false,
            states_loc: Loc::default(),
            state_enum: String::new(),
            machine: -1,
            element_states: false,
            anchor_alts: Vec::new(),
            alt_parents: Vec::new(),
            alt_children: Vec::new(),
            home_index: -1,
            inst_state_slots: Vec::new(),
            state_slots: Vec::new(),
            cal_month: None,
            cal_year: None,
            repeat: false,
            repeat_var: String::new(),
            repeat_var_made: false,
            repeat_from: None,
            repeat_to: None,
            repeat_row: String::new(),
            repeat_model: None,
            repeat_element: false,
            repeat_model_loc: Loc::default(),
            repeat_cond: None,
            branch: -1,
            if_chain: false,
            detached: false,
            repeat_active: None,
            in_view: false,
            feed_inst_id: String::new(),
            feed_slot_name: String::new(),
            feed_inst: None,
            feed_slot: None,
            view_section: false,
            section_role: String::new(),
            section_loc: Loc::default(),
            section_first: false,
            section_labels: 1,
            loader_choice: false,
            model_kind: b'r',
            row_type: Type::default(),
            list_prop: None,
            row_slots: Vec::new(),
            create_target: false,
            push_target: false,
            created_type: String::new(),
            created_mixed: false,
            created_slot: -1,
            block_props: Vec::new(),
            local_props: BTreeMap::new(),
            local_in: None,
            local_func_decls: Vec::new(),
            local_funcs: BTreeMap::new(),
            repeat_funcs: Vec::new(),
            overlay_written_in: None,
            tok_begin: -1,
            from_component: String::new(),
            creatable: String::new(),
            row_struct_name: String::new(),
            row_struct: None,
            sf_row: Type::default(),
            sf_list: None,
            sf_filter: None,
            sf_key: -1,
            sf_slot: [-1; 3],
            sf_state: 0,
            dm_groups: Vec::new(),
            dm_defaults: 0,
            dm_tree: false,
            dm_root_slot: -1,
            dm_filter: 0,
            dm_name: String::new(),
            dm_bit: -1,
            dm_model: None,
            path_attrs: Vec::new(),
            path_attr: -1,
            path_place_slot: -1,
            table_column_names: Vec::new(),
            table_columns_given: false,
            table_display_read: false,
            table_columns_loc: Loc::default(),
            table_fields: Vec::new(),
            sync_name: String::new(),
            sync_loc: Loc::default(),
            sync_target: None,
            col_provider_name: String::new(),
            row_provider_name: String::new(),
            col_provider_loc: Loc::default(),
            row_provider_loc: Loc::default(),
            col_provider: None,
            row_provider: None,
            provider_slot: -1,
            cell_slot: -1,
            table_cells: false,
            edit_delegate: false,
            edit_elem: None,
            object_model_name: String::new(),
            object_model_loc: Loc::default(),
            object_model: None,
            object_items: Vec::new(),
            object_index: -1,
            object_view: None,
            tree_rows_name: String::new(),
            tree_rows: None,
            tree_children_field: -1,
            list_mutated: false,
            list_rev_slot: -1,
            index: -1,
            var: String::new(),
            parent: None,
            instance_of: None,
            inst_written: Vec::new(),
            pseudo: false,
            conn_target: None,
            conn_global: None,
            bind_elem: None,
            bind_spec: None,
            bind_slot: -1,
            bind_prop: None,
            repeat_owner: None,
            owning_repeat: None,
            repeat_index: -1,
            repeat_count_slot: -1,
            repeat_index_slot: -1,
            paint_cache: false,
        }
    }
}

impl Element {
    pub fn has_id(&self, n: &str) -> bool {
        !n.is_empty() && (self.id == n || self.id_aliases.iter().any(|a| a == n))
    }
}

/// `slot background: bgHolder`: a part of a component an instance may replace.
#[derive(Clone, Debug, Default)]
pub struct SlotDecl {
    pub loc: Loc,
    /// as written: `background`, or `swipe.left`
    pub name: String,
    /// ...and as the generated code spells it: swipe_left
    pub cxx: String,
    /// the holder's id
    pub holder: String,
    /// sema
    pub holder_elem: Option<ElemId>,
    pub holder_kind: String,
    pub repeat_block: Option<ElemId>,
    pub count_prop: String,
    /// The property the block's range starts at (`for i in control.first..control.last`,
    /// a window of a long list); "" for a block that counts from 0.
    pub from_prop: String,
    pub click_fn: String,
    pub click_loc: Loc,
}

#[derive(Clone, Debug, Default)]
pub struct EnumItem {
    pub loc: Loc,
    pub name: String,
    /// written `= n`
    pub has_value: bool,
    /// filled in by sema when not written
    pub value: i64,
}

/// A TestCase's `SignalSpy`, taken out of the tree by sema.
#[derive(Clone, Debug, Default)]
pub struct SpyDecl {
    pub loc: Loc,
    pub id: String,
    /// id path; empty: the TestCase itself
    pub target: Vec<String>,
    pub signal: String,
    pub params: Vec<Type>,
    pub resolved: bool,
}

#[derive(Clone, Debug)]
pub struct Component {
    pub loc: Loc,
    pub name: String,
    /// the root element's kind
    pub base: String,
    /// the components merged into this one, nearest last
    pub ancestors: Vec<String>,
    pub props: Vec<PropDecl>,
    pub callbacks: Vec<CallbackDecl>,
    pub funcs: Vec<FuncDecl>,
    pub root: Option<ElemId>,
    pub rows: Vec<RowsDecl>,
    pub spies: Vec<SpyDecl>,
    /// `enum ClosePolicy { ... }` written inside the component
    pub consts: Vec<EnumItem>,

    /// declared in another file, reached through `import`
    pub imported: bool,
    /// the generated header, when imported ("card.dil.h" in dilc)
    pub header: String,
    /// the directory of the .dil it came from, for images
    pub dir: String,
    pub state_enum: String,

    // sema: what a parent needs to know to instantiate this
    pub passes: i32,
    pub geometry_props: Vec<String>,
    pub root_given: Vec<String>,
    pub has_scroll: bool,
    pub has_later: bool,
    pub has_watch: bool,
    pub has_anim: bool,
    pub has_park: bool,
    pub quiet_sync: bool,
    pub names_below: bool,
    pub default_container: Option<ElemId>,
    pub default_kind: String,
    pub slots: Vec<SlotDecl>,
    pub root_overlay: bool,
}

impl Default for Component {
    fn default() -> Self {
        Component {
            loc: Loc::default(),
            name: String::new(),
            base: String::new(),
            ancestors: Vec::new(),
            props: Vec::new(),
            callbacks: Vec::new(),
            funcs: Vec::new(),
            root: None,
            rows: Vec::new(),
            spies: Vec::new(),
            consts: Vec::new(),
            imported: false,
            header: String::new(),
            dir: String::new(),
            state_enum: String::new(),
            passes: 1,
            geometry_props: Vec::new(),
            root_given: Vec::new(),
            has_scroll: false,
            has_later: false,
            has_watch: true,
            has_anim: false,
            has_park: false,
            quiet_sync: false,
            names_below: false,
            default_container: None,
            default_kind: String::new(),
            slots: Vec::new(),
            root_overlay: false,
        }
    }
}

impl Component {
    pub fn find_slot(&self, n: &str) -> Option<&SlotDecl> {
        self.slots.iter().find(|s| s.name == n)
    }
    pub fn affects_geometry(&self, prop: &str) -> bool {
        self.geometry_props.iter().any(|n| n == prop)
    }
}

// ---- types declared in a file ------------------------------------------------------------

/// `enum Direction { Up, Down = 4 }`, at file scope.
#[derive(Clone, Debug, Default)]
pub struct EnumDecl {
    pub loc: Loc,
    pub name: String,
    pub items: Vec<EnumItem>,
    pub imported: bool,
    /// put there by dilc, because something in the file reads a value of it
    pub builtin: bool,
    /// a component's (or a StateGroup's) states
    pub states: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FieldDecl {
    pub loc: Loc,
    /// as DIL writes it
    pub name: String,
    pub ty: Type,
    /// the generated member: the DIL name, except in value types (size.width is w)
    pub cxx: String,
}

/// `struct Pair { a: int, b: string }` at file scope, or one of sema's value types.
#[derive(Clone, Debug, Default)]
pub struct StructDecl {
    pub loc: Loc,
    pub name: String,
    pub fields: Vec<FieldDecl>,
    /// the generated type
    pub cxx: String,
    pub builtin: bool,
    pub imported: bool,
    /// `native struct ParamMeta class "..." header "..." { ... }`
    pub native: bool,
    pub header: String,
}

/// `global Theme { property color accent: "#7a5af0" }`.
#[derive(Clone, Debug, Default)]
pub struct GlobalDecl {
    pub loc: Loc,
    pub name: String,
    pub props: Vec<PropDecl>,
    pub funcs: Vec<FuncDecl>,
    pub signals: Vec<CallbackDecl>,
    pub imported: bool,
    /// `global Cfg reflect { ... }`
    pub reflect: bool,
    /// `global Pins controller { ... }`
    pub controller: bool,
    /// `global Jobs native "crate::jobs" { function cancel(id: int) }`: its functions
    /// written with no body call the app's own Rust functions directly --
    /// `crate::jobs::cancel(cx, id)` -- with no trait object between. A module, or a
    /// pattern with `{snake}` or `{name}` in it (`"crate::store().{snake}"`).
    pub native_to: Option<String>,
    /// lowered from a .nav
    pub routes: bool,
    /// sema: per property, the global properties its binding reads
    pub inputs: Vec<Vec<(GlobalId, i32)>>,
    /// sema: per property, the platform facts its binding reads (rows of kPlatform)
    pub platform_inputs: Vec<Vec<i32>>,
}

/// A `native { ... }` block at file scope, and the line its `{` is on.
#[derive(Clone, Debug, Default)]
pub struct NativeBlock {
    pub line: i32,
    pub text: String,
}

/// `native type ProfileViewModel class "..." header "..."`.
#[derive(Clone, Debug, Default)]
pub struct NativeTypeDecl {
    pub loc: Loc,
    pub name: String,
    pub cls: String,
    pub header: String,
    pub imported: bool,
    /// a `native object`'s type, which sema declares beside it
    pub object: bool,
    pub base: String,
    pub base_nt: Option<NativeTypeId>,
}

/// `read g write s` of a native object's property.
#[derive(Clone, Debug, Default)]
pub struct NativeAccess {
    pub getter: String,
    pub setter: String,
}

/// `native element LogDrawer : PaintedItem class "..." header "..." { ... }`, and
/// `native object X [: Base] class "C" header "h" { ... }`.
#[derive(Clone, Debug, Default)]
pub struct NativeElementDecl {
    pub loc: Loc,
    pub name: String,
    pub base: String,
    pub cls: String,
    pub header: String,
    pub props: Vec<PropDecl>,
    pub signals: Vec<CallbackDecl>,
    pub funcs: Vec<FuncDecl>,
    pub consts: Vec<EnumItem>,
    pub imported: bool,
    pub object: bool,
    /// one per prop, in order
    pub access: Vec<NativeAccess>,
}

/// `import "card.dil"`, resolved against the importing file's directory.
#[derive(Clone, Debug, Default)]
pub struct ImportDecl {
    pub loc: Loc,
    pub path: String,
}

/// One picture this file names with a literal source, for the build to pack.
#[derive(Clone, Debug, Default)]
pub struct ImageAsset {
    pub path: String,
    pub file: String,
    pub width: i32,
    pub height: i32,
    pub pixels: usize,
    pub encoded: usize,
    pub embedded_rgba: bool,
}

/// A Component written with an id nothing in its file names (checked in a second pass).
#[derive(Clone, Debug, Default)]
pub struct UnusedComponent {
    pub id: String,
    pub begin: Loc,
    pub end: Loc,
}

/// Every regular expression written literally, compiled.
#[derive(Clone, Debug, Default)]
pub struct RegexLit {
    pub source: String,
    pub flags: String,
    /// the matcher's code
    pub code: String,
    pub groups: i32,
    pub bits: u32,
    /// per group, "" when unnamed; empty when none is named
    pub names: Vec<String>,
}

/// A parsed file, and (after the loader) everything it imports merged in.
#[derive(Clone, Debug, Default)]
pub struct File {
    pub unused_components: Vec<UnusedComponent>,
    /// raw native text pasted into the generated code
    pub native: String,
    /// the same blocks one by one, for the line map
    pub natives: Vec<NativeBlock>,
    pub imports: Vec<ImportDecl>,
    /// the generated modules of everything imported
    pub headers: Vec<String>,
    pub enums: Vec<EnumDecl>,
    pub structs: Vec<StructDecl>,
    pub globals: Vec<GlobalDecl>,
    pub native_types: Vec<NativeTypeDecl>,
    pub native_elements: Vec<NativeElementDecl>,
    pub components: Vec<Component>,
    /// the element arena: every element of every component, by `ElemId`
    pub elements: Vec<Element>,

    /// sema
    pub images: Vec<ImageAsset>,
    pub regexes: Vec<RegexLit>,
    pub regex_structs: Vec<StructDecl>,
    /// sema: what a DelegateModelGroup's get(i) gives, one per shape (from DM_ITEM_BASE);
    /// dilc keeps these in a cache of its own, cleared per analysis
    pub dm_item_structs: Vec<StructDecl>,
    /// sema: what a root's `parent` anchors to, one marker for every component (dilc's
    /// static root_parent_marker()); made on first use, in no component's tree
    pub parent_marker: Option<ElemId>,
}

impl File {
    /// The element a component root's `parent` anchors to: an Item marked
    /// root_parent_marker, made once.
    pub fn root_parent_marker(&mut self) -> ElemId {
        if let Some(m) = self.parent_marker {
            return m;
        }
        let m = self.add_element(Element { kind: "Item".into(), root_parent_marker: true, ..Element::default() });
        self.parent_marker = Some(m);
        m
    }
    /// Puts an element in the arena.
    pub fn add_element(&mut self, e: Element) -> ElemId {
        self.elements.push(e);
        ElemId(self.elements.len() as u32 - 1)
    }
    pub fn elem(&self, id: ElemId) -> &Element {
        &self.elements[id.idx()]
    }
    pub fn elem_mut(&mut self, id: ElemId) -> &mut Element {
        &mut self.elements[id.idx()]
    }
}

/// An element written as a value (`label: CheckBox { onToggled: { ... } }`) parses as a
/// struct literal, whose `onX: { ... }` and `onX: f()` fields are handlers. Takes one into
/// `el` and answers true; false for any other field.
pub fn literal_handler(name: &str, v: &mut Option<Box<Expr>>, el: &mut Element) -> bool {
    let b = name.as_bytes();
    let Some(e) = v.as_ref() else { return false };
    if b.len() < 3 || !name.starts_with("on") || !b[2].is_ascii_uppercase() {
        return false;
    }
    let mut h = Handler::new(e.loc, name);
    if e.kind == ExprKind::Stmts && e.block.is_some() && !e.inline_fn {
        let block = v.take().and_then(|e| e.block).expect("checked");
        h.body = std::mem::take(&mut *block.borrow_mut());
    } else if e.kind == ExprKind::Call {
        let mut st = Stmt::new(StmtKind::Expr, e.loc);
        st.value = v.take();
        h.body.stmts.push(st);
    } else if e.kind == ExprKind::StructLit && e.text.is_empty() && e.a.is_empty() {
        // `onTextChanged: {}`: an empty `{}` under a handler's name is an empty body
        *v = None;
    } else {
        return false;
    }
    el.handlers.push(h);
    true
}

/// The element a slot's value stands for (`contentItem: Text { ... }`, which parsed as a
/// struct literal), built from it: its `id`, its `onX:` handlers, and the rest as
/// properties. `a.value` is emptied.
pub fn element_from_literal(a: &mut Assignment, diags: &mut Diags) -> Element {
    let value = a.value.as_mut().expect("a slot's value");
    let mut el = Element { loc: value.loc, kind: value.text.clone(), slot_name: a.name.clone(), ..Element::default() };
    let fields = std::mem::take(&mut value.fields);
    let mut values: Vec<Option<Box<Expr>>> = std::mem::take(&mut value.a).into_iter().map(|e| Some(Box::new(e))).collect();
    for (f, name) in fields.iter().enumerate().take(values.len()) {
        let v = &mut values[f];
        if name == "id" {
            match v.as_deref() {
                Some(e) if e.kind == ExprKind::Ident => el.id = e.text.clone(),
                other => diags.error(other.map_or(a.loc, |e| e.loc), "an id is a name, as in id: label"),
            }
            continue;
        }
        // `label: CheckBox { onToggled: { ... } }`: a handler, as in an element's body
        if literal_handler(name, v, &mut el) {
            continue;
        }
        let loc = v.as_ref().map_or(a.loc, |e| e.loc);
        el.props.push(Assignment::new(loc, name, v.take()));
    }
    a.value = None;
    el
}
