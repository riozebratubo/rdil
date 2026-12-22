//! Text (dil.cpp's `Text`, with RichText and MarkdownText): a string laid out by the font
//! system and drawn in one colour or in runs.
//!
//! A Text's payload is big, so it lives in the tree's side arena of texts and the node
//! holds its index (DECISIONS D13).
//!
//! Left for the stage that brings them: a tap on a link (`onLinkActivated`: pointer
//! handlers, R7b). `link_at` is here.

use rdil_core::used::Optional;
use crate::item::{ItemId, Kind, Node, Tree, UNSET_MARGIN};
use crate::values::{Align, Color, Constraints, Ctx, Rect, Size, bounded};
use rdil_core::Idx;
use rdil_render::draw::{ClipRect, Corners, DrawList, DrawRecording, Flush};
use rdil_render::font::{self, Elide, Layout, Selected, Span, Style, Wrap};
use rdil_text::rich::{self, Run};
use rdil_text::{i18n, ucase};
use std::cell::RefCell;

/// font.capitalization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Capitalization {
    #[default]
    MixedCase,
    AllUppercase,
    AllLowercase,
    Capitalize,
    SmallCaps,
}

/// Text.style: the glyphs drawn again in style_color -- around the text (Outline),
/// one step below it (Raised) or above it (Sunken) -- before the text itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TextStyle {
    #[default]
    Normal,
    Outline,
    Raised,
    Sunken,
}

rdil_core::optional!(Markup);

/// What generated code gives a Text whose `textFormat` is markup: the parsers are in an app
/// that has one.
pub fn markup(m: Markup) -> Markup {
    Markup::used().set();
    m
}

/// How `text` is read: as it is, or as markup worked out while running (DIL's RichText
/// and MarkdownText). Literal markup is parsed by the compiler and arrives through
/// [`Text::set_rich`] on a Plain text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Markup {
    #[default]
    Plain,
    Rich,
    Markdown,
}

/// The index of a Text's payload in the tree's texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextId(pub(crate) Idx<Text>);

/// A layout and what it was made from.
#[derive(Clone, Debug)]
struct Laid {
    lay: Layout,
    body: String,
    st: Style,
    wrap_w: f32,
    wrap: Wrap,
    elide: Elide,
    max_lines: i32,
    weight: i32,
    rich_gen: u32,
    link_col: u32,
    /// i18n::version() it was made in
    lang_ver: u32,
    hyph_lang: String,
    valid: bool,
    /// a new number every time it is made
    rev: u32,
}

impl Default for Laid {
    fn default() -> Laid {
        Laid { lay: Layout::default(), body: String::new(), st: Style::default(), wrap_w: 0.0, wrap: Wrap::None, elide: Elide::None, max_lines: 0, weight: 0, rich_gen: 0, link_col: 0, lang_ver: 0, hyph_lang: String::new(), valid: false, rev: 0 }
    }
}

/// fontSizeMode: the size it was fitted to, and what that was worked out from; `out` 0
/// when it is drawn at its own.
#[derive(Clone, Debug)]
struct Fit {
    body: String,
    box_w: f32,
    box_h: f32,
    px: f32,
    min_px: f32,
    scale: f32,
    mode: i32,
    max_lines: i32,
    wrap: Wrap,
    elide: Elide,
    out: f32,
    /// what it was measured in: another face, spacing or run changes what fits
    st: Style,
    rich_gen: u32,
    font_gen: u32,
    lang_ver: u32,
}

impl Default for Fit {
    fn default() -> Fit {
        Fit { body: String::new(), box_w: -1.0, box_h: -1.0, px: 0.0, min_px: 0.0, scale: 0.0, mode: 0, max_lines: 0, wrap: Wrap::None, elide: Elide::None, out: 0.0, st: Style::default(), rich_gen: 0, font_gen: 0, lang_ver: 0 }
    }
}

/// What painting drew, kept (P5): replayed while everything it was drawn from holds -- the
/// layout (its rev), the colours and styles, the opacity, the atlas, and the sub-pixel
/// phase it landed at.
#[derive(Clone, Debug, Default)]
struct Quads {
    rec: DrawRecording,
    valid: bool,
    rev: u32,
    col: u32,
    style_col: u32,
    epoch: u32,
    font_gen: u32,
    fx: f32,
    fy: f32,
    opacity: f32,
    box_w: f32,
    px: f32,
    scale: f32,
    align: i32,
    flags: u8,
}

/// The face select() gave for the family, the weight and the slant, until any of those
/// or the registry changes.
#[derive(Clone, Debug, Default)]
struct SelCache {
    sel: Option<Selected>,
    family: String,
    weight: i32,
    italic: bool,
    font_gen: u32,
}

/// `text` in another case, made again only when it or the case changed.
#[derive(Clone, Debug, Default)]
struct Cased {
    from: String,
    to: String,
    mode: Capitalization,
}

/// What the node says that a Text is drawn by.
#[derive(Clone, Copy)]
struct Host {
    frame: Rect,
    visible: bool,
    mirrored: bool,
}

