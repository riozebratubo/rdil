//! What dil_sema.cpp declares after the Sema class (lines 40465..41117): if-chains, the
//! enums whose value can be worked out while running, a spec's type, colours, and the
//! platform table's parts the emitter reads. dump_schema, element_kinds and runtime_class
//! are in element_tables.rs; is_a11y_name_slot waits for Info's Slot.

#![allow(non_upper_case_globals)] // dilc's table names: kEnumFamilies

use super::builtins::builtin_type;
use super::elements::*;
use super::tables::*;
use super::*;
use crate::ast::{ElemId, Element, Expr, ExprKind, File, Type, TypeKind};
use std::cell::Cell;

// ---- if-chains ----

/// The branch before `rep` in its `if / else if / else` chain, or None.
pub fn chain_prev(f: &File, rep: ElemId) -> Option<ElemId> {
    let r = f.elem(rep);
    if !r.if_chain || r.branch <= 0 {
        return None;
    }
    let parent = f.elem(r.parent?);
    let mut prev: Option<ElemId> = None;
    for &ch in &parent.children {
        if ch == rep {
            return prev.filter(|&p| f.elem(p).if_chain && f.elem(p).branch == r.branch - 1);
        }
        prev = Some(ch);
    }
    None
}

/// Every branch of the chain `first` starts, in order.
pub fn chain_of(f: &File, first: ElemId) -> Vec<ElemId> {
    let mut out = Vec::new();
    let fe = f.elem(first);
    let Some(parent) = fe.parent else { return out };
    if !fe.if_chain || fe.branch != 0 {
        return out;
    }
    let mut on = false;
    for &ch in &f.elem(parent).children {
        if ch == first {
            on = true;
        }
        if !on {
            continue;
        }
        let c = f.elem(ch);
        if !c.if_chain || c.branch != out.len() as i32 {
            break;
        }
        out.push(ch);
    }
    out
}

/// Whether `child` lands in its instance parent's `default property` container.
pub fn is_content_child(f: &File, child: &Element) -> bool {
    let Some(p) = child.parent else { return false };
    let Some(c) = f.elem(p).instance_of else { return false };
    f.components[c.idx()].default_container.is_some() && child.slot_name.is_empty() && child.attached_as.is_empty() && !child.is_handler
}

pub fn holds_children(kind: &str) -> bool {
    is_container(kind)
}

// ---- the enums whose value can be worked out while running ----

// The words are what `Assignment::literal` holds for them, which is what the generated
// mapping is written from.
const ECHO_WORDS: &[&str] = &["Normal", "NoEcho", "Password", "PasswordEchoOnEdit"];
const WRAP_WORDS: &[&str] = &["NoWrap", "WordWrap", "WrapAnywhere", "Wrap"];
// (ElideMiddleStart and ElideMiddleEnd are DIL's own: no usual number.)
const ELIDE_WORDS: &[&str] = &["ElideNone", "ElideLeft", "ElideMiddle", "ElideRight", "ElideMiddleStart", "ElideMiddleEnd"];
const ALIGN_WORDS: &[&str] = &["start", "center", "end", "stretch"];
const FILL_WORDS: &[&str] = &["Stretch", "PreserveAspectFit", "PreserveAspectCrop", "Tile", "TileVertically", "TileHorizontally", "Pad"];
// Accessible.role's words, as dil_a11y.h's AccessibleRole spells them.
pub(super) const ROLE_WORDS: &[&str] = &[
    "None",
    "Button",
    "CheckBox",
    "RadioButton",
    "Switch",
    "StaticText",
    "EditableText",
    "Image",
    "Slider",
    "ProgressBar",
    "ComboBox",
    "Link",
    "Header",
    "ListItem",
    "AlertMessage",
    "PageTab",
    "MenuItem",
    "Dialog",
    "List",
];
const CASE_WORDS: &[&str] = &["MixedCase", "AllUppercase", "AllLowercase", "Capitalize", "SmallCaps"];
const TSTYLE_WORDS: &[&str] = &["Normal", "Outline", "Raised", "Sunken"];

