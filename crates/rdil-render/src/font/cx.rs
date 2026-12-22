//! Complex text (DIL's dil_textcx.h / .cpp): right-to-left and mixed-direction paragraphs,
//! shaped scripts, colour emoji. What lay_out(), draw() and hit() hand a paragraph to when
//! it needs more than a glyph per character in a row.
//!
//! Opt-in, in three steps that each include the one before (DECISIONS.md D19):
//!
//! - `text-bidi`     UAX #9 reordering, a glyph per character
//! - `text-shaping`  HarfBuzz: joining, ligatures, marks, Indic
//! - `text-emoji`    colour glyphs
//!
//! Without `text-bidi` nothing here is reached. With it, only a paragraph that needs it
//! goes this way -- one with a right-to-left character, a script that needs shaping
//! (shaping on), or an emoji (emoji on); plain Latin, Greek, Cyrillic and CJK text is laid
//! out and drawn as it always was.
//!
//! One paragraph at a time:
//!
//! 1. the characters, each with its byte offset in the caller's text;
//! 2. UAX #9: an embedding level for each (rdil-text's bidi);
//! 3. runs: stretches of one level, one face, one size and style, and, when shaping, one
//!    script -- the characters mirrored where an odd level asks;
//! 4. each run shaped, by HarfBuzz or, without it, a glyph per character, into glyphs in
//!    the order they are drawn (a right-to-left run comes out reversed);
//! 5. clusters: the glyphs that cannot be pulled apart, in logical order, each with its
//!    width, which is what lines are broken between;
//! 6. lines filled greedily at break opportunities (UAX #14);
//! 7. each line put in visual order (L1, L2) and written as placed glyphs and cluster
//!    boxes in the Layout.

use super::layout::{ELLIPSIS, Spans, resolve};
use super::{Cluster, Elide, FaceId, Fonts, Layout, Line, NO_HIT, PlacedGlyph, Style, Wrap, elide_head_share, embolden_by, utf8_next};
use crate::draw::DrawList;
use crate::msvc_sort;
use rdil_text::bidi::{self, Class};
use rdil_text::ucase;

/// `TEXT bidi` (DIL_TEXT_BIDI): the complex path exists.
pub(crate) const BIDI: bool = cfg!(feature = "text-bidi");

pub(crate) fn enabled() -> bool {
    BIDI
}

/// `TEXT shaping` (DIL_TEXT_SHAPING): runs are shaped by HarfBuzz.
const SHAPING: bool = cfg!(feature = "text-shaping");

/// Scripts whose characters are not one glyph each, and the marks and joiners that go with
/// any script: only with a shaper.
fn shaped_cp(c: u32) -> bool {
    SHAPING
        && matches!(c,
            0x0300..=0x036F          // combining diacritics
            | 0x0590..=0x109F        // Hebrew .. Myanmar
            | 0x1100..=0x11FF        // Hangul Jamo: composed into syllables
            | 0x1700..=0x1AFF        // Philippine scripts, Khmer, Mongolian, Limbu .. Tai Tham
            | 0x1B00..=0x1C7F        // Balinese .. Ol Chiki
            | 0x1CD0..=0x1DFF        // Vedic, phonetic extensions marks
            | 0x200C..=0x200D        // ZWNJ, ZWJ
            | 0x20D0..=0x20FF        // marks for symbols
            | 0xA800..=0xAAFF        // Syloti Nagri .. Cham
            | 0xABC0..=0xABFF        // Meetei Mayek
            | 0xFB1D..=0xFDFF        // Hebrew and Arabic presentation forms
            | 0xFE00..=0xFE2F        // variation selectors, half marks
            | 0xFE70..=0xFEFF        // Arabic presentation forms B
            | 0x11000..=0x11FFF      // Brahmic scripts of the SMP
            | 0x1E800..=0x1EFFF      // Mende Kikakui .. Arabic Mathematical
            | 0x1F1E6..=0x1F1FF      // regional indicators (flags)
            | 0xE0020..=0xE007F      // tag characters
            | 0xE0100..=0xE01EF      // variation selectors supplement
        )
}