#[derive(Clone, Debug)]
pub struct Text {
    pub text: String,
    /// black
    pub color: Color,
    /// 0 = the default size the host set
    pub pixel_size: f32,
    /// the short form of wrapMode: WordWrap
    pub wrap: bool,
    pub h_align: Align,
    /// where the lines sit in a taller box
    pub v_align: Align,
    /// clip: what reaches past the box is cut at it.
    pub clip: bool,

    /// Empty is the default family. The face is looked up through the registry, so a
    /// weight or a slant that was never registered falls back to the nearest one there is.
    pub font_family: String,
    /// 0 is normal; 700 is bold
    pub font_weight: i32,
    pub font_italic: bool,
    /// the short form of weight 700
    pub font_bold: bool,
    /// A line through each line of the text, or under it, in its colour. Paint only.
    pub font_strikeout: bool,
    pub font_underline: bool,
    /// Written in the app's own files rather than in a control's: an empty family and a
    /// zero size then mean the app font.
    pub app_font: bool,
    pub capitalization: Capitalization,
    /// font.letterSpacing and font.wordSpacing, in pixels.
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// fontSizeMode: 0 FixedSize, 1 HorizontalFit, 2 VerticalFit, 3 Fit.
    pub font_size_mode: i32,
    /// pixels; < 0 is 12 dp
    pub minimum_pixel_size: f32,
    /// Room between the box and the text, inside the box. Each side falls back to it.
    pub padding: f32,
    pub left_padding: f32,
    pub right_padding: f32,
    pub top_padding: f32,
    pub bottom_padding: f32,
    pub text_style: TextStyle,
    pub style_color: Color,
    /// drawn from distance-field glyphs, which stay sharp however the text is scaled
    pub distance_field: bool,
    pub wrap_mode: Wrap,
    pub elide: Elide,
    /// 0 is no limit
    pub maximum_line_count: i32,
    pub hyphenation: bool,
    pub hyphenation_language: String,
    /// A multiple of the font's line height, or an absolute number of dp when
    /// `line_height_fixed`.
    pub line_height: f32,
    pub line_height_fixed: bool,
    /// What a link in markup is drawn in, unless the markup gives it a colour of its own.
    pub link_color: Color,
    pub markup: Markup,
    /// linkActivated(link): a tap on a link of marked-up text says which
    pub on_link_activated: Option<crate::input::Fire>,

    // The last layouts, so that contentWidth and the rest have an answer between frames:
    // what measuring asked for (0) and what painting asked for (1), which differ when the
    // text is elided. `last` is the one made or used most recently.
    laid: [Laid; 2],
    last: usize,
    /// Slot 2, made the first time it is wanted: a wrapping text measured with no width
    /// to wrap at -- what a row asks first, to learn how wide the text would like to be,
    /// before it asks again at the width it can give. With one measuring slot the two asks
    /// took turns in it, and a row laid out again measured its clean, wrapping label four
    /// times, each a whole layout of the paragraph (review 2026-12-11 A11). A text that
    /// does not wrap never has one.
    laid_wide: Option<Box<Laid>>,
    /// The painted layout's `rev` the runs in `fspans` were last made for painting with,
    /// 0 when they were made for anything else since: a paint that only replays what it
    /// drew makes none (review 2026-12-11 A12).
    spans_for: u32,
    fit: Fit,
    quads: Quads,
    sel: RefCell<SelCache>,
    cased: Option<Box<Cased>>,
    links: Vec<String>,
    // where painting last put the text, for link_at(): the origin and box in px, the
    // alignment, and the frame's px per dp
    paint_left: f32,
    paint_top: f32,
    paint_box: f32,
    paint_align: i32,
    paint_scale: f32,
    rich: bool,
    /// bumped by set_rich: the runs may differ
    rich_gen: u32,
    plain: String,
    rich_spans: Vec<Run>,
    fspans: Vec<Span>,
    parsed_from: Option<String>,
}

impl Default for Text {
    fn default() -> Text {
        Text {
            text: String::new(),
            color: Color::rgba(0, 0, 0, 255),
            pixel_size: 0.0,
            wrap: false,
            h_align: Align::Implicit,
            v_align: Align::Start,
            clip: false,
            font_family: String::new(),
            font_weight: 0,
            font_italic: false,
            font_bold: false,
            font_strikeout: false,
            font_underline: false,
            app_font: false,
            capitalization: Capitalization::MixedCase,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            font_size_mode: 0,
            minimum_pixel_size: -1.0,
            padding: 0.0,
            left_padding: UNSET_MARGIN,
            right_padding: UNSET_MARGIN,
            top_padding: UNSET_MARGIN,
            bottom_padding: UNSET_MARGIN,
            text_style: TextStyle::Normal,
            style_color: Color::rgba(0, 0, 0, 255),
            distance_field: false,
            wrap_mode: Wrap::None,
            elide: Elide::None,
            maximum_line_count: 0,
            hyphenation: false,
            hyphenation_language: String::new(),
            line_height: 1.0,
            line_height_fixed: false,
            link_color: Color::rgba(0, 0, 255, 255),
            markup: Markup::Plain,
            on_link_activated: None,
            laid: [Laid::default(), Laid::default()],
            last: 0,
            laid_wide: None,
            spans_for: 0,
            fit: Fit::default(),
            quads: Quads::default(),
            sel: RefCell::new(SelCache::default()),
            cased: None,
            links: Vec::new(),
            paint_left: 0.0,
            paint_top: 0.0,
            paint_box: 0.0,
            paint_align: 0,
            paint_scale: 1.0,
            rich: false,
            rich_gen: 0,
            plain: String::new(),
            rich_spans: Vec::new(),
            fspans: Vec::new(),
            parsed_from: None,
        }
    }
}