const fn num(n: i32, word: &'static str) -> EnumNum {
    EnumNum { n, word }
}

// The numbers for those words (dilc review 2026-10-21d #1): enum values.
const ECHO_NUMS: &[EnumNum] = &[num(0, "Normal"), num(1, "NoEcho"), num(2, "Password"), num(3, "PasswordEchoOnEdit")];
const WRAP_NUMS: &[EnumNum] = &[num(0, "NoWrap"), num(1, "WordWrap"), num(3, "WrapAnywhere"), num(4, "Wrap")];
const ELIDE_NUMS: &[EnumNum] = &[num(0, "ElideLeft"), num(1, "ElideRight"), num(2, "ElideMiddle"), num(3, "ElideNone")];
const ALIGN_NUMS: &[EnumNum] =
    &[num(0x1, "start"), num(0x2, "end"), num(0x4, "center"), num(0x20, "start"), num(0x40, "end"), num(0x80, "center"), num(0x84, "center")];
const FILL_NUMS: &[EnumNum] = &[
    num(0, "Stretch"),
    num(1, "PreserveAspectFit"),
    num(2, "PreserveAspectCrop"),
    num(3, "Tile"),
    num(4, "TileVertically"),
    num(5, "TileHorizontally"),
    num(6, "Pad"),
];
const ROLE_NUMS: &[EnumNum] = &[
    num(0, "None"),
    num(0x08, "AlertMessage"),
    num(0x0C, "MenuItem"),
    num(0x12, "Dialog"),
    num(0x1E, "Link"),
    num(0x21, "List"),
    num(0x22, "ListItem"),
    num(0x25, "PageTab"),
    num(0x28, "Image"),
    num(0x29, "StaticText"),
    num(0x2A, "EditableText"),
    num(0x2B, "Button"),
    num(0x2C, "CheckBox"),
    num(0x2D, "RadioButton"),
    num(0x2E, "ComboBox"),
    num(0x30, "ProgressBar"),
    num(0x33, "Slider"),
];
const CASE_NUMS: &[EnumNum] = &[num(0, "MixedCase"), num(1, "AllUppercase"), num(2, "AllLowercase"), num(3, "SmallCaps"), num(4, "Capitalize")];
const TSTYLE_NUMS: &[EnumNum] = &[num(0, "Normal"), num(1, "Outline"), num(2, "Raised"), num(3, "Sunken")];

