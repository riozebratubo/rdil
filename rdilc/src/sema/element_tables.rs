//! The element property tables (dil_sema.cpp's first section): the functions between and
//! around the tables, which `tables.rs` holds (generated). Ported in dilc's order.

#![allow(non_upper_case_globals)] // dilc's table names: kContentX

use super::tables::*;
use super::*;
use crate::ast::{CallbackDecl, CallbackRef, Element, File, MemberRef, NativeElementDecl, Owner, Param, Type, TypeKind};
use std::collections::BTreeMap;


// ---- the platform facts ----

/// Where `16sp` gets its multiplier from: the row of Screen.fontScale, looked up by name.
pub fn font_scale_prop() -> i32 {
    kPlatform.iter().position(|p| p.name == "fontScale").map_or(-1, |i| i as i32)
}

/// The row Platform.hasPermission() depends on, looked up by name like font_scale_prop().
pub fn permission_prop() -> i32 {
    kPlatform.iter().position(|p| p.ns == "$permissions").map_or(-1, |i| i as i32)
}

/// The namespaces kPlatform has, for the error a misspelled property gets.
pub fn is_platform_ns(n: &str) -> bool {
    matches!(n, "Screen" | "Application" | "Clipboard" | "Notification")
}

pub fn platform_prop(ns: &str, name: &str) -> Option<&'static PlatformProp> {
    kPlatform.iter().find(|p| p.ns == ns && p.name == name)
}

/// "width, height, orientation, ...": what a namespace actually has.
pub fn platform_props_of(ns: &str) -> String {
    kPlatform.iter().filter(|p| p.ns == ns).map(|p| p.name).collect::<Vec<_>>().join(", ")
}

// ---- kinds ----

/// clipRadius and the four corners': stored in the element's LayerAttached.
pub fn is_clip_radius(name: &str) -> bool {
    matches!(name, "clipRadius" | "topLeftClipRadius" | "topRightClipRadius" | "bottomRightClipRadius" | "bottomLeftClipRadius")
}

/// Whether a component's root carries an AccessibleAttached of its own: it writes an
/// Accessible.*, or is itself an instance of one that does.
pub fn root_has_accessible(f: &File, root: &Element, depth: i32) -> bool {
    if root.has_accessible {
        return true;
    }
    if root.props.iter().any(|a| a.name.starts_with("Accessible.")) {
        return true;
    }
    // a state of the root that changes the root's Accessible.*
    for st in &root.states {
        for ch in &st.changes {
            let whole = ch.path.join(".");
            if whole.starts_with("Accessible.")
                || (!ch.path.is_empty()
                    && root.has_id(&ch.path[0])
                    && whole.len() > ch.path[0].len()
                    && whole[ch.path[0].len() + 1..].starts_with("Accessible."))
            {
                return true;
            }
        }
    }
    depth < 16
        && root
            .instance_of
            .and_then(|c| f.components[c.idx()].root)
            .is_some_and(|r| root_has_accessible(f, f.elem(r), depth + 1))
}

pub fn is_transform_step(kind: &str) -> bool {
    matches!(kind, "Rotation" | "Scale" | "Translate" | "Matrix4x4")
}

/// A path element, written inside a ShapePath: not an item.
pub fn is_path_step(kind: &str) -> bool {
    matches!(
        kind,
        "PathMove" | "PathLine" | "PathQuad" | "PathCubic" | "PathArc" | "PathSvg" | "PathAngleArc" | "PathRectangle" | "PathPolyline" | "PathMultiline" | "PathCurve" | "PathText"
    )
}

/// A ShapePath or one of its elements: the values written inside a Shape.
pub fn is_shape_part(kind: &str) -> bool {
    kind == "ShapePath" || is_path_step(kind)
}

/// The ShapePath a block inside a Shape makes, which is an item of the block's copy rather
/// than a value on the Shape.
pub fn repeated_shape_path(f: &File, e: &Element) -> bool {
    e.kind == "ShapePath"
        && e.instance_of.is_none()
        && e.repeat_owner.is_some()
        && e.parent.is_some_and(|p| {
            let p = f.elem(p);
            p.kind == "Shape" && p.instance_of.is_none()
        })
}