/// The revision numbers of every layout made (DIL's `static uint32_t revs`).
fn next_rev() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static REVS: AtomicU32 = AtomicU32::new(0);
    REVS.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

impl Text {
    pub fn pad_left(&self) -> f32 {
        if self.left_padding > UNSET_MARGIN { self.left_padding } else { self.padding }
    }
    pub fn pad_right(&self) -> f32 {
        if self.right_padding > UNSET_MARGIN { self.right_padding } else { self.padding }
    }
    pub fn pad_top(&self) -> f32 {
        if self.top_padding > UNSET_MARGIN { self.top_padding } else { self.padding }
    }
    pub fn pad_bottom(&self) -> f32 {
        if self.bottom_padding > UNSET_MARGIN { self.bottom_padding } else { self.padding }
    }

    // ---- what it came to, read back: from the last time it was measured or painted ----

    pub fn content_width(&self) -> f32 {
        self.shown().w
    }
    pub fn content_height(&self) -> f32 {
        self.shown().h
    }
    pub fn line_count(&self) -> i32 {
        self.shown().lines.len() as i32
    }
    pub fn truncated(&self) -> bool {
        self.shown().truncated
    }

    /// The layout contentWidth, lineCount and truncated report: the painted one while it
    /// is of the text as it now is, whichever was laid last. Measuring lays the text out
    /// unelided, so read from "the last one made", a Text that was measured again and not
    /// painted said it was not truncated while it stood elided on screen. Before it has
    /// been painted, or once the text or its font changed, the measured one is all there
    /// is.
    /// Layout slot `i`: 0 measured, 1 painted, 2 measured with no width to wrap at
    /// (`laid_wide`; the measured one while there is none).
    fn slot(&self, i: usize) -> &Laid {
        if i == 2 { self.laid_wide.as_deref().unwrap_or(&self.laid[0]) } else { &self.laid[i] }
    }

    fn shown(&self) -> &Layout {
        // (m: the one measuring made last)
        let (m, p) = (self.slot(if self.last == 2 { 2 } else { 0 }), &self.laid[1]);
        if p.valid && (self.last == 1 || (m.valid && m.body == p.body && m.rich_gen == p.rich_gen && m.weight == p.weight && m.max_lines == p.max_lines && m.st.face == p.st.face && m.st.px == p.st.px && m.st.letter_spacing == p.st.letter_spacing && m.st.word_spacing == p.st.word_spacing)) {
            return &p.lay;
        }
        &self.slot(self.last).lay
    }

    fn font_px(&self) -> f32 {
        font::text_px(self.pixel_size, self.app_font)
    }

    fn effective_wrap(&self) -> Wrap {
        if self.wrap_mode != Wrap::None {
            self.wrap_mode
        } else if self.wrap {
            Wrap::Word
        } else {
            Wrap::None
        }
    }

    /// The face and size this text draws with, which TextMetrics reads too. `scale` is the
    /// frame's, which an absolute lineHeight is in dp against.
    pub fn style(&self, scale: f32, mirrored: bool) -> Style {
        let px = if self.font_size_mode != 0 && self.fit.out > 0.0 { self.fit.out } else { self.font_px() };
        self.style_at(scale, px, mirrored)
    }

    /// The same at `px` pixels rather than the size it is drawn at.
    pub fn style_at(&self, scale: f32, px: f32, mirrored: bool) -> Style {
        let weight = if self.font_bold { font::WEIGHT_BOLD } else { self.font_weight };
        // The app font, when this text names no family of its own; the answer moves with
        // font::generation(), which set_app_font() bumps.
        let sel = {
            let mut c = self.sel.borrow_mut();
            let fonts = font::generation();
            match c.sel {
                Some(sel) if c.font_gen == fonts && c.weight == weight && c.italic == self.font_italic && c.family == self.font_family => sel,
                _ => {
                    let sel = font::select(font::text_family(&self.font_family, self.app_font).as_deref(), weight, self.font_italic);
                    *c = SelCache { sel: Some(sel), family: self.font_family.clone(), weight, italic: self.font_italic, font_gen: fonts };
                    sel
                }
            }
        };
        let mut s = Style { face: sel.face, fake_bold: sel.fake_bold, fake_italic: sel.fake_italic, px, letter_spacing: self.letter_spacing, word_spacing: self.word_spacing, small_caps: self.capitalization == Capitalization::SmallCaps, ..Style::default() };
        // Complex text: a paragraph with no strong character reads the way the layout
        // does, and the shaper is told the language.
        s.rtl_default = mirrored;
        s.lang = i18n::current_language();
        s.hyphenate = self.hyphenation;
        s.hyph_lang.clone_from(&self.hyphenation_language);
        s.sdf = self.distance_field;
        // lineHeight: a multiple of what the font advances a line by, or an absolute
        // number when the mode says so -- and that one is in dp.
        s.line_height = if self.line_height_fixed { self.line_height * scale } else { self.line_height * font::line_height(s.face, s.px) };
        if s.line_height <= 0.0 {
            s.line_height = font::line_height(s.face, s.px);
        }
        s
    }

