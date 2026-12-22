//! DIL's tests/text-markdown/md-test.cpp: rdil-text's markdown_to_markup (Markdown in, the
//! markup subset out) and the markup parser's `<a href>` and relative size runs.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-text-markdown/md

use rdil_test::*;
use rdil_text::rich::{markdown_to_markup, parse, Parsed};
use std::time::Instant;

fn md(s: &str) -> String {
    markdown_to_markup(s)
}

fn same(got: &str, want: &str, what: &str) {
    expect2!(got == want, format!("{what}\n      got  [{got}]\n      want [{want}]"));
}

fn chk(ok: bool, what: impl AsRef<str>) {
    expect2!(ok, what.as_ref());
}

fn p(markup: &str) -> Parsed {
    parse(markup, true)
}

fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

rdil_test!(Markdown, blocks_and_inline, {
    same(&md("# Title"), "<b><font size=\"+3\">Title</font></b>", "h1 is bold and three steps up");
    same(&md("### Small"), "<b><font size=\"+1\">Small</font></b>", "h3 one step up");
    same(&md("#### Four"), "<b>Four</b>", "h4 only bold");
    same(&md("#nospace"), "#nospace", "no space after # is a paragraph");
    same(&md("one\ntwo"), "one two", "lines of a paragraph join with a space");
    same(&md("one\n\ntwo"), "one\n\ntwo", "a blank line separates paragraphs");
    same(&md("one  \ntwo"), "one<br>two", "two trailing spaces break the line");
    same(&md("- a\n- b"), "  \u{2022} a\n  \u{2022} b", "a bullet list");
    same(&md("1. a\n2. b"), "  1. a\n  2. b", "an ordered list");
    same(&md("- a\n  - b"), "  \u{2022} a\n    \u{2022} b", "a nested list indents");
    same(&md("> quoted"), "    <i>quoted</i>", "a quote is italic and indented");
    same(&md("```\nx < 1\n  y\n```"), "x &lt; 1\n  y", "fenced code line for line, escaped");
    same(&md("a\n\n---\n\nb"), &format!("a\n\n{}\n\nb", "\u{2500}".repeat(12)), "a thematic break");
    same(&md("# T\n\npara"), "<b><font size=\"+3\">T</font></b>\n\npara", "a heading then a paragraph");
    same(&md("**bold** and *it*"), "<b>bold</b> and <i>it</i>", "strong and emphasis");
    same(&md("__b__ _i_"), "<b>b</b> <i>i</i>", "underscore forms");
    same(&md("snake_case_name"), "snake_case_name", "underscores inside a word stay");
    same(&md("a * b"), "a * b", "a lone star is a star");
    same(&md("`a<b`"), "a&lt;b", "a code span is literal and escaped");
    same(&md("[Example](https://x.example/a?b=1&c=2)"), "<a href=\"https://x.example/a?b=1&amp;c=2\">Example</a>", "a link");
    same(&md("<https://x.example>"), "<a href=\"https://x.example\">https://x.example</a>", "an autolink");
    same(&md("![a cup](cup.png)"), "a cup", "an image is its alt text");
    same(&md("\\*not\\*"), "*not*", "backslash escapes");
    same(&md("x & y < z"), "x &amp; y &lt; z", "text is escaped for the markup");
});