/// A ShaderEffect, which is a value on the item it is written in.
pub fn is_shader_effect(kind: &str) -> bool {
    kind == "ShaderEffect" || kind.starts_with("ShaderEffect#")
}

pub fn is_validator(kind: &str) -> bool {
    matches!(kind, "IntValidator" | "DoubleValidator" | "RegularExpressionValidator")
}

/// An animation element. None is an item.
pub fn is_anim_group(kind: &str) -> bool {
    matches!(kind, "SequentialAnimation" | "ParallelAnimation" | "Transition" | "ParentAnimation")
}

/// One that moves properties over time, from `from` to `to`.
pub fn is_property_anim(kind: &str) -> bool {
    matches!(kind, "NumberAnimation" | "ColorAnimation" | "RotationAnimation" | "PropertyAnimation" | "SpringAnimation" | "SmoothedAnimation")
}

pub fn is_animation(kind: &str) -> bool {
    is_property_anim(kind) || is_anim_group(kind) || matches!(kind, "PauseAnimation" | "AnchorAnimation" | "PropertyAction" | "ScriptAction")
}

/// What a State holds: none of it is an item, or anything at run time.
pub fn is_state_item(kind: &str) -> bool {
    matches!(kind, "PropertyChanges" | "AnchorChanges" | "ParentChange" | "StateChangeScript")
}

/// A handler written inside the element it watches. MouseArea is not one: it is an Item.
pub fn is_pointer_handler(kind: &str) -> bool {
    matches!(kind, "TapHandler" | "DragHandler" | "PinchHandler" | "WheelHandler" | "HoverHandler")
}

/// Whether it paints a filled, rounded box: everything whose runtime class derives from
/// the runtime's Panel, which is what a gradient replaces the fill of.
pub fn paints_a_box(kind: &str) -> bool {
    const PANELS: &[&str] = &[
        "dil::ItemContainer",
        "dil::Rectangle",
        "dil::VerticalLayout",
        "dil::HorizontalLayout",
        "dil::GridLayout",
        "dil::Row",
        "dil::Column",
        "dil::Flow",
        "dil::Grid",
        "dil::StackLayout",
        "dil::ScrollView",
        "dil::Flickable",
        "dil::MouseArea",
        // The gradient items fill their box with one
        "dil::GradientItem",
    ];
    runtime_class(kind).is_some_and(|c| PANELS.contains(&c.as_str()))
}

/// Whether a transform can go on it: anything that is in the picture.
pub fn takes_transform(kind: &str) -> bool {
    runtime_class(kind).is_some()
        && !is_pointer_handler(kind)
        && !is_validator(kind)
        && !is_transform_step(kind)
        && !is_shape_part(kind)
        && !is_shader_effect(kind)
        && !matches!(kind, "LayerMultiEffect" | "Timer" | "Shortcut" | "Request" | "Query")
        && !is_native_object(kind)
}

// ---- native elements ----

/// A `native element`, as sema registered it from the file and its imports: what the rest
/// of rdilc asks of an element of that kind. Each property is a Sink::Accessor.
#[derive(Clone, Debug)]
pub struct NativeKind {
    /// the declaration (a copy: the registry outlives the File it came from)
    pub decl: NativeElementDecl,
    /// the class written for it: <Name>Base
    pub base_cls: String,
    /// one per declared property, in order
    pub props: Vec<SpecRef>,
    /// a native object: its declaration, then those of the native objects it derives
    /// from, nearest first -- whose members it has too
    pub chain: Vec<NativeElementDecl>,
    pub sigs: Vec<&'static SignalSpec>,
}

// The native elements this run knows, by name (dilc's native_registry): filled once by
// sema before any kind is looked at. Its specs and signals are made 'static for the run,
// as dilc keeps its registry's.
thread_local! {
    // per run, on the compiler's one thread (the AST holds Rc), as dilc's registry is per run
    static NATIVE_REGISTRY: std::cell::RefCell<BTreeMap<String, &'static NativeKind>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub fn register_native_kind(name: &str, k: NativeKind) {
    let k: &'static NativeKind = Box::leak(Box::new(k));
    NATIVE_REGISTRY.with(|r| r.borrow_mut().insert(name.to_string(), k));
}

/// Forgets the native elements a run registered.
pub fn reset_native_registry() {
    NATIVE_REGISTRY.with(|r| r.borrow_mut().clear());
}

