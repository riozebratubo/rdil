//! The three elements that are about fonts rather than made of them: FontLoader,
//! TextMetrics and FontMetrics (dil_fontelems.cpp). None of them is in the picture.

use crate::item::{ItemId, Kind, Tree};
use crate::pictures::read_asset;
use crate::text::Capitalization;
use crate::values::Ctx;
use rdil_render::font::{self, Elide, Layout, Style, Wrap};
use rdil_text::ucase;

/// The font fields FontMetrics and TextMetrics both take.
#[derive(Clone, Debug, Default)]
pub struct FontFields {
    pub font_family: String,
    pub font_weight: i32,
    pub font_italic: bool,
    pub font_bold: bool,
    pub pixel_size: f32,
    /// as a Text's: set in an app's own files
    pub app_font: bool,
}

impl FontFields {
    fn style(&self) -> Style {
        let weight = if self.font_bold { font::WEIGHT_BOLD } else { self.font_weight };
        let sel = font::select(font::text_family(&self.font_family, self.app_font).as_deref(), weight, self.font_italic);
        Style { face: sel.face, fake_bold: sel.fake_bold, fake_italic: sel.fake_italic, px: font::text_px(self.pixel_size, self.app_font), ..Style::default() }
    }
}

/// What a face measures to, whatever is written in it. Every number read back is dp.
#[derive(Clone, Debug, Default)]
pub struct FontMetrics {
    pub font: FontFields,
    ascent: f32,
    descent: f32,
    height: f32,
    line_spacing: f32,
    average_width: f32,
}

impl FontMetrics {
    pub fn ascent(&self) -> f32 {
        self.ascent
    }
    pub fn descent(&self) -> f32 {
        self.descent
    }
    pub fn font_height(&self) -> f32 {
        self.height
    }
    pub fn line_spacing(&self) -> f32 {
        self.line_spacing
    }
    pub fn average_width(&self) -> f32 {
        self.average_width
    }
}

/// What one string measures to in one face.
#[derive(Clone, Debug, Default)]
pub struct TextMetrics {
    pub font: FontFields,
    pub text: String,
    pub elide: Elide,
    /// px; 0 is no limit
    pub elide_width: f32,
    pub letter_spacing: f32,
    pub capitalization: Capitalization,
    width: f32,
    height: f32,
    lines: i32,
    truncated: bool,
}

impl TextMetrics {
    pub fn advance_width(&self) -> f32 {
        self.width
    }
    pub fn text_height(&self) -> f32 {
        self.height
    }
    pub fn line_count(&self) -> i32 {
        self.lines
    }
    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

#[derive(Clone, Debug, Default)]
pub struct FontLoader {
    /// What to register it as. Empty takes the name out of the file.
    pub family: String,
    pub weight: i32,
    pub italic: bool,
    source: String,
    name: String,
    /// Null, Ready, Error: 0, 1, 2
    status: i32,
    loaded: bool,
}

impl FontLoader {
    pub fn source(&self) -> &str {
        &self.source
    }
    /// The family the face went in under, once it has loaded.
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn status(&self) -> i32 {
        self.status
    }

    fn load(&mut self) {
        if self.loaded || self.source.is_empty() {
            return;
        }
        self.loaded = true;
        // An asset first, then a path. Remembered under the asset's name, so one made again
        // gets the face the first loaded.
        let key = format!("asset:{}", self.source);
        let mut face = font::find_named(&key);
        if face.is_none() {
            face = match read_asset(&self.source) {
                Some(bytes) if !bytes.is_empty() => font::load_named(&key, &bytes),
                _ => font::load_file(&self.source),
            };
        }
        if face.is_none() {
            self.status = 2;
            return;
        }
        self.name = if self.family.is_empty() { font::family_name(face) } else { self.family.clone() };
        if self.name.is_empty() {
            self.name = self.source.clone();
        }
        font::register_face(&self.name, if self.weight > 0 { self.weight } else { font::WEIGHT_NORMAL }, self.italic, face);
        self.status = 1;
    }
}

// ---- bundled fonts (the app's `fonts`, DIL's FONTS in dil_app()) ----

/// A font the app bundles: where it is in the app, and the family to register it as (empty:
/// the file's own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundledFont {
    pub asset: &'static str,
    pub family: &'static str,
}

/// An asset's bytes where they are, good for the life of the process; None where a host
/// cannot map one, and its asset reader is asked instead.
pub type AssetMapper = fn(&str) -> Option<&'static [u8]>;