rdil_test!(Markdown, the_parsers_side, {
    let q = p(&md("see [the guide](https://g.example/one) or [two](/two)"));
    same(&q.plain, "see the guide or two", "links read as their text");
    chk(q.links.len() == 2, "both addresses kept");
    if q.links.len() == 2 {
        same(&q.links[0], "https://g.example/one", "first address");
        same(&q.links[1], "/two", "second address");
    }
    let mut linked = 0;
    for r in &q.runs {
        if r.link >= 0 {
            linked += 1;
            let text = &q.plain[r.from as usize..r.to as usize];
            chk(text == if r.link == 0 { "the guide" } else { "two" }, format!("run {} covers its text", r.link));
        }
    }
    chk(linked == 2, "a run per link");
    let q = p("<a href=\"x?a=1&amp;b=2\">q</a>");
    chk(q.links.len() == 1 && q.links[0] == "x?a=1&b=2", "an address's entities are undone");
    let q = p(&md("# Big"));
    chk(q.runs.len() == 1 && q.runs[0].scale > 1.59 && q.runs[0].scale < 1.61 && q.runs[0].bold == 1, "a heading run is bold at 1.6x");
    let q = p("<font size=\"-2\">small</font>");
    chk(q.runs.len() == 1 && q.runs[0].scale > 0.59 && q.runs[0].scale < 0.61, "size -2 is 0.6x");
    let q = p("<font size=\"20\">abs</font>");
    chk(q.runs.len() == 1 && q.runs[0].px == 20.0 && q.runs[0].scale == 0.0, "an absolute size stays px");
    // Without somewhere to keep the addresses, a link is still one to draw.
    let q = parse("<a href=\"u\">x</a>", false);
    chk(q.runs.len() == 1 && q.runs[0].link == 0, "links without a vector still mark the run");
    // An attribute is found by its whole name, never inside another name or a quoted value.
    let q = p("<a hreflang=\"en\" href=\"x\">q</a>");
    chk(q.links.len() == 1 && q.links[0] == "x", "href, not the end of hreflang");
    let q = p("<a title=\"the href=y\" href=\"x\">q</a>");
    chk(q.links.len() == 1 && q.links[0] == "x", "href, not one inside a quoted value");
    let q = p("<font color=\"#0000ff\" bgcolor=\"#ffff00\">c</font>");
    chk(q.runs.len() == 1 && q.runs[0].has_color && q.runs[0].color == 0xFFFF_0000, "color, not the end of bgcolor");
    let q = p("<font style=\"font-size: 30px\" size=\"20\">s</font>");
    chk(q.runs.len() == 1 && q.runs[0].px == 20.0, "size, not the end of font-size in a value");
    let q = p("<font size=20 color=#ff0000>u</font>");
    chk(q.runs.len() == 1 && q.runs[0].px == 20.0 && q.runs[0].has_color && q.runs[0].color == 0xFF00_00FF, "unquoted values");
    let q = p("<a HREF = 'x'>q</a>");
    chk(q.links.len() == 1 && q.links[0] == "x", "any case, spaces round the =, single quotes");
});

rdil_test!(Markdown, numeric_references_and_closing_tags, {
    // Review 2026-11-02h: a character by number that is none is U+FFFD.
    same(&p("a&#0;b").plain, "a\u{fffd}b", "&#0; is U+FFFD");
    same(&p("&#xD800;").plain, "\u{fffd}", "a surrogate is U+FFFD");
    same(&p("&#x110000;&#99999999;").plain, "\u{fffd}\u{fffd}", "past Unicode is U+FFFD");
    same(&p("&#x41;&#66;").plain, "AB", "real ones still decode");
    same(&p("&#12ab;").plain, "&#12ab;", "no number: as written");
    // A closing tag closes its own tag (and what was left open inside it).
    let q = p("<b><i>x</b>y</i>z");
    chk(q.plain == "xyz" && q.runs.len() == 1 && q.runs[0].to == 1 && q.runs[0].bold == 1 && q.runs[0].italic == 1, "</b> closes the <i> inside it: y and z are plain");
    let q = p("<i>a</b>b</i>c");
    let all_italic = q.runs.last().is_some_and(|r| r.to == 2) && q.runs.iter().all(|r| r.italic == 1 && r.bold < 0);
    chk(all_italic, "a stray </b> closes nothing: a and b italic, c plain");
    let q = p("<b/>plain<u>u</u>");
    chk(q.runs.len() == 1 && q.runs[0].from == 5 && q.runs[0].underline == 1, "<b/> opens nothing");
    let q = p("<a href=http://x/>q</a>");
    chk(q.links.len() == 1 && q.links[0] == "http://x/" && q.runs.len() == 1 && q.runs[0].link == 0, "an unquoted address ending in '/' is still a link");
});

