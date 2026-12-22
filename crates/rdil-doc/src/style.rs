//! CSS for documents: the cascade and the values it computes
//! (<https://www.w3.org/TR/css-cascade-4/>), for every element of a parsed document (DIL's
//! dil_style). It styles; it does not lay out.
//!
//! Read: `<style>` elements and style="" (never `<link>` or @import), @media against the
//! page, HTML's presentational attributes, and a default style sheet. Only the properties
//! the layout can use are kept; the rest are ignored, as are values that do not parse.
//!
//! Lengths are layout units: 1 px = 1 pt = 1 unit, so an inch is 72.

use crate::html_dom::{Dom, Kind, NodeId, Ns};
use crate::style_select::{Matcher, Selector, parse_selector_list};
use crate::style_syntax::{Declaration, Rule, T, Value, parse_declarations, parse_rules, parse_values};

/// What a percentage is a percentage of is the layout's to say.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Length {
    pub value: f32,
    pub percent: bool,
    pub is_auto: bool,
}

impl Length {
    const AUTO: Length = Length { value: 0.0, percent: false, is_auto: true };
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Display {
    #[default]
    Inline,
    Block,
    ListItem,
    None,
    Table,
    RowGroup,
    Row,
    Cell,
    Caption,
    Column,
    ColumnGroup,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Start,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VAlign {
    #[default]
    Baseline,
    Sub,
    Super,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhiteSpace {
    #[default]
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Transform {
    #[default]
    None,
    Capitalize,
    Uppercase,
    Lowercase,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ListType {
    #[default]
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Break {
    #[default]
    Auto,
    Always,
    Avoid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BorderStyle {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

pub const UNDERLINE: u8 = 1;
pub const LINE_THROUGH: u8 = 2;
pub const OVERLINE: u8 = 4;

/// The order of every four-sided field.
pub const TOP: usize = 0;
pub const RIGHT: usize = 1;
pub const BOTTOM: usize = 2;
pub const LEFT: usize = 3;

/// Every colour is packed 0xAABBGGRR.
#[derive(Clone, PartialEq, Debug)]
pub struct Style {
    // Inherited.
    /// the font-family list, comma separated; "" = the default
    pub family: String,
    pub font_size: f32,
    pub weight: u16,
    pub italic: bool,
    pub small_caps: bool,
    pub visible: bool,
    pub color: u32,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub border_spacing: f32,
    pub text_indent: Length,
    pub align: Align,
    pub white_space: WhiteSpace,
    pub transform: Transform,
    pub list_type: ListType,
    /// lines a page break leaves behind, at least
    pub orphans: u8,
    /// and carries over, at least
    pub widows: u8,
    pub border_collapse: bool,

    // Not inherited.
    pub display: Display,
    pub valign: VAlign,
    /// the element's own text-decoration lines
    pub decoration: u8,
    /// with its ancestors': what is drawn
    pub lines: u8,
    pub break_before: Break,
    pub break_after: Break,
    pub break_inside: Break,
    pub background: Option<u32>,
    pub margin: [Length; 4],
    /// honoured by lists and table cells only
    pub padding: [Length; 4],
    pub width: Length,
    pub height: Length,
    /// auto: none
    pub max_width: Length,
    /// 0 where the style is none
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [u32; 4],
}

impl Default for Style {
    fn default() -> Self {
        Style {
            family: String::new(),
            font_size: 12.0,
            weight: 400,
            italic: false,
            small_caps: false,
            visible: true,
            color: 0xFF00_0000,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            border_spacing: 0.0,
            text_indent: Length::default(),
            align: Align::Start,
            white_space: WhiteSpace::Normal,
            transform: Transform::None,
            list_type: ListType::Disc,
            orphans: 2,
            widows: 2,
            border_collapse: false,
            display: Display::Inline,
            valign: VAlign::Baseline,
            decoration: 0,
            lines: 0,
            break_before: Break::Auto,
            break_after: Break::Auto,
            break_inside: Break::Auto,
            background: None,
            margin: [Length::default(); 4],
            padding: [Length::default(); 4],
            width: Length::AUTO,
            height: Length::AUTO,
            max_width: Length::AUTO,
            border_width: [0.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// the size of "medium"
    pub font_px: f32,
    pub text: u32,
    pub link: u32,
    /// what @media's width and height are
    pub page_w: f32,
    pub page_h: f32,
}

impl Default for Env {
    fn default() -> Self {
        Env { font_px: 12.0, text: 0xFF00_0000, link: 0xFFFF_0000, page_w: 390.0, page_h: 700.0 }
    }
}

// --- the default style sheet ----------------------------------------------------------------

/// HTML's rendering rules, with the margins and sizes DIL's pages have always had.
const DEFAULT_SHEET: &str = "
html, body, div, p, h1, h2, h3, h4, h5, h6, ul, ol, dl, dt, dd, blockquote, pre, address, center, hr, form,
fieldset, legend, section, article, nav, header, footer, aside, main, figure, figcaption, details, summary,
menu, dir, search, hgroup, xmp, plaintext, listing { display: block }
li { display: list-item }
menu li, dir li { display: block }
head, style, script, title, meta, link, base, basefont, template, area, datalist, noembed, noframes, param,
rp, source, track, dialog:not([open]), input[type=hidden i], [hidden] { display: none }

table { display: table; border-spacing: 2px; border-color: gray; text-indent: 0 }
caption { display: table-caption }
colgroup { display: table-column-group }
col { display: table-column }
thead, tbody, tfoot { display: table-row-group; vertical-align: middle }
tr { display: table-row; vertical-align: inherit }
td, th { display: table-cell; padding: 1px; vertical-align: inherit }
thead, tbody, tfoot, tr, td, th { border-color: inherit }
th { font-weight: bold; text-align: center }

p { margin: 12px 0 }
h1 { margin: 18px 0 12px; font-size: 2em; font-weight: bold }
h2 { margin: 16px 0 12px; font-size: 1.5em; font-weight: bold }
h3 { margin: 14px 0 12px; font-size: 1.1667em; font-weight: bold }
h4 { margin: 12px 0; font-weight: bold }
h5 { margin: 12px 0 4px; font-size: 0.8334em; font-weight: bold }
blockquote { margin: 12px 40px }
dd { margin-left: 30px }
ul, ol { margin: 12px 0; padding-left: 40px }
ul ul, ul ol, ol ul, ol ol { margin: 0 }
ol { list-style-type: decimal }
ul { list-style-type: disc }
ul ul, ol ul { list-style-type: circle }
ul ul ul, ul ol ul, ol ul ul, ol ol ul { list-style-type: square }
pre, listing, xmp, plaintext { white-space: pre; font-family: monospace }
pre { margin: 12px 0 }

address, cite, dfn, var, i, em { font-style: italic }
b, strong { font-weight: bolder }
center { text-align: center }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
sub { vertical-align: sub; font-size: smaller }
sup { vertical-align: super; font-size: smaller }
small { font-size: smaller }
big { font-size: larger }
code, tt, kbd, samp { font-family: monospace }
nobr { white-space: nowrap }
a[href] { color: -dil-link; text-decoration: underline }
hr { margin: 0.5em auto; border-style: solid; border-width: 1px 0 0; color: gray }
";

// --- properties -----------------------------------------------------------------------------

/// A side is an index of the four-sided fields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prop {
    Color,
    FontSize,
    Font,
    FontFamily,
    FontWeight,
    FontStyle,
    FontVariant,
    TextDecoration,
    TextAlign,
    TextIndent,
    TextTransform,
    WhiteSpace,
    LetterSpacing,
    WordSpacing,
    Visibility,
    ListStyle,
    ListStyleType,
    Display,
    VerticalAlign,
    BackgroundColor,
    Background,
    Margin,
    MarginSide(usize),
    Padding,
    PaddingSide(usize),
    Width,
    Height,
    Border,
    BorderSide(usize),
    BorderWidth,
    BorderStyle,
    BorderColor,
    BorderSideWidth(usize),
    BorderSideStyle(usize),
    BorderSideColor(usize),
    BorderSpacing,
    BreakBefore,
    BreakAfter,
    BreakInside,
    MaxWidth,
    Orphans,
    Widows,
    BorderCollapse,
}

struct Decl {
    prop: Prop,
    important: bool,
    value: Vec<Value>,
}

fn prop_of(name: &str) -> Option<Prop> {
    Some(match name {
        "color" => Prop::Color,
        "font-size" => Prop::FontSize,
        "font" => Prop::Font,
        "font-family" => Prop::FontFamily,
        "font-weight" => Prop::FontWeight,
        "font-style" => Prop::FontStyle,
        "font-variant" | "font-variant-caps" => Prop::FontVariant,
        "text-decoration" | "text-decoration-line" => Prop::TextDecoration,
        "text-align" => Prop::TextAlign,
        "text-indent" => Prop::TextIndent,
        "text-transform" => Prop::TextTransform,
        "white-space" => Prop::WhiteSpace,
        "letter-spacing" => Prop::LetterSpacing,
        "word-spacing" => Prop::WordSpacing,
        "visibility" => Prop::Visibility,
        "list-style" => Prop::ListStyle,
        "list-style-type" => Prop::ListStyleType,
        "display" => Prop::Display,
        "vertical-align" => Prop::VerticalAlign,
        "background-color" => Prop::BackgroundColor,
        "background" => Prop::Background,
        "margin" => Prop::Margin,
        "padding" => Prop::Padding,
        "width" => Prop::Width,
        "height" => Prop::Height,
        "border" => Prop::Border,
        "border-width" => Prop::BorderWidth,
        "border-style" => Prop::BorderStyle,
        "border-color" => Prop::BorderColor,
        "border-spacing" => Prop::BorderSpacing,
        "page-break-before" | "break-before" => Prop::BreakBefore,
        "page-break-after" | "break-after" => Prop::BreakAfter,
        "page-break-inside" | "break-inside" => Prop::BreakInside,
        "max-width" => Prop::MaxWidth,
        "orphans" => Prop::Orphans,
        "widows" => Prop::Widows,
        "border-collapse" => Prop::BorderCollapse,
        // margin-left, padding-top, border-right, border-bottom-color, ...
        _ => {
            let mut parts = name.splitn(3, '-');
            let (head, side, tail) = (parts.next()?, parts.next()?, parts.next());
            let side = ["top", "right", "bottom", "left"].iter().position(|&s| s == side)?;
            match (head, tail) {
                ("margin", None) => Prop::MarginSide(side),
                ("padding", None) => Prop::PaddingSide(side),
                ("border", None) => Prop::BorderSide(side),
                ("border", Some("width")) => Prop::BorderSideWidth(side),
                ("border", Some("style")) => Prop::BorderSideStyle(side),
                ("border", Some("color")) => Prop::BorderSideColor(side),
                _ => return None,
            }
        }
    })
}

fn compile(input: Vec<Declaration>) -> Vec<Decl> {
    input
        .into_iter()
        .filter(|d| !d.value.is_empty())
        .filter_map(|d| Some(Decl { prop: prop_of(&d.name)?, important: d.important, value: d.value }))
        .collect()
}

// --- colours --------------------------------------------------------------------------------

fn pack(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

#[rustfmt::skip]
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF), ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF), ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4), ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF), ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00), ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400), ("darkgrey", 0xA9A9A9), ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F), ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC), ("darkred", 0x8B0000), ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B), ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22), ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700), ("goldenrod", 0xDAA520),
    ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xADFF2F), ("grey", 0x808080),
    ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C), ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3), ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899), ("lightslategrey", 0x778899), ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32), ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF), ("maroon", 0x800000), ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3), ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE), ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585), ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1), ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080), ("oldlace", 0xFDF5E6), ("olive", 0x808000), ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500), ("orangered", 0xFF4500), ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE), ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F), ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD), ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1), ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072), ("sandybrown", 0xF4A460), ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D), ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080), ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

