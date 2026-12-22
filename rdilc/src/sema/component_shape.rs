//! component()'s walk over the elements' kinds and nesting (dil_sema.cpp 10140..10766):
//! what each element is, what it may hold, and what it is attached as -- checked before
//! properties, since an unknown element would otherwise also report every property it sets.

use super::did_you_mean::{did_you_mean, opt_in_element, opt_in_features, opt_in_module};
use super::effects::effect_kind_info;
use super::element_tables::*;
use super::elements::*;
use super::elements::flick_kind;
use super::run::Sema;
use crate::ast::*;

/// The first child's loc, for "holds no elements".
fn first_child_loc(f: &File, e: ElemId) -> Option<crate::diag::Loc> {
    f.elem(e).children.first().map(|&ch| f.elem(ch).loc)
}

pub fn element_shape(s: &mut Sema, f: &mut File, c: CompId, e: ElemId) {
    let _ = c;
    let (kind, eloc) = (f.elem(e).kind.clone(), f.elem(e).loc);
    // States, what they hold and StateGroups: only what dilc compiles.
    if f.elem(e).pseudo {
        if kind == "StateGroup" {
            for &ch in &f.elem(e).children {
                let cx = f.elem(ch);
                if cx.attached_as.is_empty() && !cx.repeat {
                    s.d.error(cx.loc, format!("a StateGroup holds states and transitions, not a {}", cx.kind));
                }
            }
        }
        if kind == "ListModel" {
            s.list_model_shape(f, c, e);
        }
        if kind == "ListElement" {
            let el = f.elem(e);
            if el.parent.is_none_or(|p| f.elem(p).kind != "ListModel") {
                s.d.error(eloc, "a ListElement is one row of a ListModel");
            }
            if let Some(l) = first_child_loc(f, e) {
                s.d.error(l, "a ListElement holds values, not elements");
            }
            if !el.id.is_empty() {
                let m = el.parent.map_or_else(|| "m".to_string(), |p| f.elem(p).id.clone());
                s.d.error(eloc, format!("a ListElement has no id; read its row through the ListModel, as in {m}.get(0)"));
            }
        }
        return;
    }

    // A ShaderEffectSource is read where a ShaderEffect names it, and is an
    // item of its own too, which shows its source wherever it is given a size.
    if kind == "ShaderEffectSource"
        && let Some(l) = first_child_loc(f, e)
    {
        s.d.error(l, "a ShaderEffectSource holds no elements");
    }
    if kind == "Connections" || kind == "Binding" {
        f.elem_mut(e).pseudo = true;
        if let Some(l) = first_child_loc(f, e) {
            s.d.error(l, format!("'{kind}' holds no elements"));
        }
        return;
    }

    // A native element declared in this very file: its class includes this file's generated
    // header for the base it derives from, so this header cannot include the class in turn.
    if let Some(nk) = native_kind(&kind)
        && !nk.decl.imported
        && !nk.decl.object
    {
        s.d.error(
            eloc,
            format!("native element '{kind}' is declared in this file; declare it in a file of its own and import that, since its class derives from what that file generates"),
        );
        return;
    }

    // A name that is not a built-in element may be a component declared earlier, or
    // imported: instantiating it puts one inside this one.
    if runtime_class(&kind).is_none() {
        if let Some(&ic) = s.decl.components.get(&kind) {
            f.elem_mut(e).instance_of = Some(ic);
            // An instance of a component whose root is in the overlay is one too: its holder
            // neither places nor paints it, and whatever opens it says where it goes.
            if f.components[ic.idx()].root_overlay {
                f.elem_mut(e).overlay = true;
                s.overlay_xy(f, e, ic);
            }
            // `ButtonGroup.group: sizes` is the instance's own property, written with the type
            // of what it holds.
            s.known_attached_props(f, e);
            s.roles_pre_pass(f, e);
        } else if s.decl.all_components.contains(&kind) {
            s.d.error(eloc, format!("'{kind}' is declared after this one; a component can only hold components declared before it, or imported"));
            return;
        } else if let Some(kw) = opt_in_element(&kind) {
            s.d.error(eloc, format!("'{kind}' is an opt-in element: add \"{}\" to `modules` in build.rs, with {} in Cargo.toml (DIL's {kw})", opt_in_module(kw), opt_in_features(kw)));
            return;
        } else {
            let m = format!("unknown element '{kind}'{}", did_you_mean(&kind, &s.element_candidates()));
            s.d.error(eloc, m);
            return;
        }
    }
    let inst = f.elem(e).instance_of;

    // A Host shows a data-built tree: opt-in, filled from C++, so nothing is
    // written inside it, and one per place.
    if kind == "Host" && inst.is_none() {
        if !crate::loader::settings().modules.iter().any(|m| m == "dynamic") {
            s.d.error(eloc, "'Host' is an opt-in element: add \"dynamic\" to `modules` in build.rs, with the `dynamic` feature in Cargo.toml (DIL's DYNAMIC)");
        }
        if !f.elem(e).children.is_empty() {
            s.d.error(eloc, "a Host shows what C++ or a document puts in it (set_content()); nothing is written inside it");
        }
        if f.elem(e).repeat {
            s.d.error(eloc, "a Host is not repeated: its content is one tree");
        }
    }

    // A MultiEffect item draws through a layer of its own.
    if kind == "MultiEffect" && inst.is_none() {
        f.elem_mut(e).has_layer = true;
    }

    // A Request names a block in the .req this compile was given. Read before any other
    // property on it, because the rest of them are that request's fields.
    if kind == "Request" {
        s.request_shape(f, e);
    }
    if kind == "Query" {
        s.query_shape(f, e);
    }

    attached_shape(s, f, e);

    // A border with a width of its own per side is four bars, which cannot follow a curve:
    // say so rather than letting it look wrong.
    if inst.is_none() {
        let mut side = None;
        let mut round = false;
        for a in &f.elem(e).props {
            if matches!(a.name.as_str(), "border.left" | "border.top" | "border.right" | "border.bottom") {
                side = Some((a.loc, a.name.clone()));
            }
            let corner = matches!(a.name.as_str(), "topLeftRadius" | "topRightRadius" | "bottomRightRadius" | "bottomLeftRadius") || a.name.starts_with("radius.");
            // `radius: 0` and a corner set to 0 are square, so they are not the ones in
            // question.
            if (a.name == "radius" || corner) && !a.value.as_deref().is_some_and(|v| v.kind == ExprKind::Number && v.num == 0.0) {
                round = true;
            }
        }
        if let Some((loc, name)) = side
            && round
        {
            s.d.error(loc, format!("'{name}' is one of four bars, which cannot follow a rounded corner; a border with a width per side needs square corners"));
        }
    }

    shader_children(s, f, e);

    // Written where there is nothing to run it over.
    if inst.is_none() && is_shader_effect(&kind) && f.elem(e).attached_as.is_empty() {
        s.d.error(eloc, "a ShaderEffect runs over the element it is written in, as in Rectangle { ShaderEffect { fragmentShader: \"...\" } }");
    }

    // A PathView places its rows along its path, which it has to have; a Path and its marks
    // go nowhere else.
    if inst.is_none() && kind == "PathView" {
        let mut paths = 0;
        for &ch in &f.elem(e).children {
            if f.elem(ch).attached_as == "path" {
                paths += 1;
                if paths == 2 {
                    s.d.error(f.elem(ch).loc, "a PathView has one path");
                }
            }
        }
        if paths == 0 {
            s.d.error(eloc, "a PathView places its rows along a path: give it one, as in path: Path { startX: 0; startY: 100; PathLine { x: 300; y: 100 } }");
        }
    }
    if inst.is_none() && matches!(kind.as_str(), "Path" | "PathAttribute" | "PathPercent") && f.elem(e).attached_as.is_empty() {
        let m = if kind == "Path" { "a Path is a PathView's, as in path: Path { }".to_string() } else { format!("a {kind} is written inside a PathView's Path") };
        s.d.error(eloc, m);
    }

    // A Shape holds ShapePaths and nothing else. Marked here so that the child walk below
    // does not take them for items -- they have no geometry and nothing lays them out.
    if inst.is_none() && kind == "Shape" {
        let mut paths = 0;
        for ch in f.elem(e).children.clone() {
            let cx = f.elem(ch);
            // `for op in ops { ShapePath { ... } }`: a repeated path, whose copies the block
            // puts among the Shape's children.
            if cx.repeat {
                let made = cx.children.first().map(|&m| f.elem(m));
                if made.is_none_or(|m| m.kind != "ShapePath" || m.instance_of.is_some()) {
                    s.d.error(cx.loc, "a block inside a Shape makes ShapePaths, as in for p in paths { ShapePath { } }");
                } else {
                    paths += 1;
                }
                continue;
            }
            if cx.pseudo || is_pointer_handler(&cx.kind) || !cx.attached_as.is_empty() {
                continue;
            }
            if cx.kind != "ShapePath" {
                s.d.error(cx.loc, format!("a Shape holds ShapePath blocks, not a {}", cx.kind));
                continue;
            }
            paths += 1;
            f.elem_mut(ch).attached_as = "shapePath".into();
        }
        if paths == 0 {
            s.d.error(eloc, "a Shape with no ShapePath in it draws nothing");
        }
    }

    // Written outside one, where there is nothing to draw them on.
    if inst.is_none() && is_shape_part(&kind) && f.elem(e).attached_as.is_empty() && !repeated_shape_path(f, f.elem(e)) {
        let m = if kind == "ShapePath" {
            "a ShapePath is what a Shape paints, as in Shape { ShapePath { } }".to_string()
        } else {
            format!("a {kind} is one element of a path, as in ShapePath {{ {kind} {{ }} }}")
        };
        s.d.error(eloc, m);
    }

    f.elem_mut(e).is_handler = inst.is_none() && is_pointer_handler(&kind);
    // A handler takes no room and is attached rather than added, so it may sit inside
    // anything at all -- a Text, an Image, an instance. So may something in the overlay: a
    // Menu written in a button is drawn over the screen, not put inside the button. A
    // Connections or a Binding contributes no item at all (they are marked pseudo once the
    // walk reaches them, which is after this).
    let mut only_handlers = true;
    for &ch in &f.elem(e).children {
        let cx = f.elem(ch);
        if !cx.pseudo
            && !cx.repeat
            && !is_pointer_handler(&cx.kind)
            && !(cx.instance_of.is_none() && (cx.kind == "Connections" || cx.kind == "Binding"))
            && cx.attached_as.is_empty()
            && cx.slot_name.is_empty()
            && !s.in_overlay(f, ch)
        {
            only_handlers = false;
        }
    }

    let el = f.elem(e);
    if el.is_handler && let Some(l) = first_child_loc(f, e) {
        s.d.error(l, format!("a {} watches the element it is written in; it holds nothing itself", written_kind(el)));
    } else if let Some(ic) = inst
        && !el.children.is_empty()
        && !only_handlers
        && f.components[ic.idx()].default_container.is_none()
    {
        let l = first_child_loc(f, e).expect("checked");
        s.d.error(l, format!("'{}' says nothing about where children written inside it should go; give it a `default property alias`", f.components[ic.idx()].name));
    } else if !el.children.is_empty() && !only_handlers && !is_container(kind_of(f, el)) {
        s.d.error(
            eloc,
            format!("'{}' cannot contain child elements; only Item, Rectangle, Image, MouseArea, the layouts, the positioners and ScrollView can", written_kind(el)),
        );
    }
    if inst.is_none()
        && kind == "ScrollView"
        && let Some(extra) = s.second_scroll_child(f, e)
    {
        s.d.error(f.elem(extra).loc, "a ScrollView holds exactly one child; wrap several in a VerticalLayout");
    }
}