thread_local! {
    static BUNDLED: std::cell::RefCell<(Vec<BundledFont>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

/// The app's fonts (its `dil_init_modules`); one that comes again is registered once.
pub fn add_bundled_fonts(fonts: &[BundledFont]) {
    BUNDLED.with(|b| {
        let mut b = b.borrow_mut();
        for f in fonts {
            if !b.0.iter().any(|h| h.asset == f.asset) {
                b.0.push(*f);
            }
        }
    });
}

/// The host's, once its own default face is up and before the first frame: every bundled
/// font registered, under its family, weight and slant.
pub fn load_bundled_fonts(map: Option<AssetMapper>) {
    let fonts: Vec<BundledFont> = BUNDLED.with(|b| {
        let mut b = b.borrow_mut();
        let from = b.1;
        b.1 = b.0.len();
        b.0[from..].to_vec()
    });
    for bf in fonts {
        // under the name a FontLoader of the same asset would use, so the two share a face
        let key = format!("asset:{}", bf.asset);
        let mut face = font::find_named(&key);
        if face.is_none() {
            face = match map.and_then(|m| m(bf.asset)) {
                Some(bytes) => font::load_named_static(&key, bytes),
                None => read_asset(bf.asset).map_or(font::FaceId::NONE, |b| font::load_named(&key, &b)),
            };
        }
        if face.is_none() {
            rdil_core::log::error("rdil", &format!("bundled font {} could not be read", bf.asset));
            continue;
        }
        let (weight, italic) = font::face_style(face);
        let mut family = if bf.family.is_empty() { font::typographic_family(face) } else { bf.family.to_string() };
        if family.is_empty() {
            family = bf.asset.to_string();
        }
        font::register_face(&family, weight, italic, face);
    }
}

#[derive(Clone, Debug)]
pub enum FontElem {
    Loader(FontLoader),
    Font(FontMetrics),
    Text(TextMetrics),
}

impl Tree {
    fn new_font_elem(&mut self, e: FontElem) -> ItemId {
        let id = self.create(Kind::FontElem(Box::new(e)));
        if let Some(n) = self.get_mut(id) {
            n.no_layout = true;
        }
        id
    }

    pub fn new_font_loader(&mut self) -> ItemId {
        self.new_font_elem(FontElem::Loader(FontLoader::default()))
    }
    pub fn new_font_metrics(&mut self) -> ItemId {
        self.new_font_elem(FontElem::Font(FontMetrics::default()))
    }
    pub fn new_text_metrics(&mut self) -> ItemId {
        self.new_font_elem(FontElem::Text(TextMetrics::default()))
    }

    fn font_elem(&mut self, id: ItemId) -> Option<&mut FontElem> {
        match self.get_mut(id).map(|n| &mut n.kind) {
            Some(Kind::FontElem(e)) => Some(e),
            _ => None,
        }
    }

    pub fn font_loader(&mut self, id: ItemId) -> &mut FontLoader {
        match self.font_elem(id) {
            Some(FontElem::Loader(l)) => l,
            _ => panic!("a FontLoader"),
        }
    }
    pub fn font_metrics(&mut self, id: ItemId) -> &mut FontMetrics {
        match self.font_elem(id) {
            Some(FontElem::Font(m)) => m,
            _ => panic!("a FontMetrics"),
        }
    }
    pub fn text_metrics(&mut self, id: ItemId) -> &mut TextMetrics {
        match self.font_elem(id) {
            Some(FontElem::Text(m)) => m,
            _ => panic!("a TextMetrics"),
        }
    }

    pub fn set_font_source(&mut self, id: ItemId, source: &str) {
        let l = self.font_loader(id);
        if l.source == source {
            return;
        }
        l.source = source.to_string();
        l.loaded = false;
        l.status = 0;
        l.name.clear();
        // Loaded in a tick, which one in a hidden item is not given.
        if !source.is_empty() && !self.loaders_waiting.contains(&id) {
            self.loaders_waiting.push(id);
            self.want_next_frame();
        }
    }

    /// What each does in the frame's tick.
    pub(crate) fn font_tick(&mut self, id: ItemId, c: &Ctx) {
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        match self.font_elem(id) {
            Some(FontElem::Loader(l)) => l.load(),
            // Reported in dp, like every other number a screen reads back.
            Some(FontElem::Font(m)) => {
                let s = m.font.style();
                m.ascent = font::ascent(s.face, s.px) / dp;
                m.descent = -font::descent(s.face, s.px) / dp;
                m.line_spacing = font::line_height(s.face, s.px) / dp;
                m.height = m.ascent + m.descent;
                m.average_width = font::with(|f| f.advance(s.face, u32::from('x'), s.px)) / dp;
            }
            Some(FontElem::Text(m)) => {
                let mut s = m.font.style();
                s.letter_spacing = m.letter_spacing;
                s.small_caps = m.capitalization == Capitalization::SmallCaps;
                // In the case it is shown in.
                let shown = match m.capitalization {
                    Capitalization::AllUppercase => ucase::upper(&m.text),
                    Capitalization::AllLowercase => ucase::lower(&m.text),
                    Capitalization::Capitalize => ucase::capitalize(&m.text),
                    _ => m.text.clone(),
                };
                let mut lay = Layout::default();
                let one = [font::Span { from: 0, to: shown.len(), ..font::Span::default() }];
                font::lay_out(&mut lay, &s, shown.as_bytes(), &one, m.elide_width, Wrap::None, 0, m.elide);
                m.width = lay.w / dp;
                m.height = lay.h / dp;
                m.lines = lay.lines.len() as i32;
                m.truncated = lay.truncated;
            }
            None => {}
        }
    }
}
