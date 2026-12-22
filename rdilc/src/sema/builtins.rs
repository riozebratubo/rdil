//! The value types every file has, and the built-in signals that carry them (from
//! dil_sema.cpp: builtin_structs(), multi_touch_signals(), group_changed_signals()).
//!
//! A built-in struct is named by `StructId(BUILTIN_BASE + its index)`.

use super::*;
use crate::ast::{FieldDecl, StructDecl, StructId, Type, TypeKind};


/// Where the built-in structs' ids start (the file's own count from 0).
pub const BUILTIN_BASE: u32 = 0x4000_0000;
/// Where the ids of the structs regexes make start (`File::regex_structs`).
pub const REGEX_BASE: u32 = 0x2000_0000;
/// Where the ids of the DelegateItem structs start (`File::dm_item_structs`).
pub const DM_ITEM_BASE: u32 = 0x3000_0000;

fn field(name: &str, ty: Type, cxx: &str) -> FieldDecl {
    FieldDecl { name: name.into(), ty, cxx: cxx.into(), ..FieldDecl::default() }
}

fn decl(name: &str, cxx: &str, fields: Vec<FieldDecl>) -> StructDecl {
    StructDecl { name: name.into(), cxx: cxx.into(), builtin: true, fields, ..StructDecl::default() }
}

fn k(kind: TypeKind) -> Type {
    Type::of(kind)
}

/// A struct type naming the built-in at `index`.
fn struct_ty(name: &str, index: usize) -> Type {
    Type { kind: TypeKind::Struct, name: name.into(), st: Some(StructId(BUILTIN_BASE + index as u32)), ..Type::default() }
}

/// The value types every file has. rect and size are the runtime's Rect and Size, whose
/// members are shorter than DIL's field names. Built on first use.
pub fn builtin_structs() -> &'static [StructDecl] {
    // made once on the compiler's thread (the AST's types hold Rc) and kept for the run
    thread_local! {
        static TABLE: &'static [StructDecl] = Box::leak(make_builtin_structs().into_boxed_slice());
    }
    TABLE.with(|t| *t)
}