/// Characters drawn as pictures: only with colour glyphs (`TEXT emoji`).
fn emoji_cp(c: u32) -> bool {
    cfg!(feature = "text-emoji")
        && matches!(c, 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA | 0x231A..=0x23FF | 0x24C2 | 0x25AA..=0x25FE | 0x2600..=0x27BF | 0x2934 | 0x2935 | 0x2B05..=0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF)
}

/// A code point as rdil-text's bidi takes one. DIL's tables are asked with whatever its
/// decoder produced; one that is no `char` (a surrogate, past U+10FFFF) is stood for by a
/// plain character of the class DIL's table gives it.
fn bch(c: u32) -> char {
    if let Some(ch) = char::from_u32(c) {
        return ch;
    }
    match bidi::class_of_cp(c) {
        Class::L => 'A',
        Class::R => '\u{5D0}',
        Class::AL => '\u{627}',
        Class::EN => '0',
        Class::ES => '+',
        Class::ET => '#',
        Class::AN => '\u{660}',
        Class::CS => ',',
        Class::NSM => '\u{300}',
        Class::BN => '\u{AD}',
        Class::B => '\n',
        Class::S => '\t',
        Class::WS => ' ',
        Class::ON => '!',
        Class::LRE => '\u{202A}',
        Class::LRO => '\u{202D}',
        Class::RLE => '\u{202B}',
        Class::RLO => '\u{202E}',
        Class::PDF => '\u{202C}',
        Class::LRI => '\u{2066}',
        Class::RLI => '\u{2067}',
        Class::FSI => '\u{2068}',
        Class::PDI => '\u{2069}',
    }
}

fn bidi_cp(c: u32) -> bool {
    if c < 0x0590 {
        return false;
    }
    matches!(bidi::class_of_cp(c), Class::R | Class::AL | Class::AN | Class::LRE | Class::LRO | Class::RLE | Class::RLO | Class::PDF | Class::LRI | Class::RLI | Class::FSI | Class::PDI)
}

fn is_blank(c: u32) -> bool {
    c == 0x20 || c == 9 || c == 0x3000
}
fn is_hard_break(c: u32) -> bool {
    c == 0x2028 || c == 0x2029 || c == 0x0B || c == 0x0C || c == 0x85
}

#[derive(Clone, Copy, Default)]
struct SGlyph {
    gid: u32,
    /// index of the first character it stands for, in the paragraph
    cluster: u32,
    /// px; yo is up
    adv: f32,
    xo: f32,
    yo: f32,
}

#[derive(Default)]
struct Run {
    cp0: u32,
    cp1: u32,
    level: u8,
    face: FaceId,
    /// the face the style asked for: the baseline everything sits on
    ref_: FaceId,
    px: f32,
    bold: i32,
    slant: bool,
    /// Font.SmallCaps by the face's own small capitals
    #[cfg_attr(not(feature = "text-shaping"), allow(dead_code))]
    smcp: bool,
    /// hb_script_t, 0 until a character decides
    script: u32,
    /// in the order drawn
    g: Vec<SGlyph>,
}

#[derive(Clone, Copy, Default)]
struct Cl {
    cp0: u32,
    cp1: u32,
    run: usize,
    g0: u32,
    g1: u32,
    w: f32,
    space: bool,
}

#[derive(Default)]
struct Par {
    cp: Vec<u32>,
    shape_cp: Vec<u32>,
    /// size n + 1: the start of each character, and the end (then the ellipsis's)
    byte: Vec<u32>,
    level: Vec<u8>,
    para: u8,
    runs: Vec<Run>,
    /// logical order
    cl: Vec<Cl>,
    brk: Vec<u8>,
    /// real characters; the one past is the ellipsis's
    n: usize,
}

#[cfg(feature = "text-shaping")]
pub(super) mod hb {
    //! A face as HarfBuzz has it, made on first use and kept (faces are never freed).
    use rdil_harfbuzz::Font;
    use std::cell::RefCell;
    use std::collections::HashMap;

    pub struct HbFace {
        pub font: Option<Font>,
        /// has OpenType small capitals: -1 not asked yet
        pub smcp: i8,
        /// has colour tables: -1 not asked yet
        #[cfg_attr(not(feature = "text-emoji"), allow(dead_code))]
        pub colour: i8,
    }

    thread_local! {
        static CACHE: RefCell<HashMap<u32, HbFace>> = RefCell::new(HashMap::new());
    }

