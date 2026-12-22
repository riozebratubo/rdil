//! Canvas and its Context2D (dil_emit.cpp's Canvas built-ins and methods), for rdil-ui's
//! canvas.rs. A context is a value whose calls take the tree; its numbers are f32 where a
//! .dil's are f64.

use super::{Emitter, Ek, snake, snake_plain};
use crate::ast::{Body, Element, Expr, Stmt, Type, TypeKind};
use std::fmt::Write as _;

/// Which of the canvas's value types `t` is, by its built-in name.
fn canvas_type(t: &Type) -> Option<&str> {
    (t.kind == TypeKind::Struct && t.name.starts_with("canvas") && t.st.is_some_and(|s| s.0 >= crate::sema::builtins::REGEX_BASE)).then_some(t.name.as_str())
}

/// What a requestAnimationFrame fires as: this and the function's place among the
/// component's.
const FRAME_FIRE: u32 = 0x7800_0000;

impl<'a> Emitter<'a> {
    /// dispatch()'s arms for requestAnimationFrame: every function a Canvas could be handed,
    /// in a component that has one.
    pub(super) fn canvas_frame_arms(&self, comp: &crate::ast::Component, elems: &[&Element]) -> String {
        let mut out = String::new();
        if !elems.iter().any(|e| e.kind == "Canvas" && e.instance_of.is_none()) {
            return out;
        }
        for (i, fd) in comp.funcs.iter().enumerate() {
            let arg = match fd.params.as_slice() {
                [] => "",
                [p] if p.ty.kind == TypeKind::Real => ", dil_t",
                [p] if p.ty.kind == TypeKind::Int => ", dil_t as i32",
                _ => continue,
            };
            let up = if self.takes_up(fd) { ", up" } else { "" };
            let name = snake(&fd.name);
            let _ = writeln!(out, "                {} => {{ if let Args::Frame(dil_t) = *args {{ let _ = self.fn_{}(cx, c{up}{arg}); }} }}", FRAME_FIRE + i as u32, name.trim_start_matches("r#"));
        }
        out
    }

    pub(super) fn canvas_rust_type(&self, t: &Type) -> Option<String> {
        let name = match canvas_type(t)? {
            "canvasctx" => "CanvasContext",
            "canvasstyle" => "CanvasStyle",
            "canvasgradient" => "CanvasGradient",
            "canvaspattern" => "CanvasPattern",
            "canvasimagedata" => "CanvasImageData",
            "canvastextmetrics" => "CanvasTextMetrics",
            _ => return None,
        };
        Some(format!("rdil_ui::canvas::{name}"))
    }

    /// A context's number read: `e` is the field, `of` the context.
    pub(super) fn canvas_field_read(&self, e: &Expr) -> Option<String> {
        let of = e.a.first()?;
        if canvas_type(&of.ty) != Some("canvasctx") || e.ty.kind != TypeKind::Real {
            return None;
        }
        Some(format!("(({}).{} as f64)", self.place_or_value(of, Ek::default()), snake_plain(&e.text)))
    }