rdil_test!(Markdown, linear_on_unclosed_markers, {
    let n = 400_000;
    let t0 = Instant::now();
    let a = md(&("[".repeat(n) + "x(y)"));
    let b = md(&("<".repeat(n) + "x"));
    let t = ms(t0);
    chk(a == "[".repeat(n) + "x(y)", "unclosed [ stay [");
    chk(b.len() == n * 4 + 1 && b.starts_with("&lt;&lt;"), "unclosed < stay &lt;");
    chk(t < 1000.0, format!("unclosed markers are linear ({t:.0} ms)"));
    same(&md("[ [a](u) <b <https://x>"), "[ <a href=\"u\">a</a> &lt;b <a href=\"https://x\">https://x</a>", "a link and an autolink after unclosed markers");
    let t0 = Instant::now();
    let q = p(&("<".repeat(400_000) + "x"));
    let t = ms(t0);
    chk(q.plain == "<".repeat(400_000) + "x", "the '<'s stay text");
    chk(t < 1000.0, format!("unclosed '<' in markup is linear ({t:.0} ms)"));
    // Review 2026-11-16: closing tags of a kind not open.
    let n = 200_000;
    let m = "<b>".repeat(n) + &"</i>".repeat(n) + "x";
    let t0 = Instant::now();
    let q = p(&m);
    let t = ms(t0);
    chk(q.plain == "x" && q.runs.len() == 1 && q.runs[0].bold == 1, "the text after them is still bold");
    chk(t < 1000.0, format!("closing tags of a kind not open are linear ({t:.0} ms)"));
    let q = p("<b>a<i>b<u>c</b>d</i>e</u>f<i>g</i>h");
    chk(q.plain == "abcdefgh", "tags closed out of order: the text");
    let r = &q.runs;
    chk(
        r.len() == 4 && r[0].bold == 1 && r[0].italic != 1 && r[1].bold == 1 && r[1].italic == 1 && r[2].underline == 1 && r[2].to == 3 && r[3].italic == 1 && r[3].bold != 1 && r[3].from == 6 && r[3].to == 7,
        "</b> closes the <i> and <u> inside it, their own closing tags then close nothing",
    );
});

rdil_test!(Markdown, code_spans_and_review_1121c, {
    same(&md("``a```b``"), "a```b", "a longer run inside a span does not close it");
    same(&md("`` `c`"), "`` c", "an unclosed run is literal, and a later span still works");
    same(&md("a ```x"), "a ```x", "an unclosed run of three is three backticks");
    same(&md("# C#"), "<b><font size=\"+3\">C#</font></b>", "B1: a '#' ending the title's word stays");
    same(&md("## Done ##"), "<b><font size=\"+2\">Done</font></b>", "B1: a closing run after a blank goes");
    same(&md("# #"), "<b><font size=\"+3\"></font></b>", "B1: a title of only a closing run is empty");
    same(&md("[w](https://en.wikipedia.org/wiki/Foo_(bar))"), "<a href=\"https://en.wikipedia.org/wiki/Foo_(bar)\">w</a>", "B2: balanced parens in an address");
    same(&md("[w](a\\)b)"), "<a href=\"a)b\">w</a>", "B2: an escaped ')' in an address");
    same(&md("[t](u \"a title\")"), "<a href=\"u\">t</a>", "B2: a title is still dropped");
    same(&md("[x](a(b c)"), "[x](a(b c)", "B2: a blank inside parens is no address");
    same(&md("2 * 3 * 4"), "2 * 3 * 4", "B3: stars between blanks are stars");
    same(&md("a ** b ** c"), "a ** b ** c", "B3: double stars between blanks too");
    same(&md("*a *b*"), "<i>a *b</i>", "B3: a star after a blank does not close");
    same(&md("**x** and *y*"), "<b>x</b> and <i>y</i>", "B3: flanked markers still work");
    same(&md("````\n```\ninner\n```\n````"), "```\ninner\n```", "B4: a shorter fence does not close");
    same(&md("```\na\n```python\nb\n```"), "a\n```python\nb", "B4: a fence with an info string does not close");
    same(&md("~~~\na\n```\n~~~"), "a\n```", "B4: the other fence character does not close");
    same(&md("one  \ntwo  "), "one<br>two", "S1: a hard break ending a paragraph is dropped");
    same(&md("one\\\n\ntwo"), "one\n\ntwo", "S1: a backslash break before a blank line too");
    same(&md("- item\ncontinued"), "  \u{2022} item continued", "S2: a lazy continuation joins its item");
    let a = "[x](((y ".repeat(50_000) + ")";
    let b = "*a *".repeat(100_000);
    let t0 = Instant::now();
    let (ma, mb) = (md(&a), md(&b));
    let t = ms(t0);
    chk(!ma.is_empty() && !mb.is_empty(), "link and flanking tries come out");
    chk(t < 1000.0, format!("link and flanking tries are linear ({t:.0} ms)"));
});

rdil_test_main!();