/// What an element is attached as -- an animation, a validator, a layer effect, a mesh, a
/// gradient, a path, a transform, a view's header, a scroll bar -- checked against what it
/// is and what holds it.
fn attached_shape(s: &mut Sema, f: &mut File, e: ElemId) {
    let el = f.elem(e);
    let (kind, eloc, at, inst, parent) = (el.kind.clone(), el.loc, el.attached_as.clone(), el.instance_of, el.parent);
    let holds_none = |s: &mut Sema, f: &File, what: String| {
        if let Some(l) = first_child_loc(f, e) {
            s.d.error(l, what);
        }
    };
    // `ScrollBar.vertical: ScrollBar { }`, on a Flickable or a ScrollView. `validator:
    // IntValidator { }`, on a TextInput.
    match at.as_str() {
        "animation" => s.animation_shape(f, e),
        "behavior" => s.behavior_shape(f, e),
        "validator" => {
            if !is_validator(&kind) {
                s.d.error(eloc, format!("'validator' takes an IntValidator, a DoubleValidator or a RegularExpressionValidator, not a {kind}"));
            } else if parent.is_none_or(|p| {
                let on = f.elem(p);
                if on.instance_of.is_some() { !s.text_field_like(f, &on.kind) } else { kind_of(f, on) != "TextInput" }
            }) {
                s.d.error(eloc, "a validator belongs to a TextInput or a TextField");
            }
            holds_none(s, f, format!("a {kind} holds no elements"));
        }
        // `layer.effect: MultiEffect { }`: on an item, whose layer it draws.
        "layer.effect" => {
            if kind != "LayerMultiEffect" {
                s.d.error(eloc, format!("'layer.effect' takes a MultiEffect {{ }} or a ShaderEffect {{ }}, or Layer.Blur and the other kinds written literally, not a {kind}"));
            } else if parent.is_none_or(|p| !takes_transform(kind_of(f, f.elem(p)))) {
                s.d.error(eloc, "a layer.effect belongs to an element that is drawn");
            } else {
                f.elem_mut(parent.expect("checked")).has_layer = true;
            }
            holds_none(s, f, "a MultiEffect holds no elements".into());
        }
        // `mesh: GridMesh { resolution }` on a ShaderEffect.
        "mesh" => {
            if kind != "GridMesh" {
                s.d.error(eloc, format!("'mesh' takes a GridMesh {{ resolution: Dil.size(w, h) }}, not a {kind}"));
            } else if parent.is_none_or(|p| !is_shader_effect(&f.elem(p).kind)) {
                s.d.error(eloc, "a mesh belongs to a ShaderEffect");
            }
            holds_none(s, f, "a GridMesh holds no elements".into());
        }
        // `fillGradient: LinearGradient { GradientStop { } ... }` on a ShapePath.
        "fillGradient" => {
            if !matches!(kind.as_str(), "ShapeLinearGradient" | "ShapeRadialGradient" | "ShapeConicalGradient") {
                s.d.error(eloc, format!("'fillGradient' takes a LinearGradient, a RadialGradient or a ConicalGradient, not a {kind}"));
            } else if parent.is_none_or(|p| f.elem(p).instance_of.is_some() || f.elem(p).kind != "ShapePath") {
                s.d.error(eloc, "a fillGradient belongs to a ShapePath");
            } else {
                let spelled = f.elem(e).spelled.clone();
                gradient_stops(s, f, e, &spelled, |s, loc| s.d.error(loc, format!("a {spelled} with no GradientStop in it draws nothing")), "a gradient takes at most 16 stops");
            }
        }
        // `gradient: Gradient { GradientStop { } ... }`, on anything that paints a box.
        "gradient" => {
            if kind != "Gradient" {
                s.d.error(eloc, format!("'gradient' takes a Gradient {{ }}, not a {kind}"));
            } else if parent.is_none_or(|p| f.elem(p).instance_of.is_some() || !paints_a_box(kind_of(f, f.elem(p)))) {
                s.d.error(eloc, "a gradient belongs to an element that paints a box: a Rectangle, an Item, a layout or a positioner");
            } else {
                f.elem_mut(parent.expect("checked")).has_gradient = true;
                // Marked so that nothing downstream treats a stop as an element in the
                // picture: it is a value on the gradient.
                gradient_stops(s, f, e, "Gradient", |s, loc| s.d.error(loc, "a Gradient with no GradientStop in it paints nothing"), "a Gradient takes at most 16 stops");
            }
        }
        // A stop, which its Gradient checked and marked when it was reached: nothing more to
        // say about it here.
        "gradientStop" => holds_none(s, f, "a GradientStop holds no elements".into()),
        // `ShaderEffect { }` inside whatever it is applied to. Not laid out: it is a property
        // of the item, the way a transform is. Its `mesh: GridMesh { }` is a
        // value, not one.
        "shaderEffect" => {
            if let Some(&ch) = f.elem(e).children.iter().find(|&&ch| f.elem(ch).attached_as != "mesh") {
                s.d.error(f.elem(ch).loc, "a ShaderEffect holds no elements");
            }
        }
        // `path: Path { PathLine { } PathAttribute { } ... }` on a PathView. Its elements are
        // the ones a ShapePath takes, and between them the attributes and percents the rows
        // read.
        "path" => match parent {
            Some(pv) if f.elem(pv).instance_of.is_none() && f.elem(pv).kind == "PathView" => {
                if kind != "Path" {
                    s.d.error(eloc, format!("'path' takes a Path {{ }}, not a {kind}"));
                } else {
                    s.view_path(f, pv, e);
                }
            }
            _ => s.d.error(eloc, "'path' is a PathView's"),
        },
        "pathMark" | "pathIgnored" => holds_none(s, f, format!("a {kind} holds no elements")),
        // An ObjectModel's item: an element like any other, which the view over the model
        // places.
        "objectItem" => {}
        // `ShapePath { PathLine { } ... }` inside a Shape. Marked rather than laid out: a path
        // is what the Shape paints, not something placed in it.
        _ if at == "shapePath" || repeated_shape_path(f, f.elem(e)) => {
            let mut steps = 0;
            for ch in f.elem(e).children.clone() {
                let cx = f.elem(ch);
                if cx.pseudo || cx.repeat || is_pointer_handler(&cx.kind) || cx.attached_as == "fillGradient" {
                    continue;
                }
                // Only a PathView reads a PathPercent; a Shape ignores one: its
                // PathMark is made and never read.
                if cx.kind == "PathPercent" {
                    f.elem_mut(ch).attached_as = "pathIgnored".into();
                    continue;
                }
                if !is_path_step(&cx.kind) {
                    s.d.error(
                        cx.loc,
                        format!(
                            "a ShapePath holds path elements -- PathMove, PathLine, PathQuad, PathCubic, PathArc, PathSvg, PathAngleArc, PathRectangle, PathPolyline, PathMultiline, PathCurve and PathText -- not a {}",
                            cx.kind
                        ),
                    );
                    continue;
                }
                steps += 1;
                if steps > 4096 {
                    s.d.error(cx.loc, "a ShapePath takes at most 4096 elements");
                }
                f.elem_mut(ch).attached_as = "pathStep".into();
            }
        }
        // One of those elements, marked by the ShapePath above.
        "pathStep" => holds_none(s, f, format!("a {kind} holds no elements")),
        // `transform: Rotation { }` or `transform: [ ... ]`, on anything that is drawn.
        "transform" => {
            if !is_transform_step(&kind) {
                s.d.error(eloc, format!("'transform' takes a Rotation, a Scale, a Translate or a Matrix4x4, not a {kind}"));
            } else if parent.is_none_or(|p| f.elem(p).instance_of.is_some() || !takes_transform(kind_of(f, f.elem(p)))) {
                s.d.error(eloc, "a transform belongs to an element that is drawn");
            } else {
                let on = parent.expect("checked");
                f.elem_mut(on).has_transform = true;
                // Out of the plane it is drawn through a layer.
                let turns = kind == "Matrix4x4" || f.elem(e).props.iter().any(|a| matches!(a.name.as_str(), "axis" | "axis.x" | "axis.y"));
                if turns {
                    f.elem_mut(on).has_layer = true;
                }
            }
            holds_none(s, f, format!("a {kind} holds no elements"));
        }
        "header" | "footer" | "highlight" => {
            let ok = parent.is_some_and(|p| {
                let pe = f.elem(p);
                pe.instance_of.is_none() && (view_kind(&pe.kind) || (pe.kind == "PathView" && at == "highlight"))
            });
            if !ok {
                let or = if at == "highlight" { " or a PathView's" } else { "" };
                s.d.error(eloc, format!("'{at}' is a ListView's{or}"));
            } else {
                for &sib in &f.elem(parent.expect("checked")).children {
                    if sib == e {
                        break;
                    }
                    if f.elem(sib).attached_as == at {
                        s.d.error(eloc, format!("'{at}' is given twice"));
                    }
                }
            }
        }
        "barpart" => {
            if parent.is_none_or(|p| f.elem(p).kind != "ScrollBar" && f.elem(p).kind != "ScrollIndicator") {
                s.d.error(eloc, format!("'{}' is a ScrollBar's here", f.elem(e).bar_part));
            }
        }
        _ if !at.is_empty() => {
            let dot = at.find('.');
            let ty = &at[..dot.unwrap_or(at.len())];
            let side = match dot {
                Some(d) => &at[d + 1..],
                None => at.as_str(),
            };
            if ty != "ScrollBar" && ty != "ScrollIndicator" {
                s.d.error(eloc, format!("'{at}' attaches nothing that is an element; DIL has ScrollBar.vertical, ScrollBar.horizontal, ScrollIndicator.vertical and ScrollIndicator.horizontal"));
            } else if side != "vertical" && side != "horizontal" {
                s.d.error(eloc, format!("a {ty} is attached as {ty}.vertical or {ty}.horizontal, not {at}"));
            } else if kind != ty {
                s.d.error(eloc, format!("'{at}' takes a {ty} {{ }}, not a {kind}"));
            } else if parent.is_none_or(|p| {
                let on = f.elem(p);
                on.instance_of.is_some() || (!flick_kind(kind_of(f, on)) && kind_of(f, on) != "ScrollView")
            }) {
                s.d.error(eloc, format!("a {ty} is attached to a Flickable or a ScrollView"));
            }
            if let Some(&ch) = f.elem(e).children.iter().find(|&&ch| f.elem(ch).bar_part.is_empty()) {
                s.d.error(f.elem(ch).loc, format!("a {kind} holds no elements but its background and its contentItem"));
            }
        }
        _ if (kind == "ScrollBar" || kind == "ScrollIndicator") && f.elem(e).bar_flick.is_some() => {
            // Written as an element; `ScrollBar.vertical: <its id>` linked it.
            for &ch in &f.elem(e).children {
                if f.elem(ch).bar_part.is_empty() {
                    s.d.error(f.elem(ch).loc, format!("a {kind} holds no elements but its background and its contentItem"));
                }
            }
        }
        _ if kind == "ScrollBar" || kind == "ScrollIndicator" => {
            s.d.error(eloc, format!("a {kind} is attached to what it scrolls, as in ScrollBar.vertical: {kind} {{ }}"));
        }
        _ if inst.is_none() && is_validator(&kind) => {
            let an = if kind.starts_with('I') { "an " } else { "a " };
            s.d.error(eloc, format!("{an}{kind} is a TextInput's validator, as in validator: {kind} {{ }}"));
        }
        _ if inst.is_none() && is_transform_step(&kind) => {
            s.d.error(eloc, format!("a {kind} is an element's transform, as in transform: {kind} {{ }} or transform: [ {kind} {{ }} ]"));
        }
        _ if inst.is_none() && kind == "Gradient" => {
            s.d.error(eloc, "a Gradient is an element's fill, as in gradient: Gradient { GradientStop { } }");
        }
        // The kinds dilc makes for itself, written by hand as a child: no item, so nothing
        // could hold it (dilc review 2026-10-21b #7).
        _ if inst.is_none() && at.is_empty() && kind == "LayerMultiEffect" => {
            s.d.error(eloc, "LayerMultiEffect is what dilc makes of an element's layer effect; write layer.effect: MultiEffect { } on the element it draws");
        }
        _ if inst.is_none() && at.is_empty() && matches!(kind.as_str(), "ShapeLinearGradient" | "ShapeRadialGradient" | "ShapeConicalGradient") => {
            s.d.error(eloc, format!("{kind} is what dilc makes of a ShapePath's fill; write fillGradient: {} {{ GradientStop {{ }} }} on the ShapePath", &kind[5..]));
        }
        _ if inst.is_none() && kind == "GradientStop" && parent.is_none_or(|p| f.elem(p).kind != "Gradient") => {
            s.d.error(eloc, "a GradientStop belongs to a Gradient");
        }
        _ => {}
    }
}

