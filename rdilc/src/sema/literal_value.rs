//! An enum written literally (dil_sema.cpp 23616..24293): literal_value(). Alignment,
//! layoutDirection, flow and the rest: a string or a constant, written literally, turned
//! into the one word everything downstream reads. Which alignment constants make sense
//! depends on the axis.

use super::elements::{
    alignment_flags, bar_policy_word, bounds_word, button_word, enum_word, flick_dir_word, is_positioner, kind_of, origin_word, parent_kind_for, policy_word, vert_word, written_kind,
};
use super::run::Sema;
use super::tables::kImhNames;
use super::{Sink, SpecRef};
use crate::ast::*;

/// `Scope.Word` with Scope one of `scopes`: the word.
fn scoped<'v>(v: &'v Expr, scopes: &[&str]) -> Option<&'v str> {
    (v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && scopes.contains(&v.a[0].text.as_str())).then_some(v.text.as_str())
}

/// `Scope.Word`, Word one of `words`: the literal it stands for, from `(word, literal)`.
fn mapped(v: &Expr, scopes: &[&str], words: &[(&str, &str)]) -> String {
    scoped(v, scopes).and_then(|w| words.iter().rev().find(|x| x.0 == w)).map(|x| x.1.to_string()).unwrap_or_default()
}

/// `Scope.Word`, Word one of `words`, kept as it is.
fn same(v: &Expr, scopes: &[&str], words: &[&str]) -> String {
    scoped(v, scopes).filter(|w| words.contains(w)).map(str::to_string).unwrap_or_default()
}