    /// The face `id` (its bytes `data`, read only when it is first met), for `f`.
    pub fn with<R>(id: u32, data: &'static [u8], f: impl FnOnce(&mut HbFace) -> R) -> R {
        CACHE.with(|c| f(c.borrow_mut().entry(id).or_insert_with(|| HbFace { font: Font::new(data), smcp: -1, colour: -1 })))
    }
}

#[cfg(feature = "text-shaping")]
fn script_common(s: u32) -> bool {
    use rdil_harfbuzz::{SCRIPT_COMMON, SCRIPT_INHERITED, SCRIPT_UNKNOWN};
    s == SCRIPT_COMMON || s == SCRIPT_INHERITED || s == SCRIPT_UNKNOWN || s == 0
}
#[cfg(feature = "text-shaping")]
fn script_of(cp: u32) -> u32 {
    rdil_harfbuzz::script_of(cp)
}
#[cfg(not(feature = "text-shaping"))]
fn script_common(_s: u32) -> bool {
    true
}
#[cfg(not(feature = "text-shaping"))]
fn script_of(_cp: u32) -> u32 {
    0
}

impl Fonts {
    /// Whether the face has small capitals of its own (OpenType smcp), asked once: only a
    /// shaper says.
    #[cfg(feature = "text-shaping")]
    fn face_has_smcp(&mut self, f: FaceId) -> bool {
        let Some(face) = self.face(f) else {
            return false;
        };
        hb::with(face.id, face.data, |h| {
            let Some(font) = &h.font else { return false };
            if h.smcp < 0 {
                h.smcp = font.has_gsub_feature(rdil_harfbuzz::tag(b"smcp")) as i8;
            }
            h.smcp > 0
        })
    }
    #[cfg(not(feature = "text-shaping"))]
    fn face_has_smcp(&mut self, _f: FaceId) -> bool {
        false
    }

    /// The run shaped by HarfBuzz; false when the face has no HarfBuzz font.
    #[cfg(feature = "text-shaping")]
    fn shape_run_hb(&mut self, r: &mut Run, shape_cp: &[u32], lang: &str, bold_extra: f32) -> bool {
        use rdil_harfbuzz::{Feature, tag};
        let Some((id, data)) = self.face(r.face).map(|f| (f.id, f.data)) else {
            return false;
        };
        let k = self.scale_for(r.face, r.px);
        // With kerning off (set_kerning), off here too: what a plain line does.
        // Font.SmallCaps by the face's own small capitals: smcp on.
        let mut feats = Vec::new();
        if !self.kerning {
            feats.push(Feature { tag: tag(b"kern"), value: 0 });
        }
        if r.smcp {
            feats.push(Feature { tag: tag(b"smcp"), value: 1 });
        }
        let text = &shape_cp[r.cp0 as usize..r.cp1 as usize];
        let Some(glyphs) = hb::with(id, data, |h| h.font.as_ref().map(|f| f.shape(text, r.level & 1 != 0, r.script, lang, &feats))) else {
            return false;
        };
        let subst = self.substitute_gid(r.face);
        r.g.reserve(glyphs.len());
        for hg in glyphs {
            let mut g = SGlyph { gid: hg.gid, cluster: r.cp0 + hg.cluster, adv: hg.x_advance as f32 * k, xo: hg.x_offset as f32 * k, yo: hg.y_offset as f32 * k };
            if g.gid == 0 && subst != 0 {
                g.gid = subst as u32;
                g.adv = self.glyph_advance_px(r.face, subst, r.px);
            }
            if g.adv > 0.0 {
                g.adv += bold_extra;
            }
            r.g.push(g);
        }
        // HarfBuzz did GPOS; a face whose pairs are in the kern table it is built without
        // (Open Sans) is kerned here
        if self.face(r.face).is_some_and(|f| f.kern_src == 2 && !f.gpos_pairs) {
            self.kern_run(r);
        }
        true
    }

    fn glyph_of(&self, f: FaceId, cp: u32) -> i32 {
        self.face(f).map_or(0, |f| f.info.find_glyph_index(cp as i32))
    }

    fn substitute_gid(&self, f: FaceId) -> i32 {
        let g = self.glyph_of(f, 0xFFFD);
        if g != 0 { g } else { self.glyph_of(f, 0x3F) }
    }