/// The native element `kind` is, or None.
pub fn native_kind(kind: &str) -> Option<&'static NativeKind> {
    NATIVE_REGISTRY.with(|r| r.borrow().get(kind).copied())
}

/// A `native object`'s kind: in the tree, not in the picture, as a Timer.
pub fn is_native_object(kind: &str) -> bool {
    native_kind(kind).is_some_and(|n| n.decl.object)
}

/// Everything an element of this kind can emit.
pub fn signals_of(kind: &str) -> Vec<&'static SignalSpec> {
    if let Some(n) = native_kind(kind) {
        return n.sigs.clone();
    }
    let give = |t: &'static [SignalSpec]| t.iter().collect();
    match kind {
        "TapHandler" => give(kTapSignals),
        "DragHandler" => give(kDragSignals),
        "PinchHandler" => give(kPinchSignals),
        "WheelHandler" => give(kWheelSignals),
        "HoverHandler" => give(kHoverSignals),
        "MouseArea" => give(kMouseAreaSignals),
        "MultiPointTouchArea" => super::builtins::multi_touch_signals(),
        "DelegateModelGroup" => super::builtins::group_changed_signals(),
        "DropArea" => give(kDropAreaSignals),
        "Loader" => give(kLoaderSignals),
        "MasonryView" => give(kMasonrySignals),
        "Host" => give(kHostSignals),
        "Canvas" => give(kCanvasSignals),
        "Shortcut" => give(kShortcutSignals),
        "TableView" => give(kTableSignals),
        "TreeView" => give(kTreeSignals),
        "Request" => give(kRequestSignals),
        "Query" => give(kQuerySignals),
        "TextInput" => give(kTextInputSignals),
        "Text" => give(kTextSignals),
        "TextEdit" => give(kTextEditSignals),
        k if is_animation(k) => give(kAnimSignals),
        _ => Vec::new(),
    }
}

/// The declaration a built-in signal is checked against, made once per shape and kept for
/// the run: a handler body reads its parameters by name, as it reads a component signal's.
pub fn builtin_signal_decl(s: &SignalSpec) -> &'static CallbackDecl {
    let r = builtin_signal_ref(s);
    builtin_signal_at(r.index)
}

thread_local! {
    static MADE: std::cell::RefCell<Vec<&'static CallbackDecl>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The registry entry builtin_signal_decl() keeps, by its index (Owner::BuiltinSignal).
pub fn builtin_signal_at(index: u32) -> &'static CallbackDecl {
    MADE.with(|made| made.borrow()[index as usize])
}

/// builtin_signal_decl(s) as a CallbackRef, for what dilc points at it from (a handler's
/// signal_of): Owner::BuiltinSignal, indexed in the registry.
pub fn builtin_signal_ref(s: &SignalSpec) -> CallbackRef {
    MADE.with(|made| {
        // matched on the whole shape: a native element's signal may share a built-in one's
        // name and arity with other parameters
        for (i, d) in made.borrow().iter().enumerate() {
            if d.name == s.name
                && d.params.len() == s.params.len()
                && d.params.iter().zip(s.params).all(|(a, b)| a.name == b.name && a.ty == b.ty.ty())
            {
                return MemberRef { owner: Owner::BuiltinSignal, list: 0, index: i as u32 };
            }
        }
        let d = CallbackDecl {
            name: s.name.into(),
            params: s.params.iter().map(|p| Param { name: p.name.into(), ty: p.ty.ty(), ..Param::default() }).collect(),
            ..CallbackDecl::default()
        };
        let d: &'static CallbackDecl = Box::leak(Box::new(d));
        made.borrow_mut().push(d);
        MemberRef { owner: Owner::BuiltinSignal, list: 0, index: made.borrow().len() as u32 - 1 }
    })
}

/// A declaration sema makes for one handler -- the signal's own under the names the handler
/// gives its parameters, a function a handler is given in place of -- kept for the run as the
/// built-in ones are, so the handler's signal_of can name it (dilc points at its own_decl).
pub fn register_signal(d: CallbackDecl) -> CallbackRef {
    MADE.with(|made| {
        let d: &'static CallbackDecl = Box::leak(Box::new(d));
        made.borrow_mut().push(d);
        MemberRef { owner: Owner::BuiltinSignal, list: 0, index: made.borrow().len() as u32 - 1 }
    })
}