fn named_color(name: &str) -> Option<u32> {
    let &(_, rgb) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    let [_, r, g, b] = rgb.to_be_bytes();
    Some(pack(r, g, b, 255))
}

fn hex_digit(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

fn hex_color(s: &str) -> Option<u32> {
    let s = s.as_bytes();
    if !matches!(s.len(), 3 | 4 | 6 | 8) || !s.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut v = [0, 0, 0, 255];
    let digit = |i: usize| hex_digit(s[i]).unwrap_or(0);
    if s.len() <= 4 {
        for i in 0..s.len() {
            v[i] = digit(i) * 17;
        }
    } else {
        for i in 0..s.len() / 2 {
            v[i] = digit(i * 2) * 16 + digit(i * 2 + 1);
        }
    }
    Some(pack(v[0], v[1], v[2], v[3]))
}

fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 255.0) + 0.5) as u8
}

/// rgb(), rgba(), hsl() and hsla(), in the comma form and the space form.
fn color_function(f: &Value) -> Option<u32> {
    let is = |name: &str| f.text.eq_ignore_ascii_case(name);
    let hsl = is("hsl") || is("hsla");
    if !hsl && !is("rgb") && !is("rgba") {
        return None;
    }
    let mut args = Vec::new();
    for v in &f.children {
        if matches!(v.kind, T::Space | T::Comma) || v.delim('/') {
            continue;
        }
        let degrees = v.kind == T::Dimension && v.text.eq_ignore_ascii_case("deg");
        if !matches!(v.kind, T::Number | T::Percentage) && !degrees {
            return None;
        }
        args.push(v);
    }
    if !matches!(args.len(), 3 | 4) {
        return None;
    }
    let alpha = args.get(3).map_or(1.0, |a| if a.kind == T::Percentage { a.number / 100.0 } else { a.number });
    let a = to_byte(alpha * 255.0);
    if !hsl {
        let mut c = [0; 3];
        for (c, v) in c.iter_mut().zip(&args) {
            if v.kind == T::Dimension {
                return None;
            }
            *c = to_byte(if v.kind == T::Percentage { v.number * 2.55 } else { v.number });
        }
        return Some(pack(c[0], c[1], c[2], a));
    }
    // CSS Color 4's hslToRgb.
    let mut h = args[0].number % 360.0;
    if h < 0.0 {
        h += 360.0;
    }
    let s = (args[1].number / 100.0).clamp(0.0, 1.0);
    let l = (args[2].number / 100.0).clamp(0.0, 1.0);
    let channel = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        let amount = s * l.min(1.0 - l);
        to_byte(255.0 * (l - amount * (k - 3.0).min(9.0 - k).min(1.0).max(-1.0)))
    };
    Some(pack(channel(0.0), channel(8.0), channel(4.0), a))
}