fn make_builtin_structs() -> Vec<StructDecl> {
    {
        use TypeKind::*;
        let mut t = Vec::with_capacity(40);
        t.push(decl("point", "dil::Point", vec![field("x", k(Real), "x"), field("y", k(Real), "y")]));
        t.push(decl("size", "dil::Size", vec![field("width", k(Real), "w"), field("height", k(Real), "h")]));
        // what a ShaderEffect's vec2..vec4 uniforms take, as
        t.push(decl("vector2d", "dil::Vector2D", vec![field("x", k(Real), "x"), field("y", k(Real), "y")]));
        // Dil.matrix4x4(), a Matrix4x4 step's
        let m: Vec<FieldDecl> = (1..=4).flat_map(|r| (1..=4).map(move |c| format!("m{r}{c}"))).map(|n| field(&n, k(Real), &n)).collect();
        t.push(decl("matrix4x4", "dil::Matrix4x4", m));
        t.push(decl("vector3d", "dil::Vector3D", vec![field("x", k(Real), "x"), field("y", k(Real), "y"), field("z", k(Real), "z")]));
        t.push(decl(
            "vector4d",
            "dil::Vector4D",
            vec![field("x", k(Real), "x"), field("y", k(Real), "y"), field("z", k(Real), "z"), field("w", k(Real), "w")],
        ));
        t.push(decl(
            "rect",
            "dil::Rect",
            vec![field("x", k(Real), "x"), field("y", k(Real), "y"), field("width", k(Real), "w"), field("height", k(Real), "h")],
        ));
        // a screen, a screen as a value (Application.screens)
        t.push(decl(
            "screeninfo",
            "dil::screen::Info",
            vec![
                field("name", k(String), "name"),
                field("manufacturer", k(String), "manufacturer"),
                field("model", k(String), "model"),
                field("serialNumber", k(String), "serial_number"),
                field("virtualX", k(Real), "x"),
                field("virtualY", k(Real), "y"),
                field("width", k(Real), "width"),
                field("height", k(Real), "height"),
                field("devicePixelRatio", k(Real), "device_pixel_ratio"),
                field("pixelDensity", k(Real), "pixel_density"),
                field("desktopAvailableWidth", k(Real), "desktop_available_width"),
                field("desktopAvailableHeight", k(Real), "desktop_available_height"),
            ],
        ));
        t.push(decl(
            "font",
            "dil::Font",
            vec![field("family", k(String), "family"), field("pixelSize", k(Real), "pixel_size"), field("weight", k(Int), "weight"), field("italic", k(Bool), "italic")],
        ));
        t.push(decl("image", "dil::ImageSource", vec![field("source", k(String), "source")]));

        // `canvasctx`: what getContext("2d") returns; its fields are Context2D's style
        // properties, its methods go through the Builtin dispatch
        t.push(decl("canvasstyle", "dil::CanvasStyle", vec![]));
        let style_type = struct_ty("canvasstyle", t.len() - 1);
        t.push(decl("canvasgradient", "dil::CanvasGradient", vec![]));
        t.push(decl("canvaspattern", "dil::CanvasPattern", vec![]));
        t.push(decl(
            "canvasimagedata",
            "dil::CanvasImageData",
            vec![field("width", k(Int), "width"), field("height", k(Int), "height"), field("data", Type::list_of(k(Int)), "data")],
        ));
        t.push(decl("canvastextmetrics", "dil::CanvasTextMetrics", vec![field("width", k(Real), "width")]));
        t.push(decl(
            "canvasctx",
            "dil::CanvasContext",
            vec![
                field("strokeStyle", style_type.clone(), "strokeStyle"),
                field("fillStyle", style_type, "fillStyle"),
                field("lineWidth", k(Real), "lineWidth"),
                field("lineCap", k(String), "lineCap"),
                field("lineJoin", k(String), "lineJoin"),
                field("miterLimit", k(Real), "miterLimit"),
                field("lineDashOffset", k(Real), "lineDashOffset"),
                field("globalAlpha", k(Real), "globalAlpha"),
                field("globalCompositeOperation", k(String), "globalCompositeOperation"),
                field("font", k(String), "font"),
                field("textAlign", k(String), "textAlign"),
                field("textBaseline", k(String), "textBaseline"),
                field("shadowColor", k(Color), "shadowColor"),
                field("shadowBlur", k(Real), "shadowBlur"),
                field("shadowOffsetX", k(Real), "shadowOffsetX"),
                field("shadowOffsetY", k(Real), "shadowOffsetY"),
                field("fillRule", k(Int), "fillRule"),
            ],
        ));

        // `TouchPoint`: one finger over a MultiPointTouchArea, with the same fields
        t.push(decl(
            "TouchPoint",
            "dil::TouchPoint",
            vec![
                field("pointId", k(Int), "pointId"),
                field("x", k(Real), "x"),
                field("y", k(Real), "y"),
                field("pressed", k(Bool), "pressed"),
                field("startX", k(Real), "startX"),
                field("startY", k(Real), "startY"),
                field("previousX", k(Real), "previousX"),
                field("previousY", k(Real), "previousY"),
            ],
        ));

        // `date`: a moment on the local wall clock; its fields are its representation
        t.push(decl("date", "dil::Date", vec![field("days", k(Int), "days"), field("ms", k(Int), "ms"), field("zone", k(Int), "zone")]));
        let date_type = struct_ty("date", t.len() - 1);

        // what Calendar.days() and Calendar.weekdays() hand a delegate, in the same names
        t.push(decl(
            "CalendarDay",
            "dil::CalendarDay",
            vec![
                field("day", k(Int), "day"),
                field("month", k(Int), "month"),
                field("year", k(Int), "year"),
                field("date", date_type, "date"),
                field("today", k(Bool), "today"),
                field("weekNumber", k(Int), "week_number"),
            ],
        ));
        t.push(decl(
            "WeekdayName",
            "dil::WeekdayName",
            vec![
                field("day", k(Int), "day"),
                field("shortName", k(String), "short_name"),
                field("narrowName", k(String), "narrow_name"),
                field("longName", k(String), "long_name"),
            ],
        ));

        // `regexp`: a regular expression, from a literal or RegExp(pattern, flags)
        t.push(decl(
            "regexp",
            "dil::Regex",
            vec![
                field("source", k(String), "source"),
                field("flags", k(String), "flags"),
                field("valid", k(Bool), "valid"),
                field("error", k(String), "error"),
                // JavaScript's, shared by every copy of the value
                field("lastIndex", k(Int), "last_index()"),
            ],
        ));

        // one change a DelegateModelGroup heard
        t.push(decl("GroupChange", "dil::GroupChange", vec![field("index", k(Int), "index"), field("count", k(Int), "count")]));

        // what re.exec(s) and s.matchAll(re) give: JavaScript's match array, typed
        t.push(decl(
            "RegexMatch",
            "dil::RegexMatch",
            vec![field("index", k(Int), "index"), field("input", k(String), "input"), field("captures", Type::list_of(k(String)), "captures")],
        ));

        // MouseEvent, as a MouseArea handler written `(mouse) => ...` hands it on
        t.push(decl(
            "MouseEvent",
            "dil::MouseEvent",
            vec![
                field("x", k(Real), "x"),
                field("y", k(Real), "y"),
                field("button", k(Int), "button"),
                field("modifiers", k(Int), "modifiers"),
                field("accepted", k(Bool), "accepted"),
            ],
        ));
        t
    }
}