thread_local! {
    static KEYS_SIGNAL: std::cell::OnceCell<CallbackRef> = const { std::cell::OnceCell::new() };
}

/// The names a Keys handler sees: the key, and `accepted`, which it may assign
/// (dilc's keys_signal_decl()).
pub fn keys_signal_ref() -> CallbackRef {
    KEYS_SIGNAL.with(|k| {
        *k.get_or_init(|| {
            let ps: [(&str, TypeKind, bool); 6] = [
                ("key", TypeKind::Int, false),
                ("modifiers", TypeKind::Int, false),
                ("text", TypeKind::String, false),
                ("isAutoRepeat", TypeKind::Bool, false),
                ("count", TypeKind::Int, false),
                ("accepted", TypeKind::Bool, true),
            ];
            register_signal(CallbackDecl {
                name: "Keys".into(),
                params: ps.iter().map(|&(n, t, w)| Param { name: n.into(), ty: Type::of(t), writable: w, ..Param::default() }).collect(),
                ..CallbackDecl::default()
            })
        })
    })
}

// ---- looking a property up ----

pub fn look(table: &'static [PropSpec], name: &str) -> Option<SpecRef> {
    table.iter().find(|p| p.name == name)
}

/// A Flickable, or a view built on one: what scrolls.
pub fn flick_kind(kind: &str) -> bool {
    matches!(kind, "Flickable" | "ListView" | "GridView" | "MasonryView" | "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView")
}

static kContentX: PropSpec = PropSpec {
    name: "contentX",
    ty: TypeKind::Real,
    length: true,
    geometry: false,
    sink: Sink::Field,
    field: "content_x_to",
    elem: TypeKind::Unknown,
    enum_type: None,
    native: None,
};
static kContentY: PropSpec = PropSpec { name: "contentY", field: "content_y_to", ..kContentX };