/// A colour as written: a value of its own, or currentcolor.
#[derive(Clone, Copy)]
enum Color {
    Value(u32),
    Current,
}

fn value_color(v: &Value, env: &Env) -> Option<Color> {
    Some(Color::Value(match v.kind {
        T::Hash => hex_color(&v.text)?,
        T::Function => color_function(v)?,
        T::Ident => match v.text.to_ascii_lowercase().as_str() {
            "transparent" => 0,
            "currentcolor" => return Some(Color::Current),
            "-dil-link" => env.link,
            name => named_color(name)?,
        },
        _ => return None,
    }))
}

fn is_attr_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

/// HTML's "rules for parsing a legacy colour value", for bgcolor= and color=.
fn legacy_color(s: &str) -> Option<u32> {
    let s = s.trim_matches(is_attr_space);
    if s.is_empty() || s.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(c) = named_color(s) {
        return Some(c);
    }
    if s.len() == 4
        && let Some(c) = s.strip_prefix('#').and_then(hex_color)
    {
        return Some(c);
    }
    // Every character that is not a hex digit counts as a zero, one for each UTF-16 unit.
    let mut digits: Vec<u8> = s
        .chars()
        .flat_map(|c| {
            let kept = if c.is_ascii_hexdigit() || c == '#' { c as u8 } else { b'0' };
            std::iter::repeat_n(kept, c.len_utf16())
        })
        .take(128)
        .collect();
    if digits.first() == Some(&b'#') {
        digits.remove(0);
    }
    for c in &mut digits {
        if *c == b'#' {
            *c = b'0';
        }
    }
    while digits.is_empty() || digits.len() % 3 != 0 {
        digits.push(b'0');
    }
    let third = digits.len() / 3;
    let part = |i: usize| &digits[third * i..third * (i + 1)];
    let mut skip = third.saturating_sub(8);
    while third - skip > 2 && (0..3).all(|i| part(i)[skip] == b'0') {
        skip += 1;
    }
    let c: [u8; 3] = std::array::from_fn(|i| {
        part(i)[skip..].iter().take(2).fold(0, |v, &d| v * 16 + hex_digit(d).unwrap_or(0))
    });
    Some(pack(c[0], c[1], c[2], 255))
}

/// A CSS colour as written, for tests and attributes.
pub fn parse_color(text: &str) -> Option<u32> {
    let values = parse_values(text);
    match items_of(&values)[..] {
        [v] => match value_color(v, &Env::default())? {
            Color::Value(c) => Some(c),
            Color::Current => None,
        },
        _ => None,
    }
}

// --- values ---------------------------------------------------------------------------------

fn items_of(values: &[Value]) -> Vec<&Value> {
    values.iter().filter(|v| v.kind != T::Space).collect()
}

/// The identifier a value is, lower-cased, or "".
fn word_of(v: &Value) -> String {
    if v.kind == T::Ident { v.text.to_ascii_lowercase() } else { String::new() }
}

fn pick<E: Copy>(word: &str, table: &[(&str, E)]) -> Option<E> {
    table.iter().find(|(k, _)| *k == word).map(|&(_, e)| e)
}

fn set<E>(target: &mut E, value: Option<E>) {
    if let Some(v) = value {
        *target = v;
    }
}

#[derive(Clone, Copy)]
struct Units {
    em: f32,
    rem: f32,
    page_w: f32,
    page_h: f32,
    /// a number without a unit is px
    quirks: bool,
}

const PERCENT: u8 = 1;
const NEGATIVE: u8 = 2;
const AUTO: u8 = 4;

fn length(v: &Value, u: &Units, allow: u8) -> Option<Length> {
    let mut r = Length::default();
    match v.kind {
        T::Ident => return (allow & AUTO != 0 && v.text.eq_ignore_ascii_case("auto")).then_some(Length::AUTO),
        T::Percentage if allow & PERCENT != 0 => {
            r.value = v.number;
            r.percent = true;
        }
        T::Number if v.number == 0.0 || u.quirks => r.value = v.number,
        T::Dimension => {
            let scale = match v.text.to_ascii_lowercase().as_str() {
                "px" | "pt" => 1.0,
                "em" => u.em,
                "rem" => u.rem,
                "ex" | "ch" => u.em * 0.5,
                "pc" => 12.0,
                "in" => 72.0,
                "cm" => 72.0 / 2.54,
                "mm" => 72.0 / 25.4,
                "q" => 72.0 / 101.6,
                "vw" => u.page_w / 100.0,
                "vh" => u.page_h / 100.0,
                _ => return None,
            };
            r.value = v.number * scale;
        }
        _ => return None,
    }
    (r.value >= 0.0 || allow & NEGATIVE != 0).then_some(r)
}

fn font_size(v: &Value, u: &Units, parent: f32, medium: f32) -> Option<f32> {
    if v.kind == T::Ident {
        const SIZES: &[(&str, f32)] = &[
            ("xx-small", 0.6),
            ("x-small", 0.75),
            ("small", 8.0 / 9.0),
            ("medium", 1.0),
            ("large", 1.2),
            ("x-large", 1.5),
            ("xx-large", 2.0),
            ("xxx-large", 3.0),
        ];
        let word = word_of(v);
        return match word.as_str() {
            "smaller" => Some(parent / 1.2),
            "larger" => Some(parent * 1.2),
            _ => pick(&word, SIZES).map(|factor| medium * factor),
        };
    }
    let l = length(v, &Units { em: parent, ..*u }, PERCENT)?;
    Some(if l.percent { parent * l.value / 100.0 } else { l.value })
}

fn font_weight(v: &Value, parent: u16) -> Option<u16> {
    if v.kind == T::Number {
        return (1.0..=1000.0).contains(&v.number).then_some(v.number as u16);
    }
    Some(match word_of(v).as_str() {
        "normal" => 400,
        "bold" => 700,
        "bolder" => match parent {
            ..350 => 400,
            350..550 => 700,
            _ => parent.max(900),
        },
        "lighter" => match parent {
            ..100 => parent,
            100..550 => 100,
            550..750 => 400,
            _ => 700,
        },
        _ => return None,
    })
}

/// A comma separated list of names, each a string or some identifiers.
fn font_family(values: &[Value]) -> Option<String> {
    let mut names = Vec::new();
    for part in values.split(|v| v.kind == T::Comma) {
        let mut name = String::new();
        let mut quoted = false;
        for v in part.iter().filter(|v| v.kind != T::Space) {
            if quoted || (v.kind != T::Ident && !(v.kind == T::String && name.is_empty())) {
                return None;
            }
            quoted = v.kind == T::String;
            if !name.is_empty() {
                name.push(' ');
            }
            name += &v.text;
        }
        if name.is_empty() {
            return None;
        }
        names.push(name);
    }
    Some(names.join(", "))
}