    /// The plain string and the runs over it, for text written as markup: from the
    /// compiler when it was a literal, from the parser when it was not. The links the runs
    /// name are added after, with [`Text::add_link`].
    pub fn set_rich(&mut self, plain: &str, spans: &[Run]) {
        self.plain = plain.to_string();
        self.rich_spans = spans.to_vec();
        self.rich = true;
        self.rich_gen = self.rich_gen.wrapping_add(1);
        self.links.clear(); // the new runs' links come after
    }

    /// The address of one `<a href>` link, which a run's `link` indexes.
    /// The frame's px per dp when it was last painted.
    pub(crate) fn paint_scale(&self) -> f32 {
        self.paint_scale
    }

    pub fn add_link(&mut self, address: &str) {
        self.links.push(address.to_string());
    }

    pub fn links(&self) -> &[String] {
        &self.links
    }

    /// `text` parsed into the plain text and runs when it changed. Called before anything
    /// is measured or painted, so the layout of a frame is that of the text the frame has.
    fn refresh_markup(&mut self) {
        if !Markup::used().on() || self.markup == Markup::Plain || self.parsed_from.as_deref() == Some(self.text.as_str()) {
            return;
        }
        self.parsed_from = Some(self.text.clone());
        let parsed = if self.markup == Markup::Markdown { rich::parse(&rich::markdown_to_markup(&self.text), true) } else { rich::parse(&self.text, true) };
        self.set_rich(&parsed.plain, &parsed.runs);
        self.links = parsed.links;
    }

    /// What is actually laid out: `text`, or the plain string markup came to, or `text` in
    /// the case capitalization asks for. Markup keeps the case it was written in: its
    /// runs are offsets into the string, which a case change may make longer.
    fn body(&mut self) -> String {
        if self.rich {
            return self.plain.clone();
        }
        if self.capitalization == Capitalization::MixedCase {
            return self.text.clone();
        }
        let c = self.cased.get_or_insert_with(Box::default); // its mode is MixedCase: a miss
        if c.mode != self.capitalization || c.from != self.text {
            c.from.clone_from(&self.text);
            c.mode = self.capitalization;
            c.to = match self.capitalization {
                Capitalization::AllUppercase => ucase::upper(&self.text),
                Capitalization::AllLowercase => ucase::lower(&self.text),
                Capitalization::SmallCaps => self.text.clone(), // drawn so, not recased
                _ => ucase::capitalize(&self.text),
            };
        }
        c.to.clone()
    }

    /// The runs in the form the font system wants: a face per run, picked the same way
    /// the Text's own is, so `<b>` inside a serif Text is serif bold.
    fn build_spans(&mut self, base: &Style) {
        self.spans_for = 0; // whoever made them for painting says so after
        self.fspans.clear();
        if self.rich_spans.is_empty() {
            return;
        }
        self.fspans.reserve(self.rich_spans.len());
        for r in &self.rich_spans {
            let mut s = Span { from: r.from as usize, to: r.to as usize, ..Span::default() };
            if r.px > 0.0 {
                s.px = r.px;
            } else if r.scale > 0.0 {
                s.px = base.px * r.scale; // <font size="+2">: relative to the Text's own
            }
            // <u> and a link underlined, <s> and <del> struck out: StyledText
            s.deco = (if r.underline > 0 || r.link >= 0 { font::UNDERLINE } else { 0 }) | (if r.strike > 0 { font::STRIKE_OUT } else { 0 });
            if r.has_color {
                s.col = r.color;
                s.has_col = true;
            } else if r.link >= 0 {
                s.col = self.link_color.u32();
                s.has_col = true;
            }
            s.has_style = true;
            if r.bold >= 0 || r.italic >= 0 {
                let w = if r.bold > 0 || self.font_bold { font::WEIGHT_BOLD } else { self.font_weight };
                let it = r.italic > 0 || self.font_italic;
                let sel = font::select(font::text_family(&self.font_family, self.app_font).as_deref(), w, it);
                (s.face, s.fake_bold, s.fake_italic) = (sel.face, sel.fake_bold, sel.fake_italic);
            } else {
                (s.fake_bold, s.fake_italic) = (base.fake_bold, base.fake_italic);
            }
            self.fspans.push(s);
        }
    }