    fn glyph_advance_px(&mut self, f: FaceId, gid: i32, px: f32) -> f32 {
        if self.face(f).is_none() {
            return 0.0;
        }
        self.advance_unscaled(f, gid) as f32 * self.scale_for(f, px)
    }

    fn kern_px(&mut self, f: FaceId, g1: i32, g2: i32, px: f32) -> f32 {
        if self.face(f).is_none_or(|f| f.kern_src == 0) {
            return 0.0;
        }
        self.f(f).kern_units(g1, g2) as f32 * self.scale_for(f, px)
    }

    /// A left-to-right run's pairs, kerned as a plain line is: each glyph that takes room
    /// takes its kerning to the next. Right to left is left alone.
    fn kern_run(&mut self, r: &mut Run) {
        if r.level & 1 != 0 || !self.kerning {
            return;
        }
        for i in 0..r.g.len().saturating_sub(1) {
            if r.g[i].adv > 0.0 && r.g[i + 1].adv > 0.0 {
                r.g[i].adv += self.kern_px(r.face, r.g[i].gid as i32, r.g[i + 1].gid as i32, r.px);
            }
        }
    }

    /// A run into glyphs in the order drawn: by HarfBuzz when shaping; else a glyph for
    /// each character, in logical order, then reversed for an odd level.
    fn shape_run(&mut self, r: &mut Run, shape_cp: &[u32], lang: &str) {
        r.g.clear();
        let n = r.cp1 - r.cp0;
        let bold_extra = if r.bold != 0 { embolden_by(r.px, r.bold) } else { 0.0 };
        #[cfg(feature = "text-shaping")]
        if self.shape_run_hb(r, shape_cp, lang, bold_extra) {
            return;
        }
        let _ = lang;
        let subst = self.substitute_gid(r.face);
        for i in 0..n {
            let cp = shape_cp[(r.cp0 + i) as usize];
            let mut gid = self.glyph_of(r.face, cp);
            if gid == 0 {
                gid = subst;
            }
            let mut g = SGlyph { gid: gid as u32, cluster: r.cp0 + i, adv: if gid != 0 { self.glyph_advance_px(r.face, gid, r.px) } else { 0.0 }, xo: 0.0, yo: 0.0 };
            // characters that draw nothing and take no room
            if matches!(cp, 0x200B..=0x200F | 0x061C | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF | 0x2060) {
                g.adv = 0.0;
            }
            if g.adv > 0.0 {
                g.adv += bold_extra;
            }
            r.g.push(g);
        }
        self.kern_run(r);
        if r.level & 1 != 0 {
            r.g.reverse();
        }
    }

