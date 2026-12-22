//! DocumentPage (DIL's dil/runtime/dil_document_page.cpp): an HTML chapter laid out and
//! painted with [`Document`], as an item of the tree.
//!
//! ```text
//! DocumentPage {
//!     width: parent.width; height: parent.height
//!     text: chapterHtml               // set from the book's own bytes
//!     font.pixelSize: 16
//!     paged: true                     // false: one flowing column instead
//!     currentPage: 0
//! }
//! ```
//!
//! linkAt(x, y), imageAt(x, y) and anchorAt(name) are methods, called from wherever an app
//! has a tap's position. Every length is dp, like the rest of a screen: the document is laid
//! out in dp and multiplied by the frame's scale only when it is drawn, so a page holds the
//! same amount of text at any density. Unpaged it reports the whole document's height as
//! its implicit height (put it in a Flickable); paged it shows one page at its frame's size.
//!
//! Or it shows pages an app laid out itself: `source` names a [`crate::PageSource`] the app
//! registered, and `currentPage` is a page of that.
//!
//! Pictures a document names by an Image source ([`crate::Pictures::source`]) are drawn
//! through rdil's picture cache, decoded on a worker at the size they are shown; each
//! DocumentPage holds the ones it drew last and lets go of the rest.

use crate::{Document, Options, PageSourceRef, Pictures, find_page_source, set_source_painter};
use rdil_render::draw::{ClipRect, Corners, DrawList, Vec2};
use rdil_render::font;
use rdil_ui::custom::CustomItem;
use rdil_ui::paint::paint_mix;
use rdil_ui::pictures::{HeldPicture, ImageStatus};
use rdil_ui::values::{Color, Constraints, Ctx, Rect, Size, bounded};
use std::any::Any;
use std::cell::RefCell;

/// A picture the last paint drew, held for the next.
struct Entry {
    key: String,
    image: HeldPicture,
    used: bool,
}

thread_local! {
    /// The paint in progress' pictures: set around a DocumentPage's own drawing, which is
    /// the only time a document calls the painter from a frame.
    static PAINTING: RefCell<Option<Vec<Entry>>> = const { RefCell::new(None) };
}

/// Decoded to at least the width it is drawn at, rounded up to 64 pixels so a slightly
/// different layout does not decode it again.
fn decode_width(w: f32) -> i32 {
    let px = w.ceil() as i32;
    ((px + 63) / 64) * 64
}

/// The source painter DocumentPage installs: 1 drawn, 2 loading, 3 not to be had.
fn paint_source(dl: &mut DrawList, source: &str, a: Vec2, b: Vec2) -> i32 {
    let (w, h) = (b.x - a.x, b.y - a.y);
    if w <= 0.0 || h <= 0.0 {
        return ImageStatus::Error as i32;
    }
    PAINTING.with_borrow_mut(|set| {
        let Some(set) = set.as_mut().filter(|_| !source.is_empty()) else {
            dl.add_rect(a, b, 0xFFC0_C0C0, Corners::default(), 1.0);
            return ImageStatus::Error as i32;
        };
        let dw = decode_width(w);
        let key = format!("{source}|{dw}");
        let i = match set.iter().position(|e| e.key == key) {
            Some(i) => i,
            None => {
                set.push(Entry { key, image: HeldPicture::load(source, dw), used: false });
                set.len() - 1
            }
        };
        let e = &mut set[i];
        e.used = true;
        let status = e.image.status();
        if status == ImageStatus::Ready {
            e.image.paint(dl, a, b);
        }
        status as i32
    })
}

/// A chapter's HTML, laid out and paginated, as an item.
pub struct DocumentPage {
    // ---- inputs ----
    /// a registered PageSource's name; "" = its own document
    pub source: String,
    /// the chapter's HTML
    pub text: String,
    /// font.family; "" is the default
    pub font_family: String,
    /// font.pixelSize in device px (rdilc scales it); 0 = the host default
    pub pixel_size: f32,
    /// device px (rdilc scales it from dp); unset (< 0) = 24 dp; on every page
    pub margin: f32,
    /// proportional, 1..3 as the reader uses it
    pub line_height: f32,
    pub justify: bool,
    /// false: one flowing column (its implicit height is the document's)
    pub paged: bool,
    /// which page paged shows; clamped to pageCount() - 1
    pub current_page: i32,
    pub color: Color,
    pub link_color: Color,
    /// Q18: shrink a picture wider than the text
    pub scale_images: bool,

