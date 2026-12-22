//! R14c: DocumentPage as an element (DIL's samples/docpage, made a test): doc_page.dil
//! driven through rdil-test's Screen, what it reports checked against rdil-doc's Document
//! laid out by hand with the same options.
//!
//! What is checked: the polled read-backs (pageCount, documentHeight of a flowing column,
//! title) agree with the engine at the screen's density; a page turn by currentPage;
//! linkAt, imageAt and anchorAt from a function, in item-local px; and pages an app laid
//! out itself (a PageSource under `source`), told the frame's dp size and asked for the
//! page currentPage names, clamped.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-doc-page/doc_page

use rdil_doc::{Document, Options, PageSource, add_page_source, remove_page_source};
use rdil_render::draw::{DrawList, Vec2};
use rdil_render::font;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::*;
use rdil_test_doc_page::doc_page::DocPageTest;
use rdil_ui::generated::NoUp;
use std::cell::RefCell;
use std::rc::Rc;

type Scr = Screen<DocPageTest>;

const SCALE: f32 = 2.0;

/// The repository's Roboto Flex as the default face, in em sizes as the document wants.
fn install_font() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/dil/fonts/roboto-flex/");
    let reg = font::load_file(&format!("{dir}RobotoFlex-Regular.ttf"));
    let bold = font::load_file(&format!("{dir}RobotoFlex-Bold.ttf"));
    font::register_face("sans-serif", 400, false, reg);
    font::register_face("sans-serif", 700, false, bold);
    font::set_default_family("sans-serif");
    font::set_default(reg, 16.0);
    font::set_em_sizes(true);
}

/// A chapter long enough for several 300 dp pages: a picture first, then a link to an
/// anchor far down.
fn chapter() -> String {
    let mut s = String::from("<html><head><title>Chapter Seven</title></head><body>");
    s += "<p><img src=\"pic.png\" width=\"50\" height=\"40\"/></p>";
    s += "<p><a href=\"#far\">Go to the far anchor</a> and some words after it.</p>";
    for i in 0..40 {
        s += &format!("<p>Paragraph {i}: the quick brown fox jumps over the lazy dog, again and again, until the line wraps.</p>");
    }
    s += "<h2 id=\"far\">The far anchor</h2><p>The end.</p></body></html>";
    s
}

/// What `reader` lays out: 400 x 300 dp, margin 20, 16 px text, line height 1.15,
/// justified.
fn reader_options() -> Options {
    Options { font_px: font::size_px(16.0 * SCALE) / SCALE, margin: 20.0, line_height: 1.15, justify: true, page_w: 400.0, page_h: 300.0, text: 0xFF20_2020, link: 0xFFFF_0000, ..Options::default() }
}

fn reader_doc() -> Document {
    let mut d = Document::new();
    d.set_options(&reader_options());
    d.set_html(chapter().as_bytes());
    d
}

/// A page source counting what it was asked.
#[derive(Default)]
struct Book {
    size: Option<(f32, f32)>,
    sized: i32,
    drawn: Vec<i32>,
}

impl PageSource for Book {
    fn set_page_size(&mut self, w: f32, h: f32) {
        self.size = Some((w, h));
        self.sized += 1;
    }
    fn page_count(&mut self) -> i32 {
        7
    }
    fn draw_page(&mut self, _dl: &mut DrawList, page: i32, _origin: Vec2, _scale: f32) {
        self.drawn.push(page);
    }
    fn link_at(&mut self, page: i32, x: f32, y: f32) -> String {
        format!("book:{page}:{x}:{y}")
    }
}

fn screen() -> Scr {
    install_font();
    let mut s = Scr::with(ScreenOptions { width: 400.0, height: 800.0, scale: SCALE, ..ScreenOptions::default() });
    s.call_with(|k, cx, c| k.set_chapter(cx, c, chapter()));
    s.frames(2);
    s
}

fn probe(s: &mut Scr, x: f32, y: f32, name: &str) {
    let name = name.to_string();
    s.call_with(move |k, cx, c| k.fn_probe(cx, c, &mut NoUp, x as f64, y as f64, name));
}

/// The first y (dp) down the left of the text where the document finds a link.
fn link_y(d: &mut Document) -> Option<f32> {
    (0..300).map(|y| y as f32).find(|&y| !d.link_at(30.0, y).is_empty())
}

rdil_test!(DocPage, the_read_backs_agree_with_the_engine, {
    let s = screen();
    let mut d = reader_doc();
    verify!(d.page_count() > 2);
    compare!(s.pages(), d.page_count());
    compare!(s.chapter_title(), "Chapter Seven".to_string());
    // the flowing column: 400 dp wide, the default margin and size, no pages
    let mut col = Document::new();
    col.set_options(&Options { font_px: font::size_px(0.0) / SCALE, page_w: 400.0, page_h: -1.0, scale_images: false, ..Options::default() });
    col.set_html(chapter().as_bytes());
    compare_near!(s.column_height() as f32, col.document_height(), 0.01);
    verify!(s.column_height() > 300.0);
});

rdil_test!(DocPage, link_image_and_anchor_in_item_px, {
    let mut s = screen();
    let mut d = reader_doc();
    let ly = link_y(&mut d);
    verify!(ly.is_some());
    let ly = ly.unwrap_or(0.0);
    // the link, on page 0, from the item's corner in px
    probe(&mut s, 30.0 * SCALE, (ly + 1.0) * SCALE, "far");
    compare!(s.link(), "#far".to_string());
    compare!(s.picture(), String::new());
    // the anchor's page, as the engine has it
    let far = d.position_of_anchor("far");
    let want = d.page_of_position(far);
    verify!(want >= 1);
    compare!(s.anchor_page(), want);
    // the picture: 50 x 40 at the text's left, the first line
    probe(&mut s, 40.0 * SCALE, 45.0 * SCALE, "nowhere");
    compare!(s.picture(), "pic.png".to_string());
    compare!(s.anchor_page(), -1);
});

rdil_test!(DocPage, a_page_turn_moves_what_is_probed, {
    let mut s = screen();
    let mut d = reader_doc();
    let ly = link_y(&mut d).unwrap_or(0.0);
    s.call_with(|k, cx, c| k.set_page(cx, c, 1));
    s.frames(1);
    // the same spot on page 1 is page 1's text, which is no link
    probe(&mut s, 30.0 * SCALE, (ly + 1.0) * SCALE, "far");
    compare!(s.link(), d.link_at(30.0, 300.0 + ly + 1.0));
    expect2!(s.link() != "#far", "page 1 does not hold the link page 0 does");
});

rdil_test!(DocPage, pages_an_app_laid_out, {
    let book = Rc::new(RefCell::new(Book::default()));
    add_page_source("book", book.clone());
    let mut s = screen();
    compare!(s.book_pages(), 7);
    // told the frame's size in dp, once
    compare!(book.borrow().size, Some((200.0, 100.0)));
    compare!(book.borrow().sized, 1);
    expect2!(book.borrow().drawn.last() == Some(&0), "page 0 drawn");
    // a page past the end is the last
    s.call_with(|k, cx, c| k.set_book_page(cx, c, 40));
    s.frames(2);
    expect2!(book.borrow().drawn.last() == Some(&6), "clamped to the last page");
    compare!(book.borrow().sized, 1);
    remove_page_source("book");
});

rdil_test_main!();