/// An element kind's property by name (None: it takes none such).
pub fn find_spec(kind: &str, name: &str) -> Option<SpecRef> {
    // `contentX: ...` and `contentY: ...` bound, : the binding moves the
    // content when what it reads changes, and a finger moves it in between
    if flick_kind(kind) && (name == "contentX" || name == "contentY") {
        return Some(if name == "contentX" { &kContentX } else { &kContentY });
    }
    // a native element's own, then what every Item takes (below)
    let native = native_kind(kind);
    if let Some(n) = native
        && let Some(p) = n.props.iter().copied().find(|p| p.name == name)
    {
        return Some(p);
    }
    macro_rules! first {
        ($($t:expr),+ $(,)?) => {{
            let mut r = None;
            $( if r.is_none() { r = look($t, name); } )+
            r
        }};
    }
    match kind {
        "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView" => {
            return look(kTableView, name).or_else(|| find_spec("Flickable", name));
        }
        _ => {}
    }
    if kind == "PathView"
        && let Some(p) = look(kPathView, name)
    {
        return Some(p);
    }
    match kind {
        "Path" => return look(kViewPath, name),
        "PathAttribute" | "PathPercent" => return look(kPathMark, name),
        "GridView" | "MasonryView" => {
            if let Some(p) = look(if kind == "GridView" { kGridView } else { kMasonryView }, name) {
                return Some(p);
            }
            if name == "spacing" || name == "orientation" {
                return None;
            }
            return find_spec("ListView", name);
        }
        "ListView" => return look(kListView, name).or_else(|| find_spec("Flickable", name)),
        // a scroll bar: its own, and a thickness; an indicator cannot be held
        "ScrollBar" | "ScrollIndicator" => {
            if matches!(name, "width" | "height" | "visible" | "opacity" | "x" | "y" | "z") {
                return look(kCommon, name);
            }
            // written as an element, it is placed as any child is
            if name.starts_with("anchors.") {
                return look(kAnchors, name);
            }
            if kind == "ScrollIndicator" && matches!(name, "interactive" | "pressedColor" | "pressed") {
                return None;
            }
            return look(kScrollBar, name);
        }
        // a Shortcut is not an item either: its own, and nothing else
        "Shortcut" => return look(kShortcut, name),
        // nor is an animation, or a Behavior
        "Behavior" => return look(kBehavior, name),
        _ => {}
    }
    if is_animation(kind) {
        if kind == "Transition" {
            return look(kTransition, name);
        }
        if kind == "ScriptAction"
            && let Some(p) = look(kScriptAction, name)
        {
            return Some(p);
        }
        if kind == "PropertyAction" {
            return look(kPropertyAction, name);
        }
        let own = match kind {
            "AnchorAnimation" => look(kAnchorAnim, name),
            "ParentAnimation" => look(kParentAnim, name),
            "SpringAnimation" => look(kSpringAnim, name),
            "SmoothedAnimation" => look(kSmoothedAnim, name),
            _ => None,
        };
        if own.is_some() {
            return own;
        }
        if let Some(p) = look(kAnimation, name) {
            return Some(p);
        }
        if kind == "PauseAnimation" {
            return look(kPauseAnim, name);
        }
        if !is_property_anim(kind) {
            return None;
        }
        if let Some(p) = look(kPropertyAnim, name) {
            return Some(p);
        }
        if kind == "ColorAnimation" {
            return look(kColorAnim, name);
        }
        if kind == "RotationAnimation"
            && let Some(p) = look(kRotationAnim, name)
        {
            return Some(p);
        }
        return look(kNumberAnim, name);
    }
    // nor is a validator, nor these
    match kind {
        "FontLoader" => return look(kFontLoader, name),
        "FontMetrics" => return look(kFontMetrics, name),
        "TextMetrics" => return look(kTextMetrics, name),
        "Gradient" => return look(kGradient, name),
        "GradientStop" => return look(kGradientStop, name),
        "ShaderEffect" => return look(kShaderEffect, name),
        _ => {}
    }
    if kind.starts_with("ShaderEffect#") {
        if let Some(p) = look(kShaderEffect, name) {
            return Some(p);
        }
        return super::effects::effect_kind_spec(kind, name);
    }
    match kind {
        "GridMesh" => return look(kGridMesh, name),
        "LayerMultiEffect" => return look(kMultiEffect, name),
        _ => {}
    }
    // an item too: its own, then the geometry every item takes (below)
    if kind == "ShaderEffectSource"
        && let Some(p) = look(kShaderEffectSource, name)
    {
        return Some(p);
    }
    match kind {
        "ShapePath" => return look(kShapePath, name),
        "PathMove" | "PathLine" => return look(kPathPoint, name),
        "PathQuad" => return look(kPathQuad, name),
        "PathCubic" => return look(kPathCubic, name),
        "PathArc" => return look(kPathArc, name),
        "PathSvg" => return look(kPathSvg, name),
        "PathAngleArc" => return look(kPathAngleArc, name),
        "PathRectangle" => return look(kPathRectangle, name),
        "PathPolyline" => return look(kPathPolyline, name),
        "PathMultiline" => return look(kPathMultiline, name),
        "PathCurve" => return look(kPathPoint, name),
        "PathText" => return look(kPathText, name),
        "ShapeLinearGradient" => return look(kShapeLinearGradient, name),
        "ShapeRadialGradient" => return look(kShapeRadialGradient, name),
        "ShapeConicalGradient" => return look(kShapeConicalGradient, name),
        "Rotation" => return look(kRotationStep, name),
        "Scale" => return look(kScaleStep, name),
        "Translate" => return look(kTranslateStep, name),
        "Matrix4x4" => return look(kMatrixStep, name),
        "IntValidator" => return look(kIntValidator, name),
        "DoubleValidator" => return look(kDoubleValidator, name),
        "RegularExpressionValidator" => return look(kRegexValidator, name),
        _ => {}
    }
    // a handler takes its own and nothing else: it is not an item
    if is_pointer_handler(kind) {
        if let Some(p) = look(kHandlerCommon, name) {
            return Some(p);
        }
        return look(
            match kind {
                "TapHandler" => kTapHandler,
                "DragHandler" => kDragHandler,
                "PinchHandler" => kPinchHandler,
                "WheelHandler" => kWheelHandler,
                _ => kHoverHandler,
            },
            name,
        );
    }
    if let Some(p) = first!(kAttached, kDrag, kKeys, kKeyNavigation, kAnchors, kMirroring, kAccessible, kToolTip, kToolPiece, kCommon) {
        return Some(p);
    }
    if native.is_some() {
        return None;
    }
    // Item and Rectangle hold children placed where each says
    match kind {
        "Item" => look(kFree, name),
        "Shape" => look(kShape, name),
        "Rectangle" => first!(kFree, kPanel),
        "Text" => look(kText, name),
        "TextInput" => look(kTextInput, name),
        "TextEdit" => look(kTextEdit, name),
        "MouseArea" => first!(kMouseArea, kFree),
        "MultiPointTouchArea" => first!(kMultiPointTouchArea, kFree),
        "DropArea" => first!(kDropArea, kFree),
        "Loader" => first!(kLoader, kFree),
        "Host" => first!(kHost, kFree),
        // children placed as an Item places them, and a background as a container has
        "PathView" => first!(kFree, kPanel),
        "Flickable" => first!(kFlickable, kFlickState, kFree, kPanel),
        "Timer" => look(kTimer, name),
        "Request" => look(kRequest, name),
        "Query" => look(kQuery, name),
        "Image" => look(kImage, name),
        "BorderImage" => look(kBorderImage, name),
        "AnimatedImage" => look(kAnimatedImage, name),
        "Video" => look(kVideo, name),
        "RectangularGlow" => look(kGlow, name),
        "RectangularShadow" => look(kRectShadow, name),
        "Canvas" => first!(kCanvas, kFree),
        "MultiEffect" => first!(kMultiEffectItem, kMultiEffect),
        "LinearGradient" => look(kLinearGradientItem, name),
        "RadialGradient" => look(kRadialGradientItem, name),
        "ConicalGradient" => look(kConicalGradientItem, name),
        "DocumentPage" => look(kDocumentPage, name),
        // a container takes its own properties and, behind them, a Rectangle's
        "GridLayout" => first!(kGridLayout, kPanel),
        "ScrollView" => {
            if let Some(p) = first!(kScrollView, kFlickState) {
                return Some(p);
            }
            // and takes a Flickable's edge rule; its direction is its axis, and
            // Flickable.AutoFlickIfNeeded alone is read
            if matches!(name, "interactive" | "boundsBehavior" | "flickableDirection" | "pullToRefresh" | "refreshing") {
                return look(kFlickable, name);
            }
            look(kPanel, name)
        }
        "StackLayout" => first!(kStackLayout, kPanel),
        "Row" | "Column" | "Flow" | "Grid" => {
            if let Some(p) = look(kPositioner, name) {
                return Some(p);
            }
            if kind != "Column"
                && let Some(p) = look(kDirection, name)
            {
                return Some(p);
            }
            if kind == "Flow"
                && let Some(p) = look(kFlowOnly, name)
            {
                return Some(p);
            }
            if kind == "Grid"
                && let Some(p) = look(kGridOnly, name)
            {
                return Some(p);
            }
            look(kPanel, name)
        }
        "VerticalLayout" | "HorizontalLayout" => first!(kBoxLayout, kPanel),
        _ => None,
    }
}