    pictures: Vec<Entry>,
    /// what `source` was last told
    source_w: f32,
    source_h: f32,
    doc: Document,
    synced_text: String,
    synced: Option<Options>,
    /// the scale last synced with, for x/y and drawing
    scale: f32,
}

impl Default for DocumentPage {
    fn default() -> Self {
        DocumentPage::new()
    }
}

impl DocumentPage {
    pub fn new() -> DocumentPage {
        set_source_painter(Some(paint_source));
        DocumentPage {
            source: String::new(),
            text: String::new(),
            font_family: String::new(),
            pixel_size: 0.0,
            margin: -1.0,
            line_height: 1.0,
            justify: false,
            paged: false,
            current_page: 0,
            color: Color::rgba(0, 0, 0, 255),
            link_color: Color::rgba(51, 102, 204, 255),
            scale_images: true,
            pictures: Vec::new(),
            source_w: -1.0,
            source_h: -1.0,
            doc: Document::new(),
            synced_text: String::new(),
            synced: None,
            scale: 1.0,
        }
    }

    /// Where the book's pictures come from (an EPUB's zip, typically), set once before the
    /// first paint. Unset, every picture draws as a light placeholder box.
    pub fn set_pictures(&mut self, p: Pictures) {
        self.doc.set_pictures(p);
    }

    fn page_source(&self) -> Option<PageSourceRef> {
        find_page_source(&self.source)
    }

    /// Rebuilds the document's html and options when a property or the frame's dp size
    /// changed since the last time. `page_h` <= 0 means flow.
    fn sync(&mut self, page_w: f32, page_h: f32, scale: f32) {
        self.scale = if scale > 0.0 { scale } else { 1.0 };
        let mut changed = false;
        if self.synced_text != self.text {
            self.synced_text = self.text.clone();
            self.doc.set_html(self.text.as_bytes());
            changed = true;
        }
        // font.pixelSize arrives in device pixels, as every Text's does; the document is
        // laid out in dp and scaled when drawn, so it goes back to dp here.
        let o = Options {
            family: self.font_family.clone(),
            font_px: font::size_px(self.pixel_size) / self.scale,
            margin: if self.margin < 0.0 { 24.0 } else { self.margin / self.scale },
            line_height: self.line_height,
            justify: self.justify,
            page_w,
            page_h,
            text: self.color.u32(),
            link: self.link_color.u32(),
            scale_images: self.scale_images,
            ..self.doc.options().clone()
        };
        if self.synced.as_ref() != Some(&o) {
            self.doc.set_options(&o);
            self.synced = Some(o);
            changed = true;
        }
        if changed {
            self.doc.layout();
        }
    }

    pub fn page_count(&mut self) -> i32 {
        match self.page_source() {
            Some(s) => s.borrow_mut().page_count().max(0),
            None => self.doc.page_count(),
        }
    }

    /// dp; the whole flowing column (a page source's: the frame's height, which the caller
    /// knows)
    pub fn document_height(&mut self) -> f32 {
        if self.page_source().is_some() {
            return self.source_h * self.scale;
        }
        self.doc.document_height() * self.scale
    }

    /// x, y: item-local px, as a handler's are
    pub fn link_at(&mut self, x: f32, y: f32) -> String {
        if self.scale <= 0.0 {
            return String::new();
        }
        if let Some(s) = self.page_source() {
            return s.borrow_mut().link_at(self.current_page, x / self.scale, y / self.scale);
        }
        let dy = y / self.scale + if self.paged { self.current_page as f32 * self.doc.page_height() } else { 0.0 };
        self.doc.link_at(x / self.scale, dy)
    }

    pub fn image_at(&mut self, x: f32, y: f32) -> String {
        if self.scale <= 0.0 {
            return String::new();
        }
        if let Some(s) = self.page_source() {
            return s.borrow_mut().image_at(self.current_page, x / self.scale, y / self.scale);
        }
        let dy = y / self.scale + if self.paged { self.current_page as f32 * self.doc.page_height() } else { 0.0 };
        self.doc.image_at(x / self.scale, dy)
    }