    /// `ctx.field = v` on a local context. True when it is one.
    pub(super) fn canvas_field_write(&self, o: &mut String, s: &Stmt, body: &Body, ind: &str) -> bool {
        let Some(local) = body.locals.get(s.local as usize) else { return false };
        if s.prop.is_some() || s.global.is_some() || canvas_type(&local.ty) != Some("canvasctx") || s.path.len() != 1 {
            return false;
        }
        let (Some(fr), Some(v), Some(target)) = (s.path[0].field, s.value.as_deref(), s.target.as_deref()) else { return false };
        let fd = &crate::sema::declare::struct_decl(self.f, fr.st).fields[fr.index as usize];
        let place = format!("{}.{}", Self::local_name(s.local, &local.name), snake_plain(&fd.cxx));
        let k = Ek::default();
        let line = if canvas_type(&target.ty) == Some("canvasstyle") {
            match canvas_type(&v.ty) {
                Some("canvasgradient") => format!("{{ let dil_v = {}; {place}.set_gradient(&dil_v); }}", self.ex(v, k)),
                Some("canvaspattern") => format!("{{ let dil_v = {}; {place}.set_pattern(&dil_v); }}", self.ex(v, k)),
                Some("canvasstyle") => format!("{{ let dil_v = {}; {place} = dil_v; }}", self.ex(v, k)),
                _ => format!("{{ let dil_v = {}; {place}.set(&dil_v); }}", self.ex(v, k)),
            }
        } else if target.ty.kind == TypeKind::Real {
            format!("{{ let dil_v = {}; {place} = dil_v as f32; }}", self.as_type(v, &target.ty, k))
        } else {
            format!("{{ let dil_v = {}; {place} = dil_v; }}", self.as_type(v, &target.ty, k))
        };
        let _ = writeln!(o, "{ind}{line}");
        true
    }

    /// A picture argument: an Image's item, or a URL.
    fn canvas_picture(&self, a: &Expr) -> String {
        match a.ref_elem.filter(|_| a.ty.kind == TypeKind::Element) {
            Some(el) => self.item(self.el(el)),
            None => format!("&({})", self.ex(a, Ek::default())),
        }
    }

    /// The context's and the gradient's functions.
    pub(super) fn canvas_builtin(&self, e: &Expr) -> Option<String> {
        use crate::ast::Builtin as B;
        let name = match e.builtin {
            B::CanvasGetContext => return Some("cx.tree.painting_context()".to_string()),
            B::CanvasReset => "reset",
            B::CanvasBeginPath => "beginPath",
            B::CanvasClosePath => "closePath",
            B::CanvasStroke => "stroke",
            B::CanvasFill => "fill",
            B::CanvasMoveTo => "moveTo",
            B::CanvasLineTo => "lineTo",
            B::CanvasBezierCurveTo => "bezierCurveTo",
            B::CanvasMethod => e.text.as_str(),
            _ => return None,
        };
        let Some(object) = e.object.as_deref() else { return Some(self.todo("a canvas function of nothing")) };
        let on = self.place_or_value(object, Ek::default());
        let k = Ek::default();
        let n = e.a.len();
        // every argument is worked out before the call, which holds the tree
        let mut lets = String::new();
        let mut args: Vec<String> = Vec::new();
        let mut method = snake_plain(name);
        let real = Type::of(TypeKind::Real);
        let num = |i: usize| format!("(({}) as f32)", self.as_type(&e.a[i], &real, k));
        let val = |i: usize| self.ex(&e.a[i], k);
        let bind = |lets: &mut String, args: &mut Vec<String>, value: String, by_ref: bool| {
            let i = args.len();
            let _ = write!(lets, "let dil_a{i} = {value}; ");
            args.push(if by_ref { format!("&dil_a{i}") } else { format!("dil_a{i}") });
        };
        match name {
            "drawImage" if n == 3 && canvas_type(&e.a[0].ty) == Some("canvasimagedata") => {
                method = "draw_image_data".into();
                bind(&mut lets, &mut args, val(0), true);
                bind(&mut lets, &mut args, num(1), false);
                bind(&mut lets, &mut args, num(2), false);
            }
            "drawImage" | "createPattern" => {
                if name == "drawImage" {
                    method = match n {
                        3 => "draw_image",
                        5 => "draw_image_sized",
                        _ => "draw_image_part",
                    }
                    .into();
                }
                // an item's id is passed as it is, a URL by reference
                if e.a[0].ty.kind == TypeKind::Element {
                    bind(&mut lets, &mut args, self.canvas_picture(&e.a[0]), false);
                } else {
                    bind(&mut lets, &mut args, val(0), true);
                }
                for i in 1..n {
                    if name == "createPattern" {
                        bind(&mut lets, &mut args, val(i), true);
                    } else {
                        bind(&mut lets, &mut args, num(i), false);
                    }
                }
            }
            "addColorStop" => {
                bind(&mut lets, &mut args, num(0), false);
                bind(&mut lets, &mut args, val(1), true);
            }
            "setLineDash" => {
                let list = Type::list_of(real.clone());
                bind(&mut lets, &mut args, format!("({}).iter().map(|&dil_x: &f64| dil_x as f32).collect::<Vec<f32>>()", self.as_type(&e.a[0], &list, k)), true);
            }
            "createImageData" if n == 1 => {
                method = "create_image_data_like".into();
                bind(&mut lets, &mut args, val(0), true);
            }
            "putImageData" => {
                bind(&mut lets, &mut args, val(0), true);
                bind(&mut lets, &mut args, num(1), false);
                bind(&mut lets, &mut args, num(2), false);
            }
            "text" | "fillText" | "strokeText" | "measureText" => {
                bind(&mut lets, &mut args, val(0), true);
                let wanted = if name == "strokeText" { n.min(3) } else { n };
                for i in 1..wanted {
                    bind(&mut lets, &mut args, num(i), false);
                }
                if name == "fillText" && n == 3 {
                    args.push("-1.0".into());
                }
            }
            "fill" | "clip" if n == 1 => {
                method.push_str("_with");
                bind(&mut lets, &mut args, val(0), true);
            }
            "isPointInPath" => {
                bind(&mut lets, &mut args, num(0), false);
                bind(&mut lets, &mut args, num(1), false);
                if n == 3 {
                    method.push_str("_with");
                    bind(&mut lets, &mut args, val(2), true);
                }
            }
            "arc" => {
                for i in 0..n.min(5) {
                    bind(&mut lets, &mut args, num(i), false);
                }
                if n == 6 {
                    bind(&mut lets, &mut args, val(5), false);
                } else {
                    args.push("false".into());
                }
            }
            _ => {
                for i in 0..n {
                    bind(&mut lets, &mut args, num(i), false);
                }
            }
        }
        let takes_tree = !matches!(name, "addColorStop" | "createLinearGradient" | "createRadialGradient" | "createConicalGradient" | "createImageData");
        if takes_tree {
            args.insert(0, "&mut cx.tree".into());
        }
        let call = format!("{on}.{method}({})", args.join(", "));
        let call = if name == "measureText" { format!("rdil_ui::canvas::CanvasTextMetrics {{ width: {call} as f64 }}") } else { call };
        Some(format!("{{ {lets}{call} }}"))
    }