struct FontShorthand<'a> {
    italic: bool,
    small_caps: bool,
    weight: u16,
    size: &'a Value,
    family: String,
}

fn font_shorthand<'a>(values: &'a [Value], u: &Units, parent_weight: u16) -> Option<FontShorthand<'a>> {
    let (mut italic, mut small_caps, mut weight) = (false, false, 400);
    let mut i = 0;
    let n = values.len();
    let spaces = |i: &mut usize| {
        while *i < n && values[*i].kind == T::Space {
            *i += 1;
        }
    };
    loop {
        spaces(&mut i);
        let v = values.get(i)?;
        let word = word_of(v);
        if word == "italic" || word == "oblique" {
            italic = true;
        } else if word == "small-caps" {
            small_caps = true;
        } else if word == "normal" || word.contains("condensed") || word.contains("expanded") {
        } else if (v.kind == T::Number && v.number >= 1.0) || matches!(word.as_str(), "bold" | "bolder" | "lighter") {
            weight = font_weight(v, parent_weight)?;
        } else {
            break;
        }
        i += 1;
    }
    let size = &values[i];
    font_size(size, u, 12.0, 12.0)?;
    i += 1;
    spaces(&mut i);
    if values.get(i)?.delim('/') {
        // The line height, which is Options'.
        i += 1;
        spaces(&mut i);
        values.get(i)?;
        i += 1;
        spaces(&mut i);
    }
    let family = font_family(values.get(i..)?)?;
    Some(FontShorthand { italic, small_caps, weight, size, family })
}

// --- applying a declaration -----------------------------------------------------------------

struct Working {
    s: Style,
    /// which border colours are currentcolor
    border_current: [bool; 4],
    background_current: bool,
}

struct Context<'a> {
    env: &'a Env,
    parent: &'a Style,
    initial: &'a Style,
    units: Units,
}

/// inherit / initial / unset: `from` has the values to take.
fn take(prop: Prop, from: &Style, w: &mut Working) {
    let s = &mut w.s;
    let (first, last) = match prop {
        Prop::MarginSide(i)
        | Prop::PaddingSide(i)
        | Prop::BorderSide(i)
        | Prop::BorderSideWidth(i)
        | Prop::BorderSideStyle(i)
        | Prop::BorderSideColor(i) => (i, i),
        _ => (0, 3),
    };
    let mut border = |width: bool, style: bool, color: bool| {
        for i in first..=last {
            if width {
                s.border_width[i] = from.border_width[i];
            }
            if style {
                s.border_style[i] = from.border_style[i];
            }
            if color {
                s.border_color[i] = from.border_color[i];
                w.border_current[i] = false;
            }
        }
    };
    match prop {
        Prop::Color => s.color = from.color,
        Prop::FontSize => s.font_size = from.font_size,
        Prop::Font => {
            s.italic = from.italic;
            s.small_caps = from.small_caps;
            s.weight = from.weight;
            s.family.clone_from(&from.family);
        }
        Prop::FontFamily => s.family.clone_from(&from.family),
        Prop::FontWeight => s.weight = from.weight,
        Prop::FontStyle => s.italic = from.italic,
        Prop::FontVariant => s.small_caps = from.small_caps,
        Prop::TextDecoration => s.decoration = from.decoration,
        Prop::TextAlign => s.align = from.align,
        Prop::TextIndent => s.text_indent = from.text_indent,
        Prop::TextTransform => s.transform = from.transform,
        Prop::WhiteSpace => s.white_space = from.white_space,
        Prop::LetterSpacing => s.letter_spacing = from.letter_spacing,
        Prop::WordSpacing => s.word_spacing = from.word_spacing,
        Prop::Visibility => s.visible = from.visible,
        Prop::ListStyle | Prop::ListStyleType => s.list_type = from.list_type,
        Prop::Display => s.display = from.display,
        Prop::VerticalAlign => s.valign = from.valign,
        Prop::BackgroundColor | Prop::Background => {
            s.background = from.background;
            w.background_current = false;
        }
        Prop::Margin | Prop::MarginSide(_) => s.margin[first..=last].copy_from_slice(&from.margin[first..=last]),
        Prop::Padding | Prop::PaddingSide(_) => s.padding[first..=last].copy_from_slice(&from.padding[first..=last]),
        Prop::Width => s.width = from.width,
        Prop::Height => s.height = from.height,
        Prop::Border | Prop::BorderSide(_) => border(true, true, true),
        Prop::BorderWidth | Prop::BorderSideWidth(_) => border(true, false, false),
        Prop::BorderStyle | Prop::BorderSideStyle(_) => border(false, true, false),
        Prop::BorderColor | Prop::BorderSideColor(_) => border(false, false, true),
        Prop::BorderSpacing => s.border_spacing = from.border_spacing,
        Prop::BreakBefore => s.break_before = from.break_before,
        Prop::BreakAfter => s.break_after = from.break_after,
        Prop::BreakInside => s.break_inside = from.break_inside,
        Prop::MaxWidth => s.max_width = from.max_width,
        Prop::Orphans => s.orphans = from.orphans,
        Prop::Widows => s.widows = from.widows,
        Prop::BorderCollapse => s.border_collapse = from.border_collapse,
    }
}

fn inherited(p: Prop) -> bool {
    matches!(
        p,
        Prop::Color
            | Prop::FontSize
            | Prop::Font
            | Prop::FontFamily
            | Prop::FontWeight
            | Prop::FontStyle
            | Prop::FontVariant
            | Prop::TextAlign
            | Prop::TextIndent
            | Prop::TextTransform
            | Prop::WhiteSpace
            | Prop::LetterSpacing
            | Prop::WordSpacing
            | Prop::Visibility
            | Prop::ListStyle
            | Prop::ListStyleType
            | Prop::BorderSpacing
            | Prop::Orphans
            | Prop::Widows
            | Prop::BorderCollapse
    )
}

fn border_width_value(v: &Value, u: &Units) -> Option<f32> {
    if v.kind == T::Ident {
        return pick(&word_of(v), &[("thin", 1.0), ("medium", 3.0), ("thick", 5.0)]);
    }
    length(v, u, 0).map(|l| l.value)
}

fn border_style_value(v: &Value) -> Option<BorderStyle> {
    use BorderStyle::*;
    const STYLES: &[(&str, BorderStyle)] = &[
        ("none", None),
        ("hidden", None),
        ("solid", Solid),
        ("dashed", Dashed),
        ("dotted", Dotted),
        ("double", Double),
        ("groove", Solid),
        ("ridge", Solid),
        ("inset", Solid),
        ("outset", Solid),
    ];
    pick(&word_of(v), STYLES)
}

fn set_border_color(w: &mut Working, side: usize, color: Color) {
    w.border_current[side] = matches!(color, Color::Current);
    w.s.border_color[side] = match color {
        Color::Value(c) => c,
        Color::Current => 0,
    };
}