/// Every table all_prop_names() and dump_schema() draw from, in dilc's order.
static EVERY_TABLE: &[&[PropSpec]] = &[
        kAttached, kMirroring, kAccessible, kToolTip, kToolPiece, kAnchors, kCommon, kPanel, kFontLoader, kFontMetrics, kTextMetrics,
        kGradient, kGradientStop, kFree, kText, kBoxLayout, kGridLayout, kPositioner, kDirection, kFlowOnly, kGridOnly, kStackLayout,
        kShaderEffect, kTimer, kRequest, kQuery, kAnimation, kPropertyAnim, kNumberAnim, kColorAnim, kRotationAnim, kSpringAnim,
        kSmoothedAnim, kBehavior, kTransition, kScriptAction, kPauseAnim, kAnchorAnim, kParentAnim, kPropertyAction, kImage, kBorderImage,
        kAnimatedImage, kVideo, kGlow, kShapePath, kPathPoint, kPathQuad, kPathCubic, kPathArc, kPathSvg, kShape, kPathAngleArc,
        kPathRectangle, kPathPolyline, kPathMultiline, kPathText, kShapeLinearGradient, kShapeRadialGradient, kShapeConicalGradient,
        kLinearGradientItem, kRadialGradientItem, kConicalGradientItem, kMultiEffect, kMultiEffectItem, kCanvas, kScrollView,
        kHandlerCommon, kTapHandler, kDragHandler, kPinchHandler, kWheelHandler, kHoverHandler, kMouseArea, kDrag, kKeys,
        kKeyNavigation, kTextInput, kTextEdit, kRotationStep, kScaleStep, kTranslateStep, kIntValidator, kDoubleValidator,
        kRegexValidator, kShortcut, kLoader, kHost, kDropArea, kScrollBar, kFlickable, kFlickState, kListView, kGridView,
        kMasonryView, kPathView, kTableView, kViewPath, kPathMark,
    ];