/// A gradient's stops: GradientStop blocks, at most 16, each marked `gradientStop`; none at
/// all is said with `none`.
fn gradient_stops(s: &mut Sema, f: &mut File, e: ElemId, holder: &str, none: impl Fn(&mut Sema, crate::diag::Loc), too_many: &str) {
    let mut stops = 0;
    for ch in f.elem(e).children.clone() {
        let cx = f.elem(ch);
        if cx.kind != "GradientStop" {
            s.d.error(cx.loc, format!("a {holder} holds GradientStop blocks, not a {}", cx.kind));
            continue;
        }
        stops += 1;
        if stops > 16 {
            s.d.error(cx.loc, too_many);
        }
        f.elem_mut(ch).attached_as = "gradientStop".into();
    }
    if stops == 0 {
        none(s, f.elem(e).loc);
    }
}

/// A ShaderEffect written inside an item is that item's shader, not a child of it: marked so
/// the walk below does not take it for one; and its text checked by the shared front end.
fn shader_children(s: &mut Sema, f: &mut File, e: ElemId) {
    if f.elem(e).instance_of.is_some() || !takes_transform(kind_of(f, f.elem(e))) {
        return;
    }
    let mut shaders = 0;
    for ch in f.elem(e).children.clone() {
        let cx = f.elem(ch);
        if cx.pseudo || cx.repeat || !cx.attached_as.is_empty() || !is_shader_effect(&cx.kind) {
            continue;
        }
        shaders += 1;
        if shaders > 1 {
            s.d.error(cx.loc, "an element takes one ShaderEffect");
            continue;
        }
        let (ckind, cloc) = (cx.kind.clone(), cx.loc);
        f.elem_mut(ch).attached_as = "shaderEffect".into();
        let el = f.elem_mut(e);
        el.has_layer = true;
        el.has_shader = true;

        // On a Windows build the shader runs as HLSL: translated here, so what is outside
        // the subset is an error where it is written, and compiled by fxc so the binary
        // carries it.
        if let Some(ki) = effect_kind_info(&ckind)
            && !ki.error.is_empty()
        {
            if ki.error_loc.line > 0 {
                s.shader_error_at(ki.error_loc, cloc, "ShaderEffect: ", &ki.error);
            } else {
                s.d.error(cloc, format!("ShaderEffect: {}", ki.error));
            }
            continue;
        }
        // The graphics work's rule on the property side too: a shader with uniforms of its own lays
        // them out over the same u[] slots, so u0..u7 written beside them silently wrote over
        // the uniforms (dilc review 2026-10-18).
        if let Some(ki2) = effect_kind_info(&ckind)
            && let Some(u0) = ki2.iface.uniforms.first()
        {
            for sa in &f.elem(ch).props {
                let b = sa.name.as_bytes();
                if b.len() == 2 && b[0] == b'u' && (b'0'..=b'7').contains(&b[1]) {
                    s.d.error(sa.loc, format!("a ShaderEffect reads either u0..u7 or uniforms of its own, not both: this shader declares '{}'", u0.name));
                }
            }
        }
        // The shared front end runs on EVERY build (dilc review pass 2, 2026-10-18): gated
        // behind --hlsl it let a plain compile -- an Android build -- ship any shader error to
        // the device. What it gives back is what the GL backend compiles, in place of the
        // user's text; the translators stay behind their flags.
        let ki3 = effect_kind_info(&ckind);
        for k in 0..f.elem(ch).props.len() {
            let sa = &f.elem(ch).props[k];
            let frag = sa.name == "fragmentShader";
            let vert = sa.name == "vertexShader";
            if !frag && !vert {
                continue;
            }
            let Some(text) = sa.value.as_deref().filter(|v| v.kind == ExprKind::StringLit).map(|v| v.text.clone()) else {
                // Not a text dilc can check; the HLSL path still says so where it is refused.
                if s.opt.hlsl {
                    s.translate_shader(f, ch, k, &ckind, frag);
                }
                continue;
            };
            let src = match ki3 {
                Some(ki) => {
                    if vert {
                        ki.vstripped.clone()
                    } else {
                        ki.stripped.clone()
                    }
                }
                None => text,
            };
            match s.glsl_to_gles(&src, ki3.map(|k| &k.iface), vert) {
                Err(err) => {
                    // Once: the per-flag translators run the same front end and would say it
                    // again.
                    s.shader_error(f, ch, k, if vert { "ShaderEffect vertex: " } else { "ShaderEffect: " }, &err);
                    continue;
                }
                Ok(source) => {
                    // The writer names the interface by what the GL preludes declare (uU[k].x,
                    // uTex1, vUV), so the text needs no effect_gl_text() #defines (dilc review
                    // 2026-10-19).
                    if let Some(v) = f.elem_mut(ch).props[k].value.as_deref_mut() {
                        v.text = source;
                    }
                    if s.opt.hlsl {
                        s.translate_shader(f, ch, k, &ckind, frag);
                    }
                }
            }
        }
    }
}