/// border and border-<side>: a width, a style and a colour in any order.
fn apply_border(items: &[&Value], c: &Context, sides: std::ops::RangeInclusive<usize>, w: &mut Working) {
    if items.is_empty() || items.len() > 3 {
        return;
    }
    let (mut width, mut style, mut color) = (None, None, None);
    for v in items {
        if style.is_none()
            && let Some(s) = border_style_value(v)
        {
            style = Some(s);
        } else if width.is_none()
            && let Some(x) = border_width_value(v, &c.units)
        {
            width = Some(x);
        } else if color.is_none()
            && let Some(x) = value_color(v, c.env)
        {
            color = Some(x);
        } else {
            return;
        }
    }
    for i in sides {
        w.s.border_width[i] = width.unwrap_or(3.0);
        w.s.border_style[i] = style.unwrap_or_default();
        set_border_color(w, i, color.unwrap_or(Color::Current));
    }
}

/// The 1 to 4 values of margin, padding and border-width and their kin: which of them each
/// side takes.
fn boxed<V: Copy>(values: &[V]) -> [V; 4] {
    const INDEX: [[usize; 4]; 4] = [[0, 0, 0, 0], [0, 1, 0, 1], [0, 1, 2, 1], [0, 1, 2, 3]];
    INDEX[values.len() - 1].map(|i| values[i])
}

/// Every item as `read` has it, if there are 1 to `most` and all of them are good.
fn all<V>(items: &[&Value], most: usize, read: impl Fn(&Value) -> Option<V>) -> Option<Vec<V>> {
    if items.is_empty() || items.len() > most {
        return None;
    }
    items.iter().map(|v| read(v)).collect()
}

/// Color and font-size go first: other values are relative to them.
fn first_pass(p: Prop) -> bool {
    matches!(p, Prop::Color | Prop::FontSize)
}

const BREAKS: &[(&str, Break)] = &[
    ("auto", Break::Auto),
    ("always", Break::Always),
    ("page", Break::Always),
    ("left", Break::Always),
    ("right", Break::Always),
    ("avoid", Break::Avoid),
    ("avoid-page", Break::Avoid),
];

const LIST_TYPES: &[(&str, ListType)] = &[
    ("disc", ListType::Disc),
    ("circle", ListType::Circle),
    ("square", ListType::Square),
    ("decimal", ListType::Decimal),
    ("decimal-leading-zero", ListType::Decimal),
    ("lower-alpha", ListType::LowerAlpha),
    ("lower-latin", ListType::LowerAlpha),
    ("upper-alpha", ListType::UpperAlpha),
    ("upper-latin", ListType::UpperAlpha),
    ("lower-roman", ListType::LowerRoman),
    ("upper-roman", ListType::UpperRoman),
    ("none", ListType::None),
];