    /// Layout `slot`, made again only when what it would be made from changed.
    fn lay(&mut self, slot: usize, s: &Style, body: &str, wrap_w: f32, w: Wrap, e: Elide) {
        self.last = slot;
        let weight = (self.font_bold as i32) | ((self.font_italic as i32) << 1) | (((self.font_weight as u32) << 2) as i32);
        let l = self.slot(slot);
        // (slot 2 with no layout of its own yet reads as slot 0: made, whatever that holds)
        if (slot != 2 || self.laid_wide.is_some())
            && l.valid
            && l.wrap_w == wrap_w
            && l.wrap == w
            && l.elide == e
            && l.max_lines == self.maximum_line_count
            && l.weight == weight
            && l.rich_gen == self.rich_gen
            && l.link_col == self.link_color.u32()
            && l.st.face == s.face
            && l.st.px == s.px
            && l.st.fake_bold == s.fake_bold
            && l.st.fake_italic == s.fake_italic
            && l.st.line_height == s.line_height
            && l.st.dir == s.dir
            && l.st.rtl_default == s.rtl_default
            && l.st.hyphenate == s.hyphenate
            && l.hyph_lang == self.hyphenation_language
            && l.st.letter_spacing == s.letter_spacing
            && l.st.word_spacing == s.word_spacing
            && l.st.small_caps == s.small_caps
            && l.lang_ver == i18n::version()
            && l.body == body
        {
            return;
        }
        self.build_spans(s);
        let l: &mut Laid = if slot == 2 { &mut **self.laid_wide.get_or_insert_with(Box::default) } else { &mut self.laid[slot] };
        font::lay_out(&mut l.lay, s, body.as_bytes(), &self.fspans, wrap_w, w, self.maximum_line_count, e);
        l.rev = next_rev();
        l.body = body.to_string();
        l.st = s.clone();
        (l.wrap_w, l.wrap, l.elide, l.max_lines, l.weight) = (wrap_w, w, e, self.maximum_line_count, weight);
        (l.rich_gen, l.link_col, l.lang_ver) = (self.rich_gen, self.link_color.u32(), i18n::version());
        l.hyph_lang.clone_from(&self.hyphenation_language);
        l.valid = true;
    }

    /// fontSizeMode (a search): the largest whole dp size between the
    /// minimum and the text's own at which it fits the box -- the minimum when none does
    /// -- worked out again only when what it depends on changed.
    fn fit_px(&mut self, c: &Ctx, body: &str, box_w: f32, box_h: f32, w: Wrap, mirrored: bool) -> f32 {
        let k = if c.scale > 0.0 { c.scale } else { 1.0 };
        let own = self.font_px();
        let min_px = own.min(if self.minimum_pixel_size >= 0.0 { self.minimum_pixel_size } else { 12.0 * k });
        let at_own = self.style_at(c.scale, own, mirrored);
        let f = &self.fit;
        if f.body == body
            && f.box_w == box_w
            && f.box_h == box_h
            && f.px == own
            && f.min_px == min_px
            && f.scale == k
            && f.mode == self.font_size_mode
            && f.max_lines == self.maximum_line_count
            && f.wrap == w
            && f.elide == self.elide
            && f.out > 0.0
            && f.st.face == at_own.face
            && f.st.fake_bold == at_own.fake_bold
            && f.st.fake_italic == at_own.fake_italic
            && f.st.letter_spacing == at_own.letter_spacing
            && f.st.word_spacing == at_own.word_spacing
            && f.st.small_caps == at_own.small_caps
            && f.st.line_height == at_own.line_height
            && f.st.hyphenate == at_own.hyphenate
            && f.st.rtl_default == at_own.rtl_default
            && f.rich_gen == self.rich_gen
            && f.font_gen == font::generation()
            && f.lang_ver == i18n::version()
        {
            return f.out;
        }
        let across = self.font_size_mode == 1 || self.font_size_mode == 3;
        let down = self.font_size_mode == 2 || self.font_size_mode == 3;
        let wrap_w = if w != Wrap::None || self.elide != Elide::None { box_w } else { 0.0 };
        let (scale, max_lines, elide) = (c.scale, self.maximum_line_count, self.elide);
        let mut lay = Layout::default();
        let mut fits = |t: &mut Text, px: f32| {
            let s = t.style_at(scale, px, mirrored);
            t.build_spans(&s);
            font::lay_out(&mut lay, &s, body.as_bytes(), &t.fspans, wrap_w, w, max_lines, elide);
            (!across || lay.w <= box_w + 0.5) && (!down || lay.h <= box_h + 0.5) && !lay.truncated
        };
        let mut out = own;
        if !fits(self, own) {
            // whole dp: the largest that fits
            let (mut lo, mut hi) = ((min_px / k).ceil() as i32, (own / k).floor() as i32);
            if hi as f32 * k >= own {
                hi -= 1;
            }
            let mut best = lo;
            while lo <= hi {
                let mid = (lo + hi) / 2;
                if fits(self, mid as f32 * k) {
                    best = mid;
                    lo = mid + 1;
                } else {
                    hi = mid - 1;
                }
            }
            out = min_px.max(best as f32 * k);
        }
        self.fit = Fit { body: body.to_string(), box_w, box_h, px: own, min_px, scale: k, mode: self.font_size_mode, max_lines, wrap: w, elide, out, st: at_own, rich_gen: self.rich_gen, font_gen: font::generation(), lang_ver: i18n::version() };
        out
    }