const fn fam(sink: Sink, scope: &'static str, f: &'static str, ty: &'static str, names: &'static [&'static str], nums: &'static [EnumNum]) -> EnumFamily {
    EnumFamily { sink, scope, r#fn: f, ty, names, nums }
}

/// `scope` lists every name the enum may be written under.
pub static kEnumFamilies: &[EnumFamily] = &[
    fam(Sink::EchoEnum, "TextInput", "dil_enum_echo_", "dil::TextInput::EchoMode", ECHO_WORDS, ECHO_NUMS),
    fam(Sink::WrapEnum, "TextEdit", "dil_enum_wrap_", "dil::TextInput::WrapMode", WRAP_WORDS, WRAP_NUMS),
    fam(Sink::TWrapEnum, "Text", "dil_enum_twrap_", "dil::font::Wrap", WRAP_WORDS, WRAP_NUMS),
    fam(Sink::ElideEnum, "Text", "dil_enum_elide_", "dil::font::Elide", ELIDE_WORDS, ELIDE_NUMS),
    fam(Sink::AlignEnum, "Dil|Text|Grid|Image|AnimatedImage|TextInput|TextEdit", "dil_enum_align_", "dil::Align", ALIGN_WORDS, ALIGN_NUMS),
    fam(Sink::FillEnum, "Image|AnimatedImage", "dil_enum_fill_", "dil::FillMode", FILL_WORDS, FILL_NUMS),
    fam(Sink::RoleEnum, "Accessible", "dil_enum_role_", "dil::AccessibleRole", ROLE_WORDS, ROLE_NUMS),
    fam(Sink::CaseEnum, "Font", "dil_enum_case_", "dil::Capitalization", CASE_WORDS, CASE_NUMS),
    fam(Sink::TStyleEnum, "Text", "dil_enum_tstyle_", "dil::TextStyle", TSTYLE_WORDS, TSTYLE_NUMS),
];

pub fn enum_family(s: Sink) -> Option<&'static EnumFamily> {
    kEnumFamilies.iter().find(|f| f.sink == s)
}

/// A property that cannot be read back as a value (dil_sema.h's comment on it).
pub fn unreadable_sink(s: Sink) -> bool {
    use Sink::*;
    match s {
        // alignment words are two in one and read as DIL's words; the rest are names,
        // elements and arrays the node keeps in no readable form
        AlignEnum | Anchor | ItemRef | Sequence | ImhFlags | Regex | MaskSource | AnimProperty | BezierCurve | AnimTarget | DragTarget
        | ActionValue | ScriptName => true,
        AxisEnum | EchoEnum | NotationEnum | WrapEnum | PolicyEnum | ButtonsEnum | VertEnum | BarPolicyEnum | BoundsEnum | FlickDirEnum
        | OriginEnum | GradEnum | TWrapEnum | ElideEnum | LineModeEnum | FormatEnum | SizeModeEnum | FillEnum | TileEnum | CapEnum
        | JoinEnum | RuleEnum | DashEnum | ContainsEnum | SpreadEnum | BlendEnum | FxEnum | DirEnum | FlowEnum | EasingEnum | RotDirEnum
        | ReversingEnum | RoleEnum | CaseEnum | TStyleEnum | RenderEnum => enum_family(s).is_none(),
        _ => false,
    }
}

/// Whether `v` is written as the family's literal: a word, or `Scope.Name` under one of its
/// scopes.
pub fn enum_literal_form(v: &Expr, fam: &EnumFamily) -> bool {
    if v.kind == ExprKind::StringLit {
        return true; // a word, which the family's own reader checks
    }
    if v.kind != ExprKind::Member || v.a.len() != 1 || v.a[0].kind != ExprKind::Ident {
        return false;
    }
    fam.scope.split('|').any(|s| s == v.a[0].text)
}

pub fn enum_word_of_number(fam: &EnumFamily, n: i64) -> String {
    fam.nums.iter().find(|x| x.n as i64 == n).map_or_else(String::new, |x| x.word.to_string())
}

pub fn enum_word_of(fam: &EnumFamily, text: &str) -> String {
    let w = text.rfind('.').map_or(text, |d| &text[d + 1..]);
    if fam.names.contains(&w) { w.to_string() } else { String::new() }
}

/// The DIL type a property takes.
pub fn spec_type(f: &File, s: &PropSpec) -> Type {
    if s.ty == TypeKind::Native
        && let Some(n) = s.native
    {
        return Type { kind: TypeKind::Native, name: f.native_types[n.idx()].name.clone(), nt: Some(n), ..Type::default() };
    }
    // a builtin value type -- `point`, `rect` -- or a list of one, named in enum_type
    let builtin = |k: TypeKind| {
        if k == TypeKind::Struct
            && let Some(name) = s.enum_type
        {
            let t = builtin_type(name);
            if t.kind == TypeKind::Struct {
                return t;
            }
        }
        Type::of(k)
    };
    // Drag.mimeData: string keys, values of the named kind
    if s.ty == TypeKind::Map {
        return Type::map_of(Type::of(TypeKind::String), builtin(s.elem));
    }
    if s.ty != TypeKind::List {
        return builtin(s.ty);
    }
    // PathMultiline's `paths`: a list of lists of the named type
    if s.elem == TypeKind::List && s.enum_type.is_some() {
        return Type::list_of(Type::list_of(builtin(TypeKind::Struct)));
    }
    Type::list_of(builtin(s.elem))
}

// ---- colours ----

thread_local! {
    /// SemaOptions::argb_colors, for this analysis.
    static ARGB_COLORS: Cell<bool> = const { Cell::new(false) };
}

pub fn set_argb_colors(on: bool) {
    ARGB_COLORS.with(|c| c.set(on));
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` (alpha first: `#argb`, `#aarrggbb`) as 0xAABBGGRR.
pub fn parse_color(s: &str, css: bool) -> Option<u32> {
    let alpha_first = ARGB_COLORS.with(Cell::get) && !css;
    let h = s.strip_prefix('#')?.as_bytes();
    let d1 = |i: usize| {
        let v = hex_digit(h[i]);
        if v < 0 { -1 } else { v * 17 }
    };
    let d2 = |i: usize| {
        let (hi, lo) = (hex_digit(h[i]), hex_digit(h[i + 1]));
        if hi < 0 || lo < 0 { -1 } else { hi * 16 + lo }
    };
    // Alpha first in ours, last in CSS
    let (r, g, b, a) = match h.len() {
        4 if alpha_first => (d1(1), d1(2), d1(3), d1(0)),
        8 if alpha_first => (d2(2), d2(4), d2(6), d2(0)),
        3 => (d1(0), d1(1), d1(2), 255),
        4 => (d1(0), d1(1), d1(2), d1(3)),
        6 => (d2(0), d2(2), d2(4), 255),
        8 => (d2(0), d2(2), d2(4), d2(6)),
        _ => return None,
    };
    if r < 0 || g < 0 || b < 0 || a < 0 {
        return None;
    }
    Some((a as u32) << 24 | (b as u32) << 16 | (g as u32) << 8 | r as u32)
}

/// The CSS and SVG colour names, accepted, as 0xRRGGBB.
const COLOR_NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("grey", 0x808080),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

/// A colour name (any case), or "transparent", as 0xAABBGGRR.
pub fn parse_color_name(s: &str) -> Option<u32> {
    let n = s.to_ascii_lowercase();
    if n == "transparent" {
        return Some(0);
    }
    COLOR_NAMES.iter().find(|e| e.0 == n).map(|e| 0xFF00_0000 | (e.1 & 0xFF) << 16 | (e.1 & 0xFF00) | (e.1 >> 16 & 0xFF))
}

// ---- the platform table, as the emitter reads it ----

pub fn platform_read_cxx(prop: i32) -> &'static str {
    usize::try_from(prop).ok().and_then(|i| kPlatform.get(i)).map_or("0", |p| p.read)
}

pub fn platform_version_cxx(prop: i32) -> &'static str {
    if prop == LANGUAGE_INPUT {
        return "dil::i18n::version()";
    }
    usize::try_from(prop).ok().and_then(|i| kPlatform.get(i)).map_or("0u", |p| p.version)
}

pub fn platform_label(prop: i32) -> String {
    if prop == LANGUAGE_INPUT {
        return "the language".into();
    }
    match usize::try_from(prop).ok().and_then(|i| kPlatform.get(i)) {
        Some(p) => format!("{}.{}", p.ns, p.name),
        None => "platform".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#ff0000", true), Some(0xFF00_00FF));
        assert_eq!(parse_color("#f00", true), Some(0xFF00_00FF));
        assert_eq!(parse_color("#ff000080", true), Some(0x8000_00FF));
        assert_eq!(parse_color("#xyz", true), None);
        assert_eq!(parse_color_name("Red"), Some(0xFF00_00FF));
        assert_eq!(parse_color_name("transparent"), Some(0));
    }

    #[test]
    fn enums() {
        let f = enum_family(Sink::AlignEnum).unwrap();
        assert_eq!(enum_word_of_number(f, 0x84), "center");
        assert_eq!(enum_word_of(enum_family(Sink::ElideEnum).unwrap(), "Text.ElideRight"), "ElideRight");
        assert!(unreadable_sink(Sink::AlignEnum));
        assert!(!unreadable_sink(Sink::ElideEnum));
    }
}