fn apply(d: &Decl, early: bool, c: &Context, w: &mut Working) {
    if d.prop != Prop::Font && first_pass(d.prop) != early {
        return;
    }
    let items = items_of(&d.value);
    let Some(&one) = items.first() else { return };
    let single = items.len() == 1;
    let word = if single { word_of(one) } else { String::new() };

    if matches!(word.as_str(), "inherit" | "initial" | "unset" | "revert") {
        let from_parent = word == "inherit" || (word != "initial" && inherited(d.prop));
        let from = if from_parent { c.parent } else { c.initial };
        if d.prop == Prop::Font && early {
            w.s.font_size = from.font_size;
        } else {
            take(d.prop, from, w);
            if !from_parent {
                match d.prop {
                    Prop::Border | Prop::BorderColor => w.border_current = [true; 4],
                    Prop::BorderSide(i) | Prop::BorderSideColor(i) => w.border_current[i] = true,
                    _ => {}
                }
            }
        }
        return;
    }

    let u = &c.units;
    match d.prop {
        Prop::Color => {
            if single && let Some(color) = value_color(one, c.env) {
                w.s.color = match color {
                    Color::Value(v) => v,
                    Color::Current => c.parent.color,
                };
            }
        }
        Prop::FontSize => {
            if single {
                set(&mut w.s.font_size, font_size(one, u, c.parent.font_size, c.env.font_px));
            }
        }
        Prop::Font => {
            let Some(f) = font_shorthand(&d.value, u, c.parent.weight) else { return };
            if early {
                set(&mut w.s.font_size, font_size(f.size, u, c.parent.font_size, c.env.font_px));
            } else {
                w.s.italic = f.italic;
                w.s.small_caps = f.small_caps;
                w.s.weight = f.weight;
                w.s.family = f.family;
            }
        }
        Prop::FontFamily => set(&mut w.s.family, font_family(&d.value)),
        Prop::FontWeight => {
            if single {
                set(&mut w.s.weight, font_weight(one, c.parent.weight));
            }
        }
        Prop::FontStyle => {
            let first = word_of(one);
            if single && first == "normal" {
                w.s.italic = false;
            } else if (single && first == "italic") || first == "oblique" {
                w.s.italic = true;
            }
        }
        Prop::FontVariant => match word.as_str() {
            "small-caps" => w.s.small_caps = true,
            "normal" | "none" => w.s.small_caps = false,
            _ => {}
        },
        Prop::TextDecoration => {
            let mut lines = 0;
            for v in &items {
                match word_of(v).as_str() {
                    "underline" => lines |= UNDERLINE,
                    "line-through" => lines |= LINE_THROUGH,
                    "overline" => lines |= OVERLINE,
                    "none" | "blink" | "solid" | "double" | "dotted" | "dashed" | "wavy" => {}
                    _ if value_color(v, c.env).is_some() => {}
                    _ => return,
                }
            }
            w.s.decoration = lines;
        }
        Prop::TextAlign => {
            const ALIGNS: &[(&str, Align)] = &[
                ("left", Align::Left),
                ("right", Align::Right),
                ("center", Align::Center),
                ("justify", Align::Justify),
                ("start", Align::Start),
                ("end", Align::Right),
            ];
            set(&mut w.s.align, pick(&word, ALIGNS));
        }
        Prop::TextIndent => {
            if single {
                set(&mut w.s.text_indent, length(one, u, PERCENT | NEGATIVE));
            }
        }
        Prop::TextTransform => {
            const TRANSFORMS: &[(&str, Transform)] = &[
                ("none", Transform::None),
                ("capitalize", Transform::Capitalize),
                ("uppercase", Transform::Uppercase),
                ("lowercase", Transform::Lowercase),
            ];
            set(&mut w.s.transform, pick(&word, TRANSFORMS));
        }
        Prop::WhiteSpace => {
            const SPACES: &[(&str, WhiteSpace)] = &[
                ("normal", WhiteSpace::Normal),
                ("nowrap", WhiteSpace::NoWrap),
                ("pre", WhiteSpace::Pre),
                ("pre-wrap", WhiteSpace::PreWrap),
                ("break-spaces", WhiteSpace::PreWrap),
                ("pre-line", WhiteSpace::PreLine),
            ];
            set(&mut w.s.white_space, pick(&word, SPACES));
        }
        Prop::LetterSpacing | Prop::WordSpacing => {
            let value = if word == "normal" {
                Some(0.0)
            } else if single {
                length(one, u, NEGATIVE).map(|l| l.value)
            } else {
                None
            };
            let target =
                if d.prop == Prop::LetterSpacing { &mut w.s.letter_spacing } else { &mut w.s.word_spacing };
            set(target, value);
        }
        Prop::Visibility => match word.as_str() {
            "visible" => w.s.visible = true,
            "hidden" | "collapse" => w.s.visible = false,
            _ => {}
        },
        Prop::ListStyleType => set(&mut w.s.list_type, pick(&word, LIST_TYPES)),
        Prop::ListStyle => {
            let (mut kind, mut none) = (None, false);
            for v in &items {
                let k = word_of(v);
                if k == "none" {
                    none = true;
                } else if k == "inside" || k == "outside" || v.kind == T::Url {
                } else if kind.is_none() && pick(&k, LIST_TYPES).is_some() {
                    kind = pick(&k, LIST_TYPES);
                } else {
                    return;
                }
            }
            w.s.list_type = kind.unwrap_or(if none { ListType::None } else { ListType::Disc });
        }
        Prop::Display => {
            const DISPLAYS: &[(&str, Display)] = &[
                ("none", Display::None),
                ("inline", Display::Inline),
                ("block", Display::Block),
                ("list-item", Display::ListItem),
                ("inline-block", Display::Inline),
                ("inline-flex", Display::Inline),
                ("inline-grid", Display::Inline),
                ("inline-table", Display::Inline),
                ("contents", Display::Inline),
                ("flex", Display::Block),
                ("grid", Display::Block),
                ("flow-root", Display::Block),
                // The table values come from the default sheet alone, which is read through
                // here too.
                ("table", Display::Table),
                ("table-row-group", Display::RowGroup),
                ("table-row", Display::Row),
                ("table-cell", Display::Cell),
                ("table-caption", Display::Caption),
                ("table-column", Display::Column),
                ("table-column-group", Display::ColumnGroup),
            ];
            set(&mut w.s.display, pick(&word, DISPLAYS));
        }
        Prop::VerticalAlign => {
            const ALIGNS: &[(&str, VAlign)] = &[
                ("baseline", VAlign::Baseline),
                ("sub", VAlign::Sub),
                ("super", VAlign::Super),
                ("top", VAlign::Top),
                ("middle", VAlign::Middle),
                ("bottom", VAlign::Bottom),
                ("text-top", VAlign::Top),
                ("text-bottom", VAlign::Bottom),
            ];
            match pick(&word, ALIGNS) {
                Some(v) => w.s.valign = v,
                // A shift by a length is valid and has no place here.
                None if single && length(one, u, PERCENT | NEGATIVE).is_some() => w.s.valign = VAlign::Baseline,
                None => {}
            }
        }
        Prop::BackgroundColor | Prop::Background => {
            let color = items.iter().find_map(|v| value_color(v, c.env));
            if d.prop == Prop::BackgroundColor && !(single && color.is_some()) {
                return;
            }
            // The shorthand without a colour (an image, "none") resets it.
            w.background_current = matches!(color, Some(Color::Current));
            w.s.background = color.map(|c| match c {
                Color::Value(v) => v,
                Color::Current => 0,
            });
        }
        Prop::Margin | Prop::Padding => {
            let margin = d.prop == Prop::Margin;
            let allow = if margin { PERCENT | NEGATIVE | AUTO } else { PERCENT };
            if let Some(l) = all(&items, 4, |v| length(v, u, allow)) {
                *(if margin { &mut w.s.margin } else { &mut w.s.padding }) = boxed(&l);
            }
        }
        Prop::MarginSide(side) => {
            if single {
                set(&mut w.s.margin[side], length(one, u, PERCENT | NEGATIVE | AUTO));
            }
        }
        Prop::PaddingSide(side) => {
            if single {
                set(&mut w.s.padding[side], length(one, u, PERCENT));
            }
        }
        Prop::Width => {
            if single {
                set(&mut w.s.width, length(one, u, PERCENT | AUTO));
            }
        }
        Prop::Height => {
            if single {
                set(&mut w.s.height, length(one, u, PERCENT | AUTO));
            }
        }
        Prop::Border => apply_border(&items, c, 0..=3, w),
        Prop::BorderSide(side) => apply_border(&items, c, side..=side, w),
        Prop::BorderWidth => {
            if let Some(v) = all(&items, 4, |v| border_width_value(v, u)) {
                w.s.border_width = boxed(&v);
            }
        }
        Prop::BorderSideWidth(side) => {
            if single {
                set(&mut w.s.border_width[side], border_width_value(one, u));
            }
        }
        Prop::BorderStyle => {
            if let Some(v) = all(&items, 4, border_style_value) {
                w.s.border_style = boxed(&v);
            }
        }
        Prop::BorderSideStyle(side) => {
            if single {
                set(&mut w.s.border_style[side], border_style_value(one));
            }
        }
        Prop::BorderColor => {
            if let Some(v) = all(&items, 4, |v| value_color(v, c.env)) {
                for (side, color) in boxed(&v).into_iter().enumerate() {
                    set_border_color(w, side, color);
                }
            }
        }
        Prop::BorderSideColor(side) => {
            if single && let Some(color) = value_color(one, c.env) {
                set_border_color(w, side, color);
            }
        }
        Prop::BorderSpacing => {
            if items.len() <= 2 {
                set(&mut w.s.border_spacing, length(one, u, 0).map(|l| l.value));
            }
        }
        Prop::BreakBefore => set(&mut w.s.break_before, pick(&word, BREAKS)),
        Prop::BreakAfter => set(&mut w.s.break_after, pick(&word, BREAKS)),
        Prop::BreakInside => {
            set(&mut w.s.break_inside, pick(&word, BREAKS).filter(|&b| b != Break::Always));
        }
        Prop::MaxWidth => {
            if word == "none" {
                w.s.max_width = Length::AUTO;
            } else if single {
                set(&mut w.s.max_width, length(one, u, PERCENT));
            }
        }
        Prop::Orphans | Prop::Widows => {
            // A positive whole number.
            if single && one.kind == T::Number && one.integer && one.number >= 1.0 {
                let n = one.number.min(100.0) as u8;
                if d.prop == Prop::Orphans {
                    w.s.orphans = n;
                } else {
                    w.s.widows = n;
                }
            }
        }
        Prop::BorderCollapse => {
            if word == "collapse" || word == "separate" {
                w.s.border_collapse = word == "collapse";
            }
        }
    }
}

// --- presentational attributes --------------------------------------------------------------

fn hint(out: &mut Vec<Decl>, prop: Prop, value: &str) {
    out.push(Decl { prop, important: false, value: parse_values(value) });
}

fn color_hint(out: &mut Vec<Decl>, prop: Prop, value: Option<&str>) {
    if let Some(c) = value.and_then(legacy_color) {
        let [r, g, b, _] = c.to_le_bytes();
        hint(out, prop, &format!("#{r:02x}{g:02x}{b:02x}"));
    }
}

