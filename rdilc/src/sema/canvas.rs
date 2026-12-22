//! A Context2D call (dil_sema.cpp 38283..38448): canvas_sig(), canvas_call()
//! G7.
//!
//! Context2D's methods and what each parameter takes: r a real, b a bool, s a string, c a
//! colour (or a string read as one), l a list<real>, d ImageData, i a picture (a URL, an
//! Image's id or ImageData), p a picture (a URL or an Image's id). `min` arguments at
//! least; drawImage takes 3, 5 or 9.

use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::run::Sema;
use super::types::builtin_named;
use crate::ast::*;

#[derive(Clone, Copy, Debug)]
pub struct CanvasSig {
    pub name: &'static str,
    pub params: &'static str,
    pub min: usize,
    /// a builtin struct's name, "bool", "list", or "" for none
    pub ret: &'static str,
}

const fn s(name: &'static str, params: &'static str, min: usize, ret: &'static str) -> CanvasSig {
    CanvasSig { name, params, min, ret }
}

const STOP: CanvasSig = s("addColorStop", "rc", 2, "");
const CTX: &[CanvasSig] = &[
    s("reset", "", 0, ""),
    s("beginPath", "", 0, ""),
    s("closePath", "", 0, ""),
    s("fill", "s", 0, ""),
    s("stroke", "", 0, ""),
    s("clip", "s", 0, ""),
    s("save", "", 0, ""),
    s("restore", "", 0, ""),
    s("resetTransform", "", 0, ""),
    s("moveTo", "rr", 2, ""),
    s("lineTo", "rr", 2, ""),
    s("quadraticCurveTo", "rrrr", 4, ""),
    s("bezierCurveTo", "rrrrrr", 6, ""),
    s("arc", "rrrrrb", 5, ""),
    s("arcTo", "rrrrr", 5, ""),
    s("rect", "rrrr", 4, ""),
    s("roundedRect", "rrrrrr", 6, ""),
    s("ellipse", "rrrr", 4, ""),
    s("text", "srr", 3, ""),
    s("fillRect", "rrrr", 4, ""),
    s("strokeRect", "rrrr", 4, ""),
    s("clearRect", "rrrr", 4, ""),
    s("translate", "rr", 2, ""),
    s("scale", "rr", 2, ""),
    s("rotate", "r", 1, ""),
    s("setTransform", "rrrrrr", 6, ""),
    s("transform", "rrrrrr", 6, ""),
    s("setLineDash", "l", 1, ""),
    s("getLineDash", "", 0, "list"),
    s("createLinearGradient", "rrrr", 4, "canvasgradient"),
    s("createRadialGradient", "rrrrrr", 6, "canvasgradient"),
    s("createConicalGradient", "rrr", 3, "canvasgradient"),
    s("createPattern", "ps", 2, "canvaspattern"),
    s("drawImage", "irrrrrrrr", 3, ""),
    s("fillText", "srrr", 3, ""),
    s("strokeText", "srrr", 3, ""),
    s("measureText", "s", 1, "canvastextmetrics"),
    s("getImageData", "rrrr", 4, "canvasimagedata"),
    s("putImageData", "drr", 3, ""),
    s("createImageData", "rr", 1, "canvasimagedata"),
    s("isPointInPath", "rrs", 2, "bool"),
];

pub fn canvas_sig(n: &str, gradient: bool) -> Option<CanvasSig> {
    if gradient {
        return (n == STOP.name).then_some(STOP);
    }
    CTX.iter().find(|x| x.name == n).copied()
}

