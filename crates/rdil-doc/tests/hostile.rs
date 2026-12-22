//! DIL's tests/regress/review2_test.cpp, its dil::doc part (test_doc): the engine staying
//! fast and on its feet with markup built to hurt it -- CSS functions nested 200000 deep,
//! a backtracking selector over deep divs, thousands of unclosed tags, 5000 nested tables,
//! colspans that wrap rows * columns, lengths past anything a layout can hold, pages shorter than
//! a line -- and rowspan, empty padding-*, rgb() and <font size> past an int.
//!
//!   cargo test -p rdil-doc --test hostile

use rdil_doc::{Document, Options};
use rdil_render::draw::{ClipRect, DrawList, Vec2};
use rdil_render::font;
use std::time::Instant;

fn install_font() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/dil/fonts/roboto-flex/");
    let f = font::load_file(&format!("{dir}RobotoFlex-Regular.ttf"));
    font::set_default(f, 16.0);
    font::set_em_sizes(true);
}

/// Laid out, counted and page 0 drawn: (seconds, pages).
fn lay_out(html: &str) -> (f64, i32) {
    install_font();
    let t0 = Instant::now();
    let mut d = Document::new();
    d.set_html(html.as_bytes());
    d.layout();
    let n = d.page_count();
    let mut dl = DrawList::new();
    dl.begin(ClipRect::new(0.0, 0.0, 4000.0, 4000.0));
    d.draw_page(&mut dl, 0, Vec2::new(0.0, 0.0), 1.0);
    (t0.elapsed().as_secs_f64(), n)
}

/// On a thread with Windows' main-thread stack (1 MB), less than the test harness's 2 MB:
/// the engine's own recursion has to fit where DIL's does.
fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(1 << 20).spawn(f).expect("a thread").join().expect("no panic");
}

#[test]
fn deeply_nested_css_functions() {
    on_small_stack(|| {
        let nest = "f(".repeat(200_000);
        lay_out(&format!("<html><head><style>p {{ color: {nest} }}</style></head><body><p>x</p></body></html>"));
        let (_, pages) = lay_out(&format!("<p style=\"color: {nest}\">x</p>"));
        assert!(pages >= 1, "deeply nested CSS functions lay out without overflowing the stack");
        let shallow = format!("{}rgb(1,2,3){}", "f(".repeat(8), ")".repeat(8));
        let (_, pages) = lay_out(&format!("<p style=\"color: {shallow}; margin-top: 4px\">x</p>"));
        assert!(pages >= 1, "...and ordinary nesting still parses");
    });
}

#[test]
fn a_long_descendant_selector_over_deep_divs() {
    let mut h = String::from("<html><head><style>section div div div div div div div div div div div p { color: red }</style></head><body>");
    h += &"<div class=\"d\">".repeat(60);
    h += "<p>deep</p><p>deeper</p>";
    h += &"</div>".repeat(60);
    h += "</body></html>";
    let (s, _) = lay_out(&h);
    assert!(s < 2.0, "lays out at once: {s} s");
}

#[test]
fn thousands_of_unclosed_tags() {
    let mut h = String::from("<html><head><style>span { font-style: italic } font { color: blue }</style></head><body><p>");
    h += &"<font><span>w ".repeat(4000);
    h += "</p></body></html>";
    let (s, _) = lay_out(&h);
    assert!(s < 5.0, "in reasonable time: {s} s");
}

#[test]
fn five_thousand_nested_tables() {
    on_small_stack(|| {
        let h = format!("<html><body>{}innermost{}</body></html>", "<table><tr><td>".repeat(5000), "</td></tr></table>".repeat(5000));
        let (s, pages) = lay_out(&h);
        assert!(pages >= 1, "no stack overflow");
        assert!(s < 5.0, "the tables past the cap are blocks: {s} s");
    });
}

