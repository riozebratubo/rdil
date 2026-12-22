//! DIL's built-in value types (`point`, `size`, `rect`, the vectors, `matrix4x4`, `font`,
//! `image`) and `Dil.point(x, y)` and its kin, for rdil-ui's value types. Their numbers are
//! f32 where a .dil's real is f64, as dilc's structs hold floats.

use super::{Emitter, Ek, snake_plain};
use crate::ast::{Expr, FieldRef, Stmt, Type, TypeKind};

impl<'a> Emitter<'a> {
    /// The built-in value struct `t` is, by its DIL name.
    fn value_name(t: &Type) -> Option<&str> {
        let builtin = t.kind == TypeKind::Struct && t.st.is_some_and(|s| s.0 >= crate::sema::builtins::BUILTIN_BASE);
        (builtin && matches!(t.name.as_str(), "point" | "size" | "rect" | "vector2d" | "vector3d" | "vector4d" | "matrix4x4" | "font" | "image" | "screeninfo" | "MouseEvent" | "TouchPoint")).then_some(t.name.as_str())
    }

    pub(super) fn value_rust_type(&self, t: &Type) -> Option<String> {
        Some(match Self::value_name(t)? {
            "point" => "rdil_ui::value_types::Point",
            "size" => "rdil_ui::Size",
            "rect" => "rdil_ui::Rect",
            "vector2d" => "rdil_ui::value_types::Vector2D",
            "vector3d" => "rdil_ui::value_types::Vector3D",
            "vector4d" => "rdil_ui::value_types::Vector4D",
            "matrix4x4" => "rdil_ui::Matrix4x4",
            "font" => "rdil_ui::value_types::Font",
            "screeninfo" => "rdil_ui::screen::Info",
            "MouseEvent" => "rdil_ui::value_types::MouseEvent",
            // one finger over a MultiPointTouchArea (touch.rs), its reals f32 too
            "TouchPoint" => "rdil_ui::touch::TouchPoint",
            _ => "rdil_ui::value_types::ImageSource",
        }
        .to_string())
    }

    /// Whether a field of the struct `st` is one of a value type's reals.
    fn value_real_field(&self, fr: FieldRef) -> bool {
        let (st, index) = (fr.st, fr.index as usize);
        let d = crate::sema::declare::struct_decl(self.f, st);
        d.builtin && !d.name.starts_with("canvas") && d.fields.get(index).is_some_and(|f| f.ty.kind == TypeKind::Real) && matches!(d.name.as_str(), "point" | "size" | "rect" | "vector2d" | "vector3d" | "vector4d" | "matrix4x4" | "font" | "screeninfo" | "MouseEvent" | "TouchPoint")
    }

    /// `m.m14` as rdil holds a matrix: `m[0][3]`, row and column.
    pub(super) fn matrix_member(&self, fr: FieldRef) -> Option<String> {
        let d = crate::sema::declare::struct_decl(self.f, fr.st);
        if !d.builtin || d.name != "matrix4x4" {
            return None;
        }
        let mut at = d.fields.get(fr.index as usize)?.name.chars().filter_map(|c| c.to_digit(10));
        let (row, column) = (at.next()?, at.next()?);
        Some(format!("m[{}][{}]", row.checked_sub(1)?, column.checked_sub(1)?))
    }

    /// `p.x`: a value's number, as a .dil's real.
    pub(super) fn value_field_read(&self, e: &Expr) -> Option<String> {
        let (of, fr) = (e.a.first()?, e.field?);
        if !self.value_real_field(fr) {
            return None;
        }
        let d = crate::sema::declare::struct_decl(self.f, fr.st);
        let field = self.matrix_member(fr).unwrap_or_else(|| snake_plain(&d.fields[fr.index as usize].cxx).to_string());
        Some(format!("(({}).{field} as f64)", self.place_or_value(of, Ek::default())))
    }

    /// The value of `p.x = v` (and `list[i].p.x = v`), as the f32 the field holds: the line
    /// that names it `dil_v`.
    pub(super) fn value_path_value(&self, s: &Stmt, v: &Expr) -> Option<String> {
        let fr = s.path.last()?.field?;
        if !self.value_real_field(fr) {
            return None;
        }
        Some(format!("let dil_v: f32 = ({}) as f32;", self.as_type(v, &Type::of(TypeKind::Real), Ek::default())))
    }

    /// `Dil.point`, `Dil.size`, `Dil.rect`, the vectors and `Dil.matrix4x4`.
    pub(super) fn value_builtin(&self, e: &Expr) -> Option<String> {
        use crate::ast::Builtin as B;
        let real = Type::of(TypeKind::Real);
        let num = |i: usize| e.a.get(i).map_or("0.0".to_string(), |a| format!("(({}) as f32)", self.as_type(a, &real, Ek::default())));
        let make = |ty: &str, fields: &[&str]| format!("{ty} {{ {} }}", fields.iter().enumerate().map(|(i, f)| format!("{f}: {}", num(i))).collect::<Vec<_>>().join(", "));
        Some(match e.builtin {
            // console.log and print; warn, error and debug say their level
            B::ConsoleLog => {
                let level = match e.text.as_str() {
                    "warn" => "warning",
                    "error" => "error",
                    "debug" => "debug",
                    _ => "info",
                };
                let line = e.a.first().map_or("String::new()".to_string(), |a| self.ex(a, Ek::default()));
                format!("{{ let dil_line = {line}; rdil_ui::log::{level}(\"dil\", &dil_line) }}")
            }
            B::MakePoint => make("rdil_ui::value_types::Point", &["x", "y"]),
            B::MakeSize => make("rdil_ui::Size", &["w", "h"]),
            B::MakeRect => make("rdil_ui::Rect", &["x", "y", "w", "h"]),
            B::MakeVector2D => make("rdil_ui::value_types::Vector2D", &["x", "y"]),
            B::MakeVector3D => make("rdil_ui::value_types::Vector3D", &["x", "y", "z"]),
            B::MakeVector4D => make("rdil_ui::value_types::Vector4D", &["x", "y", "z", "w"]),
            B::MakeMatrix4x4 if e.a.len() == 16 => format!("rdil_ui::Matrix4x4::from_rows([{}])", (0..16).map(num).collect::<Vec<_>>().join(", ")),
            B::MakeMatrix4x4 if e.a.is_empty() => "rdil_ui::Matrix4x4::default()".to_string(),
            B::MakeMatrix4x4 => self.todo("Dil.matrix4x4 of a list"),
            _ => return None,
        })
    }

    /// A value for a runtime field that holds another type than the .dil's.
    pub(super) fn value_for_field(&self, spec: &crate::sema::PropSpec, s: &str) -> Option<String> {
        let points = spec.enum_type == Some("point");
        Some(match spec.field {
            "axis" => format!("{{ let dil_a = {s}; [dil_a.x, dil_a.y, dil_a.z] }}"),
            "dash_pattern" => format!("({s}).iter().map(|&dil_x: &f64| dil_x as f32).collect::<Vec<f32>>()"),
            // a gradient item's two ends
            "start" | "end" if points => format!("{{ let dil_p = {s}; rdil_ui::Vec2::new(dil_p.x, dil_p.y) }}"),
            "points" if points => format!("({s}).iter().map(|dil_p| rdil_ui::Vec2::new(dil_p.x, dil_p.y)).collect::<Vec<_>>()"),
            "lines" if points => format!("({s}).iter().map(|dil_l| dil_l.iter().map(|dil_p| rdil_ui::Vec2::new(dil_p.x, dil_p.y)).collect::<Vec<_>>()).collect::<Vec<_>>()"),
            _ => return None,
        })
    }
}