/// The struct type of the built-in value type `name` (Unknown when there is none).
pub fn builtin_type(name: &str) -> Type {
    builtin_structs().iter().position(|d| d.name == name).map_or_else(Type::default, |i| struct_ty(name, i))
}

/// The built-in struct a `StructId` at or above BUILTIN_BASE names.
pub fn builtin_struct(id: StructId) -> Option<&'static StructDecl> {
    id.0.checked_sub(BUILTIN_BASE).and_then(|i| builtin_structs().get(i as usize))
}

/// MultiPointTouchArea's four signals, each carrying the live point list as
/// `list<TouchPoint>`.
pub fn multi_touch_signals() -> Vec<&'static SignalSpec> {
    static PARAMS: [SigParam; 1] = [SigParam { name: "points", ty: SigType::ListOfBuiltin("TouchPoint") }];
    static TABLE: [SignalSpec; 4] = [
        SignalSpec { name: "pressed", field: "on_pressed", ctx: "pressed_ctx", params: &PARAMS },
        SignalSpec { name: "touchUpdated", field: "on_touch_updated", ctx: "touch_updated_ctx", params: &PARAMS },
        SignalSpec { name: "released", field: "on_released", ctx: "released_ctx", params: &PARAMS },
        SignalSpec { name: "canceled", field: "on_canceled", ctx: "canceled_ctx", params: &PARAMS },
    ];
    TABLE.iter().collect()
}

/// DelegateModelGroup.changed(removed, inserted): each a list of { index, count }.
pub fn group_changed_signals() -> Vec<&'static SignalSpec> {
    static PARAMS: [SigParam; 2] = [
        SigParam { name: "removed", ty: SigType::ListOfBuiltin("GroupChange") },
        SigParam { name: "inserted", ty: SigType::ListOfBuiltin("GroupChange") },
    ];
    static TABLE: [SignalSpec; 1] = [SignalSpec { name: "changed", field: "on_changed", ctx: "changed_ctx", params: &PARAMS }];
    TABLE.iter().collect()
}