    /// The font's ascent at the size this text is drawn at: where its first line sits,
    /// from the top of the item.
    fn baseline(&self, mirrored: bool) -> f32 {
        let s = self.style(1.0, mirrored);
        // lower by however far a bigger span on the first line moved its baseline down
        let mut down = 0.0;
        let l = self.slot(self.last);
        if l.valid && l.lay.lines.first().is_some_and(|ln| ln.h > 0.0) && l.st.face == s.face && l.st.px == s.px {
            down = l.lay.lines[0].base - (font::ascent(s.face, s.px) + 0.5).floor();
        }
        self.pad_top() + font::ascent(s.face, s.px) + down
    }

    fn measure_content(&mut self, c: &Ctx, con: Constraints, mirrored: bool) -> Size {
        self.refresh_markup();
        // its own size, fitted or not: what it is drawn at changes nothing here
        let s = self.style_at(c.scale, self.font_px(), mirrored);
        let body = self.body();
        let (pad_w, pad_h) = (self.pad_left() + self.pad_right(), self.pad_top() + self.pad_bottom());
        // An empty string still occupies a line box, so a label appearing or disappearing
        // does not make the rest of the column jump.
        if body.is_empty() {
            let l = &mut self.laid[0];
            l.lay.lines.clear();
            (l.lay.w, l.lay.h, l.lay.truncated) = (0.0, s.line_height, false);
            l.valid = false;
            self.last = 0;
            return Size { w: pad_w, h: s.line_height + pad_h };
        }
        let w = self.effective_wrap();
        let wrap_w = if w != Wrap::None && bounded(con.max_w) { (con.max_w - pad_w).max(1.0) } else { 0.0 };
        // Measured unelided: eliding is what happens when the text meets the width it was
        // given, and that is not known until it has one. DIL reports the same.
        // A wrapping text asked with no width to wrap at has a slot of its own (laid_wide),
        // so that ask and the one at a width do not take turns in one.
        let slot = if w != Wrap::None && wrap_w == 0.0 { 2 } else { 0 };
        self.lay(slot, &s, &body, wrap_w, w, Elide::None);
        let lay = &self.slot(slot).lay;
        Size { w: lay.w + pad_w, h: lay.h + pad_h }
    }

    fn paint(&mut self, c: &Ctx, dl: &mut DrawList, h: Host) {
        self.refresh_markup(); // a Text whose size is set is painted without being measured
        if self.clip && h.visible {
            dl.push_clip(ClipRect { x0: h.frame.x, y0: h.frame.y, x1: h.frame.x + h.frame.w, y1: h.frame.y + h.frame.h }, true);
            self.paint_text(c, dl, h);
            dl.pop_clip();
            return;
        }
        self.paint_text(c, dl, h);
    }