/// HTML's "rules for parsing dimension values": "120", "50%", "10.5px".
fn dimension_attr(value: Option<&str>, ignore_zero: bool) -> Option<String> {
    let s = value?.trim_start_matches(is_attr_space);
    let b = s.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut end = digits(0);
    if end == 0 || end > 7 {
        return None;
    }
    if b.get(end) == Some(&b'.') && b.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1 + digits(end + 1);
    }
    let number = &s[..end];
    if ignore_zero && number.bytes().all(|c| c == b'0' || c == b'.') {
        return None;
    }
    Some(format!("{number}{}", if b.get(end) == Some(&b'%') { "%" } else { "px" }))
}

fn hints(dom: &Dom, node: NodeId) -> Vec<Decl> {
    let mut out = Vec::new();
    let e = &dom.nodes[node];
    if e.ns != Ns::Html {
        return out;
    }
    let tag = e.name.as_str();
    let cell = matches!(tag, "td" | "th");
    let table_part = cell || matches!(tag, "thead" | "tbody" | "tfoot" | "tr" | "col");
    if (table_part || matches!(tag, "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "caption" | "colgroup"))
        && let Some(a) = e.attr("align")
    {
        match a.to_ascii_lowercase().as_str() {
            v @ ("left" | "right" | "center" | "justify") => hint(&mut out, Prop::TextAlign, v),
            "middle" => hint(&mut out, Prop::TextAlign, "center"),
            _ => {}
        }
    }
    if table_part && let Some(a) = e.attr("valign") {
        let v = a.to_ascii_lowercase();
        if matches!(v.as_str(), "top" | "middle" | "bottom" | "baseline") {
            hint(&mut out, Prop::VerticalAlign, &v);
        }
    }
    if table_part || tag == "body" || tag == "table" {
        color_hint(&mut out, Prop::BackgroundColor, e.attr("bgcolor"));
    }
    if tag == "body" {
        color_hint(&mut out, Prop::Color, e.attr("text"));
    }
    if tag == "font" {
        color_hint(&mut out, Prop::Color, e.attr("color"));
        if let Some(face) = e.attr("face") {
            hint(&mut out, Prop::FontFamily, face);
        }
        if let Some(size) = e.attr("size") {
            let mut s = size.trim_start_matches(is_attr_space);
            let sign = s.chars().next().filter(|c| matches!(c, '+' | '-'));
            if sign.is_some() {
                s = &s[1..];
            }
            let digits = s.bytes().take_while(u8::is_ascii_digit);
            if s.starts_with(|c: char| c.is_ascii_digit()) {
                let n = digits.fold(0i32, |n, d| (n * 10 + i32::from(d - b'0')).min(100));
                let n = match sign {
                    Some('+') => 3 + n,
                    Some(_) => 3 - n,
                    None => n,
                };
                const SIZES: [&str; 7] = ["x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"];
                hint(&mut out, Prop::FontSize, SIZES[(n.clamp(1, 7) - 1) as usize]);
            }
        }
    }
    let table_like = cell || tag == "table";
    if (table_like || matches!(tag, "img" | "col" | "hr"))
        && let Some(v) = dimension_attr(e.attr("width"), table_like)
    {
        hint(&mut out, Prop::Width, &v);
    }
    if (table_like || tag == "img" || tag == "tr")
        && let Some(v) = dimension_attr(e.attr("height"), table_like)
    {
        hint(&mut out, Prop::Height, &v);
    }
    if tag == "hr" {
        color_hint(&mut out, Prop::Color, e.attr("color"));
        if let Some(v) = dimension_attr(e.attr("size"), true) {
            hint(&mut out, Prop::Height, &v);
        }
    }
    if tag == "table" {
        if let Some(border) = e.attr("border") {
            let width = dimension_attr(Some(border), false).unwrap_or_else(|| "1px".into());
            hint(&mut out, Prop::BorderWidth, &width);
            hint(&mut out, Prop::BorderStyle, "solid");
        }
        if let Some(v) = dimension_attr(e.attr("cellspacing"), false) {
            hint(&mut out, Prop::BorderSpacing, &v);
        }
    }
    if cell {
        let table = std::iter::successors(e.parent, |&p| dom.nodes[p].parent)
            .map(|p| &dom.nodes[p])
            .find(|p| p.kind == Kind::Element && p.name == "table");
        if let Some(table) = table {
            let zero = |v| dimension_attr(Some(v), false).is_some() && dimension_attr(Some(v), true).is_none();
            if table.attr("border").is_some_and(|v| !zero(v)) {
                hint(&mut out, Prop::BorderWidth, "1px");
                hint(&mut out, Prop::BorderStyle, "solid");
            }
            if let Some(v) = dimension_attr(table.attr("cellpadding"), false) {
                hint(&mut out, Prop::Padding, &v);
            }
        }
        if e.attr("nowrap").is_some() {
            hint(&mut out, Prop::WhiteSpace, "nowrap");
        }
    }
    if matches!(tag, "ol" | "ul" | "li")
        && let Some(a) = e.attr("type")
    {
        let numbered = pick(a, &[("1", "decimal"), ("a", "lower-alpha"), ("A", "upper-alpha"), ("i", "lower-roman"),
            ("I", "upper-roman")]);
        let v = a.to_ascii_lowercase();
        match numbered {
            Some(kind) if tag != "ul" => hint(&mut out, Prop::ListStyleType, kind),
            _ if tag != "ol" && matches!(v.as_str(), "disc" | "circle" | "square" | "none") => {
                hint(&mut out, Prop::ListStyleType, &v);
            }
            _ => {}
        }
    }
    out
}

// --- media queries --------------------------------------------------------------------------

/// One feature in parentheses. None voids the whole query.
fn media_feature(paren: &Value, env: &Env) -> Option<bool> {
    let [name, colon, value] = items_of(&paren.children)[..] else { return None };
    if name.kind != T::Ident || colon.kind != T::Colon {
        return None;
    }
    let name = word_of(name);
    if name == "orientation" {
        let portrait = env.page_h >= env.page_w;
        return match word_of(value).as_str() {
            "portrait" => Some(portrait),
            "landscape" => Some(!portrait),
            _ => None,
        };
    }
    let u = Units { em: env.font_px, rem: env.font_px, page_w: env.page_w, page_h: env.page_h, quirks: false };
    let v = length(value, &u, 0)?.value;
    Some(match name.as_str() {
        "width" => env.page_w == v,
        "min-width" => env.page_w >= v,
        "max-width" => env.page_w <= v,
        "height" => env.page_h == v,
        "min-height" => env.page_h >= v,
        "max-height" => env.page_h <= v,
        _ => return None,
    })
}

fn media_query(q: &[&Value], env: &Env) -> Option<bool> {
    let mut rest = q;
    let mut negated = false;
    if let Some((first, tail)) = rest.split_first()
        && matches!(word_of(first).as_str(), "not" | "only")
    {
        negated = word_of(first) == "not";
        rest = tail;
    }
    let (first, mut rest) = rest.split_first()?;
    let mut result = match first.kind {
        T::Ident => matches!(word_of(first).as_str(), "all" | "screen"),
        T::Paren => media_feature(first, env)?,
        _ => return None,
    };
    while !rest.is_empty() {
        let [and, paren, tail @ ..] = rest else { return None };
        if word_of(and) != "and" || paren.kind != T::Paren {
            return None;
        }
        let feature = media_feature(paren, env)?;
        result = result && feature;
        rest = tail;
    }
    Some(result != negated)
}

fn media_matches(list: &[Value], env: &Env) -> bool {
    items_of(list).is_empty()
        || list.split(|v| v.kind == T::Comma).any(|query| media_query(&items_of(query), env) == Some(true))
}

// --- sheets ---------------------------------------------------------------------------------

struct CompiledRule {
    selectors: Vec<Selector>,
    decls: Vec<Decl>,
    /// of its first declaration
    order: u32,
}

#[derive(Default)]
struct Sheet {
    rules: Vec<CompiledRule>,
    next: u32,
}

impl Sheet {
    fn add(&mut self, rules: Vec<Rule>, env: &Env) {
        for r in rules {
            if r.at {
                if r.name == "media"
                    && let Some(block) = &r.block
                    && media_matches(&r.prelude, env)
                {
                    self.add(parse_rules(block, false), env);
                }
                continue;
            }
            let Some(selectors) = parse_selector_list(&r.prelude) else { continue };
            let decls = compile(parse_declarations(r.block.as_deref().unwrap_or_default()));
            if decls.is_empty() {
                continue;
            }
            let order = self.next;
            self.next += decls.len() as u32;
            self.rules.push(CompiledRule { selectors, decls, order });
        }
    }
}

/// The cascade's origin and importance.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Default,
    Hint,
    Author,
    Inline,
    Important,
    InlineImportant,
}

struct Candidate<'a> {
    key: (Layer, u32, u32),
    decl: &'a Decl,
}