#[test]
fn thousands_of_nested_boxes() {
    on_small_stack(|| {
        let h = format!("<html><body>{}innermost", "<div style=\"border:1px solid\"><blockquote>".repeat(3000));
        let (s, pages) = lay_out(&h);
        assert!(pages >= 1 && s < 5.0, "no stack overflow: {s} s");
    });
}

#[test]
fn colspans_that_wrap_rows_times_columns() {
    let mut h = String::from("<html><body><table><tr>");
    h += &"<td colspan=20480>x".repeat(102);
    h += "<td colspan=8192>last cell";
    h += &"<tr>".repeat(2047);
    h += "</table><p>after</p></body></html>";
    let (s, pages) = lay_out(&h);
    assert!(pages >= 1 && s < 2.0, "past the grid cap the table is blocks: {s} s");
    // below the wrap, only huge: 4.5 million slots
    let mut h = String::from("<html><body><table><tr>");
    h += &"<td colspan=20480>x".repeat(20);
    h += &"<tr><td>y".repeat(10);
    h += "</table></body></html>";
    let (s, _) = lay_out(&h);
    assert!(s < 2.0, "a grid past the cap lays out at once: {s} s");
}

#[test]
fn huge_lengths() {
    for body in [
        "<table cellpadding=1e12><tr><td>x</td></tr></table><p>after</p>",
        "<table cellspacing=1e13><tr><td>x</td></tr></table><p>after</p>",
        "<table cellpadding=1e30><tr><td>x</td></tr><tr><td>y</td></tr></table><p>after</p>",
        "<p style=\"margin-top:1e13px\">x</p><p style=\"margin-bottom:-1e13px\">y</p><p>after</p>",
        "<p style=\"text-indent:1e30px; margin-top:1e3em\">x</p><img src=a height=1e20><p>after</p>",
    ] {
        let (s, pages) = lay_out(&format!("<html><body>{body}</body></html>"));
        assert!(pages >= 1 && s < 2.0, "a huge length lays out at once: {body}: {s} s");
    }
    // a page smaller than its margins
    install_font();
    let mut d = Document::new();
    d.set_options(&Options { page_h: 40.0, margin: 24.0, ..Options::default() });
    let t0 = Instant::now();
    d.set_html(b"<html><body><table cellpadding=1e9><tr><td>x</td></tr></table><p>after</p></body></html>");
    d.layout();
    let pages = d.page_count();
    assert!(pages >= 1 && t0.elapsed().as_secs_f64() < 2.0, "a page that holds no line still lays out at once");
}

#[test]
fn room_shared_among_thousands_of_columns() {
    let h = "<html><body><td><table><tr><td><table><tr><td>/><td colspan=\"20480\"><table><tr><td><table><tr><td colspan=10240>x</body></html>";
    let (s, pages) = lay_out(h);
    assert!(pages >= 1 && s < 2.0, "{s} s");
}

#[test]
fn sibling_tables_nesting_as_laid_out() {
    let h = format!("<html><body>{}{}innermost</body></html>", "<table><td></table><td>".repeat(40), "<table><tr><td>".repeat(12));
    let (s, pages) = lay_out(&h);
    assert!(pages >= 1 && s < 2.0, "{s} s");
}

#[test]
fn tables_on_pages_shorter_than_a_line() {
    install_font();
    let one = "><td></tr><td></tr<><td><table><tr><td colspan=\"67296\">he<td colspan=\"4267296\"r><tr>d><tr>";
    let h = format!("{one}{one}");
    let mut d = Document::new();
    d.set_options(&Options { font_px: 12.0, margin: 7.0, line_height: 3.0, justify: true, page_h: 22.0, ..Options::default() });
    let t0 = Instant::now();
    d.set_html(h.as_bytes());
    d.layout();
    let pages = d.page_count();
    let s = t0.elapsed().as_secs_f64();
    assert!(pages >= 1 && s < 2.0, "bounded time: {s} s");
}