impl Sema<'_> {
    pub fn literal_value(&mut self, f: &mut File, e: ElemId, k: usize, spec: SpecRef) {
        let x = f.elem(e);
        let a = &x.props[k];
        let v = a.value.as_deref().expect("checked");
        let name = a.name.clone();
        let parent_kind = || x.parent.map(|p| parent_kind_for(f, p, x).to_string()).unwrap_or_default();

        // The words that come out the same however they are written: the literal, or the
        // error that says what it takes.
        let simple: Option<(String, String)> = match spec.sink {
            Sink::EasingEnum => {
                let lit = scoped(v, &["Easing"]).filter(|w| easing_name_known(w)).map(str::to_string).unwrap_or_default();
                Some((lit, "'easing.type' takes an easing curve, as in Easing.OutBounce or Easing.InOutQuad, written literally".into()))
            }
            Sink::ReversingEnum => Some((
                same(v, &["SmoothedAnimation"], &["Eased", "Immediate", "Sync"]),
                "'reversingMode' takes SmoothedAnimation.Eased, SmoothedAnimation.Immediate or SmoothedAnimation.Sync, written literally".into(),
            )),
            // A RotationAnimator's are its own: RotationAnimator.Clockwise.
            Sink::RotDirEnum => Some((
                same(v, &["RotationAnimation", "RotationAnimator"], &["Numerical", "Clockwise", "Counterclockwise", "Shortest"]),
                "'direction' takes RotationAnimation.Numerical, RotationAnimation.Clockwise, RotationAnimation.Counterclockwise or RotationAnimation.Shortest, written literally".into(),
            )),
            Sink::WrapEnum => Some((
                // Wrap is this one's other name.
                mapped(v, &["TextEdit"], &[("NoWrap", "NoWrap"), ("WordWrap", "WordWrap"), ("WrapAnywhere", "WrapAnywhere"), ("Wrap", "Wrap"), ("WrapAtWordBoundaryOrAnywhere", "Wrap")]),
                "'wrapMode' takes TextEdit.NoWrap, TextEdit.WordWrap, TextEdit.WrapAnywhere or TextEdit.Wrap; the name as a string does as well, and is how a value worked out while running names one"
                    .into(),
            )),
            Sink::EchoEnum => Some((
                same(v, &["TextInput"], &["Normal", "NoEcho", "Password", "PasswordEchoOnEdit"]),
                "'echoMode' takes TextInput.Normal, TextInput.NoEcho, TextInput.Password or TextInput.PasswordEchoOnEdit; the name as a string does as well, and is how a value worked out while running names one"
                    .into(),
            )),
            Sink::CaseEnum => Some((
                same(v, &["Font"], &["MixedCase", "AllUppercase", "AllLowercase", "Capitalize", "SmallCaps"]),
                "'font.capitalization' takes Font.MixedCase, Font.AllUppercase, Font.AllLowercase, Font.Capitalize or Font.SmallCaps; the name as a string does as well".into(),
            )),
            Sink::TStyleEnum => Some((
                same(v, &["Text"], &["Normal", "Outline", "Raised", "Sunken"]),
                "'style' takes Text.Normal, Text.Outline, Text.Raised or Text.Sunken; the name as a string does as well".into(),
            )),
            Sink::RoleEnum => Some((
                same(
                    v,
                    &["Accessible"],
                    &["None", "Button", "CheckBox", "RadioButton", "Switch", "StaticText", "EditableText", "Image", "Slider", "ProgressBar", "ComboBox", "Link", "Header", "ListItem", "AlertMessage", "PageTab", "MenuItem", "Dialog", "List"],
                ),
                "'Accessible.role' takes Accessible.Button, Accessible.CheckBox, Accessible.RadioButton, Accessible.Switch, Accessible.StaticText, Accessible.EditableText, Accessible.Image, Accessible.Slider, Accessible.ProgressBar, Accessible.ComboBox, Accessible.Link, Accessible.Header, Accessible.ListItem, Accessible.AlertMessage, Accessible.PageTab, Accessible.MenuItem, Accessible.Dialog or Accessible.List, written literally; the name as a string does as well"
                    .into(),
            )),
            Sink::NotationEnum => Some((
                mapped(v, &["DoubleValidator"], &[("StandardNotation", "Standard"), ("ScientificNotation", "Scientific")]),
                "'notation' takes DoubleValidator.StandardNotation or DoubleValidator.ScientificNotation, written literally".into(),
            )),
            Sink::RenderEnum => {
                // Which renderer a Text, a Shape or a Canvas asks for: here the one way each
                // can be drawn on the GPU that the others are not.
                let (ty, words, says): (&str, &[&str], &str) = if spec.field == "distance_field" {
                    ("Text", &["DilRendering", "NativeRendering", "CurveRendering"], "'renderType' takes Text.DilRendering, Text.NativeRendering or Text.CurveRendering, written literally")
                } else if spec.name == "renderTarget" {
                    ("Canvas", &["Image", "FramebufferObject"], "'renderTarget' takes Canvas.Image or Canvas.FramebufferObject, written literally")
                } else {
                    (
                        "Shape",
                        &["UnknownRenderer", "GeometryRenderer", "SoftwareRenderer", "CurveRenderer"],
                        "'preferredRendererType' takes Shape.UnknownRenderer, Shape.GeometryRenderer, Shape.SoftwareRenderer or Shape.CurveRenderer, written literally",
                    )
                };
                Some((same(v, &[ty], words), says.into()))
            }
            Sink::FormatEnum => Some((
                mapped(v, &["Text", "TextEdit"], &[("PlainText", "p"), ("RichText", "r"), ("StyledText", "r"), ("AutoText", "a"), ("MarkdownText", "m")]),
                "'textFormat' takes Text.PlainText, Text.RichText, Text.StyledText, Text.AutoText or Text.MarkdownText, written literally".into(),
            )),
            Sink::FillEnum => Some((
                same(v, &["Image", "AnimatedImage"], &["Stretch", "PreserveAspectFit", "PreserveAspectCrop", "Tile", "TileVertically", "TileHorizontally", "Pad"]),
                "'fillMode' takes Image.Stretch, Image.PreserveAspectFit, Image.PreserveAspectCrop, Image.Tile, Image.TileVertically, Image.TileHorizontally or Image.Pad; the name as a string does as well, and is how a value worked out while running names one"
                    .into(),
            )),
            // The graphics work added the six after Contrast.
            Sink::FxEnum => Some((
                same(
                    v,
                    &["Layer"],
                    &["None", "Blur", "Shadow", "Colorize", "Brightness", "Contrast", "Saturation", "Desaturate", "ColorOverlay", "Gamma", "OpacityMask", "InnerShadow"],
                ),
                "'layer.effect' takes Layer.None, Layer.Blur, Layer.Shadow, Layer.Colorize, Layer.Brightness, Layer.Contrast, Layer.Saturation, Layer.Desaturate, Layer.ColorOverlay, Layer.Gamma, Layer.OpacityMask or Layer.InnerShadow, written literally, or a MultiEffect { } or a ShaderEffect { }; a shader of your own is a ShaderEffect"
                    .into(),
            )),
            Sink::CapEnum => Some((
                mapped(v, &["ShapePath"], &[("FlatCap", "Flat"), ("SquareCap", "Square"), ("RoundCap", "Round")]),
                "'capStyle' takes ShapePath.FlatCap, ShapePath.SquareCap or ShapePath.RoundCap, written literally".into(),
            )),
            Sink::JoinEnum => Some((
                mapped(v, &["ShapePath"], &[("MiterJoin", "Miter"), ("BevelJoin", "Bevel"), ("RoundJoin", "Round")]),
                "'joinStyle' takes ShapePath.MiterJoin, ShapePath.BevelJoin or ShapePath.RoundJoin, written literally".into(),
            )),
            Sink::DashEnum => Some((
                mapped(v, &["ShapePath"], &[("SolidLine", "Solid"), ("DashLine", "Dash")]),
                "'strokeStyle' takes ShapePath.SolidLine or ShapePath.DashLine, written literally".into(),
            )),
            Sink::BlendEnum => Some((
                same(
                    v,
                    &["Layer"],
                    &[
                        "Normal",
                        "Add",
                        "Multiply",
                        "Screen",
                        "Darken",
                        "Lighten",
                        "Overlay",
                        "SoftLight",
                        "HardLight",
                        "ColorDodge",
                        "ColorBurn",
                        "Difference",
                        "Exclusion",
                        "Hue",
                        "Saturation",
                        "Color",
                        "Luminosity",
                    ],
                ),
                "'layer.blendMode' takes Layer.Normal, Layer.Add, Layer.Multiply, Layer.Screen, Layer.Darken, Layer.Lighten, Layer.Overlay, Layer.SoftLight, Layer.HardLight, Layer.ColorDodge, Layer.ColorBurn, Layer.Difference, Layer.Exclusion, Layer.Hue, Layer.Saturation, Layer.Color or Layer.Luminosity, written literally"
                    .into(),
            )),
            Sink::SpreadEnum => Some((
                mapped(v, &["ShapeGradient"], &[("PadSpread", "Pad"), ("ReflectSpread", "Reflect"), ("RepeatSpread", "Repeat")]),
                "'spread' takes ShapeGradient.PadSpread, ShapeGradient.ReflectSpread or ShapeGradient.RepeatSpread, written literally".into(),
            )),
            Sink::ContainsEnum => Some((
                mapped(v, &["Shape"], &[("BoundingRectContains", "Box"), ("FillContains", "Fill")]),
                "'containsMode' takes Shape.BoundingRectContains or Shape.FillContains, written literally".into(),
            )),
            Sink::RuleEnum => Some((
                mapped(v, &["ShapePath"], &[("OddEvenFill", "OddEven"), ("WindingFill", "Winding")]),
                "'fillRule' takes ShapePath.OddEvenFill or ShapePath.WindingFill, written literally".into(),
            )),
            Sink::TileEnum => Some((
                same(v, &["BorderImage"], &["Stretch", "Repeat", "Round"]),
                "a tile mode takes BorderImage.Stretch, BorderImage.Repeat or BorderImage.Round, written literally".into(),
            )),
            Sink::TWrapEnum => Some((
                mapped(v, &["Text"], &[("NoWrap", "NoWrap"), ("WordWrap", "WordWrap"), ("WrapAnywhere", "WrapAnywhere"), ("Wrap", "Wrap"), ("WrapAtWordBoundaryOrAnywhere", "Wrap")]),
                "'wrapMode' takes Text.NoWrap, Text.WordWrap, Text.WrapAnywhere or Text.Wrap; the name as a string does as well, and is how a value worked out while running names one".into(),
            )),
            Sink::ElideEnum => Some((
                same(v, &["Text"], &["ElideNone", "ElideLeft", "ElideMiddle", "ElideRight", "ElideMiddleStart", "ElideMiddleEnd"]),
                "'elide' takes Text.ElideNone, Text.ElideLeft, Text.ElideMiddle, Text.ElideRight, Text.ElideMiddleStart or Text.ElideMiddleEnd; the name as a string does as well, and is how a value worked out while running names one"
                    .into(),
            )),
            Sink::SizeModeEnum => Some((
                mapped(v, &["Text"], &[("FixedSize", "0"), ("HorizontalFit", "1"), ("VerticalFit", "2"), ("Fit", "3")]),
                "'fontSizeMode' takes Text.FixedSize, Text.HorizontalFit, Text.VerticalFit or Text.Fit, written literally".into(),
            )),
            Sink::LineModeEnum => Some((
                mapped(v, &["Text"], &[("ProportionalHeight", "false"), ("FixedHeight", "true")]),
                "'lineHeightMode' takes Text.ProportionalHeight or Text.FixedHeight, written literally; a fixed line height is in dp, a proportional one a multiple".into(),
            )),
            Sink::GradEnum => {
                let lit = if scoped(v, &["Gradient"]).is_some() {
                    mapped(v, &["Gradient"], &[("Vertical", "0"), ("Horizontal", "90")])
                } else if v.kind == ExprKind::StringLit {
                    match v.text.as_str() {
                        "vertical" => "0".into(),
                        "horizontal" => "90".into(),
                        _ => String::new(),
                    }
                } else {
                    String::new()
                };
                Some((
                    lit,
                    "'orientation' takes Gradient.Vertical or Gradient.Horizontal, or \"vertical\" or \"horizontal\", written literally; `angle` takes any number of degrees".into(),
                ))
            }
            Sink::OriginEnum => Some((
                origin_word(v),
                "'transformOrigin' takes Item.TopLeft, Item.Top, Item.TopRight, Item.Left, Item.Center, Item.Right, Item.BottomLeft, Item.Bottom or Item.BottomRight, or the same words as strings, written literally"
                    .into(),
            )),
            Sink::DirEnum => Some((enum_word(v, b'd'), format!("'{name}' takes Dil.LeftToRight or Dil.RightToLeft, or \"leftToRight\" or \"rightToLeft\", written literally"))),
            Sink::BoundsEnum => Some((
                bounds_word(v),
                "'boundsBehavior' takes Flickable.StopAtBounds, Flickable.DragOverBounds, Flickable.OvershootBounds or Flickable.DragAndOvershootBounds, or the same words as strings, written literally"
                    .into(),
            )),
            Sink::FlickDirEnum => Some((
                flick_dir_word(v),
                "'flickableDirection' takes Flickable.AutoFlickDirection, Flickable.HorizontalFlick, Flickable.VerticalFlick, Flickable.HorizontalAndVerticalFlick or Flickable.AutoFlickIfNeeded, or \"auto\", \"horizontal\", \"vertical\", \"horizontalAndVertical\" or \"autoIfNeeded\", written literally"
                    .into(),
            )),
            Sink::BarPolicyEnum => Some((
                bar_policy_word(v),
                "'policy' takes ScrollBar.AsNeeded, ScrollBar.AlwaysOff or ScrollBar.AlwaysOn, or the same words as strings, written literally".into(),
            )),
            Sink::PolicyEnum => Some((
                policy_word(v),
                "'gesturePolicy' takes TapHandler.DragThreshold, TapHandler.WithinBounds, TapHandler.ReleaseWithinBounds or TapHandler.DragWithinBounds, or the same words as strings, written literally"
                    .into(),
            )),
            Sink::VertEnum => Some((vert_word(v), format!("'{name}' takes Dil.Vertical or Dil.Horizontal, or \"vertical\" or \"horizontal\", written literally"))),
            Sink::FlowEnum => {
                let wk = written_kind(x);
                Some((enum_word(v, b'f'), format!("'{name}' takes {wk}.LeftToRight or {wk}.TopToBottom, or \"leftToRight\" or \"topToBottom\", written literally")))
            }
            _ => None,
        };
        if let Some((lit, says)) = simple {
            if lit.is_empty() {
                self.d.error(v.loc, says);
            } else {
                f.elem_mut(e).props[k].literal = lit;
            }
            return;
        }

        if spec.sink == Sink::ImhFlags {
            let mut flags = Vec::new();
            alignment_flags(v, &mut flags); // `|` list, as acceptedButtons reads it
            let mut mask = 0;
            for fl in flags {
                let known: Vec<i32> = if scoped(fl, &["Dil"]).is_some() { kImhNames.iter().filter(|n| n.name == fl.text).map(|n| n.value).collect() } else { Vec::new() };
                if known.is_empty() {
                    self.d.error(fl.loc, "'inputMethodHints' takes Imh flags, as in Dil.ImhDigitsOnly | Dil.ImhNoPredictiveText, written literally");
                    return;
                }
                for n in known {
                    mask |= n;
                }
            }
            f.elem_mut(e).props[k].literal = mask.to_string();
            return;
        }
        if spec.sink == Sink::ButtonsEnum {
            let mut flags = Vec::new();
            alignment_flags(v, &mut flags); // the same `|` list, read the same way
            let mut lit = String::new();
            for fl in flags {
                let w = button_word(fl);
                if w.is_empty() {
                    self.d.error(fl.loc, format!("'{name}' takes Dil.LeftButton, Dil.RightButton, Dil.MiddleButton or Dil.AllButtons, joined with '|', or the same words as strings, written literally"));
                    f.elem_mut(e).props[k].literal += &lit;
                    return;
                }
                if !lit.is_empty() || !f.elem(e).props[k].literal.is_empty() {
                    lit.push('|');
                }
                lit += &w;
            }
            f.elem_mut(e).props[k].literal += &lit;
            return;
        }

        // Layout.alignment: flags, one per axis, joined with `|`, or a string across the
        // layout as `alignment` takes. Kept as two words, "across|vertical": the first goes
        // where `alignment` goes, and the second, only in a GridLayout, places the child
        // vertically in its cell.
        if name == "Layout.alignment" {
            let pk = parent_kind();
            let (mut h, mut w) = (String::new(), String::new());
            if v.kind == ExprKind::StringLit {
                let word = enum_word(v, b'e');
                if word.is_empty() {
                    self.d.error(v.loc, "'Layout.alignment' takes \"start\", \"center\", \"end\" or \"stretch\", or Align flags joined with '|', written literally");
                    return;
                }
                if pk == "HorizontalLayout" {
                    w = word;
                } else {
                    h = word;
                }
            } else {
                let mut flags = Vec::new();
                alignment_flags(v, &mut flags);
                for fl in flags {
                    let (fh, fv) = (enum_word(fl, b'h'), enum_word(fl, b'v'));
                    if fh.is_empty() && fv.is_empty() {
                        self.d.error(
                            fl.loc,
                            "this is not one of the Align flags: Dil.AlignLeft, Dil.AlignHCenter, Dil.AlignRight, Dil.AlignTop, Dil.AlignVCenter, Dil.AlignBottom or Dil.AlignCenter",
                        );
                        return;
                    }
                    if !fh.is_empty() {
                        if !h.is_empty() {
                            self.d.error(fl.loc, "'Layout.alignment' has two horizontal flags");
                            return;
                        }
                        h = fh;
                    }
                    if !fv.is_empty() {
                        if !w.is_empty() {
                            self.d.error(fl.loc, "'Layout.alignment' has two vertical flags");
                            return;
                        }
                        w = fv;
                    }
                }
            }
            // In a Vertical/HorizontalLayout the flag along the line is the third word
            // (S3-11): the child's cell keeps its share of the room past the child's maximum
            // and the child sits inside it by this.
            f.elem_mut(e).props[k].literal = match pk.as_str() {
                "HorizontalLayout" => format!("{w}||{h}"),
                "VerticalLayout" => format!("{h}||{w}"),
                "GridLayout" => format!("{h}|{w}"),
                _ => format!("{h}|"),
            };
            return;
        }

        let mut family = b'h';
        let mut stretch_ok = true;
        // Where an element's own content sits in the box it was given, as against where a
        // layout puts the element itself.
        let content = name == "verticalAlignment" || name == "horizontalAlignment";
        if name == "verticalItemAlignment" || name == "verticalAlignment" {
            family = b'v';
            stretch_ok = false;
        } else if name == "horizontalItemAlignment" || name == "horizontalAlignment" {
            stretch_ok = false;
        } else if name == "alignment" || name == "Layout.alignment" {
            // Across the parent's line: horizontal in a column, vertical in a row.
            let pk = parent_kind();
            family = match pk.as_str() {
                "HorizontalLayout" | "Row" => b'v',
                "VerticalLayout" | "Column" | "GridLayout" | "ScrollView" => b'h',
                _ => b'e',
            };
            stretch_ok = !is_positioner(&pk);
        }

        let lit = enum_word(v, family);
        let kind = kind_of(f, x);
        // Text.AlignJustify: a Text's or a TextEdit's lines, and nothing else's.
        if lit == "justify" && !(name == "horizontalAlignment" && (kind == "Text" || kind == "TextEdit")) {
            self.d.error(v.loc, format!("'{name}' takes start, center or end; only a Text's or a TextEdit's horizontalAlignment is justified"));
            f.elem_mut(e).props[k].literal = lit;
            return;
        }
        if lit == "stretch" && !stretch_ok {
            let m = if content {
                let fills = if kind == "Text" { "the text itself" } else { "'fillMode'" };
                format!("'{name}' says where the content sits in the box, and takes start, center or end; what fills the box is {fills}")
            } else if is_positioner(&parent_kind()) {
                format!("a positioner keeps each child at its own size, so '{name}' takes start, center or end")
            } else {
                format!("'{name}' takes start, center or end")
            };
            self.d.error(v.loc, m);
            f.elem_mut(e).props[k].literal = lit;
            return;
        }
        if !lit.is_empty() {
            f.elem_mut(e).props[k].literal = lit;
            return;
        }
        let constants = match family {
            b'v' => "Dil.AlignTop, Dil.AlignVCenter or Dil.AlignBottom",
            b'h' => "Dil.AlignLeft, Dil.AlignHCenter or Dil.AlignRight",
            _ => "one of the Align constants",
        };
        let stretch = if stretch_ok { " or \"stretch\"" } else { "" };
        self.d.error(v.loc, format!("'{name}' takes \"start\", \"center\", \"end\"{stretch}, or {constants}, written literally"));
    }
}