    /// Builds everything up to the clusters. `skip_newlines` drops '\n' from the
    /// characters (an elided line spans paragraphs).
    fn cx_build(&mut self, st: &Style, spans: &Spans, t: &[u8], from: usize, to: usize, skip_newlines: bool) -> Par {
        let mut p = Par::default();
        let mut s = from;
        while s < to {
            let (cp, used) = utf8_next(t, s, to);
            if cp != 0x0D && !(skip_newlines && cp == 0x0A) {
                p.cp.push(cp);
                p.byte.push(s as u32);
            }
            s += used;
        }
        p.n = p.cp.len();
        p.byte.push(to as u32);
        // the ellipsis's own, one past the end
        p.cp.push(ELLIPSIS);
        p.byte.push(to as u32);

        let n = p.n;
        p.level = vec![0; n + 1];
        let dir = match st.dir {
            1 => bidi::Dir::Ltr,
            2 => bidi::Dir::Rtl,
            _ => bidi::Dir::Auto,
        };
        p.para = if n != 0 {
            let chars: Vec<char> = p.cp[..n].iter().map(|&c| bch(c)).collect();
            bidi::resolve(&chars, dir, st.rtl_default, &mut p.level[..n])
        } else {
            (st.dir == 2 || (st.dir == 0 && st.rtl_default)) as u8
        };
        p.level[n] = p.para;

        // Mirrored characters at odd levels. A tab is shaped as a space: no face has a
        // glyph for it.
        p.shape_cp = p.cp.clone();
        for i in 0..n {
            if p.cp[i] == 9 {
                p.shape_cp[i] = 0x20;
            } else if p.level[i] & 1 != 0
                && let Some(m) = char::from_u32(p.cp[i]).and_then(bidi::mirror)
            {
                p.shape_cp[i] = m as u32;
            }
        }

        // runs
        let inherits = |c: u32| {
            let k = bidi::class_of_cp(c);
            k == Class::NSM || k == Class::BN || c == 0x200D || c == 0x200C || (0xFE00..=0xFE0F).contains(&c) || (0xE0100..=0xE01EF).contains(&c) || (0x1F3FB..=0x1F3FF).contains(&c) || (0xE0020..=0xE007F).contains(&c) || c == 0x20E3
        };
        // Font.SmallCaps: by the face's own small capitals where it has them; otherwise a
        // lowercase letter is shaped as its capital in a run at 70% of the size
        let smcp = st.small_caps && self.face_has_smcp(st.face);
        for i in 0..n + 1 {
            let virt = i == n;
            let mut r = resolve(st, spans, p.byte[if virt && i != 0 { i - 1 } else { i }] as usize);
            if !virt && st.small_caps && !smcp && p.cp[i] >= 0x61 {
                let up = ucase::to_upper(p.cp[i]);
                if up != p.cp[i] {
                    p.shape_cp[i] = up;
                    r.px *= 0.7;
                }
            }
            let mut f = r.face;
            if !virt {
                f = if !p.runs.is_empty() && i > 0 && inherits(p.cp[i]) { p.runs.last().unwrap().face } else { self.glyph_face(r.face, p.cp[i]) };
            }
            let sc = if virt { 0 } else { script_of(p.cp[i]) };
            let mut same = false;
            if !virt && let Some(cur) = p.runs.last_mut() {
                same = cur.level == p.level[i] && cur.face == f && cur.px == r.px && cur.bold == r.bold && cur.slant == r.slant && (script_common(sc) || script_common(cur.script) || sc == cur.script) && cur.cp1 as usize == i;
                if same && !script_common(sc) && script_common(cur.script) {
                    cur.script = sc;
                }
                if same {
                    cur.cp1 = i as u32 + 1;
                }
            }
            if same {
                continue;
            }
            p.runs.push(Run { cp0: i as u32, cp1: i as u32 + 1, level: p.level[i], face: f, ref_: r.face, px: r.px, bold: r.bold, slant: r.slant, smcp, script: sc, g: Vec::new() });
        }

        let mut runs = std::mem::take(&mut p.runs);
        for r in &mut runs {
            self.shape_run(r, &p.shape_cp, &st.lang);
            // font.letterSpacing after every character, and font.wordSpacing after every
            // space: on the first glyph of each cluster met
            if st.letter_spacing != 0.0 || st.word_spacing != 0.0 {
                let mut prev = u32::MAX;
                for g in &mut r.g {
                    if g.cluster == prev {
                        continue;
                    }
                    prev = g.cluster;
                    let c = p.cp[g.cluster as usize];
                    g.adv += st.letter_spacing + if c == 0x20 || c == 0xA0 { st.word_spacing } else { 0.0 };
                }
            }
        }

        // clusters, logical order
        for (ri, r) in runs.iter().enumerate() {
            let mut groups: Vec<Cl> = Vec::new();
            let mut j = 0;
            while j < r.g.len() {
                let mut k = j + 1;
                let mut w = r.g[j].adv;
                while k < r.g.len() && r.g[k].cluster == r.g[j].cluster {
                    w += r.g[k].adv;
                    k += 1;
                }
                groups.push(Cl { cp0: r.g[j].cluster, cp1: 0, run: ri, g0: j as u32, g1: k as u32, w, space: false });
                j = k;
            }
            msvc_sort::sort_by(&mut groups, |a, b| a.cp0 < b.cp0);
            for gi in 0..groups.len() {
                groups[gi].cp1 = if gi + 1 < groups.len() { groups[gi + 1].cp0 } else { r.cp1 };
                let c = p.cp[groups[gi].cp0 as usize];
                groups[gi].space = is_blank(c) || is_hard_break(c);
            }
            p.cl.extend(groups);
        }
        p.runs = runs;

        // brk[i]: a line may break before character i (1), or must (2); brk[n] is 1
        let chars: Vec<char> = p.cp[..n].iter().map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect();
        p.brk = rdil_text::linebreak::breaks(&chars).iter().map(|&b| b as u8).collect();
        p.brk[n] = 1;
        p
    }