impl Sema<'_> {
    /// A Context2D call: ctx.arc(...), a gradient's (or a style's) addColorStop().
    pub fn canvas_call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, gradient: bool) -> Type {
        let Some(sig) = canvas_sig(&e.text, gradient) else {
            let m = if gradient {
                "a gradient has one function, addColorStop(offset, color)".to_string()
            } else {
                const NAMES: &[&str] = &[
                    "arc",
                    "arcTo",
                    "beginPath",
                    "bezierCurveTo",
                    "clearRect",
                    "clip",
                    "closePath",
                    "createLinearGradient",
                    "createPattern",
                    "drawImage",
                    "ellipse",
                    "fill",
                    "fillRect",
                    "fillText",
                    "getImageData",
                    "lineTo",
                    "measureText",
                    "moveTo",
                    "putImageData",
                    "quadraticCurveTo",
                    "rect",
                    "reset",
                    "restore",
                    "rotate",
                    "save",
                    "scale",
                    "setLineDash",
                    "setTransform",
                    "stroke",
                    "strokeRect",
                    "strokeText",
                    "translate",
                ];
                format!("a canvas context has no function '{}'{}", e.text, did_you_mean(&e.text, NAMES))
            };
            self.d.error(e.loc, m);
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        e.callee = Callee::Builtin;
        e.builtin = Builtin::CanvasMethod;
        let n = e.a.len();
        let max = sig.params.len();
        let draw_image = sig.name == "drawImage";
        let counts_ok = if draw_image { n == 3 || n == 5 || n == 9 } else { n >= sig.min && n <= max };
        if !counts_ok {
            let takes = if draw_image {
                "3, 5 or 9 arguments".to_string()
            } else if sig.min == max {
                format!("{max} argument{}", if max == 1 { "" } else { "s" })
            } else {
                format!("{} to {max} arguments", sig.min)
            };
            self.d.error(e.loc, format!("'{}' takes {takes}, not {n}", e.text));
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        }
        // createImageData(imageData): the other one's size.
        let like = sig.name == "createImageData" && n == 1;
        for i in 0..n {
            let k = if like { b'd' } else { sig.params.as_bytes()[i] };
            let what = format!("'{}' argument {}", e.text, i + 1);
            let a = &mut e.a[i];
            let simple = |s: &mut Sema, f: &mut File, a: &mut Expr, env: &mut Env, want: Type| {
                let got = s.check_assign(f, a, env, &want);
                s.require_assignable(f, &got, &want, a.loc, &what);
            };
            match k {
                b'r' => simple(self, f, a, env, Type::of(TypeKind::Real)),
                b'b' => simple(self, f, a, env, Type::of(TypeKind::Bool)),
                b's' => simple(self, f, a, env, Type::of(TypeKind::String)),
                b'l' => simple(self, f, a, env, Type::list_of(Type::of(TypeKind::Real))),
                b'd' => {
                    let want = self.struct_named(f, "canvasimagedata");
                    simple(self, f, a, env, want);
                }
                b'c' => {
                    let got = self.check_assign(f, a, env, &Type::of(TypeKind::Color));
                    if got.kind != TypeKind::Color && got.kind != TypeKind::String && got.kind != TypeKind::Unknown {
                        self.d.error(a.loc, format!("{what} is a colour, or a string naming one"));
                    }
                }
                b'i' | b'p' => {
                    // An Image's id is the item; anything else a URL, or for drawImage,
                    // ImageData.
                    if a.kind == ExprKind::Ident {
                        let t = self.check_as_is(f, a, env, Type::of(TypeKind::Element));
                        if t.kind == TypeKind::Element {
                            continue;
                        }
                        if k == b'i' && builtin_named(&t, "canvasimagedata") {
                            if n != 3 {
                                self.d.error(e.loc, "drawImage(imageData, x, y) takes the pixels as they are: three arguments");
                            }
                            continue;
                        }
                        if t.kind != TypeKind::String && t.kind != TypeKind::Unknown {
                            let or = if k == b'i' { " or ImageData" } else { "" };
                            self.d.error(a.loc, format!("{what} is a picture: a URL, an Image's id{or}"));
                        }
                        continue;
                    }
                    let t = self.check_assign(f, a, env, &Type::of(TypeKind::String));
                    if k == b'i' && builtin_named(&t, "canvasimagedata") {
                        continue;
                    }
                    self.require_assignable(f, &t, &Type::of(TypeKind::String), a.loc, &what);
                }
                _ => {
                    self.check(f, a, env, Type::default());
                }
            }
        }
        if env.slot.is_some() && !gradient && sig.name != "measureText" && sig.name != "isPointInPath" {
            self.d.error(e.loc, "a binding cannot draw on a canvas; do it from onPaint or a handler");
        }
        e.ty = match sig.ret {
            "" => Type::of(TypeKind::Void),
            "bool" => Type::of(TypeKind::Bool),
            "list" => Type::list_of(Type::of(TypeKind::Real)),
            r => self.struct_named(f, r),
        };
        e.ty.clone()
    }
}