    /// A Canvas element's own methods.
    pub(super) fn canvas_method(&self, e: &Expr, on: &Element) -> String {
        let it = self.item(on);
        let k = Ek::default();
        let arg = || e.a.first().map_or("String::new()".to_string(), |a| self.ex(a, k));
        match e.text.as_str() {
            // (markDirty's area is not kept: the whole of it is painted again)
            "requestPaint" | "markDirty" => format!("cx.tree.request_paint({it})"),
            "getContext" => format!("cx.tree.canvas_context({it})"),
            "loadImage" | "unloadImage" | "isImageLoaded" | "isImageLoading" | "isImageError" | "save" => {
                format!("{{ let dil_url = {}; cx.tree.canvas_{}({it}, &dil_url) }}", arg(), snake_plain(&e.text))
            }
            "cancelRequestAnimationFrame" => format!("{{ let dil_id = ({}) as i32; cx.tree.cancel_animation_frame({it}, dil_id) }}", arg()),
            "toDataURL" => format!("cx.tree.canvas_to_data_url({it})"),
            "requestAnimationFrame" => match e.func {
                Some(fr) => format!("cx.tree.request_animation_frame({it}, Fire {{ owner: self.owner, index: {} }})", FRAME_FIRE + fr.index),
                None => self.todo("requestAnimationFrame of no function"),
            },
            other => self.todo(&format!("a Canvas's {other}")),
        }
    }
}