fn inherit_from(parent: &Style) -> Style {
    Style {
        family: parent.family.clone(),
        font_size: parent.font_size,
        weight: parent.weight,
        italic: parent.italic,
        small_caps: parent.small_caps,
        visible: parent.visible,
        color: parent.color,
        letter_spacing: parent.letter_spacing,
        word_spacing: parent.word_spacing,
        border_spacing: parent.border_spacing,
        text_indent: parent.text_indent,
        align: parent.align,
        white_space: parent.white_space,
        transform: parent.transform,
        list_type: parent.list_type,
        orphans: parent.orphans,
        widows: parent.widows,
        border_collapse: parent.border_collapse,
        ..Style::default()
    }
}

/// Every `<style>`, in document order.
fn author_sheet(dom: &Dom, env: &Env) -> Sheet {
    let mut sheet = Sheet::default();
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        let n = &dom.nodes[i];
        // The next sibling is pushed first, so that the children come before it.
        stack.extend(n.next);
        if n.kind == Kind::Fragment {
            continue;
        }
        if n.kind == Kind::Element && n.name == "style" && n.ns != Ns::MathMl {
            let css = n.attr("type").is_none_or(|t| t.is_empty() || t.eq_ignore_ascii_case("text/css"));
            if css && n.attr("media").is_none_or(|m| media_matches(&parse_values(m), env)) {
                let text: String = dom
                    .children(i)
                    .filter(|&c| dom.nodes[c].kind == Kind::Text)
                    .map(|c| dom.nodes[c].data.as_str())
                    .collect();
                sheet.add(parse_rules(&parse_values(&text), true), env);
            }
            continue;
        }
        stack.extend(n.first_child);
    }
    sheet
}

/// One style for every node of `dom`, by its index. Only elements' are filled in: text takes
/// its parent's.
pub fn compute(dom: &Dom, env: &Env) -> Vec<Style> {
    let mut out = vec![Style::default(); dom.nodes.len()];
    if dom.nodes.is_empty() {
        return out;
    }
    let mut defaults = Sheet::default();
    defaults.add(parse_rules(&parse_values(DEFAULT_SHEET), true), env);
    let author = author_sheet(dom, env);
    let initial = Style { font_size: env.font_px, color: env.text, ..Style::default() };

    let mut matcher = Matcher::new(dom);
    let mut rem = env.font_px;
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        let n = &dom.nodes[i];
        if n.kind == Kind::Fragment {
            continue;
        }
        stack.extend(dom.children(i));
        if n.kind != Kind::Element {
            continue;
        }

        let parent_element = n.parent.filter(|&p| dom.nodes[p].kind == Kind::Element);
        let parent = parent_element.map_or(&initial, |p| &out[p]);

        let attrs = hints(dom, i);
        let inline = n.attr("style").map_or_else(Vec::new, |s| compile(parse_declarations(&parse_values(s))));
        let mut found: Vec<Candidate> = Vec::new();
        for (sheet, normal, important) in
            [(&defaults, Layer::Default, Layer::Default), (&author, Layer::Author, Layer::Important)]
        {
            for r in &sheet.rules {
                let best = r.selectors.iter().fold(None, |best, s| {
                    if best < Some(s.specificity) && matcher.matches(s, i) { Some(s.specificity) } else { best }
                });
                let Some(best) = best else { continue };
                for (order, decl) in (r.order..).zip(&r.decls) {
                    let layer = if decl.important { important } else { normal };
                    found.push(Candidate { key: (layer, best, order), decl });
                }
            }
        }
        found.extend((0..).zip(&attrs).map(|(order, decl)| Candidate { key: (Layer::Hint, 0, order), decl }));
        found.extend((0..).zip(&inline).map(|(order, decl)| {
            let layer = if decl.important { Layer::InlineImportant } else { Layer::Inline };
            Candidate { key: (layer, 0, order), decl }
        }));
        found.sort_unstable_by_key(|c| c.key);

        let mut w = Working { s: inherit_from(parent), border_current: [true; 4], background_current: false };
        let units = Units {
            em: parent.font_size,
            rem,
            page_w: env.page_w,
            page_h: env.page_h,
            quirks: dom.quirks,
        };
        let mut context = Context { env, parent, initial: &initial, units };
        for c in &found {
            apply(c.decl, true, &context, &mut w);
        }
        context.units.em = w.s.font_size;
        let mut default_display = Display::Inline;
        for c in &found {
            apply(c.decl, false, &context, &mut w);
            if c.key.0 == Layer::Default && c.decl.prop == Prop::Display {
                default_display = w.s.display;
            }
        }

        let mut s = w.s;
        // A table's parts stay what they are, unless not shown at all.
        if default_display >= Display::Table && s.display != Display::None {
            s.display = default_display;
        }
        s.lines = parent.lines | s.decoration;
        for side in 0..4 {
            if s.border_style[side] == BorderStyle::None {
                s.border_width[side] = 0.0;
            }
            if w.border_current[side] {
                s.border_color[side] = s.color;
            }
        }
        if w.background_current {
            s.background = Some(s.color);
        }
        s.background = s.background.filter(|&c| c >> 24 != 0);

        if n.ns == Ns::Html && n.name == "html" && parent_element.is_none() {
            rem = s.font_size;
        }
        out[i] = s;
    }
    out
}
