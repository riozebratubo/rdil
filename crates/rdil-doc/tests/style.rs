//! tests/css-cascade/cases.txt against rdil-doc's style, as DIL's
//! tests/css-cascade/cascade_test.cpp runs it, hostile inputs included.
//!
//!   cargo test -p rdil-doc --test style

use rdil_doc::html_tree::parse;
use rdil_doc::style::*;

const CASES: &str = include_str!("../../../from-dil/tests/css-cascade/cases.txt");

fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn len(l: Length) -> String {
    if l.is_auto { "auto".into() } else { num(l.value) + if l.percent { "%" } else { "" } }
}

fn color(c: u32) -> String {
    let [r, g, b, a] = c.to_le_bytes();
    format!("{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn border(s: &Style, side: usize) -> String {
    if s.border_width[side] == 0.0 {
        return "0".into();
    }
    let style = ["none", "solid", "dashed", "dotted", "double"][s.border_style[side] as usize];
    format!("{} {style} {}", num(s.border_width[side]), color(s.border_color[side]))
}

fn flag(b: bool) -> String {
    u8::from(b).to_string()
}

fn property(s: &Style, name: &str) -> String {
    let breaks = ["auto", "always", "avoid"];
    match name {
        "display" => ["inline", "block", "list-item", "none", "table", "row-group", "row", "cell", "caption", "column",
            "column-group"][s.display as usize].into(),
        "size" => num(s.font_size),
        "weight" => s.weight.to_string(),
        "italic" => flag(s.italic),
        "smallcaps" => flag(s.small_caps),
        "visible" => flag(s.visible),
        "family" => s.family.clone(),
        "color" => color(s.color),
        "bg" => s.background.map_or_else(|| "none".into(), color),
        "mt" => len(s.margin[TOP]),
        "mr" => len(s.margin[RIGHT]),
        "mb" => len(s.margin[BOTTOM]),
        "ml" => len(s.margin[LEFT]),
        "pl" => len(s.padding[LEFT]),
        "width" => len(s.width),
        "height" => len(s.height),
        "indent" => len(s.text_indent),
        "align" => ["start", "left", "right", "center", "justify"][s.align as usize].into(),
        "valign" => ["baseline", "sub", "super", "top", "middle", "bottom"][s.valign as usize].into(),
        "ws" => ["normal", "nowrap", "pre", "pre-wrap", "pre-line"][s.white_space as usize].into(),
        "transform" => ["none", "capitalize", "uppercase", "lowercase"][s.transform as usize].into(),
        "list" => ["disc", "circle", "square", "decimal", "lower-alpha", "upper-alpha", "lower-roman", "upper-roman",
            "none"][s.list_type as usize].into(),
        "ls" => num(s.letter_spacing),
        "wordspacing" => num(s.word_spacing),
        "spacing" => num(s.border_spacing),
        "before" => breaks[s.break_before as usize].into(),
        "after" => breaks[s.break_after as usize].into(),
        "inside" => breaks[s.break_inside as usize].into(),
        "btop" => border(s, TOP),
        "bbottom" => border(s, BOTTOM),
        "bleft" => border(s, LEFT),
        "lines" => [(UNDERLINE, "u"), (LINE_THROUGH, "l"), (OVERLINE, "o")]
            .iter()
            .filter(|(bit, _)| s.lines & bit != 0)
            .map(|&(_, c)| c)
            .collect(),
        _ => format!("?{name}"),
    }
}

#[test]
fn cases() {
    let mut cases: Vec<(&str, String, Vec<&str>)> = Vec::new();
    let mut expecting = false;
    for line in CASES.lines() {
        if let Some(name) = line.strip_prefix("== ") {
            cases.push((name, String::new(), Vec::new()));
            expecting = false;
            continue;
        }
        let Some(case) = cases.last_mut() else { continue };
        if line == "--" {
            expecting = true;
        } else if !expecting {
            case.1 += line;
            case.1.push('\n');
        } else if !line.is_empty() {
            case.2.push(line);
        }
    }

    let (mut checked, mut failed) = (0, Vec::new());
    for (name, markup, expect) in &cases {
        let dom = parse(markup.as_bytes());
        let styles = compute(&dom, &Env::default());
        for e in expect {
            let (id, rest) = e.split_once(':').expect("id: property=value");
            let node = dom.nodes.iter().position(|n| n.attr("id") == Some(id));
            for pair in rest.split(';') {
                let (prop, want) = pair.split_once('=').expect("property=value");
                let (prop, want) = (prop.trim(), want.trim());
                let got = node.map_or_else(|| "<no element>".into(), |n| property(&styles[n], prop));
                checked += 1;
                if got != want {
                    failed.push(format!("{name}: {id} {prop}: want \"{want}\", got \"{got}\""));
                }
            }
        }
    }
    println!("{} cases, {checked} values checked", cases.len());
    assert!(!cases.is_empty() && failed.is_empty(), "{}", failed.join("\n"));
}

/// Inputs that would recurse, loop or go quadratic in a careless reader. They only have to
/// finish.
#[test]
fn hostile() {
    let deep = "<div>".repeat(3000) + "<b>x</b>";
    let wide = "<i></i><b></b>".repeat(20000);
    let inputs = [
        format!("<style>{}</style><p>x", "{".repeat(100_000)),
        format!("<style>p{{a:{}}}</style><p style='{}'>x", "(".repeat(100_000), "[".repeat(100_000)),
        format!("<style>{}p{}{{margin:1px}}</style><p>x", ":not(".repeat(5000), ")".repeat(5000)),
        format!("<style>{}q{{margin:1px}} {}b{{margin:1px}}</style>{deep}", "div ".repeat(200), "div ~ ".repeat(50)),
        format!("<style>i:nth-of-type(2n){{margin:1px}} b:nth-last-child(3){{margin:1px}} i ~ i ~ q{{margin:1px}}</style>{wide}"),
        format!("<style>@media screen{{{}p{{margin:1px}}</style><p>x", "@media screen{".repeat(1000)),
        "<style>\\ @ # <!-- --> \"unclosed\n url( 'a' ) url(a b) /* never closed</style><p style='margin:1e999999px;width:-0'>x".into(),
    ];
    for input in &inputs {
        compute(&parse(input.as_bytes()), &Env::default());
    }
    // Every byte in every place, a fixed pseudo-random walk.
    let alphabet = b"abp{}[]()<>:;,.#*+~=|^$!@%-_\\\"' \n0123456789/emnot\xc3\xa9";
    let mut seed = 1u32;
    for _ in 0..3000 {
        let junk: Vec<u8> = (0..120)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                alphabet[(seed >> 16) as usize % alphabet.len()]
            })
            .collect();
        let junk = String::from_utf8_lossy(&junk);
        let input = format!("<style>{junk}</style><p class=a style='{junk}'><b>x</b></p>");
        compute(&parse(input.as_bytes()), &Env::default());
    }
}