    fn paint_text(&mut self, c: &Ctx, dl: &mut DrawList, h: Host) {
        let body = self.body();
        if !h.visible || body.is_empty() {
            return;
        }
        let w = self.effective_wrap();
        // The width the text meets: what wraps it, what elides it, and what it is aligned
        // inside -- the box less its padding.
        let frame = h.frame;
        let left = frame.x + self.pad_left();
        let box_w = (frame.w - self.pad_left() - self.pad_right()).max(0.0);
        let box_h = (frame.h - self.pad_top() - self.pad_bottom()).max(0.0);
        let wrap_w = if w != Wrap::None || self.elide != Elide::None { box_w } else { 0.0 };

        // fontSizeMode: the size it fits the box at, then drawn at that
        self.fit.out = if self.font_size_mode != 0 { self.fit_px(c, &body, box_w, box_h, w, h.mirrored) } else { 0.0 };
        let s = self.style(c.scale, h.mirrored);
        self.lay(1, &s, &body, wrap_w, w, self.elide);
        // What the runs are drawn with (and link_at() hits): made again only when they
        // are not this layout's already. A rich text picked a face for each of its runs on
        // every paint, also one that only replays what it drew (review 2026-12-11 A12; DIL
        // makes them where it draws, and again in link_at()).
        if self.spans_for != self.laid[1].rev {
            self.build_spans(&s);
            self.spans_for = self.laid[1].rev;
        }

        // effectiveHorizontalAlignment: a mirrored Text's written left is its right.
        // Left unwritten (Implicit) it follows each paragraph's own direction.
        let turned = |a: Align| if !h.mirrored { a } else if a == Align::Start { Align::End } else if a == Align::End { Align::Start } else { a };
        let align = match self.h_align {
            Align::Implicit => font::ALIGN_AUTO,
            Align::Justify => font::ALIGN_JUSTIFY,
            a => match turned(a) {
                Align::Center => 1,
                Align::End => 2,
                _ => 0,
            },
        };
        // in a box taller than its lines, verticalAlignment says where they go
        let lay_h = self.laid[1].lay.h;
        let mut top = frame.y + self.pad_top();
        if self.v_align != Align::Start && box_h > lay_h {
            top += (box_h - lay_h) * if self.v_align == Align::Center { 0.5 } else { 1.0 };
        }
        // where it went, for link_at()
        (self.paint_left, self.paint_top, self.paint_box, self.paint_align) = (left, top, box_w, align);
        self.paint_scale = if c.scale > 0.0 { c.scale } else { 1.0 };

        // From what it drew last time, when that still holds (P5). Not for a text of many
        // lines, whose recording would hold every line where drawing it draws only those
        // inside the clip.
        let can = dl.transform_translation_only() && self.laid[1].lay.lines.len() <= 64;
        if can {
            let at = rdil_render::draw::Vec2::new(left + dl.transform().tx, top + dl.transform().ty);
            // Text lands on whole units of its own coordinates, so the phase that matters
            // is the fraction of where it is in them. A system rasteriser's glyphs are put
            // on whole device pixels instead, so there the phase is where it lands on the
            // screen.
            let dev = font::raster() != font::Raster::Stb;
            let (ux, uy) = if dev { (at.x, at.y) } else { (left, top) };
            let (fx, fy) = (ux - font::snap_down(ux), uy - font::snap_down(uy));
            let flags = self.text_style as u8 | (if self.font_strikeout { 8 } else { 0 }) | (if self.font_underline { 16 } else { 0 }) | (if self.distance_field { 32 } else { 0 });
            let rev = self.laid[1].rev;
            let q = &self.quads;
            if q.valid && q.rev == rev && q.col == self.color.u32() && q.style_col == self.style_color.u32() && q.epoch == font::atlas_epoch() && q.font_gen == font::generation() && q.fx == fx && q.fy == fy && q.opacity == dl.opacity() && q.box_w == box_w && q.px == c.px && q.scale == c.scale && q.align == align && q.flags == flags {
                dl.replay(&q.rec, at);
                return;
            }
            let mark = dl.record_begin();
            self.draw_text(c, dl, &s, &body, left, top, box_w, align);
            let mut rec = std::mem::take(&mut self.quads.rec);
            let valid = dl.record_end(&mark, at, &mut rec);
            self.quads.rec = rec;
            self.quads.valid = valid;
            if valid {
                let q = &mut self.quads;
                (q.rev, q.col, q.style_col, q.epoch, q.font_gen) = (rev, self.color.u32(), self.style_color.u32(), font::atlas_epoch(), font::generation());
                (q.fx, q.fy, q.opacity, q.box_w, q.px, q.scale, q.align, q.flags) = (fx, fy, dl.opacity(), box_w, c.px, c.scale, align, flags);
                dl.replay(&q.rec, at);
                return;
            }
        }
        self.draw_text(c, dl, &s, &body, left, top, box_w, align);
    }

    /// What paint_text() draws, at that place: the ghosts of a styled text, the text, its
    /// lines.
    #[allow(clippy::too_many_arguments)]
    fn draw_text(&self, c: &Ctx, dl: &mut DrawList, s: &Style, body: &str, left: f32, top: f32, box_w: f32, align: i32) {
        use rdil_render::draw::Vec2;
        let lay = &self.laid[1].lay;
        let t = body.as_bytes();
        // Text.style: the same layout drawn in styleColor first, every run in it (a run's
        // own colour is the text's, not its outline's).
        if self.text_style != TextStyle::Normal && self.style_color.opaque() {
            let plain: Vec<Span> = self.fspans.iter().map(|sp| Span { has_col: false, ..*sp }).collect();
            let sc = self.style_color.u32();
            let mut ghost = |dx: f32, dy: f32| font::draw(dl, s, lay, t, &plain, Vec2::new(left + dx, top + dy), sc, align, box_w);
            // About half a dp, and never under a device pixel: the width of a thin outline
            // comes to on a phone. In whole pixels, as font::draw() starts a run on the
            // pixel at or before where it is asked to.
            let d = c.px.max(0.6 * c.scale).round().max(1.0);
            if self.text_style == TextStyle::Outline {
                // (DIL's 0.7071f itself, not the constant: the same pixels)
                #[allow(clippy::approx_constant)]
                let k = (d * 0.7071).round().max(1.0);
                for (dx, dy) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d), (-k, -k), (k, -k), (-k, k), (k, k)] {
                    ghost(dx, dy);
                }
            } else {
                ghost(0.0, if self.text_style == TextStyle::Raised { d } else { -d });
            }
        }
        font::draw(dl, s, lay, t, &self.fspans, Vec2::new(left, top), self.color.u32(), align, box_w);

        // font.strikeout / font.underline: each line's own extent, as aligned
        if (self.font_strikeout || self.font_underline) && !lay.lines.is_empty() {
            // Placed as on a line of the text's own height, from its baseline: a line a
            // bigger span made taller carries them down with it.
            let lh = if s.line_height > 0.0 { s.line_height } else { font::line_height(s.face, s.px) };
            let ascent = font::ascent(s.face, s.px);
            let a0 = (ascent + 0.5).floor();
            // From the baseline by the face's own metrics, as a text node places
            // them.
            let (under, thick) = font::decoration_metrics(s.face, s.px, if s.fake_bold != 0 { 700 } else { 400 });
            let thick = c.px.max(thick);
            let col = self.color.u32();
            for (i, ln) in lay.lines.iter().enumerate() {
                if ln.width <= 0.0 {
                    continue;
                }
                // as font::draw() puts the line: implicit alignment by its own direction
                let x = font::line_left(s, lay, t, i, left, align, box_w);
                let y = font::snap_down(top) + if ln.h > 0.0 { ln.top + ln.base - a0 } else { font::line_offset(i, lh) };
                // a justified line reaches across the box
                let wd = if font::justify_space(lay, t, i, align, box_w) > 0.0 { box_w } else { ln.width };
                let base = y + a0;
                if self.font_strikeout {
                    let ys = (base - ascent / 3.0).round();
                    dl.add_rect_filled(Vec2::new(x, ys), Vec2::new(x + wd, ys + thick), col, Corners::default(), Flush::default());
                }
                if self.font_underline {
                    let yu = (base + under).round();
                    dl.add_rect_filled(Vec2::new(x, yu), Vec2::new(x + wd, yu + thick), col, Corners::default(), Flush::default());
                }
            }
        }
    }

    /// linkAt(x, y): the address of the link drawn at (x, y) -- dp, from the
    /// element's corner -- as it was last painted; None on none.
    fn link_at(&self, frame: Rect, x: f32, y: f32) -> Option<&str> {
        let l = &self.laid[1]; // what paint() drew
        if self.links.is_empty() || !l.valid || self.rich_spans.is_empty() {
            return None;
        }
        use rdil_render::draw::Vec2;
        let p = Vec2::new(frame.x + x * self.paint_scale, frame.y + y * self.paint_scale);
        let at = font::hit(&l.st, &l.lay, l.body.as_bytes(), &self.fspans, Vec2::new(self.paint_left, self.paint_top), self.paint_align, self.paint_box, p);
        if at == font::NO_HIT {
            return None;
        }
        self.rich_spans.iter().find(|r| at >= r.from as usize && at < r.to as usize && r.link >= 0 && (r.link as usize) < self.links.len()).map(|r| self.links[r.link as usize].as_str())
    }
}