    /// the page that anchor is on, -1 if none
    pub fn anchor_at(&mut self, name: &str) -> i32 {
        if self.page_source().is_some() {
            return -1;
        }
        let pos = self.doc.position_of_anchor(name);
        if pos < 0 { -1 } else { self.doc.page_of_position(pos) }
    }

    pub fn title(&mut self) -> String {
        if self.page_source().is_some() { String::new() } else { self.doc.title().to_string() }
    }

    fn end_paint(&mut self) {
        if let Some(set) = PAINTING.with_borrow_mut(Option::take) {
            self.pictures = set;
        }
        // what the paint drew stays; the rest goes
        self.pictures.retain(|e| e.used);
        for e in &mut self.pictures {
            e.used = false;
        }
    }
}

impl CustomItem for DocumentPage {
    fn measure(&mut self, c: &Ctx, con: Constraints) -> Size {
        let scale = if c.scale > 0.0 { c.scale } else { 1.0 };
        // A page needs some width to wrap text at; an unbounded one falls back to the
        // document's own default page width.
        let defaults = Options::default();
        let avail_w_px = if bounded(con.max_w) { con.max_w } else { defaults.page_w * scale };
        let avail_h_px = if bounded(con.max_h) { con.max_h } else { defaults.page_h * scale };
        // Another's pages are whatever size the frame is: nothing to measure.
        if self.page_source().is_some() {
            return Size { w: avail_w_px, h: avail_h_px };
        }
        let page_w = avail_w_px / scale;
        let page_h = if self.paged { avail_h_px / scale } else { -1.0 };
        self.sync(page_w, page_h, scale);
        let h = if self.paged { avail_h_px } else { self.doc.document_height() * scale };
        Size { w: avail_w_px, h }
    }

    fn paint(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect) {
        let scale = if c.scale > 0.0 { c.scale } else { 1.0 };
        let origin = Vec2::new(frame.x, frame.y);
        PAINTING.with_borrow_mut(|p| *p = Some(std::mem::take(&mut self.pictures)));
        let clip = ClipRect::new(frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
        if let Some(s) = self.page_source() {
            self.scale = scale;
            let (w, h) = (frame.w / scale, frame.h / scale);
            let mut s = s.borrow_mut();
            if w != self.source_w || h != self.source_h {
                self.source_w = w;
                self.source_h = h;
                s.set_page_size(w, h);
            }
            let pc = s.page_count();
            if pc > 0 {
                let pg = self.current_page.clamp(0, pc - 1);
                dl.push_clip(clip, true);
                s.draw_page(dl, pg, origin, scale);
                dl.pop_clip();
            }
            drop(s);
            self.end_paint();
            return;
        }
        let page_w = frame.w / scale;
        let page_h = if self.paged { frame.h / scale } else { -1.0 };
        self.sync(page_w, page_h, scale);
        dl.push_clip(clip, true);
        if self.paged {
            let pc = self.doc.page_count().max(1);
            let pg = self.current_page.clamp(0, pc - 1);
            self.doc.draw_page(dl, pg, origin, scale);
        } else {
            self.doc.draw_page(dl, 0, origin, scale);
        }
        dl.pop_clip();
        self.end_paint();
    }

    /// Its own document is laid out from its properties and its frame, which mark it, and
    /// drawn with its pictures: kept while those hold. An app's page source is kept only
    /// when it says when it moves (PageSource::revision()).
    fn paint_sig(&self) -> Option<u64> {
        if let Some(s) = self.page_source() {
            let r = s.borrow_mut().revision();
            return (r != 0).then(|| paint_mix(paint_mix(0, std::rc::Rc::as_ptr(&s) as *const () as usize as u64), r));
        }
        Some(self.pictures.iter().fold(paint_mix(0x0D0C, self.pictures.len() as u64), |h, e| paint_mix(h, e.image.paint_sig())))
    }

    /// A picture inside the document landing may move its text: measured again (sync()
    /// does nothing when nothing it reads changed).
    fn content_changed(&mut self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