    /// Writes the logical clusters `idx` as one visual line at the end of `out`.
    fn cx_emit_line(&mut self, out: &mut Layout, p: &Par, idx: &[usize]) {
        let mut ln = Line { cx: true, rtl: p.para & 1 != 0, g_from: out.glyphs.len() as u32, c_from: out.clusters.len() as u32, ..Line::default() };
        let count = idx.len();
        let mut lv: Vec<u8> = idx.iter().map(|&i| p.level[p.cl[i].cp0 as usize]).collect();
        // L1 over clusters
        let mut reset = true;
        for k in (0..count).rev() {
            match bidi::class_of_cp(p.cp[p.cl[idx[k]].cp0 as usize]) {
                Class::B | Class::S => {
                    lv[k] = p.para;
                    reset = true;
                }
                Class::WS | Class::LRI | Class::RLI | Class::FSI | Class::PDI | Class::BN => {
                    if reset {
                        lv[k] = p.para;
                    }
                }
                _ => reset = false,
            }
        }
        let vis = if count != 0 { bidi::reorder(&lv) } else { Vec::new() };

        let mut pen = 0.0f32;
        for pos in 0..count {
            let k = vis[pos] as usize;
            let c = p.cl[idx[k]];
            let r = &p.runs[c.run];
            let x0 = pen;
            for g in c.g0..c.g1 {
                let sg = r.g[g as usize];
                // a glyph from another face (a fallback) sits on the style's baseline
                let shift = if r.ref_.is_some() && r.ref_ != r.face { self.baseline(r.ref_, r.px) - self.baseline(r.face, r.px) } else { 0.0 };
                // the face its span asked for: the baseline the glyph is put on
                let asked = if r.ref_.is_some() { r.ref_ } else { r.face };
                let asc = self.baseline(asked, r.px);
                out.glyphs.push(PlacedGlyph {
                    face: r.face,
                    gid: sg.gid,
                    x: pen + sg.xo,
                    y: -sg.yo + shift,
                    px: r.px,
                    asc,
                    below: self.line_height(asked, r.px) - asc,
                    byte: p.byte[c.cp0 as usize],
                    bold: r.bold as u8,
                    slant: r.slant,
                    blank: c.space,
                });
                pen += sg.adv;
            }
            let virt = c.cp0 as usize == p.n;
            out.clusters.push(Cluster { byte_from: if virt { p.byte[p.n] } else { p.byte[c.cp0 as usize] }, byte_to: if virt { p.byte[p.n] } else { p.byte[(c.cp1 as usize).min(p.n)] }, x0, x1: pen, rtl: lv[k] & 1 != 0, level: lv[k] });
        }
        ln.g_to = out.glyphs.len() as u32;
        ln.c_to = out.clusters.len() as u32;
        ln.width = pen;
        if count != 0 {
            // the logical range, over the real characters
            let (a, b) = (p.cl[idx[0]], p.cl[idx[count - 1]]);
            ln.from = p.byte[(a.cp0 as usize).min(p.n)] as usize;
            ln.to = p.byte[(b.cp1 as usize).min(p.n)] as usize;
            if ln.to < ln.from {
                ln.to = ln.from;
            }
        }
        out.lines.push(ln);
    }