impl Tree {
    /// Makes a Text, in no container yet.
    pub fn create_text(&mut self, text: Text) -> ItemId {
        let t = TextId(self.texts.insert(text));
        self.create(Kind::Text(t))
    }

    fn text_id(&self, id: ItemId) -> Option<TextId> {
        match self.nodes.get(id.0)?.kind {
            Kind::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The item's Text, when it is one.
    pub fn text(&self, id: ItemId) -> Option<&Text> {
        self.texts.get(self.text_id(id)?.0)
    }

    /// ...to write its fields. A write that changes what it measures to is followed by
    /// [`Tree::relayout`], one that changes only how it draws by [`Tree::repaint`].
    pub fn text_mut(&mut self, id: ItemId) -> Option<&mut Text> {
        let t = self.text_id(id)?;
        self.texts.get_mut(t.0)
    }

    fn text_and_node(&mut self, id: ItemId) -> Option<(&mut Text, &Node)> {
        let n = self.nodes.get(id.0)?;
        let Kind::Text(t) = n.kind else { return None };
        Some((self.texts.get_mut(t.0)?, n))
    }

    pub(crate) fn text_baseline(&self, id: ItemId) -> f32 {
        let Some(n) = self.nodes.get(id.0) else { return 0.0 };
        self.text(id).map_or(0.0, |t| t.baseline(n.mirrored()))
    }

    pub(crate) fn text_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some((t, n)) = self.text_and_node(id) else { return Size::default() };
        t.measure_content(c, con, n.mirrored())
    }

    /// implicitHeight is the height at the width the text has: a wrapping text laid
    /// out at 200 dp reports the lines that come of it. The width stays the natural one,
    /// or nothing that is as wide as its text could ever grow.
    pub(crate) fn text_implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        let Some((t, n)) = self.text_and_node(id) else { return Size::default() };
        let mirrored = n.mirrored();
        let mut s = t.measure_content(c, Constraints::default(), mirrored);
        if n.frame.w > 0.0 && t.effective_wrap() != Wrap::None {
            s.h = t.measure_content(c, Constraints { max_w: n.frame.w, ..Constraints::default() }, mirrored).h;
        }
        // The width is the text's whole width, held to `minWidth` but not cut to
        // `maxWidth`: the maximum is where the text elides, and what reads a Text's
        // implicitWidth wants to know how wide it would be uncut.
        let b = n.implicit_bounded(s);
        Size { w: if n.implicit_w >= 0.0 { b.w } else { s.w.max(n.min_w) }, h: b.h }
    }

    pub(crate) fn text_paint(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        let Some((t, n)) = self.text_and_node(id) else { return };
        let h = Host { frame: n.frame, visible: n.visible, mirrored: n.mirrored() };
        t.paint(c, dl, h);
    }

    /// linkAt(x, y) on a Text: dp from the element's corner.
    pub fn text_link_at(&self, id: ItemId, x: f32, y: f32) -> Option<&str> {
        self.text(id)?.link_at(self.frame(id), x, y)
    }

    pub(crate) fn text_forget(&mut self, id: ItemId) {
        if let Some(t) = self.text_id(id) {
            self.texts.remove(t.0);
        }
    }
}
