//! rdil-doc's document model against tests/doc-flow/expected.txt, as DIL's
//! tests/doc-flow/flow_test.cpp runs it, and hostile inputs.
//!
//!   cargo test -p rdil-doc --test flow

use rdil_doc::flow::{self, Flow, LINE_BREAK, PICTURE};
use rdil_doc::html_tree::parse;
use rdil_doc::style::{Env, compute};
use std::collections::HashSet;
use std::fmt::Write;

const CASES: &str = include_str!("../../../from-dil/tests/snapshots/doc/positions/cases.txt");
const EXPECTED: &str = include_str!("../../../from-dil/tests/doc-flow/expected.txt");

/// \n \t \r \\ \uXXXX and \UXXXXXXXX.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(u @ ('u' | 'U')) => {
                let hex: String = chars.by_ref().take(if u == 'u' { 4 } else { 8 }).collect();
                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).expect("a character"));
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn build(html: &str) -> Flow {
    let dom = parse(html.as_bytes());
    let styles = compute(&dom, &Env::default());
    flow::build(&dom, &styles)
}

/// Every id="..." and name="..." of the markup, in order, once each.
fn anchors_of(html: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for key in [" id=\"", " name=\""] {
        for (at, _) in html.match_indices(key) {
            let rest = &html[at + key.len()..];
            let Some(end) = rest.find('"') else { break };
            if seen.insert(&rest[..end]) {
                out.push(&rest[..end]);
            }
        }
    }
    out
}

fn describe(out: &mut String, name: &str, html: &str) {
    let flow = build(html);
    writeln!(out, "C {name}\nD {}", flow.length).unwrap();
    for b in &flow.blocks {
        write!(out, "B {} {}", b.pos, b.len).unwrap();
        let (mut start, mut at, mut pictures) = (0, 0, String::new());
        for &c in &b.text {
            if c == PICTURE {
                write!(pictures, " I{at}").unwrap();
            }
            at += c.len_utf16();
            if c == LINE_BREAK {
                write!(out, " L{start}+{}", at - start).unwrap();
                start = at;
            }
        }
        writeln!(out, " L{start}+{}{pictures}", at - start).unwrap();
    }
    for anchor in anchors_of(html) {
        let pos = flow.anchors.get(anchor).map_or(-1, |&p| p as i64);
        writeln!(out, "A {anchor} {pos}").unwrap();
    }
}

#[test]
fn positions_as_expected() {
    let mut got = String::new();
    let mut names = Vec::new();
    for line in CASES.lines().filter(|l| !l.starts_with('#')) {
        if let Some((name, html)) = line.split_once('\t') {
            names.push(name);
            describe(&mut got, name, &unescape(html));
        }
    }
    let split = |s: &str| s.replace('\r', "").split("C ").skip(1).map(str::to_string).collect::<Vec<_>>();
    let (want, have) = (split(EXPECTED), split(&got));
    let failed: Vec<&String> = have.iter().zip(&want).filter(|(h, w)| h != w).map(|(h, _)| h).collect();
    assert!(failed.is_empty(), "{} differ, the first:\n{}", failed.len(), failed[0]);
    assert_eq!(want.len(), names.len());
}

#[test]
fn hostile() {
    let deep = "<div>".repeat(3000) + "x";
    let tables = "<table><tr><td>".repeat(500);
    let wide = format!("<table>{}", "<tr><td colspan=1000000 rowspan=0>a".repeat(3000));
    let ragged = format!("<table><tr>{}{}", "<td>a".repeat(3000), "<tr><td>b".repeat(3000));
    let numbers = "<ol start=99999999999999999999 reversed><li value=-99999999999999999999>a<li>b</ol>";
    for html in [deep.as_str(), &tables, &wide, &ragged, numbers, "</table><td>x<caption>y</li></ol>"] {
        let flow = build(html);
        assert_eq!(flow.length, flow.blocks.iter().map(|b| b.len).sum::<usize>());
    }
}
