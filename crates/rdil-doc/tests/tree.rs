//! web-platform-tests' tree construction files against html_tree, as DIL's
//! tests/html-parser/tree_test.cpp does, with the same cases left out. The files are not in
//! git (from-dil/tests/html-parser/fetch.py gets them); without them this does nothing.
//!
//!   cargo test -p rdil-doc --test tree -- --nocapture

use rdil_doc::html_dom::{Dom, Kind, NodeId, Ns};
use rdil_doc::html_tree::{parse, parse_fragment};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/tests/html-parser/wpt-resources");

#[derive(Default)]
struct Case {
    data: String,
    context: String,
    expected: String,
    script_on: bool,
}

fn read_cases(text: &str) -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    let mut section = "";
    let mut first_data = true;
    for line in text.split_terminator('\n') {
        if line == "#data" {
            out.push(Case::default());
            section = line;
            first_data = true;
            continue;
        }
        let Some(case) = out.last_mut() else { continue };
        if section != "#data" && line == "#script-on" {
            case.script_on = true;
        }
        if line == "#errors" || (section != "#data" && line.starts_with('#')) {
            section = line;
            continue;
        }
        match section {
            "#data" => {
                if !first_data {
                    case.data.push('\n');
                }
                case.data.push_str(line);
                first_data = false;
            }
            "#document-fragment" => line.clone_into(&mut case.context),
            "#document" => {
                case.expected.push_str(line);
                case.expected.push('\n');
            }
            _ => {}
        }
    }
    // The blank line between tests is not part of the tree.
    for case in &mut out {
        while case.expected.ends_with("\n\n") {
            case.expected.pop();
        }
    }
    out
}

fn dump(dom: &Dom, id: NodeId, depth: usize, out: &mut String) {
    let n = &dom.nodes[id];
    let pad = format!("| {}", "  ".repeat(depth));
    match n.kind {
        Kind::Doctype => {
            out.push_str(&format!("{pad}<!DOCTYPE {}", n.name));
            let (public, system) = (n.attr("public").unwrap_or(""), n.attr("system").unwrap_or(""));
            if !public.is_empty() || !system.is_empty() {
                out.push_str(&format!(" \"{public}\" \"{system}\""));
            }
            out.push_str(">\n");
            return;
        }
        Kind::Comment => {
            out.push_str(&format!("{pad}<!-- {} -->\n", n.data));
            return;
        }
        Kind::Text => {
            out.push_str(&format!("{pad}\"{}\"\n", n.data));
            return;
        }
        Kind::Fragment => out.push_str(&format!("{pad}content\n")),
        Kind::Element => {
            let ns = match n.ns {
                Ns::Svg => "svg ",
                Ns::MathMl => "math ",
                Ns::Html => "",
            };
            out.push_str(&format!("{pad}<{ns}{}>\n", n.name));
            const NAMESPACED: [&str; 10] = [
                "xlink:actuate", "xlink:arcrole", "xlink:href", "xlink:role", "xlink:show", "xlink:title",
                "xlink:type", "xml:lang", "xml:space", "xmlns:xlink",
            ];
            let mut attrs: Vec<(String, &str)> = n
                .attrs
                .iter()
                .map(|a| {
                    let foreign = n.ns != Ns::Html && NAMESPACED.contains(&a.name.as_str());
                    let name = if foreign { a.name.replace(':', " ") } else { a.name.clone() };
                    (name, a.value.as_str())
                })
                .collect();
            attrs.sort();
            for (name, value) in attrs {
                out.push_str(&format!("{pad}  {name}=\"{value}\"\n"));
            }
        }
        Kind::Document => {}
    }
    let depth = if n.kind == Kind::Document { depth } else { depth + 1 };
    for c in dom.children(id) {
        dump(dom, c, depth, out);
    }
}

#[test]
fn web_platform_tree_tests() {
    let Ok(entries) = std::fs::read_dir(ROOT) else {
        println!("no {ROOT}: nothing run (from-dil/tests/html-parser/fetch.py)");
        return;
    };
    let mut files: Vec<_> = entries
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "dat"))
        .collect();
    files.sort();
    let (mut total, mut skipped, mut failures) = (0, 0, Vec::new());
    for file in files {
        let name = file.file_name().expect("a name").to_string_lossy().into_owned();
        let text = std::fs::read(&file).expect("a test file");
        for (i, c) in read_cases(&String::from_utf8_lossy(&text)).iter().enumerate() {
            // Processing instructions are read as comments, and <selectedcontent>'s copying
            // is the DOM's work.
            if c.script_on || c.data.contains("<?") || c.data.contains("<selectedcontent>") {
                skipped += 1;
                continue;
            }
            let mut got = String::new();
            if c.context.is_empty() {
                let dom = parse(c.data.as_bytes());
                if dom.xhtml {
                    skipped += 1;
                    continue;
                }
                dump(&dom, 0, 0, &mut got);
            } else {
                let (ns, context) = match c.context.split_once(' ') {
                    Some(("svg", n)) => (Ns::Svg, n),
                    Some(("math", n)) => (Ns::MathMl, n),
                    _ => (Ns::Html, c.context.as_str()),
                };
                let dom = parse_fragment(c.data.as_bytes(), ns, context);
                if let Some(root) = dom.nodes[0].first_child {
                    for n in dom.children(root) {
                        dump(&dom, n, 0, &mut got);
                    }
                }
            }
            if got != c.expected {
                // Known and left: <template> against a later <frameset>, and <form> inside
                // templates. A document shows neither.
                if name == "template.dat" && [43, 44, 45, 116, 119, 123].contains(&i) {
                    skipped += 1;
                    continue;
                }
                failures.push(format!("{name} case {i}\n{}\n-- expected\n{}-- got\n{got}", c.data, c.expected));
            }
            total += 1;
        }
    }
    println!("{total} tests, {} failed, {skipped} left out", failures.len());
    assert!(failures.is_empty(), "{}", failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}