    /// Lays [from, to) of `t`, one paragraph, out as lines appended to `out`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cx_layout_paragraph(&mut self, out: &mut Layout, st: &Style, spans: &Spans, t: &[u8], from: usize, to: usize, wrap_w: f32, wrap: Wrap) {
        let p = self.cx_build(st, spans, t, from, to, false);
        // the ellipsis's cluster is not text
        let text: Vec<usize> = (0..p.cl.len()).filter(|&i| p.cl[i].cp0 as usize != p.n).collect();
        let breaking = wrap != Wrap::None && wrap_w > 0.0;
        let tn = text.len();
        if tn == 0 {
            self.cx_emit_line(out, &p, &[]);
            return;
        }
        let brk = |c: usize| p.brk[p.cl[text[c]].cp0 as usize];
        // from each cluster on, the first a hard line break comes before (tn for none)
        let mut next_hard = vec![tn; tn + 1];
        for c in (0..tn).rev() {
            next_hard[c] = if brk(c) == 2 { c } else { next_hard[c + 1] };
        }
        let mut ls = 0;
        while ls < tn {
            // a hard line break ends the line whether it wraps or not
            let hard = if ls + 1 < tn { next_hard[ls + 1] } else { tn };
            let mut end = hard;
            if breaking {
                let (mut w, mut trimmed) = (0.0f32, 0.0f32);
                let mut last_brk = usize::MAX;
                let mut c = ls;
                while c < hard {
                    let cl = p.cl[text[c]];
                    if c > ls && (wrap == Wrap::Anywhere || brk(c) != 0) {
                        last_brk = c;
                    }
                    let after = if cl.space { trimmed } else { w + cl.w };
                    if !cl.space && after > wrap_w && c > ls {
                        end = if last_brk != usize::MAX && last_brk > ls { last_brk } else { c };
                        // Text.WordWrap breaks only between words: a word wider than the
                        // line runs on to the next place one may break
                        if end == c && wrap == Wrap::Word && brk(c) == 0 {
                            end = (c + 1..hard).find(|&k| brk(k) != 0).unwrap_or(hard);
                        }
                        break;
                    }
                    w += cl.w;
                    if !cl.space {
                        trimmed = w;
                    }
                    c += 1;
                }
            }
            // the blanks a break drops are neither drawn nor measured; those at the end
            // of the paragraph are, as in a plain line
            let mut line_end = end;
            if end < tn {
                while line_end > ls && p.cl[text[line_end - 1]].space {
                    line_end -= 1;
                }
            }
            self.cx_emit_line(out, &p, &text[ls..line_end]);
            // ...and the blanks a break dropped are skipped -- but not those that start
            // the line after a hard break, which are the text's own
            let mut next = end;
            while next < tn && next > ls && end != hard && p.cl[text[next]].space {
                next += 1;
            }
            if next == ls {
                next = if end > ls { end } else { ls + 1 };
            }
            ls = next;
        }
    }

    /// Lays [from, to) out as one line no wider than `limit`, ending in an ellipsis where
    /// it was cut, and appends it to `out`. `more`: text follows the range, so a Right
    /// elide ends in the ellipsis even when the range fits.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cx_layout_elided(&mut self, out: &mut Layout, st: &Style, spans: &Spans, t: &[u8], from: usize, to: usize, limit: f32, elide: Elide, more: bool) {
        let p = self.cx_build(st, spans, t, from, to, true);
        let mut text = Vec::new();
        let mut ell = None;
        for i in 0..p.cl.len() {
            if p.cl[i].cp0 as usize == p.n {
                ell = Some(i);
            } else {
                text.push(i);
            }
        }
        let mut total = 0.0f32;
        for &i in &text {
            total += p.cl[i].w;
        }
        let w_of = |k: usize| p.cl[text[k]].w;
        // cut at a line break with room for the ellipsis: the whole range and then it
        let tell = more && elide == Elide::Right && ell.is_some();
        let Some(ell) = ell.filter(|_| !(total <= limit && !tell) && elide != Elide::None) else {
            self.cx_emit_line(out, &p, &text);
            return;
        };
        let ew = p.cl[ell].w;
        if tell && total + ew <= limit {
            let mut all = text.clone();
            all.push(ell);
            self.cx_emit_line(out, &p, &all);
            return;
        }
        let budget = limit - ew;
        let mut idx = Vec::new();
        match elide {
            Elide::Right => {
                let (mut w, mut k) = (0.0f32, 0);
                while k < text.len() && w + w_of(k) <= budget {
                    w += w_of(k);
                    k += 1;
                }
                idx.extend_from_slice(&text[..k]);
                idx.push(ell);
            }
            Elide::Left => {
                let (mut w, mut k) = (0.0f32, text.len());
                while k > 0 && w + w_of(k - 1) <= budget {
                    k -= 1;
                    w += w_of(k);
                }
                idx.push(ell);
                idx.extend_from_slice(&text[k..]);
            }
            _ => {
                let (mut w, mut k) = (0.0f32, 0);
                while k < text.len() && w + w_of(k) <= budget * elide_head_share(elide) {
                    w += w_of(k);
                    k += 1;
                }
                let (mut tw, mut m) = (0.0f32, text.len());
                while m > k && tw + w + w_of(m - 1) <= budget {
                    m -= 1;
                    tw += w_of(m);
                }
                idx.extend_from_slice(&text[..k]);
                idx.push(ell);
                idx.extend_from_slice(&text[m..]);
            }
        }
        self.cx_emit_line(out, &p, &idx);
    }

    /// Draws a complex line, its left edge at x and its top at y.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cx_draw_line(&mut self, dl: &mut DrawList, lay: &Layout, ln: &Line, spans: &Spans, x: f32, y: f32, col: u32) {
        for g in &lay.glyphs[ln.g_from as usize..ln.g_to as usize] {
            if g.blank || g.face.is_none() {
                continue;
            }
            let c = spans.colour_at(g.byte as usize, col);
            // down onto the line's one baseline (Line::base), from its own span's
            let down = if ln.h > 0.0 { ln.base - g.asc } else { 0.0 };
            self.put_gid(dl, g.face, g.px, g.gid as i32, g.bold as i32, g.slant, x + g.x, y + g.y + down, c);
        }
        // rich text's underlines and strikeouts, cluster by cluster in the order they are
        // drawn, on the line's baseline
        if !spans.s.iter().any(|s| s.deco != 0) {
            return;
        }
        // the clusters and their glyphs are in one visual order: one cursor that only
        // moves on
        let mut at = ln.g_from as usize;
        for cl in &lay.clusters[ln.c_from as usize..ln.c_to as usize] {
            let d = spans.deco_at(cl.byte_from as usize);
            if d == 0 || cl.byte_from == cl.byte_to {
                continue;
            }
            // the face and size its glyphs were drawn in
            let Some(k) = (at..ln.g_to as usize).find(|&k| lay.glyphs[k].byte == cl.byte_from && lay.glyphs[k].face.is_some()) else {
                continue;
            };
            at = k;
            let g = lay.glyphs[k];
            let base = y + if ln.h > 0.0 { ln.base } else { g.asc };
            let c = spans.colour_at(cl.byte_from as usize, col);
            self.draw_decoration(dl, g.face, g.px, g.bold as i32, d, x + cl.x0, x + cl.x1, base, c);
        }
    }
}