/// Every property name DIL knows, from every table above, sorted: the vocabulary a "did
/// you mean" is drawn from.
pub fn all_prop_names() -> &'static [String] {
    thread_local! {
        static NAMES: &'static [String] = {
            let mut v: Vec<String> = EVERY_TABLE.iter().flat_map(|t| t.iter().map(|p| p.name.to_string())).collect();
            v.sort();
            v.dedup();
            Box::leak(v.into_boxed_slice())
        };
    }
    NAMES.with(|n| *n)
}

/// The properties an element of this kind takes.
pub fn prop_names_of(kind: &str) -> Vec<String> {
    all_prop_names().iter().filter(|n| find_spec(kind, n).is_some()).cloned().collect()
}

/// The names for DIL's layouts: the same class and the same rules. Sema rewrites the
/// kind before anything reads it, and keeps what was written.
pub fn synonym_of(kind: &str) -> Option<&'static str> {
    match kind {
        "ColumnLayout" => Some("VerticalLayout"),
        "RowLayout" => Some("HorizontalLayout"),
        "FocusScope" => Some("Item"), // an Item that is its own focus scope
        _ => None,
    }
}

/// `rdilc --dump-schema`: "Kind property" per line for every element kind (dilc's).
pub fn dump_schema(out: &mut String) {
    let names = all_prop_names();
    for k in kElementKinds {
        // a synonym (ColumnLayout) is asked as what sema rewrites it to
        let asked = synonym_of(k.name).unwrap_or(k.name);
        for n in names {
            if find_spec(asked, n).is_some() {
                out.push_str(&format!("{} {n}\n", k.name));
            }
        }
    }
    // MonthGrid and DayOfWeekRow are lowered to a GridLayout over a Repeater before the
    // kinds are looked at (calendars())
    for kind in ["MonthGrid", "DayOfWeekRow"] {
        for n in names {
            if find_spec("GridLayout", n).is_some() {
                out.push_str(&format!("{kind} {n}\n"));
            }
        }
        out.push_str(&format!("{kind} delegate\n{kind} locale\n"));
        if kind == "MonthGrid" {
            out.push_str(&format!("{kind} month\n{kind} year\n"));
        }
    }
}

/// An element kind's property by name (dilc's element_spec): find_spec.
pub fn element_spec(kind: &str, name: &str) -> Option<SpecRef> {
    find_spec(kind, name)
}

/// "Rectangle" -> "dil::Rectangle", and so on (the runtime class's name as dilc spells it;
/// rdilc's emitter maps it). None for an unknown element. A `native element` answers with
/// the app's own class.
pub fn runtime_class(kind: &str) -> Option<String> {
    if let Some(n) = native_kind(kind) {
        return Some(if n.decl.object { n.base_cls.clone() } else { n.decl.cls.clone() });
    }
    if let Some(e) = kElementKinds.iter().find(|e| e.name == kind) {
        return Some(e.cls.to_string());
    }
    // a ShaderEffect's kind of its own is the one class
    if kind.starts_with("ShaderEffect#") {
        return Some("dil::ShaderEffectDef".into());
    }
    // Rotation, Scale and Translate are one class under three names
    if is_transform_step(kind) {
        return Some("dil::TransformStep".into());
    }
    None
}

/// The table runtime_class() reads.
pub fn element_kinds() -> &'static [ElementKind] {
    kElementKinds
}

/// An element type the plain `Type` of a SigParam has, for tests.
pub fn sig_type(p: &SigParam) -> Type {
    p.ty.ty()
}
