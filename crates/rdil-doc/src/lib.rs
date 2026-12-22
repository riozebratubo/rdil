//! Documents: HTML with CSS, laid out and paginated (DIL's dil::doc, dil/doc).
//!
//! The module an app's reader is built on, and DocumentPage's engine. The markup is read
//! as the HTML standard reads it (`html_tree`), styled as CSS does it (`style`; inline
//! `<style>` and style="" only), flowed into blocks and tables (`flow`) and placed in lines
//! and pages (`layout`, which follows dil_layout.cpp).
//!
//! Units are layout units: 1 pt = 1 px = 1 unit, so the default text is 12 units and a
//! phone-sized page about 390 x 700. A page is drawn scaled to the pixels it is shown in,
//! which is the caller's `scale`. Built for a font system in em mode
//! (`font::set_em_sizes(true)`).
//!
//! Not built (recorded so it is not mistaken for a bug): right-to-left and bidirectional
//! text, complex-script shaping, kerning, floats, `position`, background images.

mod document;
pub mod flow;
pub mod html_dom;
mod html_entities;
mod html_token;
pub mod html_tree;
mod layout;
mod page;
pub mod style;
mod style_select;
mod style_syntax;

pub use page::DocumentPage;

pub use document::Document;
use rdil_render::draw::{DrawList, Vec2};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::RwLock;

/// How a document is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// "" = the default family
    pub family: String,
    /// the document's default size, in units
    pub font_px: f32,
    /// kept clear around every page
    pub margin: f32,
    /// proportional, over every block
    pub line_height: f32,
    /// over every block, replacing the book's alignment
    pub justify: bool,
    pub page_w: f32,
    /// <= 0: no pages, one long column (flow)
    pub page_h: f32,
    /// packed 0xAABBGGRR
    pub text: u32,
    /// blue
    pub link: u32,
    /// 0: not painted
    pub page_bg: u32,
    /// shrink a picture wider than the text to fit
    pub scale_images: bool,
    /// Break words with the language's hyphenation patterns where a line would otherwise
    /// wrap early (a DIL extension; soft hyphens work regardless). Needs the app built with
    /// the language's patterns: without them this is quietly nothing.
    pub hyphenate: bool,
    /// the book's language; empty is the app's active one
    pub hyph_language: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            family: String::new(),
            font_px: 12.0,
            margin: 24.0,
            line_height: 1.0,
            justify: false,
            page_w: 390.0,
            page_h: 700.0,
            text: 0xFF00_0000,
            link: 0xFFFF_0000,
            page_bg: 0,
            scale_images: true,
            hyphenate: false,
            hyph_language: String::new(),
        }
    }
}

/// The natural size of a picture, in units; None: not there.
pub type SizeFn = Box<dyn Fn(&str) -> Option<(f32, f32)>>;
/// Draws a picture into a rectangle.
pub type DrawFn = Box<dyn Fn(&mut DrawList, &str, Vec2, Vec2)>;
/// Names a picture's Image source.
pub type SourceFn = Box<dyn Fn(&str) -> String>;

/// Pictures come from the host: a book's are members of an archive.
#[derive(Default)]
pub struct Pictures {
    /// The natural size of `href` (as written in the markup), in units. None: not there.
    pub size: Option<SizeFn>,
    /// Draw it into the rectangle. Absent: `source` is tried, then a light box.
    pub draw: Option<DrawFn>,
    /// Or say where rdil's own picture cache finds it (an Image source) and let the
    /// runtime's painter draw it (set_source_painter; DocumentPage installs it).
    pub source: Option<SourceFn>,
}

/// What draws a picture named by an Image source: 1 drawn, 2 still loading, 3 it could not
/// be had. The runtime installs it, so rdil-doc on its own links no decoder.
pub type SourcePainter = fn(&mut DrawList, &str, Vec2, Vec2) -> i32;

static SOURCE_PAINTER: RwLock<Option<SourcePainter>> = RwLock::new(None);

pub fn set_source_painter(painter: Option<SourcePainter>) {
    *SOURCE_PAINTER.write().unwrap_or_else(|e| e.into_inner()) = painter;
}

pub fn source_painter() -> Option<SourcePainter> {
    *SOURCE_PAINTER.read().unwrap_or_else(|e| e.into_inner())
}

/// Pages an app laid out itself, for DocumentPage to show: a book of many chapters (a
/// Document each), registered under a name the way an image provider is. Lengths are
/// layout units, which on a DocumentPage are dp. Everything is called on the frame thread.
pub trait PageSource {
    /// The size of the frame the pages are shown in; a source repaginates to it (when it
    /// likes) and draws what it has meanwhile.
    fn set_page_size(&mut self, w: f32, h: f32);
    fn page_count(&mut self) -> i32;
    /// Page `page`, its top-left at `origin`, every unit `scale` pixels.
    fn draw_page(&mut self, dl: &mut DrawList, page: i32, origin: Vec2, scale: f32);
    /// What is at (x, y) on a page, in the page's own units.
    fn link_at(&mut self, _page: i32, _x: f32, _y: f32) -> String {
        String::new()
    }
    fn image_at(&mut self, _page: i32, _x: f32, _y: f32) -> String {
        String::new()
    }
    /// A number that moves whenever what draw_page() draws does, so a DocumentPage showing
    /// this source is drawn from a recording while it holds. 0 says nothing.
    fn revision(&mut self) -> u64 {
        0
    }
}

pub type PageSourceRef = Rc<RefCell<dyn PageSource>>;

thread_local! {
    static PAGE_SOURCES: RefCell<Vec<(String, PageSourceRef)>> = const { RefCell::new(Vec::new()) };
}

pub fn add_page_source(name: &str, source: PageSourceRef) {
    PAGE_SOURCES.with_borrow_mut(|s| match s.iter_mut().find(|(n, _)| n == name) {
        Some(e) => e.1 = source,
        None => s.push((name.to_string(), source)),
    });
}

pub fn remove_page_source(name: &str) {
    PAGE_SOURCES.with_borrow_mut(|s| {
        if let Some(i) = s.iter().position(|(n, _)| n == name) {
            s.remove(i);
        }
    });
}

pub fn find_page_source(name: &str) -> Option<PageSourceRef> {
    if name.is_empty() {
        return None;
    }
    PAGE_SOURCES.with_borrow(|s| s.iter().find(|(n, _)| n == name).map(|(_, p)| p.clone()))
}

/// A line of a block. `start` and `len` count UTF-16 units of the block's text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineInfo {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub start: i32,
    pub len: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Img {
    pub pos: i32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockInfo {
    /// in the document's positions
    pub pos: i32,
    pub len: i32,
    pub top: f32,
    pub bottom: f32,
    pub lines: Vec<LineInfo>,
    pub images: Vec<Img>,
}