/// Whether the bytes -- one paragraph, no newline -- need the complex path.
pub(crate) fn needs_complex(fonts: &mut Fonts, t: &[u8], st: &Style) -> bool {
    if !BIDI {
        return false;
    }
    if st.dir == 2 {
        return true;
    }
    // small capitals the face has of its own come from shaping
    if st.small_caps && fonts.face_has_smcp(st.face) {
        return true;
    }
    let mut s = 0;
    while s < t.len() {
        if t[s] < 0x80 {
            s += 1;
            continue;
        }
        let (cp, used) = utf8_next(t, s, t.len());
        s += used;
        if bidi_cp(cp) || shaped_cp(cp) || emoji_cp(cp) {
            return true;
        }
    }
    false
}

/// The byte offset of the character at `x` from the line's left edge, or NO_HIT.
pub(crate) fn hit_line(lay: &Layout, ln: &Line, x: f32) -> usize {
    for c in &lay.clusters[ln.c_from as usize..ln.c_to as usize] {
        if x >= c.x0 && x < c.x1 {
            return if c.byte_from == c.byte_to { NO_HIT } else { c.byte_from as usize };
        }
    }
    NO_HIT
}

/// Whether a line that is not complex reads right to left, for implicit alignment: it
/// has no strong right-to-left character, so it does only when it has no strong character
/// at all and the style says so.
pub(crate) fn plain_line_rtl(st: &Style, t: &[u8], ln: &Line) -> bool {
    if !st.rtl_default {
        return false;
    }
    if !BIDI {
        return true;
    }
    let mut s = ln.from;
    while s < ln.to {
        let (cp, used) = utf8_next(t, s, ln.to);
        s += used;
        let c = bidi::class_of_cp(cp);
        if matches!(c, Class::L | Class::R | Class::AL) {
            return c != Class::L;
        }
    }
    true
}
