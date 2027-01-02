//! TextInput and TextEdit (dil_textinput.cpp): keys, the pointer, the picture, and the
//! touch selection drawn above it. A TextEdit is a TextInput whose line breaks are text:
//! both lay out what they show as lines, and a TextInput has one.
//!
//! The editor ([`TextInput`]) knows nothing of the tree: what DIL's editor asks of its
//! globals (a relayout, a frame, the input method, a signal) it notes in [`Effects`], and
//! the `Tree` carries them out after the call ([`Tree::text_input_do`]). What it derives
//! from its text (DIL's `mutable` members) is in a `RefCell`, so it reads through `&self`.
//!
//! Signals are [`Fire`]s: `on_accepted`, `on_editing_finished`, `on_text_edited`,
//! `on_link_activated`. They reach the screen when the key, pointer, input-method or tick
//! call that caused them returns. (`textChanged` is polled by generated code, as in DIL.)
//!
//! The clipboard is the context's (`screen::clipboard`).
//!
//! Hosts (R9): [`Tree::take_ime_notices`],
//! [`Tree::ime_state`], [`ime_apply`], [`ime_action`], [`Tree::ime_preedit`],
//! [`ime_commit`], [`Tree::ime_caret_rect`].

use crate::Cx;
use crate::input::{Args, Dispatch, Fire, Handler, HandlerId, HandlerKind, Hook, What, drag_threshold, grab_exclusive};
use crate::input_mask::InputMask;
use crate::item::{ItemId, Kind, Node, Tree};
use crate::paint::paint_mix;
use crate::text::{Capitalization, Markup};
use crate::textbuffer::{TextBuffer, utf8_of, utf32_of};
use crate::validator::{State, Validator};
use crate::values::{Align, Color, Constraints, Ctx, Rect, Size, SizeMode, Vec2, bounded};
use rdil_core::{Idx, keys};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush};
use rdil_render::font::{self, EditLine, FaceId, Style};
use rdil_text::i18n::{self, FrameworkString};
use rdil_text::linebreak::{self, Break};
use rdil_text::rich::{self, Run};
use rdil_text::ucase;
use std::cell::{Ref, RefCell};

/// s the cursor shows, and then hides
const BLINK_HALF: f64 = 0.5;
/// How many frames after the caret moves an editor asks to have it shown.
const FOLLOW_FRAMES: i32 = 3;
/// s between two taps that make a double
const DOUBLE_TAP: f64 = 0.4;
/// s a still finger takes to select a word
const LONG_PRESS: f64 = 0.5;
/// s between looks at the clipboard, for canPaste
const PASTE_LOOK: f64 = 1.0;
/// How many frames after it gains focus, or after the room it has changes, an editor asks
/// what scrolls around it to show it; and how many of those it draws a frame for.
const REVEAL_ASKS: i32 = 30;
const REVEAL_FORCED: i32 = 3;

const NL: u32 = 10;
const SPACE: u32 = 32;

/// The index of an editor's payload in the tree's editors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditId(pub(crate) Idx<TextInput>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EchoMode {
    #[default]
    Normal,
    NoEcho,
    Password,
    PasswordEchoOnEdit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WrapMode {
    #[default]
    NoWrap,
    WordWrap,
    WrapAnywhere,
    Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Grips {
    #[default]
    None,
    Cursor,
    Selection,
}

/// Which of the editor's handlers one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditPart {
    /// the pointer on the field itself
    Press,
    /// a selection handle: 0 the cursor's or the selection's start, 1 its end
    Grip(u8),
    /// the bar of Cut, Copy, Paste, Select all
    Menu,
}

/// The clipboard as an editor uses it: the context's (`screen::clipboard`).
pub trait Clipboard {
    fn text(&mut self) -> String;
    fn set_text(&mut self, text: &str);
    /// Whether there is text to paste, where the host can say without reading it (iOS).
    fn has_text(&mut self) -> Option<bool> {
        None
    }
}

/// The clipboard of a process with none: what was put on it.
#[derive(Debug, Default)]
pub struct MemoryClipboard(pub String);

impl Clipboard for MemoryClipboard {
    fn text(&mut self) -> String {
        self.0.clone()
    }
    fn set_text(&mut self, text: &str) {
        self.0 = text.to_string();
    }
}

fn clip_has_text(clip: &mut dyn Clipboard) -> bool {
    clip.has_text().unwrap_or_else(|| !clip.text().is_empty())
}

/// What the input method is told (DIL's ime_show, ime_hide, ime_update).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImeNotice {
    /// an editor has taken active focus, or was tapped while it had it
    Show,
    /// it has let active focus go, or is going away
    Hide,
    /// its text or selection changed by something other than the input method; `restart`
    /// when the text was replaced rather than edited
    Update { restart: bool },
}

/// What a host's input method reads of an editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ImeState {
    pub text: String,
    /// code points
    pub sel_start: i32,
    pub sel_end: i32,
    pub input_method_hints: i32,
    pub multi_line: bool,
    pub echo_mode: EchoMode,
}

/// What a call on an editor asks of the tree.
#[derive(Debug, Default)]
struct Effects {
    relayout: bool,
    request_layout: bool,
    repaint: bool,
    next_frame: bool,
    look_paste: bool,
    ime: Vec<ImeNotice>,
    fires: Vec<(Option<Fire>, Args)>,
}

/// Rich runs over the text, in code points ([`TextInput::set_rich`]).
#[derive(Clone, Copy, Debug)]
struct RichCp {
    from: i32,
    to: i32,
    run: Run,
    deco: u8,
}

/// ...and the face and size each comes to.
#[derive(Clone, Copy, Debug, Default)]
struct Resolved {
    face: FaceId,
    px: f32,
    fake_bold: i32,
    fake_italic: bool,
}

/// What an edit left alone: so many characters the same from the start and so many from
/// the end, of a text that was `old_n` long. Two edits are one, of what both left alone.
#[derive(Clone, Copy, Debug, Default)]
struct Edit {
    valid: bool,
    head: usize,
    tail: usize,
    old_n: usize,
}

impl Edit {
    fn add(&mut self, head: usize, tail: usize, was: usize) {
        if !self.valid {
            *self = Edit { valid: true, head, tail, old_n: was };
            return;
        }
        self.head = self.head.min(head);
        self.tail = self.tail.min(tail);
    }
}

/// A line of what is shown: shown positions `[from, to)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Line {
    from: i32,
    to: i32,
    /// px
    width: f32,
    /// right to left, shaped or emoji: laid out by `cx[line]`, not by x_of()
    cx: bool,
    /// ...and its paragraph runs right to left
    rtl: bool,
}

#[derive(Clone, Debug)]
struct Shown {
    s: Vec<u32>,
    dirty: bool,
    /// `s` has been made once: there is an old text to compare with
    made: bool,
    /// what is shown is the buffer's own text, not a copy in `s`
    plain: bool,
    echo: EchoMode,
    mask: String,
    case: Capitalization,
}

impl Default for Shown {
    fn default() -> Shown {
        Shown { s: Vec::new(), dirty: true, made: false, plain: false, echo: EchoMode::Normal, mask: String::new(), case: Capitalization::MixedCase }
    }
}

/// Where each position of what is shown falls, in px from its paragraph's start.
#[derive(Clone, Debug)]
struct Xs {
    x: Vec<f32>,
    px: f32,
    face: FaceId,
    letter: f32,
    word: f32,
    case: Capitalization,
    // What `x` is the running sum of: each character's advance and its kerning to the one
    // before. An edit changes a few characters; the rest keep theirs.
    adv: Vec<f32>,
    kern: Vec<f32>,
    adv_ok: bool,
    adv_px: f32,
    adv_face: FaceId,
    adv_letter: f32,
    adv_word: f32,
    adv_case: Capitalization,
    /// since `x` was made
    edit: Edit,
    rich: Vec<Resolved>,
    rich_key: Option<(u32, u32)>,
}

impl Default for Xs {
    fn default() -> Xs {
        Xs { x: Vec::new(), px: -1.0, face: FaceId::NONE, letter: 0.0, word: 0.0, case: Capitalization::MixedCase, adv: Vec::new(), kern: Vec::new(), adv_ok: false, adv_px: -1.0, adv_face: FaceId::NONE, adv_letter: 0.0, adv_word: 0.0, adv_case: Capitalization::MixedCase, edit: Edit::default(), rich: Vec::new(), rich_key: None }
    }
}

#[derive(Clone, Debug)]
struct Lines {
    lines: Vec<Line>,
    /// Text.AlignJustify: the positions with each wrapped line's spaces widened until it
    /// fills the width, and each line's widening, which its glyphs are drawn with.
    jx: Vec<f32>,
    jextra: Vec<f32>,
    /// the complex lines' layouts, by line
    cx: Vec<Option<Box<EditLine>>>,
    rd: bool,
    jst: bool,
    dirty: bool,
    wrap: f32,
    px: f32,
    mode: WrapMode,
    /// since `lines` was made
    edit: Edit,
    /// `lines` is the table of the text `edit` started from
    patch: bool,
    any_cx: bool,
    /// natural_size(), until the lines change
    natural: Option<(f32, usize)>,
}

impl Default for Lines {
    fn default() -> Lines {
        Lines { lines: Vec::new(), jx: Vec::new(), jextra: Vec::new(), cx: Vec::new(), rd: false, jst: false, dirty: true, wrap: -2.0, px: -1.0, mode: WrapMode::NoWrap, edit: Edit::default(), patch: false, any_cx: false, natural: None }
    }
}

#[derive(Clone, Debug, Default)]
struct Cache {
    sh: Shown,
    xs: Xs,
    ln: Lines,
}

/// TextInput: one line of editable text, drawn by DIL. A TextEdit
/// ([`TextInput::text_edit`]) is any number of lines; it does not scroll itself.
#[derive(Debug)]
pub struct TextInput {
    // ---- written by bindings ----
    pub color: Color,
    pub selection_color: Color,
    pub selected_text_color: Color,
    pub placeholder_color: Color,
    /// 0: the current font's size
    pub pixel_size: f32,
    pub font_family: String,
    pub app_font: bool,
    /// 0 is normal; 700 is bold
    pub font_weight: i32,
    pub font_italic: bool,
    pub capitalization: Capitalization,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub font_strikeout: bool,
    pub font_underline: bool,
    /// px; 0 is one dp
    pub cursor_width: f32,
    pub h_align: Align,
    pub echo_mode: EchoMode,
    /// empty: a dot, drawn
    pub password_character: String,
    pub maximum_length: i32,
    pub read_only: bool,
    pub active_focus_on_press: bool,
    pub select_by_mouse: bool,
    pub persistent_selection: bool,
    pub auto_scroll: bool,
    pub clip: bool,
    /// Dil.Imh* flags
    pub input_method_hints: i32,
    pub placeholder_text: String,
    pub validator: Option<Validator>,
    /// a TextEdit's: a TextInput is one line
    pub wrap_mode: WrapMode,
    /// a multiple of the font's line height, or dp when `line_height_fixed`
    pub line_height: f32,
    pub line_height_fixed: bool,
    pub link_color: Color,
    /// a TextEdit's textFormat for text worked out while it runs
    pub markup: Markup,
    /// pairs (from, to) swapped, in order, in what copy() and cut() put on the clipboard
    pub copy_replace: Vec<String>,
    // the touch selection's look: a colour left at 0 follows the controls'
    pub handle_color: Color,
    pub menu_color: Color,
    pub menu_text_color: Color,
    /// px, a handle's radius; 0 is 11 dp
    pub handle_size: f32,
    /// px; 0 is 14 dp
    pub menu_pixel_size: f32,

    // ---- signals ----
    pub on_accepted: Option<Fire>,
    pub on_editing_finished: Option<Fire>,
    pub on_text_edited: Option<Fire>,
    /// carries the address ([`Args::Text`])
    pub on_link_activated: Option<Fire>,

    multi_line: bool,
    buf: TextBuffer,
    preedit: Vec<u32>,
    mask: InputMask,
    rich: Vec<RichCp>,
    links: Vec<String>,
    rich_gen: u32,
    /// the buffer's text as UTF-8, patched as it changes
    utf8: String,
    /// one place in `utf8` whose character and byte are both known
    utf8_at: (usize, usize),
    /// a RichText/MarkdownText editor's `text` as written
    source: String,
    cache: RefCell<Cache>,
    fx: Effects,

    // what the last measure or paint saw
    frame: Rect,
    mirrored: bool,
    px: f32,
    face: FaceId,
    fake_italic: bool,
    scale: f32,
    /// px the text is scrolled left by
    scroll: f32,
    /// px lines wrap at; below 0, they do not
    wrap_w: f32,
    /// the x Up and Down keep to
    goal_x: f32,
    vertical: bool,
    /// End left the caret at the end of a line broken inside a word
    eol: bool,
    can_paste: bool,
    pasted_look: f64,
    focused: bool,
    seen_bounds: Rect,
    reveal_left: i32,
    follow_left: i32,
    /// PasswordEchoOnEdit: shown as typed
    echo_editing: bool,
    /// what changes now came from the input method
    ime_applying: bool,
    now: f64,
    blink_from: f64,

    point: i32,
    moved_far: bool,
    held: bool,
    mouse: bool,
    last_tap: f64,
    last_tap_at: Vec2,
    /// presses in a row: 2 took a word, 3 the line
    taps: i32,
    /// the word a double click took, while that press is held
    word: Option<(i32, i32)>,

    grips: Grips,
    menu_open: bool,
    menu_was_open: bool,
    grip_point: i32,
    grip_moved: bool,
    grip_offset: Vec2,
    menu_pressed: Option<MenuAction>,
    /// the screen, as the last frame drew into it
    bounds: Rect,
    /// the grips' and the bar's handlers, which are over everything rather than on the item
    loose: [Option<HandlerId>; 3],
}

impl Default for TextInput {
    fn default() -> TextInput {
        TextInput {
            color: Color::rgba(0, 0, 0, 255),
            selection_color: Color::rgba(0x7a, 0x5a, 0xf0, 0xff),
            selected_text_color: Color::rgba(255, 255, 255, 255),
            placeholder_color: Color::rgba(0, 0, 0, 128),
            pixel_size: 0.0,
            font_family: String::new(),
            app_font: false,
            font_weight: 0,
            font_italic: false,
            capitalization: Capitalization::MixedCase,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            font_strikeout: false,
            font_underline: false,
            cursor_width: 0.0,
            h_align: Align::Implicit,
            echo_mode: EchoMode::Normal,
            password_character: String::new(),
            maximum_length: 32767,
            read_only: false,
            active_focus_on_press: true,
            select_by_mouse: true,
            persistent_selection: false,
            auto_scroll: true,
            clip: false,
            input_method_hints: 0,
            placeholder_text: String::new(),
            validator: None,
            wrap_mode: WrapMode::NoWrap,
            line_height: 1.0,
            line_height_fixed: false,
            link_color: Color::rgba(0, 0, 255, 255),
            markup: Markup::Plain,
            copy_replace: Vec::new(),
            handle_color: Color::default(),
            menu_color: Color::default(),
            menu_text_color: Color::default(),
            handle_size: 0.0,
            menu_pixel_size: 0.0,
            on_accepted: None,
            on_editing_finished: None,
            on_text_edited: None,
            on_link_activated: None,
            multi_line: false,
            buf: TextBuffer::default(),
            preedit: Vec::new(),
            mask: InputMask::default(),
            rich: Vec::new(),
            links: Vec::new(),
            rich_gen: 0,
            utf8: String::new(),
            utf8_at: (0, 0),
            source: String::new(),
            cache: RefCell::new(Cache::default()),
            fx: Effects::default(),
            frame: Rect::default(),
            mirrored: false,
            px: 13.0,
            face: FaceId::NONE,
            fake_italic: false,
            scale: 1.0,
            scroll: 0.0,
            wrap_w: -1.0,
            goal_x: 0.0,
            vertical: false,
            eol: false,
            can_paste: false,
            pasted_look: -1.0e9,
            focused: false,
            seen_bounds: Rect::default(),
            reveal_left: 0,
            follow_left: 0,
            echo_editing: false,
            ime_applying: false,
            now: 0.0,
            blink_from: 0.0,
            point: -1,
            moved_far: false,
            held: false,
            mouse: false,
            last_tap: -1.0e9,
            last_tap_at: Vec2::default(),
            taps: 0,
            word: None,
            grips: Grips::None,
            menu_open: false,
            menu_was_open: false,
            grip_point: -1,
            grip_moved: false,
            grip_offset: Vec2::default(),
            menu_pressed: None,
            bounds: Rect::default(),
            loose: [None; 3],
        }
    }
}

fn printable(c: u32) -> bool {
    c >= 0x20 && c != 0x7F && !(0x80..0xA0).contains(&c)
}

fn inside(r: Rect, p: Vec2, slop: f32) -> bool {
    p.x >= r.x - slop && p.x <= r.x + r.w + slop && p.y >= r.y - slop && p.y <= r.y + r.h + slop
}

/// A single line takes no line breaks: each becomes a space.
fn one_line(s: &[u32]) -> Vec<u32> {
    s.iter().filter(|&&c| c != 13).map(|&c| if c == NL || c == 0x2028 || c == 0x2029 { SPACE } else { c }).collect()
}

/// Several lines keep their breaks, each as a '\n'.
fn many_lines(s: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len());
    for (i, &(mut c)) in s.iter().enumerate() {
        if c == 13 {
            if s.get(i + 1) == Some(&NL) {
                continue;
            }
            c = NL;
        }
        if c == 0x2028 || c == 0x2029 {
            c = NL;
        }
        out.push(c);
    }
    out
}

/// For each byte offset of `s`, and its end, the position its character lands at in
/// clean(utf32_of(s)): less the '\r' clean() drops.
fn cleaned_positions(s: &str, multi: bool) -> Vec<i32> {
    let mut at = vec![0; s.len() + 1];
    let mut out = 0;
    for (i, ch) in s.char_indices() {
        let dropped = ch == '\r' && (!multi || s.as_bytes().get(i + 1) == Some(&b'\n'));
        at[i..i + ch.len_utf8()].fill(out);
        if !dropped {
            out += 1;
        }
    }
    at[s.len()] = out;
    at
}

/// How long a text counts as: its UTF-16 units, two for a character outside the BMP.
fn utf16_units(s: &[u32]) -> i64 {
    s.iter().map(|&c| if c > 0xFFFF { 2 } else { 1 }).sum()
}

/// `s` cut to at most `units` UTF-16 units, never half a surrogate pair.
fn fit_utf16(s: &mut Vec<u32>, units: i64) {
    if units <= 0 {
        s.clear();
        return;
    }
    let mut used = 0;
    if let Some(end) = s.iter().position(|&c| {
        used += if c > 0xFFFF { 2 } else { 1 };
        used > units
    }) {
        s.truncate(end);
    }
}

/// What copy and cut hand the clipboard: the selection, with the pairs swapped in.
fn replaced_for_clipboard(mut s: String, pairs: &[String]) -> String {
    for pair in pairs.as_chunks::<2>().0 {
        if !pair[0].is_empty() {
            s = s.replace(pair[0].as_str(), &pair[1]);
        }
    }
    s
}

/// The byte at which character `cp` starts, walked from a place known.
fn byte_of(s: &str, cp: usize, mut from_cp: usize, mut at: usize) -> usize {
    let b = s.as_bytes();
    let lead = |i: usize| b[i] & 0xC0 != 0x80;
    while from_cp < cp && at < b.len() {
        at += 1;
        while at < b.len() && !lead(at) {
            at += 1;
        }
        from_cp += 1;
    }
    while from_cp > cp && at > 0 {
        at -= 1;
        while at > 0 && !lead(at) {
            at -= 1;
        }
        from_cp -= 1;
    }
    at
}

// ---- what is shown -----------------------------------------------------------------------

impl TextInput {
    /// A TextEdit: line breaks are text, Return types one, and lines wrap.
    pub fn text_edit() -> TextInput {
        TextInput { multi_line: true, maximum_length: i32::MAX, ..TextInput::default() }
    }

    fn clean(&self, s: &[u32]) -> Vec<u32> {
        if self.multi_line { many_lines(s) } else { one_line(s) }
    }

    fn masked(&self) -> bool {
        self.echo_mode == EchoMode::Password || (self.echo_mode == EchoMode::PasswordEchoOnEdit && !self.echo_editing)
    }

    /// how wide one drawn password dot is
    fn cell_px(&self) -> f32 {
        self.px * 0.6
    }

    /// how wide the cursor is
    fn cursor_px(&self) -> f32 {
        if self.cursor_width > 0.0 {
            self.cursor_width
        } else if self.scale > 1.0 {
            (self.scale + 0.5).floor()
        } else {
            1.0
        }
    }

    fn face(&self) -> FaceId {
        if self.face == FaceId::NONE { font::default_face() } else { self.face }
    }

    fn pick_face(&mut self) {
        let sel = font::select(font::text_family(&self.font_family, self.app_font).as_deref(), self.font_weight, self.font_italic);
        self.face = sel.face;
        // A slant changes no advance, so the carets stay; only the drawing leans.
        self.fake_italic = sel.face != FaceId::NONE && sel.fake_italic;
    }

    /// `st` with this editor's letter and word spacing and its small capitals.
    fn spaced(&self, mut st: Style) -> Style {
        st.letter_spacing = self.letter_spacing;
        st.word_spacing = self.word_spacing;
        st.small_caps = self.capitalization == Capitalization::SmallCaps;
        st
    }

    fn edit_style(&self) -> Style {
        // tab_stops off: the caret's x_of() is the characters' own advances
        self.spaced(Style { face: self.face(), px: self.px, fake_italic: self.fake_italic, rtl_default: self.mirrored, lang: i18n::current_language(), tab_stops: false, ..Style::default() })
    }

    fn rich_style(&self, r: &Resolved) -> Style {
        Style { face: r.face, px: r.px, fake_bold: r.fake_bold, fake_italic: r.fake_italic, ..Style::default() }
    }

    /// The text with the preedit at the cursor, masked as echoMode says.
    fn shown<'a>(&'a self, sh: &'a Shown) -> &'a [u32] {
        if sh.plain { self.buf.text() } else { &sh.s }
    }

    fn update_shown(&self, c: &mut Cache) {
        let Cache { sh, xs, ln } = c;
        if !sh.dirty && sh.echo == self.echo_mode && sh.mask == self.password_character && sh.case == self.capitalization {
            return;
        }
        sh.dirty = false;
        sh.echo = self.echo_mode;
        sh.mask.clone_from(&self.password_character);
        sh.case = self.capitalization;
        xs.px = -1.0;
        // The lines were those of the text as it is being left: they can be brought up to
        // date from what changes (patch_lines()).
        if !ln.dirty {
            ln.patch = true;
            ln.edit = Edit::default();
        }
        ln.dirty = true;

        let change = self.buf.take_change(0);
        if self.echo_mode == EchoMode::NoEcho {
            sh.s.clear();
            sh.made = false;
            sh.plain = false;
            xs.edit.valid = false;
            xs.adv_ok = false;
            ln.patch = false;
            return;
        }
        let recased = self.capitalization != Capitalization::MixedCase && self.capitalization != Capitalization::SmallCaps;
        // Shown as it is written: the buffer's own text, and what changed in it is what
        // the buffer says changed.
        if self.preedit.is_empty() && !self.masked() && !recased {
            match change {
                Some((head, tail, was)) if sh.made && sh.plain => xs.edit.add(head, tail, was),
                _ => {
                    // not known how this text came of the one measured
                    xs.edit.valid = false;
                    xs.adv_ok = false;
                    ln.patch = false;
                }
            }
            if !sh.plain {
                sh.s = Vec::new();
            }
            sh.plain = true;
            sh.made = true;
            return;
        }
        if sh.plain {
            sh.made = false; // no copy of what was shown: nothing to compare with
        }
        sh.plain = false;
        let mut s = self.buf.text().to_vec();
        if !self.preedit.is_empty() {
            let at = self.buf.cursor() as usize;
            s.splice(at..at, self.preedit.iter().copied());
        }
        if self.masked() {
            let m = self.password_character.chars().next().map_or(0x25CF, u32::from);
            s.fill(m);
        } else if recased {
            let mut in_word = false;
            for ch in &mut s {
                let c = *ch;
                if self.capitalization == Capitalization::AllUppercase {
                    *ch = ucase::to_upper(c);
                } else if self.capitalization == Capitalization::AllLowercase {
                    *ch = ucase::to_lower(c);
                } else if !in_word && ucase::is_letter(c) {
                    *ch = ucase::to_upper(c);
                }
                // Capitalize's word, as a Text's
                in_word = ucase::is_letter(c) || (0x30..=0x39).contains(&c) || c == u32::from('\'');
            }
        }
        // what of it is as it was, from the start and from the end
        if sh.made {
            let (n, o) = (s.len(), sh.s.len());
            let head = s.iter().zip(&sh.s).take_while(|(a, b)| a == b).count();
            let mut tail = 0;
            while tail < n - head && tail < o - head && s[n - 1 - tail] == sh.s[o - 1 - tail] {
                tail += 1;
            }
            xs.edit.add(head, tail, o);
        } else {
            xs.edit.valid = false;
            xs.adv_ok = false;
            ln.patch = false;
        }
        sh.made = true;
        sh.s = s;
    }

    /// Faces and sizes of the rich runs, when those moved.
    fn resolve_rich(&self, xs: &mut Xs) {
        let key = (font::generation(), self.px.to_bits());
        if self.rich.is_empty() || (xs.rich_key == Some(key) && xs.rich.len() == self.rich.len()) {
            return;
        }
        xs.rich_key = Some(key);
        let family = font::text_family(&self.font_family, self.app_font);
        xs.rich = self
            .rich
            .iter()
            .map(|r| {
                let w = if r.run.bold > 0 { font::WEIGHT_BOLD } else if r.run.bold == 0 { 0 } else { self.font_weight };
                let it = r.run.italic > 0 || (r.run.italic < 0 && self.font_italic);
                let sel = font::select(family.as_deref(), w, it);
                let none = sel.face == FaceId::NONE;
                let px = if r.run.px > 0.0 { r.run.px } else if r.run.scale > 0.0 { self.px * r.run.scale } else { self.px };
                Resolved { face: if none { self.face() } else { sel.face }, px, fake_bold: if none { 0 } else { sel.fake_bold }, fake_italic: !none && sel.fake_italic }
            })
            .collect();
        xs.px = -1.0; // the advances follow the faces
    }

    fn update_xs(&self, c: &mut Cache) {
        let Cache { sh, xs, ln } = c;
        let s = self.shown(sh);
        self.resolve_rich(xs);
        let face = self.face();
        if xs.px == self.px && xs.face == face && xs.x.len() == s.len() + 1 && xs.letter == self.letter_spacing && xs.word == self.word_spacing && xs.case == self.capitalization {
            return;
        }
        let dots = self.masked() && self.password_character.is_empty();
        ln.jx.clear(); // made again with the lines
        let base = self.edit_style();
        let edit = xs.edit;
        xs.edit.valid = false;

        // Plain text in one face: a character's advance is its own, and its kerning the
        // pair's, so after an edit only the characters that are new -- and the one after
        // them -- are asked of the face again. A position is counted from the start of its
        // paragraph, so an edit moves nothing outside its own.
        if !dots && self.rich.is_empty() {
            let n = s.len();
            let same = xs.adv_ok && xs.adv_px == self.px && xs.adv_face == face && xs.adv_letter == self.letter_spacing && xs.adv_word == self.word_spacing && xs.adv_case == self.capitalization;
            let inc = same && edit.valid && xs.adv.len() == edit.old_n && xs.x.len() == edit.old_n + 1 && edit.head + edit.tail <= n && edit.head + edit.tail <= edit.old_n;
            let (old_n, head, tail) = if inc { (edit.old_n, edit.head, edit.tail) } else { (0, 0, 0) };
            let kerned = |i: usize| if i > 0 && s[i] != NL && s[i - 1] != NL && s[i] != 0xAD && s[i - 1] != 0xAD { font::kern_styled(&base, s[i - 1], s[i]) } else { 0.0 };
            if !inc {
                xs.x.clear();
                xs.x.resize(n + 1, 0.0);
            } else if n != old_n {
                // the end slides to where it now stands, positions and all
                let most = n.max(old_n);
                xs.adv.resize(most, 0.0);
                xs.kern.resize(most, 0.0);
                xs.x.resize(most + 1, 0.0);
                if tail > 0 {
                    xs.adv.copy_within(old_n - tail..old_n, n - tail);
                    xs.kern.copy_within(old_n - tail..old_n, n - tail);
                    xs.x.copy_within(old_n - tail + 1..old_n + 1, n - tail + 1);
                }
            }
            xs.adv.resize(n, 0.0);
            xs.kern.resize(n, 0.0);
            xs.x.resize(n + 1, 0.0);
            if tail > 0 {
                xs.kern[n - tail] = kerned(n - tail); // the first of the end has a new neighbour
            }
            for i in head..n - tail {
                xs.kern[i] = kerned(i);
                xs.adv[i] = if s[i] == NL { 0.0 } else { font::advance_styled(&base, s[i]) };
            }
            xs.adv_ok = true;
            xs.adv_px = self.px;
            xs.adv_face = face;
            xs.adv_letter = self.letter_spacing;
            xs.adv_word = self.word_spacing;
            xs.adv_case = self.capitalization;
            // Summed from the character before the first that changed, to the end of the
            // paragraph the change ends in.
            let first = if inc && head > 0 { head - 1 } else { 0 };
            if first == 0 {
                xs.x[0] = if n > 0 { xs.kern[0] } else { 0.0 };
            }
            for i in first..n {
                if i > first {
                    xs.x[i] += xs.kern[i];
                }
                xs.x[i + 1] = if s[i] == NL { 0.0 } else { xs.x[i] + xs.adv[i] };
                if inc && s[i] == NL && i >= n - tail {
                    break;
                }
            }
            if inc && ln.patch {
                ln.edit.add(head, tail, old_n);
            } else {
                ln.patch = false;
            }
        } else {
            xs.adv_ok = false;
            ln.patch = false;
            xs.x.clear();
            xs.x.resize(s.len() + 1, 0.0);
            let mut ri = 0; // the run at or after i: they are in order
            let mut before: Option<(FaceId, f32)> = None;
            for i in 0..s.len() {
                while ri < self.rich.len() && self.rich[ri].to <= i as i32 {
                    ri += 1;
                }
                let r = (ri < self.rich.len() && self.rich[ri].from <= i as i32).then(|| xs.rich[ri]);
                let st = r.map_or_else(|| base.clone(), |r| self.spaced(self.rich_style(&r)));
                // kerned as a Text is: the caret before s[i] is where s[i] is drawn
                let at = r.map_or((face, self.px), |r| (r.face, r.px));
                if !dots && i > 0 && before == Some(at) && s[i] != NL && s[i - 1] != NL && s[i] != 0xAD && s[i - 1] != 0xAD {
                    xs.x[i] += font::kern_styled(&st, s[i - 1], s[i]);
                }
                before = Some(at);
                xs.x[i + 1] = if s[i] == NL { 0.0 } else { xs.x[i] + if dots { self.cell_px() } else { font::advance_styled(&st, s[i]) } };
            }
        }
        xs.px = self.px;
        xs.face = face;
        xs.letter = self.letter_spacing;
        xs.word = self.word_spacing;
        xs.case = self.capitalization;
        ln.dirty = true;
    }

    /// One paragraph, `[start, end)`, as the lines it takes at `wrap` (not wrapped when
    /// that is not above 0), added to `out`.
    fn wrap_paragraph(&self, s: &[u32], x: &[f32], start: usize, end: usize, wrap: f32, out: &mut Vec<Line>) {
        // A line that ends where it wraps does not count the spaces it ends with.
        let push = |out: &mut Vec<Line>, from: usize, to: usize, soft: bool| {
            let mut seen = to;
            while soft && seen > from && s[seen - 1] == SPACE {
                seen -= 1;
            }
            out.push(Line { from: from as i32, to: to as i32, width: x[seen] - x[from], ..Line::default() });
        };
        // Where a line may break is Unicode's answer (UAX #14), asked only of a paragraph
        // that has to wrap.
        let mut brk: Vec<Break> = Vec::new();
        let mut may_break = |q: usize| {
            if brk.is_empty() {
                let chars: Vec<char> = s[start..end].iter().map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect();
                brk = linebreak::breaks(&chars);
            }
            brk.get(q - start).is_some_and(|&b| b != Break::None)
        };
        let mut from = start;
        loop {
            if wrap <= 0.0 || x[end] - x[from] <= wrap {
                push(out, from, end, false);
                break;
            }
            let mut fit = from + 1; // [from, fit) fits, and holds at least one character
            while fit < end && x[fit + 1] - x[from] <= wrap {
                fit += 1;
            }
            let mut cut = fit;
            if self.wrap_mode != WrapMode::WrapAnywhere {
                let mut space = None; // the last place that fits where a line may break
                // spaces right at the edge hang past it: the break is after them
                let mut hung = fit;
                while hung < end && s[hung] == SPACE {
                    hung += 1;
                }
                if hung > fit && (hung >= end || may_break(hung)) {
                    space = Some(hung);
                }
                let mut q = fit;
                while q > from && space.is_none() {
                    // (a paragraph's end is not a place the table is asked about)
                    if q < end && may_break(q) {
                        space = Some(q);
                    }
                    q -= 1;
                }
                match space {
                    Some(at) if at > from => cut = at,
                    _ if self.wrap_mode == WrapMode::WordWrap => {
                        // a word longer than the line runs on past it
                        while cut < end && !may_break(cut) {
                            cut += 1;
                        }
                    }
                    _ => {}
                }
            }
            while cut < end && s[cut] == SPACE {
                cut += 1; // the spaces at a break stay with the line that ends there
            }
            if cut >= end {
                push(out, from, end, false);
                break;
            }
            push(out, from, cut, true);
            from = cut;
        }
    }

    /// The lines brought up to date after an edit: the paragraphs it reached are broken
    /// into lines again and the lines after them are the ones they were, further along.
    /// False when it cannot say so, and the whole table is made again.
    fn patch_lines(&self, s: &[u32], x: &[f32], ln: &mut Lines, edit: Edit, wrap: f32) -> bool {
        let (n, old_n, head, tail) = (s.len(), edit.old_n, edit.head, edit.tail);
        if ln.lines.is_empty() || ln.any_cx || !self.rich.is_empty() || head + tail > n || head + tail > old_n || (self.h_align == Align::Justify && self.multi_line) || (self.masked() && self.password_character.is_empty()) {
            return false;
        }
        let delta = n as i32 - old_n as i32;
        // from the start of the paragraph the change begins in to the end of the one it
        // ends in
        let mut ps = head;
        while ps > 0 && s[ps - 1] != NL {
            ps -= 1;
        }
        let mut pe = n - tail;
        while pe < n && s[pe] != NL {
            pe += 1;
        }
        let pe_old = pe as i32 - delta;
        let a = ln.lines.partition_point(|l| l.from < ps as i32);
        let b = ln.lines.partition_point(|l| l.from < pe_old + 1);
        if ln.lines.get(a).is_none_or(|l| l.from != ps as i32) || b < a {
            return false;
        }
        let mut fresh = Vec::new();
        let mut start = ps;
        for i in ps..=pe {
            if i < pe && s[i] != NL {
                continue;
            }
            self.wrap_paragraph(s, x, start, i, wrap, &mut fresh);
            start = i + 1;
        }
        let st = self.edit_style();
        if fresh.iter().any(|l| font::edit_complex(&st, s, l.from as usize, l.to as usize)) {
            return false;
        }
        for l in &mut ln.lines[b..] {
            l.from += delta;
            l.to += delta;
        }
        ln.lines.splice(a..b, fresh);
        ln.jx.clear();
        ln.jextra.clear();
        ln.jextra.resize(ln.lines.len(), 0.0);
        ln.cx.clear();
        ln.cx.resize_with(ln.lines.len(), || None);
        true
    }

    fn update_lines(&self, c: &mut Cache) {
        let Cache { sh, xs, ln } = c;
        let s = self.shown(sh);
        // a hair of slack: ten advances added one by one can come out a rounding error
        // past the same width written as ten times one
        let wrap = if self.multi_line && self.wrap_mode != WrapMode::NoWrap { if self.wrap_w > 0.0 { self.wrap_w + 0.001 } else { self.wrap_w } } else { -1.0 };
        let same_keys = ln.wrap == wrap && ln.px == self.px && ln.mode == self.wrap_mode && ln.rd == self.mirrored && ln.jst == (self.h_align == Align::Justify);
        if !ln.dirty && same_keys {
            return;
        }
        // an edit, and the lines of the text before it: only what it touched is broken
        // into lines again
        let patch = same_keys && ln.patch && ln.edit.valid;
        let edit = ln.edit;
        ln.patch = false;
        ln.edit.valid = false;
        ln.natural = None;
        if patch && self.patch_lines(s, &xs.x, ln, edit, wrap) {
            ln.dirty = false;
            return;
        }
        ln.rd = self.mirrored;
        ln.jst = self.h_align == Align::Justify;
        ln.dirty = false;
        ln.wrap = wrap;
        ln.px = self.px;
        ln.mode = self.wrap_mode;
        ln.lines.clear();

        let n = s.len();
        let mut start = 0;
        for i in 0..=n {
            if i < n && s[i] != NL {
                continue;
            }
            self.wrap_paragraph(s, &xs.x, start, i, wrap, &mut ln.lines);
            start = i + 1;
        }

        // Text.AlignJustify, a TextEdit's: every line that wraps gets its inner spaces
        // widened until it fills the width.
        ln.jx.clear();
        ln.jextra.clear();
        ln.jextra.resize(ln.lines.len(), 0.0);
        if self.multi_line && self.h_align == Align::Justify && wrap > 0.0 && !self.masked() {
            let mut any = false;
            for li in 0..ln.lines.len().saturating_sub(1) {
                let l = ln.lines[li];
                if ln.lines[li + 1].from != l.to {
                    continue; // a line break ends it
                }
                let mut seen = l.to as usize;
                while seen > l.from as usize && s[seen - 1] == SPACE {
                    seen -= 1;
                }
                let spaces = s[l.from as usize..seen].iter().filter(|&&c| c == SPACE).count();
                if spaces > 0 && l.width < self.wrap_w {
                    ln.jextra[li] = (self.wrap_w - l.width) / spaces as f32;
                    any = true;
                }
            }
            if any {
                ln.jx.resize(xs.x.len(), 0.0);
                ln.jx[0] = xs.x[0];
                let mut li = 0;
                for k in 0..n {
                    while li + 1 < ln.lines.len() && ln.lines[li + 1].from <= k as i32 {
                        li += 1;
                    }
                    let extra = if s[k] == SPACE { ln.jextra[li] } else { 0.0 };
                    ln.jx[k + 1] = ln.jx[k] + (xs.x[k + 1] - xs.x[k]) + extra;
                }
            }
        }

        // the lines that need more than a glyph per character, laid out whole
        ln.cx.clear();
        ln.cx.resize_with(ln.lines.len(), || None);
        if self.rich.is_empty() && !(self.masked() && self.password_character.is_empty()) {
            let st = self.edit_style();
            for (i, l) in ln.lines.iter_mut().enumerate() {
                if !font::edit_complex(&st, s, l.from as usize, l.to as usize) {
                    continue;
                }
                let mut e = Box::<EditLine>::default();
                font::edit_layout(&mut e, &st, s, l.from as usize, l.to as usize);
                if !e.cx {
                    continue;
                }
                l.cx = true;
                l.rtl = e.rtl;
                l.width = font::edit_width(&e);
                ln.cx[i] = Some(e);
            }
        }
        ln.any_cx = ln.lines.iter().any(|l| l.cx);
    }

    /// The caches brought up to date, to read.
    fn view(&self) -> View<'_> {
        {
            let mut c = self.cache.borrow_mut();
            self.update_shown(&mut c);
            self.update_xs(&mut c);
            self.update_lines(&mut c);
        }
        View { e: self, c: self.cache.borrow() }
    }

    fn reshow(&mut self) {
        self.cache.get_mut().sh.dirty = true;
        self.fx.relayout = true;
    }

    /// A position in the text as a position in what is shown: past the cursor, the preedit
    /// is in between.
    fn display_pos(&self, text_pos: i32) -> i32 {
        if self.echo_mode == EchoMode::NoEcho {
            return 0;
        }
        if text_pos < self.buf.cursor() { text_pos } else { text_pos + self.preedit.len() as i32 }
    }

    /// ...and back: inside the preedit is where the preedit is, the cursor.
    fn text_pos(&self, mut shown_pos: i32) -> i32 {
        if self.echo_mode == EchoMode::NoEcho {
            return 0;
        }
        if !self.preedit.is_empty() {
            let (c, pe) = (self.buf.cursor(), self.preedit.len() as i32);
            if shown_pos > c + pe {
                shown_pos -= pe;
            } else if shown_pos > c {
                shown_pos = c;
            }
        }
        shown_pos.max(0).min(self.buf.size())
    }

    /// How far apart lines are, in px, at the size `px` (lineHeight).
    fn line_px_at(&self, px: f32) -> f32 {
        let font_h = font::line_height(self.face(), px);
        let h = if self.line_height_fixed { self.line_height * self.scale } else { self.line_height * font_h };
        if h > 0.0 { h } else { font_h }
    }

    fn line_px(&self) -> f32 {
        self.line_px_at(self.px)
    }
}

/// The editor with its lines made: where everything is.
struct View<'a> {
    e: &'a TextInput,
    c: Ref<'a, Cache>,
}

impl View<'_> {
    fn lines(&self) -> &[Line] {
        &self.c.ln.lines
    }

    fn shown(&self) -> &[u32] {
        self.e.shown(&self.c.sh)
    }

    fn x_of(&self, pos: i32) -> f32 {
        let at = (pos.max(0) as usize).min(self.shown().len());
        let x = &self.c.xs.x;
        let jx = &self.c.ln.jx;
        if jx.len() == x.len() { jx[at] } else { x[at] }
    }

    fn edit_line(&self, li: usize) -> Option<&EditLine> {
        if self.c.ln.lines[li].cx { self.c.ln.cx[li].as_deref() } else { None }
    }

    fn space_extra(&self, li: usize) -> f32 {
        self.c.ln.jextra.get(li).copied().unwrap_or(0.0)
    }

    /// x of a shown position from the left edge of its line's text.
    fn lx(&self, li: usize, pos: i32) -> f32 {
        match self.edit_line(li) {
            Some(e) => font::edit_caret_x(e, pos.max(0) as usize),
            None => self.x_of(pos) - self.x_of(self.lines()[li].from),
        }
    }

    /// Whether a line reads right to left: its own paragraph direction when it has one; a
    /// line of plain text does when it has no letter to say otherwise and the layout is
    /// mirrored.
    fn line_rtl(&self, li: usize) -> bool {
        let ls = self.lines();
        if ls.is_empty() {
            return self.e.mirrored;
        }
        let l = ls[li.min(ls.len() - 1)];
        if l.cx {
            return l.rtl;
        }
        if !self.e.mirrored {
            return false;
        }
        !self.shown()[l.from as usize..l.to as usize].iter().any(|&c| (0x41..=0x5A).contains(&c) || (0x61..=0x7A).contains(&c) || c >= 0xC0)
    }

    /// implicit alignment follows the text; a written one is mirrored.
    fn line_align(&self, li: usize) -> Align {
        match self.e.h_align {
            Align::Implicit | Align::Justify => {
                if self.line_rtl(li) { Align::End } else { Align::Start }
            }
            a => mirror_align(self.e.mirrored, a),
        }
    }

    /// The line a shown position is on. A position where a line wraps is the next line's
    /// start; one before a line break is the end of its own.
    fn line_of(&self, shown_pos: i32) -> usize {
        self.lines().partition_point(|l| l.from <= shown_pos).saturating_sub(1)
    }

    fn content_width(&self) -> f32 {
        self.lines().iter().fold(0.0, |w, l| if l.width > w { l.width } else { w })
    }

    fn content_height(&self) -> f32 {
        self.lines().len() as f32 * self.e.line_px()
    }

    /// Where a TextInput's text starts on the screen: aligned when it fits, and scrolled
    /// when it does not.
    fn text_left(&self) -> f32 {
        let cw = self.content_width();
        let room = self.e.frame.w - self.e.cursor_px();
        if cw <= room {
            let off = match self.line_align(0) {
                Align::Center => (room - cw) * 0.5,
                Align::End => room - cw,
                _ => 0.0,
            };
            return self.e.frame.x + off;
        }
        self.e.frame.x - self.e.scroll
    }

    /// Where a line's first position is on the screen: on the whole pixel at or before it,
    /// where the line's glyphs start.
    fn line_left(&self, li: usize) -> f32 {
        if !self.e.multi_line {
            return font::snap_down(self.text_left());
        }
        let l = self.lines()[li];
        let room = self.e.frame.w - self.e.cursor_px();
        let mut off = 0.0;
        if l.width < room {
            match self.line_align(li) {
                Align::Center => off = (room - l.width) * 0.5,
                Align::End => off = room - l.width,
                _ => {}
            }
        }
        font::snap_down(self.e.frame.x + off)
    }

    /// A shown position on the screen: its x, and the top of its line.
    fn caret(&self, shown_pos: i32) -> Vec2 {
        self.caret_on(self.line_of(shown_pos), shown_pos)
    }

    fn caret_on(&self, li: usize, shown_pos: i32) -> Vec2 {
        Vec2::new(self.line_left(li) + self.lx(li, shown_pos), self.e.frame.y + li as f32 * self.e.line_px())
    }

    /// The line the cursor is on. Where a line was broken inside a word, a position is the
    /// next line's start -- unless End put the caret there (eol).
    fn cursor_line(&self) -> usize {
        let p = self.e.display_pos(self.e.buf.cursor());
        let li = self.line_of(p);
        let ls = self.lines();
        if self.e.eol && self.e.multi_line && li > 0 && li < ls.len() && ls[li].from == p && ls[li - 1].to == p {
            return li - 1;
        }
        li
    }

    /// Where the cursor is drawn.
    fn cursor_caret(&self) -> Vec2 {
        let p = self.e.display_pos(self.e.buf.cursor());
        if self.lines().is_empty() {
            return self.caret(p);
        }
        self.caret_on(self.cursor_line(), p)
    }

    fn position_at(&self, at_x: f32, at_y: f32) -> i32 {
        if self.e.echo_mode == EchoMode::NoEcho {
            return 0;
        }
        let ls = self.lines();
        let lh = self.e.line_px();
        let li = if self.e.multi_line { ((at_y / lh).floor() as i32).max(0).min(ls.len() as i32 - 1) as usize } else { 0 };
        let l = ls[li];
        let wraps = |p: i32| p == l.to && p > l.from && li + 1 < ls.len() && ls[li + 1].from == l.to;
        if let Some(e) = self.edit_line(li) {
            let p = font::edit_position_at(e, self.e.frame.x + at_x - self.line_left(li)) as i32;
            let p = p.max(l.from).min(l.to);
            return self.e.text_pos(if wraps(p) { p - 1 } else { p });
        }
        let local = self.e.frame.x + at_x - self.line_left(li) + self.x_of(l.from);
        let mut best = l.from;
        while best < l.to && self.x_of(best + 1) <= local {
            best += 1;
        }
        if best < l.to && local - self.x_of(best) > self.x_of(best + 1) - local {
            best += 1;
        }
        // past the end of a line that wraps is still on it: its last position
        if wraps(best) {
            best -= 1;
        }
        self.e.text_pos(best)
    }

    /// A text position when a point is past the last character of a line broken inside a
    /// word: a click or an Up or Down that lands there puts the caret at the line's end.
    fn line_end_at(&self, at_x: f32, at_y: f32) -> Option<i32> {
        if !self.e.multi_line || self.e.echo_mode == EchoMode::NoEcho {
            return None;
        }
        let ls = self.lines();
        let li = ((at_y / self.e.line_px()).floor() as i32).max(0).min(ls.len() as i32 - 1) as usize;
        let l = ls[li];
        if li + 1 >= ls.len() || ls[li + 1].from != l.to || l.to <= l.from || l.cx || self.shown()[l.to as usize - 1] == SPACE {
            return None;
        }
        let x = self.e.frame.x + at_x - self.line_left(li);
        let (last, end) = (self.lx(li, l.to - 1), self.lx(li, l.to));
        (x - last > end - x).then(|| self.e.text_pos(l.to))
    }

    /// The size of the text with no line wrapped, from the lines as they are wrapped now.
    /// None when a line is laid out whole, whose width is that layout's.
    fn natural_size(&self) -> Option<(f32, usize)> {
        let ls = self.lines();
        let x = &self.c.xs.x;
        if self.c.ln.any_cx || ls.is_empty() || x.is_empty() {
            return None;
        }
        if let Some(n) = self.c.ln.natural {
            return Some(n);
        }
        let (mut widest, mut paragraphs, mut first) = (0.0f32, 0, 0);
        for k in 0..ls.len() {
            // the last line of its paragraph: the next one does not start where it ends
            if k + 1 < ls.len() && ls[k + 1].from == ls[k].to {
                continue;
            }
            widest = widest.max(x[ls[k].to as usize] - x[ls[first].from as usize]);
            paragraphs += 1;
            first = k + 1;
        }
        Some((widest, paragraphs))
    }
}

fn mirror_align(mirrored: bool, a: Align) -> Align {
    match (mirrored, a) {
        (_, Align::Implicit) => if mirrored { Align::End } else { Align::Start },
        (true, Align::Start) => Align::End,
        (true, Align::End) => Align::Start,
        _ => a,
    }
}

// ---- read back ---------------------------------------------------------------------------

impl TextInput {
    /// `text`: for a RichText or Markdown editor, what was written.
    pub fn text(&self) -> &str {
        if self.markup == Markup::Plain { &self.utf8 } else { &self.source }
    }

    pub fn display_text(&self) -> String {
        // font.capitalization is how it is drawn, not what it shows
        let recased = self.capitalization != Capitalization::MixedCase && self.capitalization != Capitalization::SmallCaps;
        if recased && !self.masked() && self.echo_mode != EchoMode::NoEcho {
            let mut s = self.buf.text().to_vec();
            let at = self.buf.cursor() as usize;
            s.splice(at..at, self.preedit.iter().copied());
            return utf8_of(&s);
        }
        utf8_of(self.view().shown())
    }

    pub fn length(&self) -> i32 {
        self.buf.size()
    }
    pub fn cursor_position(&self) -> i32 {
        self.buf.cursor()
    }
    pub fn selection_start(&self) -> i32 {
        self.buf.sel_start()
    }
    pub fn selection_end(&self) -> i32 {
        self.buf.sel_end()
    }
    pub fn has_selection(&self) -> bool {
        self.buf.has_selection()
    }
    pub fn selected_text(&self) -> String {
        utf8_of(&self.buf.text()[self.buf.sel_start() as usize..self.buf.sel_end() as usize])
    }
    pub fn acceptable_input(&self) -> bool {
        if self.mask.active() && !self.mask.complete(self.buf.text()) {
            return false;
        }
        self.validator.is_none_or(|v| v.validate(self.buf.text()) == State::Acceptable)
    }
    pub fn input_method_composing(&self) -> bool {
        !self.preedit.is_empty()
    }
    pub fn preedit_text(&self) -> String {
        utf8_of(&self.preedit)
    }
    pub fn can_undo(&self) -> bool {
        !self.read_only && self.buf.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        !self.read_only && self.buf.can_redo()
    }
    pub fn can_paste(&self) -> bool {
        !self.read_only && self.can_paste
    }
    pub fn cursor_visible(&self) -> bool {
        self.focused
    }
    pub fn multi_line(&self) -> bool {
        self.multi_line
    }
    pub fn input_mask(&self) -> &str {
        self.mask.source()
    }
    pub fn content_width(&self) -> f32 {
        self.view().content_width()
    }
    pub fn content_height(&self) -> f32 {
        self.view().content_height()
    }
    pub fn line_count(&self) -> i32 {
        self.view().lines().len() as i32
    }
    pub fn links(&self) -> &[String] {
        &self.links
    }
    pub fn handles_shown(&self) -> bool {
        self.grips != Grips::None
    }
    pub fn menu_shown(&self) -> bool {
        self.menu_open && self.focused
    }

    /// The position nearest a point, in px from the item's top-left.
    pub fn position_at(&self, at_x: f32, at_y: f32) -> i32 {
        self.view().position_at(at_x, at_y)
    }

    /// positionToRectangle(): the cursor at `pos`, in px from the item's top-left.
    pub fn position_to_rectangle(&self, pos: i32) -> Rect {
        let lh = self.line_px();
        let v = self.view();
        if v.lines().is_empty() {
            return Rect { x: 0.0, y: 0.0, w: self.cursor_px(), h: lh };
        }
        let pos = pos.max(0).min(self.buf.size());
        let at = if pos == self.buf.cursor() { v.cursor_caret() } else { v.caret(self.display_pos(pos)) };
        Rect { x: at.x - self.frame.x, y: at.y - self.frame.y, w: self.cursor_px(), h: lh }
    }

    /// The link of the character under a point in screen px, or None.
    fn link_at_px(&self, p: Vec2) -> Option<&str> {
        if self.links.is_empty() || self.rich.is_empty() {
            return None;
        }
        let lh = self.line_px();
        let v = self.view();
        if v.lines().is_empty() || lh <= 0.0 || p.y < self.frame.y {
            return None;
        }
        let li = ((p.y - self.frame.y) / lh) as usize;
        let l = *v.lines().get(li)?;
        let local = p.x - v.line_left(li) + v.x_of(l.from);
        let i = (l.from..l.to).find(|&i| local >= v.x_of(i) && local < v.x_of(i + 1))?;
        let r = self.rich.iter().find(|r| i >= r.from && i < r.to)?;
        usize::try_from(r.run.link).ok().and_then(|k| self.links.get(k)).map(String::as_str)
    }
}

// ---- editing -----------------------------------------------------------------------------

impl TextInput {
    /// The buffer's UTF-8 brought up to date: the bytes between what it kept are written
    /// again, and no more.
    fn sync_utf8(&mut self) {
        let t = self.buf.text();
        match self.buf.take_change(1) {
            Some((head, tail, old_n)) => {
                if head == old_n && old_n == t.len() {
                    return;
                }
                let far = |a: usize| a.abs_diff(head);
                let mut from = (0, 0);
                if far(old_n) < far(from.0) {
                    from = (old_n, self.utf8.len());
                }
                if self.utf8_at.0 <= old_n && self.utf8_at.1 <= self.utf8.len() && far(self.utf8_at.0) < far(from.0) {
                    from = self.utf8_at;
                }
                let b0 = byte_of(&self.utf8, head, from.0, from.1);
                let gone = old_n - tail - head;
                let b1 = if gone < tail { byte_of(&self.utf8, old_n - tail, head, b0) } else { byte_of(&self.utf8, old_n - tail, old_n, self.utf8.len()) };
                let with = utf8_of(&t[head..t.len() - tail]);
                self.utf8.replace_range(b0..b1, &with);
                self.utf8_at = (t.len() - tail, b0 + with.len());
            }
            None => {
                self.utf8 = utf8_of(t);
                self.utf8_at = (0, 0);
            }
        }
    }

    fn changed(&mut self, by_user: bool) {
        // rich text is shown, not edited: typing into it makes it plain
        if by_user && !self.rich.is_empty() {
            self.rich.clear();
            self.links.clear();
            self.cache.get_mut().xs.px = -1.0;
        }
        self.sync_utf8();
        self.vertical = false;
        self.eol = false;
        self.reshow();
        self.blink_from = self.now;
        self.fx.repaint = true;
        // typed, nothing else would lay it out: a TextArea grows as the lines come
        if by_user {
            self.fx.request_layout = true;
        }
        // the input method keeps its own copy, so it hears of every change it did not make
        if self.focused && !self.ime_applying {
            self.fx.ime.push(ImeNotice::Update { restart: !by_user });
        }
        if by_user {
            self.hide_grips();
        }
        if self.focused {
            self.follow_caret();
        }
        if by_user {
            self.fx.fires.push((self.on_text_edited, Args::None));
        }
    }

    fn moved(&mut self) {
        // Up and Down keep to the x they started from only while nothing else moves the
        // caret; they set it again after they call this
        self.vertical = false;
        self.eol = false;
        if !self.preedit.is_empty() {
            self.reshow(); // the text being composed moves with the caret
        }
        self.blink_from = self.now;
        if self.focused && !self.ime_applying {
            self.fx.ime.push(ImeNotice::Update { restart: false });
        }
        if self.focused {
            self.follow_caret();
        }
    }

    /// The caret moved, or the text under it changed: what scrolls around the editor keeps
    /// it in view, over a few frames, since a TextArea that grew is laid out on the next.
    fn follow_caret(&mut self) {
        self.follow_left = FOLLOW_FRAMES;
        self.fx.next_frame = true;
    }

    /// Only a text the validator does not already refuse is guarded: the person
    /// must be able to edit their way out of what a program wrote.
    fn refused_by_validator(&self, next: &[u32]) -> bool {
        self.validator.is_some_and(|v| v.validate(next) == State::Invalid && v.validate(self.buf.text()) != State::Invalid)
    }

    /// An edit of `[from, to)` into `with`: read-only, the maximum length and the
    /// validator have their say. `typing` merges undo steps; `by_user` is what makes it
    /// textEdited. `program`: insert()/remove() called by the app, which a read-only
    /// editor takes.
    fn edit(&mut self, from: i32, to: i32, mut with: Vec<u32>, typing: bool, by_user: bool, program: bool) -> bool {
        if self.read_only && !program {
            return false;
        }
        let n = self.buf.size();
        let mut from = from.max(0).min(n);
        let mut to = to.max(from).min(n);

        // PasswordEchoOnEdit: typing starts the text again, shown as it is typed
        if typing && self.echo_mode == EchoMode::PasswordEchoOnEdit && !self.echo_editing {
            self.echo_editing = true;
            self.reshow();
            from = 0;
            to = n;
        }

        // maximumLength counts, in UTF-16 units
        let max = i64::from(self.maximum_length);
        if self.maximum_length != i32::MAX && (i64::from(n) + with.len() as i64) * 2 > max {
            let t = self.buf.text();
            fit_utf16(&mut with, max - (utf16_units(t) - utf16_units(&t[from as usize..to as usize])));
        }
        if from == to && with.is_empty() {
            return false;
        }

        let next = |buf: &TextBuffer| {
            let mut next = buf.text().to_vec();
            next.splice(from as usize..to as usize, with.iter().copied());
            next
        };
        // an input mask: the text as it would be, formatted as the mask says
        if self.mask.active() {
            let Some((formatted, cursor)) = self.mask.format(&next(&self.buf), from + with.len() as i32) else { return false };
            if self.refused_by_validator(&formatted) {
                return false;
            }
            if formatted != self.buf.text() {
                self.buf.replace(0, n, &formatted, typing);
                self.buf.move_to(cursor, false);
                self.changed(by_user);
            } else {
                self.buf.move_to(cursor, false);
                self.moved();
            }
            return true;
        }
        if self.validator.is_some() && self.refused_by_validator(&next(&self.buf)) {
            return false;
        }
        self.buf.replace(from, to, &with, typing);
        self.changed(by_user);
        true
    }

    fn delete(&mut self, from: i32, to: i32) {
        self.edit(from, to, Vec::new(), false, true, false);
    }

    fn delete_selection(&mut self) {
        self.delete(self.buf.sel_start(), self.buf.sel_end());
    }

    /// `text` as a binding or a handler sets it: the cursor goes to the end, and nothing is
    /// undone past it.
    pub fn set_text(&mut self, t: &str) {
        if <Markup as rdil_core::used::Optional>::used().on() && self.markup != Markup::Plain {
            if self.source == t {
                return;
            }
            self.source = t.to_string();
            let parsed = if self.markup == Markup::Markdown { rich::parse(&rich::markdown_to_markup(t), true) } else { rich::parse(t, true) };
            self.set_rich(&parsed.plain, &parsed.runs);
            self.links = parsed.links;
            return;
        }
        self.set_plain(t);
    }

    fn set_plain(&mut self, t: &str) {
        let mut u = self.clean(&utf32_of(t));
        if self.mask.active() {
            u = self.mask.format_lenient(&u);
        }
        fit_utf16(&mut u, i64::from(self.maximum_length));
        if u == self.buf.text() && self.preedit.is_empty() {
            return;
        }
        self.preedit.clear();
        self.buf.reset(u);
        // written, a TextArea starts at its top; a TextField keeps the caret at the end
        if self.multi_line {
            self.buf.move_to(0, false);
        }
        self.changed(false);
    }

    /// textFormat: the plain text and the runs over it -- rdilc's for a literal --
    /// whose links are added after with [`TextInput::add_link`].
    pub fn set_rich(&mut self, plain: &str, spans: &[Run]) {
        self.links.clear();
        self.rich.clear();
        self.set_plain(plain);
        // byte offsets as the buffer's positions, of the text as it is kept
        let cp_at = cleaned_positions(plain, self.multi_line);
        let held = self.length();
        for sp in spans {
            let (from, to) = (sp.from as usize, sp.to as usize);
            if to <= from || from >= plain.len() {
                continue;
            }
            let (from, to) = (cp_at[from].min(held), cp_at[to.min(plain.len())].min(held));
            let deco = if sp.underline > 0 || sp.link >= 0 { font::UNDERLINE } else { 0 } | if sp.strike > 0 { font::STRIKE_OUT } else { 0 };
            if to > from {
                self.rich.push(RichCp { from, to, run: *sp, deco });
            }
        }
        // other faces, other sizes: every line again
        self.rich_gen = self.rich_gen.wrapping_add(1);
        let c = self.cache.get_mut();
        c.xs.rich_key = None;
        c.xs.px = -1.0;
        c.ln.dirty = true;
        c.ln.patch = false;
        self.fx.relayout = true;
    }

    pub fn add_link(&mut self, address: &str) {
        self.links.push(address.to_string());
    }

    /// inputMask: typing is checked and formatted by it.
    pub fn set_input_mask(&mut self, mask: &str) {
        if mask == self.mask.source() {
            return;
        }
        self.mask.set(mask);
        // what is there already is read through the new mask
        if self.mask.active() {
            let formatted = self.mask.format_lenient(self.buf.text());
            if formatted != self.buf.text() {
                self.buf.reset(formatted);
                self.changed(false);
            }
        }
    }

    pub fn set_cursor_position(&mut self, pos: i32) {
        self.buf.move_to(pos, false);
        self.moved();
    }

    pub fn select_all(&mut self) {
        self.buf.select(0, self.buf.size());
        self.moved();
    }

    pub fn select(&mut self, start: i32, end: i32) {
        self.buf.select(start, end);
        self.moved();
    }

    pub fn deselect(&mut self) {
        self.buf.move_to(self.buf.cursor(), false);
        self.moved();
    }

    pub fn select_word(&mut self, pos: i32) {
        let (from, to) = self.buf.word_at(pos);
        self.select(from, to);
    }

    pub fn copy(&mut self, clip: &mut dyn Clipboard) {
        if self.echo_mode != EchoMode::Normal || !self.buf.has_selection() {
            return;
        }
        clip.set_text(&replaced_for_clipboard(self.selected_text(), &self.copy_replace));
    }

    pub fn cut(&mut self, clip: &mut dyn Clipboard) {
        if self.read_only || self.echo_mode != EchoMode::Normal || !self.buf.has_selection() {
            return;
        }
        self.copy(clip);
        self.edit(self.buf.sel_start(), self.buf.sel_end(), Vec::new(), false, false, false);
    }

    fn paste_as(&mut self, clip: &mut dyn Clipboard, by_user: bool) {
        if self.read_only {
            return;
        }
        let s = self.clean(&utf32_of(&clip.text()));
        if !s.is_empty() {
            self.edit(self.buf.sel_start(), self.buf.sel_end(), s, false, by_user, false);
        }
    }

    pub fn paste(&mut self, clip: &mut dyn Clipboard) {
        self.paste_as(clip, false);
    }

    /// The app's own insert(): works on a read-only editor, and past either end does
    /// nothing. The caret and the selection stay with the text they were in.
    pub fn insert(&mut self, position: i32, s: &str) {
        if position < 0 || position > self.buf.size() {
            return;
        }
        let (cur, anc, n) = (self.buf.cursor(), self.buf.anchor(), self.buf.size());
        let s = self.clean(&utf32_of(s));
        if !self.edit(position, position, s, false, false, true) || self.mask.active() {
            return;
        }
        let added = self.buf.size() - n;
        let along = |p: i32| if p >= position { p + added } else { p };
        self.select(along(anc), along(cur));
    }

    pub fn remove(&mut self, start: i32, end: i32) {
        let n = self.buf.size();
        let from = start.min(end).max(0).min(n);
        let to = start.max(end).max(from).min(n);
        let (cur, anc) = (self.buf.cursor(), self.buf.anchor());
        if !self.edit(from, to, Vec::new(), false, false, true) || self.mask.active() {
            return;
        }
        let after = |p: i32| if p <= from { p } else if p >= to { p - (to - from) } else { from };
        self.select(after(anc), after(cur));
    }

    pub fn undo(&mut self) {
        if !self.read_only && self.buf.undo() {
            self.changed(false);
        }
    }

    pub fn redo(&mut self) {
        if !self.read_only && self.buf.redo() {
            self.changed(false);
        }
    }

    pub fn clear(&mut self) {
        self.preedit.clear();
        if self.buf.size() > 0 {
            self.buf.replace(0, self.buf.size(), &[], false);
            self.changed(false);
        } else {
            self.reshow();
        }
    }

    // ---- the input method's half ----

    /// What an input method shows under the cursor while it composes: part of the picture,
    /// not yet of `text`. Empty ends composing without committing.
    pub fn set_preedit(&mut self, preedit: &str) {
        self.preedit = self.clean(&utf32_of(preedit));
        self.reshow();
        self.blink_from = self.now;
        self.fx.request_layout = true;
    }

    fn commit_u32(&mut self, s: &[u32]) {
        let text = self.clean(s);
        self.preedit.clear();
        self.reshow();
        self.edit(self.buf.sel_start(), self.buf.sel_end(), text, true, true, false);
    }

    fn commit_preedit(&mut self) {
        if !self.preedit.is_empty() {
            let s = std::mem::take(&mut self.preedit);
            self.commit_u32(&s);
        }
    }

    /// What the input method did, all at once: its text with what it is composing inside
    /// it, and the selection, in code points; a composing region of -1 is none.
    fn apply_ime(&mut self, full: &[u32], sel_start: i32, sel_end: i32, compose_start: i32, compose_end: i32) {
        let n = full.len() as i32;
        let mut ss = sel_start.max(0).min(n);
        let mut se = sel_end.max(0).min(n);
        let (mut cs, mut ce) = (compose_start, compose_end);
        let mut composing = cs >= 0 && ce > cs && ce <= n;

        // a line break is one '\n' (on one line, a space): every position past a dropped
        // '\r' moves back by one
        let mut committed = Vec::with_capacity(full.len());
        let mut dropped: Vec<i32> = Vec::new();
        for (i, &(mut ch)) in full.iter().enumerate() {
            if ch == 13 && full.get(i + 1) == Some(&NL) {
                dropped.push(i as i32);
                continue;
            }
            if ch == 13 || ch == NL || ch == 0x2028 || ch == 0x2029 {
                ch = if self.multi_line { NL } else { SPACE };
            }
            committed.push(ch);
        }
        if !dropped.is_empty() {
            let shift = |p: i32| p - dropped.partition_point(|&d| d < p) as i32;
            ss = shift(ss);
            se = shift(se);
            if composing {
                cs = shift(cs);
                ce = shift(ce);
                composing = ce > cs;
            }
        }
        let mut composed = Vec::new();
        if composing {
            composed = committed.drain(cs as usize..ce as usize).collect();
            let outside = |p: i32| if p >= ce { p - (ce - cs) } else { p.min(cs) };
            ss = outside(ss);
            se = outside(se);
        }

        // the committed change as one edit, over the part that differs
        self.ime_applying = true;
        let mut resync = false;
        if committed != self.buf.text() {
            let was = self.buf.text();
            let head = was.iter().zip(&committed).take_while(|(a, b)| a == b).count();
            let mut tail = 0;
            while tail < was.len() - head && tail < committed.len() - head && was[was.len() - 1 - tail] == committed[committed.len() - 1 - tail] {
                tail += 1;
            }
            let (mut from, mut to) = (head, was.len() - tail);
            let mut with = committed[head..committed.len() - tail].to_vec();
            // typed over the selection: that is the edit, when the text says so
            if self.buf.has_selection() {
                let (a, b) = (self.buf.sel_start() as usize, self.buf.sel_end() as usize);
                let after = was.len() - b;
                if committed.len() >= a + after && committed[..a] == was[..a] && committed[committed.len() - after..] == was[b..] {
                    from = a;
                    to = b;
                    with = committed[a..committed.len() - after].to_vec();
                }
            }
            resync = !self.edit(from as i32, to as i32, with, true, true, false) || self.buf.text() != committed;
        }

        if resync {
            self.preedit.clear();
            self.reshow();
            self.ime_applying = false;
            self.fx.ime.push(ImeNotice::Update { restart: true });
            return;
        }

        self.preedit = composed;
        self.reshow();
        self.fx.request_layout = true; // what is being composed is measured with the text
        if composing {
            self.buf.move_to(cs, false); // the preedit shows at the cursor
        } else {
            self.buf.select(ss, se);
        }
        self.vertical = false;
        self.blink_from = self.now;
        self.ime_applying = false;
        // the input method still holds the "\r\n" it sent
        if !dropped.is_empty() {
            self.fx.ime.push(ImeNotice::Update { restart: true });
        }
    }

    fn accept(&mut self) {
        self.commit_preedit();
        if self.acceptable_input() {
            self.fx.fires.push((self.on_accepted, Args::None));
            self.fx.fires.push((self.on_editing_finished, Args::None));
        }
    }
}

// ---- keys --------------------------------------------------------------------------------

/// A key as the editor takes it.
struct Key<'a> {
    key: i32,
    modifiers: i32,
    text: &'a str,
}

impl TextInput {
    fn key_press(&mut self, now: f64, ev: Key<'_>, clip: &mut dyn Clipboard, mac: bool) -> bool {
        self.now = now;
        self.hide_grips(); // a keyboard at work puts the handles away
        let was_vertical = std::mem::replace(&mut self.vertical, false);

        let mut mods = ev.modifiers & !keys::KeypadModifier;
        let mut key = ev.key;
        let n = self.buf.size();
        let cur = self.buf.cursor();

        // The Mac's editing keys, as the PC keys below that do the same: Command (Control
        // here, by the usual rule) with an arrow goes to the line's or the text's ends, Option
        // (Alt) by words; ⌃A and ⌃E (Meta) are Emacs's line ends. Home and End scroll the
        // view rather than move the caret, as in a Cocoa field.
        if mac {
            let sh = mods & keys::ShiftModifier;
            let rest = mods & !keys::ShiftModifier;
            if rest == keys::ControlModifier && (key == keys::Key_Left || key == keys::Key_Right) {
                key = if key == keys::Key_Left { keys::Key_Home } else { keys::Key_End };
                mods = sh;
            } else if rest == keys::ControlModifier && (key == keys::Key_Up || key == keys::Key_Down) {
                key = if key == keys::Key_Up { keys::Key_Home } else { keys::Key_End };
                mods = sh | keys::ControlModifier;
            } else if rest == keys::AltModifier && (key == keys::Key_Right || key == keys::Key_Delete) {
                // forward by words is to the end of this word on a Mac
                let mut to = self.buf.word_end(cur);
                if key == keys::Key_Right {
                    if sh == 0 && self.buf.has_selection() {
                        to = to.max(self.buf.sel_end());
                    }
                    if to == cur && !self.buf.has_selection() {
                        return false;
                    }
                    self.buf.move_to(to, sh != 0);
                    self.moved();
                    return true;
                }
                if self.read_only {
                    return false;
                }
                if self.buf.has_selection() {
                    self.delete_selection();
                } else if to > cur {
                    self.delete(cur, to);
                }
                return true;
            } else if rest == keys::AltModifier && (key == keys::Key_Left || key == keys::Key_Backspace) {
                mods = sh | keys::ControlModifier;
            } else if rest == keys::MetaModifier && (key == i32::from(b'A') || key == i32::from(b'E')) {
                key = if key == i32::from(b'A') { keys::Key_Home } else { keys::Key_End };
                mods = sh;
            } else if rest == keys::ControlModifier && key == keys::Key_Backspace && !self.read_only {
                if self.buf.has_selection() {
                    self.delete_selection();
                } else {
                    let from = if self.multi_line {
                        let v = self.view();
                        self.text_pos(v.lines()[v.cursor_line()].from)
                    } else {
                        0
                    };
                    if from < cur {
                        self.delete(from, cur);
                    }
                }
                return true;
            } else if mods == keys::NoModifier && (key == keys::Key_Home || key == keys::Key_End) && ev.key == key {
                return false;
            }
        }

        let shift = mods & keys::ShiftModifier != 0;
        let ctrl = mods & keys::ControlModifier != 0;
        let alt = mods & keys::AltModifier != 0;
        let meta = mods & keys::MetaModifier != 0;

        if key == keys::Key_Left || key == keys::Key_Right {
            if alt || meta {
                return false;
            }
            // in a right-to-left line the left key goes on through the text
            let rtl = {
                let v = self.view();
                v.line_rtl(v.cursor_line())
            };
            let left = (key == keys::Key_Left) != rtl;
            if !shift && !ctrl && self.buf.has_selection() {
                self.buf.move_to(if left { self.buf.sel_start() } else { self.buf.sel_end() }, false);
                self.moved();
                return true;
            }
            let to = match (ctrl, left) {
                (true, true) => self.buf.word_before(cur),
                (true, false) => self.buf.word_after(cur),
                (false, true) => self.buf.grapheme_before(cur),
                (false, false) => self.buf.grapheme_after(cur),
            }
            .max(0)
            .min(n);
            // At the end already: the key goes on, so KeyNavigation around the field
            // still works.
            if to == cur && !(self.buf.has_selection() && !shift) {
                return false;
            }
            self.buf.move_to(to, shift);
            self.moved();
            return true;
        }
        if key == keys::Key_Up || key == keys::Key_Down {
            if !self.multi_line || alt || meta || ctrl {
                return false;
            }
            let (li, count, caret_x) = {
                let v = self.view();
                (v.cursor_line() as i32, v.lines().len() as i32, v.cursor_caret().x)
            };
            let next = li + if key == keys::Key_Up { -1 } else { 1 };
            if next < 0 || next >= count {
                // Shift+Down on the last line selects to the end of the text
                if shift && next > 0 && cur < n {
                    self.buf.move_to(n, true);
                    self.moved();
                    return true;
                }
                return false;
            }
            // moving on from one line to the next keeps to the x it started from
            let lh = self.line_px();
            let gx = if was_vertical { self.goal_x } else { caret_x };
            let (end, to) = {
                let v = self.view();
                let (x, y) = (gx - self.frame.x, (next as f32 + 0.5) * lh);
                let end = v.line_end_at(x, y);
                (end, end.unwrap_or_else(|| v.position_at(x, y)))
            };
            self.buf.move_to(to, shift);
            self.moved();
            self.eol = end.is_some();
            self.goal_x = gx;
            self.vertical = true;
            return true;
        }
        if key == keys::Key_Home || key == keys::Key_End {
            if alt || meta {
                return false;
            }
            let home = key == keys::Key_Home;
            if self.multi_line && !ctrl {
                let (to, at_break) = {
                    let v = self.view();
                    let ls = v.lines();
                    let li = v.cursor_line();
                    let l = ls[li];
                    let wraps = li + 1 < ls.len() && ls[li + 1].from == l.to;
                    let mut to = l.to;
                    // a line that wraps at a space ends before it, as EndOfLine
                    if !home && wraps && to > l.from && v.shown()[to as usize - 1] == SPACE {
                        to -= 1;
                    }
                    // broken inside a word, the caret stays on this line
                    (self.text_pos(if home { l.from } else { to }), !home && to == l.to && wraps)
                };
                self.buf.move_to(to, shift);
                self.moved();
                self.eol = at_break;
                if at_break {
                    self.fx.repaint = true; // (the same position, drawn on the other line)
                }
                return true;
            }
            self.buf.move_to(if home { 0 } else { n }, shift);
            self.moved();
            return true;
        }
        if key == keys::Key_Backspace {
            if self.read_only {
                return false;
            }
            if self.buf.has_selection() {
                self.delete_selection();
            } else if cur > 0 {
                // A code point,  -- so an accent comes off its letter -- but an
                // emoji goes whole.
                let mut from = if ctrl { self.buf.word_before(cur) } else { cur - 1 };
                if !ctrl {
                    let g = self.buf.grapheme_before(cur);
                    if g < cur - 1 && self.buf.text()[g as usize..cur as usize].iter().any(|&c| (0x1F000..=0x1FAFF).contains(&c) || c == 0x20E3 || c == 0xFE0F) {
                        from = g;
                    }
                }
                self.delete(from, cur);
            }
            return true;
        }
        if key == keys::Key_Delete {
            if shift && !ctrl {
                self.cut(clip);
                return true;
            }
            if self.read_only {
                return false;
            }
            if self.buf.has_selection() {
                self.delete_selection();
            } else if cur < n {
                let to = if ctrl { self.buf.word_after(cur) } else { self.buf.grapheme_after(cur) };
                self.delete(cur, to);
            }
            return true;
        }
        if key == keys::Key_Insert {
            if ctrl && !shift {
                self.copy(clip);
                return true;
            }
            if shift && !ctrl {
                self.paste(clip);
                return true;
            }
            return false;
        }
        if key == keys::Key_Return || key == keys::Key_Enter {
            // A TextEdit types a line break. A TextInput emits, and lets the key go on, so
            // a dialog around the field still hears Return.
            if self.multi_line {
                if self.read_only {
                    return false;
                }
                self.edit(self.buf.sel_start(), self.buf.sel_end(), vec![NL], true, true, false);
                return true;
            }
            self.accept();
            return false;
        }
        // NOT as is usual for a TextEdit, whose Tab types a tab: here Tab goes on to the tab
        // chain (the user's decision, review 2026-11-02g).
        if key == keys::Key_Tab || key == keys::Key_Backtab || key == keys::Key_Escape {
            return false;
        }

        if ctrl && !alt && !meta {
            return match u8::try_from(key).unwrap_or(0) {
                b'A' => {
                    self.select_all();
                    true
                }
                b'C' => {
                    self.copy(clip);
                    true
                }
                b'X' => {
                    self.cut(clip);
                    !self.read_only
                }
                b'V' => {
                    self.paste(clip);
                    !self.read_only
                }
                k @ (b'Z' | b'Y') => {
                    if self.read_only {
                        return false;
                    }
                    if if k == b'Y' || shift { self.buf.redo() } else { self.buf.undo() } {
                        self.changed(true);
                    }
                    true
                }
                _ => false,
            };
        }

        // typing; Ctrl+Alt is AltGr on Windows, which types
        if !ev.text.is_empty() && !meta && (!ctrl || alt) {
            let typed: Vec<u32> = ev.text.chars().map(u32::from).filter(|&c| printable(c)).collect();
            if typed.is_empty() || self.read_only {
                return false;
            }
            self.edit(self.buf.sel_start(), self.buf.sel_end(), typed, true, true, false);
            return true;
        }
        false
    }

    fn overrides_shortcut(&self, key: i32, modifiers: i32, mac: bool) -> bool {
        let mods = modifiers & !keys::KeypadModifier;
        if mac {
            let rest = mods & !keys::ShiftModifier;
            if rest == keys::AltModifier && [keys::Key_Left, keys::Key_Right, keys::Key_Backspace, keys::Key_Delete].contains(&key) {
                return true;
            }
            if rest == keys::ControlModifier && (key == keys::Key_Up || key == keys::Key_Down) {
                return true;
            }
            if rest == keys::MetaModifier && (key == i32::from(b'A') || key == i32::from(b'E')) {
                return true;
            }
        }
        if mods == keys::ControlModifier || mods == keys::ControlModifier | keys::ShiftModifier {
            return b"ACXVZY".iter().any(|&c| key == i32::from(c)) || [keys::Key_Left, keys::Key_Right, keys::Key_Home, keys::Key_End, keys::Key_Backspace, keys::Key_Delete, keys::Key_Insert].contains(&key);
        }
        if mods == keys::NoModifier || mods == keys::ShiftModifier {
            if key < keys::Key_Escape {
                return true; // a character: typing
            }
            if [keys::Key_Delete, keys::Key_Home, keys::Key_End, keys::Key_Backspace, keys::Key_Left, keys::Key_Right].contains(&key) {
                return true;
            }
            return self.multi_line && [keys::Key_Up, keys::Key_Down, keys::Key_Return, keys::Key_Enter].contains(&key);
        }
        false
    }
}

// ---- the pointer -------------------------------------------------------------------------

impl TextInput {
    /// A tap, or a mouse press: the cursor where it landed -- the word, when it follows
    /// the last one quickly and close by. `at` is in the item's coordinates.
    fn place(&mut self, time: f64, near: f32, modifiers: i32, at: Vec2) {
        let (x, y) = (at.x - self.frame.x, at.y - self.frame.y);
        let pos = self.view().position_at(x, y);
        let (dx, dy) = (at.x - self.last_tap_at.x, at.y - self.last_tap_at.y);
        let again = time - self.last_tap < DOUBLE_TAP && dx * dx + dy * dy < near * near;
        self.word = None;
        if again && self.mouse && self.taps == 2 {
            // a mouse's third click: the line, or the paragraph without its newline
            let (mut from, mut to) = (0, self.buf.size());
            if self.multi_line {
                let t = self.buf.text();
                let mut a = pos.min(to) as usize;
                let mut b = a;
                while a > 0 && t[a - 1] != NL {
                    a -= 1;
                }
                while b < t.len() && t[b] != NL {
                    b += 1;
                }
                (from, to) = (a as i32, b as i32);
            }
            self.select(from, to);
            self.taps = 0;
            self.last_tap = -1.0e9;
        } else if again {
            self.select_word(pos);
            // a mouse may click once more, or drag on from the word by words
            self.taps = if self.mouse { 2 } else { 0 };
            self.last_tap = if self.mouse { time } else { -1.0e9 };
            if self.mouse {
                self.word = Some((self.buf.sel_start(), self.buf.sel_end()));
            }
            if !self.mouse && self.buf.has_selection() {
                self.show_grips(Grips::Selection, true);
            }
        } else {
            // Shift held with a mouse: the selection reaches to the click
            let extend = self.mouse && self.select_by_mouse && modifiers & keys::ShiftModifier != 0;
            let end = self.view().line_end_at(x, y);
            self.buf.move_to(end.unwrap_or(pos), extend);
            self.moved();
            self.eol = end.is_some();
            self.taps = 1;
            self.last_tap = time;
            self.last_tap_at = at;
            if !self.mouse && self.buf.size() > 0 {
                self.show_grips(Grips::Cursor, false);
            } else {
                self.hide_grips();
            }
        }
    }

    /// A mouse dragged to `at`: selects, by words after a double click.
    fn drag_to(&mut self, at: Vec2) {
        let pos = self.view().position_at(at.x - self.frame.x, at.y - self.frame.y);
        if self.word.is_some_and(|w| w.1 > self.buf.size()) {
            self.word = None; // the text changed under the press
        }
        if let Some((word_from, word_to)) = self.word {
            let (from, to) = if pos < word_from || pos > word_to { self.buf.word_at(pos) } else { (pos, pos) };
            if pos < word_from {
                self.buf.select(word_to, from.min(word_from));
            } else if pos > word_to {
                self.buf.select(word_from, to.max(word_to));
            } else {
                self.buf.select(word_from, word_to);
            }
            self.moved();
        } else if pos != self.buf.cursor() {
            self.buf.move_to(pos, true);
            self.moved();
        }
    }
}

// ---- the item protocol -------------------------------------------------------------------

impl TextInput {
    fn measure_content(&mut self, c: &Ctx, con: Constraints) -> Size {
        self.px = font::text_px(self.pixel_size, self.app_font);
        self.pick_face();
        self.scale = c.scale;
        if self.multi_line && self.wrap_mode != WrapMode::NoWrap {
            if bounded(con.max_w) {
                self.wrap_w = con.max_w - self.cursor_px();
            } else {
                // what it would be with all the room there is, read off the lines it has
                // at the width it has
                if self.wrap_w > 0.0 {
                    let natural = self.view().natural_size();
                    if let Some((w, paragraphs)) = natural {
                        return Size { w: w + self.cursor_px(), h: paragraphs as f32 * self.line_px() };
                    }
                }
                self.wrap_w = -1.0;
            }
        }
        let v = self.view();
        Size { w: v.content_width() + self.cursor_px(), h: v.content_height() }
    }

    fn arranged(&mut self) {
        if self.multi_line && self.wrap_mode != WrapMode::NoWrap {
            self.wrap_w = self.frame.w - self.cursor_px();
        }
    }

    fn baseline(&self) -> f32 {
        let px = font::text_px(self.pixel_size, self.app_font);
        (self.line_px_at(px) - font::line_height(self.face(), px)) * 0.5 + font::ascent(self.face(), px)
    }

    fn keep_cursor_in_view(&mut self) {
        // a TextEdit does not scroll itself: a Flickable around it does
        if self.multi_line {
            self.scroll = 0.0;
            return;
        }
        let room = self.frame.w - self.cursor_px();
        let (cw, cx) = {
            let v = self.view();
            (v.content_width(), v.lx(0, self.display_pos(self.buf.cursor())))
        };
        if cw <= room {
            self.scroll = 0.0;
            return;
        }
        // without the keyboard there is no caret to keep in view, and the line is shown
        // from where it starts (its right-hand end, a line that runs right to left): a
        // field set to a text longer than itself showed the text's end, the caret being
        // there (controls audit 2027-01-01). Not while a selection that persists is shown.
        if self.auto_scroll && !self.focused && !(self.persistent_selection && self.buf.has_selection()) {
            self.scroll = if self.view().line_rtl(0) { cw - room } else { 0.0 };
            return;
        }
        if self.auto_scroll {
            if cx - self.scroll > room {
                self.scroll = cx - room;
            }
            // the line is drawn from a whole pixel: the scroll that puts the snapped
            // line's caret on or after the edge
            if font::snap_down(self.frame.x - self.scroll) + cx < self.frame.x {
                self.scroll = self.frame.x - (self.frame.x - cx).ceil();
            }
        }
        self.scroll = self.scroll.min(cw - room).max(0.0);
    }

    fn blink_on(&self) -> bool {
        self.focused && !self.read_only && (self.now - self.blink_from) % (BLINK_HALF * 2.0) < BLINK_HALF
    }

    /// The caret, the selection, the scroll, the blink, the handles: drawn state no
    /// property write says has moved.
    fn paint_sig(&self) -> u64 {
        let mut h = paint_mix(0, self.buf.cursor() as u64);
        h = paint_mix(h, self.buf.anchor() as u64);
        h = paint_mix(h, self.buf.size() as u64);
        h = paint_mix(h, u64::from(self.scroll.to_bits()));
        h = paint_mix(h, u64::from(self.wrap_w.to_bits()));
        h = paint_mix(h, self.preedit.len() as u64);
        let flags = u32::from(self.focused) | u32::from(self.menu_open) << 1 | u32::from(self.echo_editing) << 2 | u32::from(self.held) << 3 | (self.grips as u32) << 4;
        h = paint_mix(h, u64::from(flags));
        h = paint_mix(h, u64::from(self.blink_on()));
        // The lines paint() leaves out as off the screen: a recording made while the
        // field sat below the fold held none of its text.
        if self.bounds.w > 0.0 && self.bounds.h > 0.0 {
            let lh = self.line_px();
            let n = self.line_count();
            let (mut first, mut last) = (0, n - 1);
            if lh > 0.0 {
                let lo = (f64::from(self.bounds.y - self.frame.y - lh) / f64::from(lh)).ceil();
                let hi = (f64::from(self.bounds.y + self.bounds.h - self.frame.y) / f64::from(lh)).floor();
                if lo > f64::from(first) {
                    first = if lo < f64::from(n) { lo as i32 } else { n };
                }
                if hi < f64::from(last) {
                    last = if hi > -1.0 { hi as i32 } else { -1 };
                }
            }
            h = paint_mix(h, first as u32 as u64);
            h = paint_mix(h, last as u32 as u64);
        }
        h
    }

    /// `[a, b)` of a rich line, run by run, on the editor's own baseline. Every run carries
    /// on from the whole pixel the line's first, at `from`, starts on.
    #[allow(clippy::too_many_arguments)]
    fn draw_rich(&self, v: &View<'_>, dl: &mut DrawList, from: i32, a: i32, b: i32, left: f32, top: f32, selected: bool) {
        let s = v.shown();
        let base = font::ascent(self.face(), self.px);
        let x0 = font::snap_down(left + v.x_of(from)) - v.x_of(from);
        let mut i = a;
        while i < b {
            let run = self.rich.iter().position(|r| i >= r.from && i < r.to);
            let end = match run {
                Some(k) => self.rich[k].to.min(b),
                None => self.rich.iter().filter(|n| n.from > i).map(|n| n.from).fold(b, i32::min),
            };
            let r = run.map(|k| (self.rich[k], v.c.xs.rich[k]));
            let (f, px) = r.map_or((self.face(), self.px), |r| (r.1.face, r.1.px));
            let mut st = match &r {
                Some(r) => self.rich_style(&r.1),
                None => Style { face: f, px, ..Style::default() },
            };
            st = self.spaced(st);
            st.exact_x = true;
            st.tab_stops = false;
            st.space_extra = v.space_extra(v.line_of(from));
            let col = match &r {
                _ if selected => self.selected_text_color.u32(),
                Some((run, _)) if run.run.has_color => run.run.color,
                Some((run, _)) if run.run.link >= 0 => self.link_color.u32(),
                _ => self.color.u32(),
            };
            let y = top + base - font::ascent(f, px);
            font::draw_styled_cps(dl, &st, Vec2::new(x0 + v.x_of(i), y), col, s, i as usize, end as usize);
            // <u>, <s>, a link: along the run, on the editor's baseline
            if let Some((run, _)) = &r
                && run.deco != 0
            {
                font::draw_decoration(dl, f, px, st.fake_bold, run.deco, x0 + v.x_of(i), x0 + v.x_of(end), top + base, col);
            }
            i = end;
        }
    }

    fn paint(&mut self, c: &Ctx, dl: &mut DrawList) {
        self.px = font::text_px(self.pixel_size, self.app_font);
        self.pick_face();
        self.scale = c.scale;
        self.bounds = c.bounds;
        if self.multi_line && self.wrap_mode != WrapMode::NoWrap {
            self.wrap_w = self.frame.w - self.cursor_px();
        }
        self.keep_cursor_in_view();

        let frame = self.frame;
        // One line scrolled sideways is cut at the field's sides; above and below are left
        // alone, for tall glyphs and the caret's own height.
        let side_clip = !self.clip && !self.multi_line;
        if self.clip {
            dl.push_clip(ClipRect { x0: frame.x, y0: frame.y, x1: frame.x + frame.w, y1: frame.y + frame.h }, true);
        } else if side_clip {
            dl.push_clip(ClipRect { x0: frame.x, y0: frame.y - frame.h, x1: frame.x + frame.w + self.cursor_px(), y1: frame.y + 2.0 * frame.h }, true);
        }
        self.paint_inside(c, dl);
        if self.clip || side_clip {
            dl.pop_clip();
        }
    }

    fn fill(dl: &mut DrawList, a: Vec2, b: Vec2, col: u32) {
        dl.add_rect_filled(a, b, col, Corners::default(), Flush::default());
    }

    fn paint_inside(&self, c: &Ctx, dl: &mut DrawList) {
        let frame = self.frame;
        let lh = self.line_px();
        let gh = font::line_height(self.face(), self.px); // how tall the glyphs are
        let gy = (lh - gh) * 0.5; // ...and how far down their line
        let v = self.view();
        let s = v.shown();

        if self.buf.size() == 0 && self.preedit.is_empty() && !self.placeholder_text.is_empty() {
            let ph = self.clean(&utf32_of(&self.placeholder_text));
            let pst = self.edit_style();
            let (mut pw, mut prev) = (0.0, 0);
            for &ch in &ph {
                pw += if ch == NL { 0.0 } else { font::advance_styled(&pst, ch) + font::kern_styled(&pst, prev, ch) };
                prev = ch;
            }
            let room = frame.w - self.cursor_px();
            let align = mirror_align(self.mirrored, self.h_align);
            let off = if pw < room && align == Align::Center {
                (room - pw) * 0.5
            } else if pw < room && align == Align::End {
                room - pw
            } else {
                0.0
            };
            font::draw_styled_cps(dl, &pst, Vec2::new(frame.x + off, frame.y + gy), self.placeholder_color.u32(), &ph, 0, ph.len());
        }

        let selecting = self.buf.has_selection() && (self.focused || self.persistent_selection) && self.echo_mode != EchoMode::NoEcho;
        let ss = self.display_pos(self.buf.sel_start());
        let se = self.display_pos(self.buf.sel_end());
        let dots = self.masked() && self.password_character.is_empty();
        let culled = self.bounds.w > 0.0 && self.bounds.h > 0.0;
        let pa = self.buf.cursor();
        let pb = pa + self.preedit.len() as i32;
        let composing = !self.preedit.is_empty() && self.echo_mode != EchoMode::NoEcho;
        let col = self.color.u32();

        for (li, l) in v.lines().iter().copied().enumerate() {
            let top = frame.y + li as f32 * lh;
            if culled && (top > self.bounds.y + self.bounds.h || top + lh < self.bounds.y) {
                continue;
            }
            let left = v.line_left(li) - v.x_of(l.from); // plus x_of(p) is p's x
            let under = top + gy + gh - self.cursor_px();

            if let Some(e) = v.edit_line(li) {
                // right to left, shaped or emoji: where each position is is the layout's
                let x0 = v.line_left(li);
                if selecting && ss <= l.to && se >= l.from {
                    for r in font::edit_selection(e, ss.max(l.from) as usize, se.min(l.to) as usize) {
                        Self::fill(dl, Vec2::new(x0 + r.0, top), Vec2::new(x0 + r.1, top + lh), self.selection_color.u32());
                    }
                }
                let (a, b) = if selecting { (ss as usize, se as usize) } else { (0, 0) };
                font::edit_draw(dl, &self.edit_style(), e, Vec2::new(x0, top + gy), col, a, b, self.selected_text_color.u32());
                if composing {
                    for r in font::edit_selection(e, pa.max(l.from) as usize, pb.min(l.to).max(0) as usize) {
                        dl.add_line(Vec2::new(x0 + r.0, under), Vec2::new(x0 + r.1, under), col, self.cursor_px());
                    }
                }
                continue;
            }

            if selecting && ss <= l.to && se >= l.from {
                let x0 = left + v.x_of(ss.max(l.from));
                let mut x1 = left + v.x_of(se.min(l.to));
                if se > l.to && self.multi_line {
                    x1 += self.px * 0.3; // a selected line break shows as a sliver
                }
                if x1 > x0 {
                    Self::fill(dl, Vec2::new(x0, top), Vec2::new(x1, top + lh), self.selection_color.u32());
                }
            }

            if dots {
                // a password's dots are drawn, not typed: the font has no bullet
                let r = self.px * 0.18;
                for i in l.from..l.to {
                    let c = if selecting && i >= ss && i < se { self.selected_text_color } else { self.color };
                    dl.add_circle_filled(Vec2::new(left + (v.x_of(i) + v.x_of(i + 1)) * 0.5, top + gy + gh * 0.55), r, c.u32(), 12);
                }
            } else if !self.rich.is_empty() {
                let a = if selecting { ss.max(l.from).min(l.to) } else { l.to };
                let b = if selecting { se.max(l.from).min(l.to) } else { l.to };
                self.draw_rich(&v, dl, l.from, l.from, a, left, top + gy, false);
                self.draw_rich(&v, dl, l.from, a, b, left, top + gy, true);
                self.draw_rich(&v, dl, l.from, b, l.to, left, top + gy, false);
            } else if selecting && ss < l.to && se > l.from {
                let a = ss.max(l.from).min(l.to);
                let b = se.max(l.from).min(l.to);
                // three runs, the second and third carrying on from the whole pixel the
                // first starts on: selecting moves no glyph
                let mut st = self.edit_style();
                st.space_extra = v.space_extra(li);
                let x0 = font::snap_down(left + v.x_of(l.from));
                font::draw_styled_cps(dl, &st, Vec2::new(x0, top + gy), col, s, l.from as usize, a as usize);
                st.exact_x = true;
                font::draw_styled_cps(dl, &st, Vec2::new(x0 + v.x_of(a) - v.x_of(l.from), top + gy), self.selected_text_color.u32(), s, a as usize, b as usize);
                font::draw_styled_cps(dl, &st, Vec2::new(x0 + v.x_of(b) - v.x_of(l.from), top + gy), col, s, b as usize, l.to as usize);
            } else {
                let mut st = self.edit_style();
                st.space_extra = v.space_extra(li);
                font::draw_styled_cps(dl, &st, Vec2::new(left + v.x_of(l.from), top + gy), col, s, l.from as usize, l.to as usize);
            }

            // what is being composed is underlined
            if composing {
                let (a, b) = (pa.max(l.from), pb.min(l.to));
                if b > a {
                    dl.add_line(Vec2::new(left + v.x_of(a), under), Vec2::new(left + v.x_of(b), under), col, self.cursor_px());
                }
            }
        }

        // font.strikeout / font.underline, over each line's extent; not over dots
        if (self.font_strikeout || self.font_underline) && !self.masked() {
            let weight = if self.font_weight > 0 { self.font_weight } else { 400 };
            let (under, thick) = font::decoration_metrics(self.face(), self.px, weight);
            let thick = c.px.max(thick);
            let asc = font::ascent(self.face(), self.px);
            for (li, l) in v.lines().iter().enumerate() {
                if l.width <= 0.0 {
                    continue;
                }
                let base = frame.y + li as f32 * lh + gy + asc;
                let x0 = v.line_left(li);
                if self.font_strikeout {
                    let y = (base - asc / 3.0).round();
                    Self::fill(dl, Vec2::new(x0, y), Vec2::new(x0 + l.width, y + thick), col);
                }
                if self.font_underline {
                    let y = (base + under).round();
                    Self::fill(dl, Vec2::new(x0, y), Vec2::new(x0 + l.width, y + thick), col);
                }
            }
        }

        if self.blink_on() {
            let at = v.cursor_caret();
            Self::fill(dl, at, Vec2::new(at.x + self.cursor_px(), at.y + lh), col);
        }
    }

    /// Focus has left: what is being composed is committed, the selection goes unless it
    /// persists, a PasswordEchoOnEdit field is masked again, and the edit is finished if
    /// what is there is acceptable.
    fn blur_done(&mut self) {
        self.commit_preedit();
        self.fx.ime.push(ImeNotice::Hide);
        self.hide_grips();
        if !self.persistent_selection && self.buf.has_selection() {
            self.deselect();
        }
        if self.echo_editing {
            self.echo_editing = false;
            self.reshow();
        }
        if self.acceptable_input() {
            self.fx.fires.push((self.on_editing_finished, Args::None));
        }
    }
}

// ---- touch selection: the handles and the bar --------------------------------------------

impl TextInput {
    fn handle_r(&self) -> f32 {
        if self.handle_size > 0.0 { self.handle_size } else { 11.0 * self.scale }
    }

    fn menu_px(&self) -> f32 {
        if self.menu_pixel_size > 0.0 { self.menu_pixel_size } else { 14.0 * self.scale }
    }

    fn show_grips(&mut self, g: Grips, menu: bool) {
        self.grips = g;
        self.menu_open = menu;
        if menu {
            self.fx.look_paste = true;
        }
        self.fx.next_frame = true;
    }

    fn hide_grips(&mut self) {
        if self.grips == Grips::None && !self.menu_open {
            return;
        }
        self.grips = Grips::None;
        self.menu_open = false;
        self.grip_point = -1;
        self.fx.next_frame = true;
    }

    fn menu_do(&mut self, action: MenuAction, clip: &mut dyn Clipboard) {
        match action {
            MenuAction::Cut => {
                if self.echo_mode == EchoMode::Normal && self.buf.has_selection() && !self.read_only {
                    clip.set_text(&replaced_for_clipboard(self.selected_text(), &self.copy_replace));
                    self.delete_selection();
                }
                self.hide_grips();
            }
            MenuAction::Copy => {
                self.copy(clip);
                self.buf.move_to(self.buf.sel_end(), false);
                self.moved();
                self.hide_grips();
            }
            MenuAction::Paste => {
                self.paste_as(clip, true);
                self.hide_grips();
            }
            MenuAction::SelectAll => {
                self.select_all();
                self.show_grips(Grips::Selection, true);
            }
        }
    }
}

fn menu_label(action: MenuAction) -> Vec<u32> {
    let which = match action {
        MenuAction::Cut => FrameworkString::Cut,
        MenuAction::Copy => FrameworkString::Copy,
        MenuAction::Paste => FrameworkString::Paste,
        MenuAction::SelectAll => FrameworkString::SelectAll,
    };
    utf32_of(&i18n::framework_string(which))
}

// ---- the tree's side ---------------------------------------------------------------------

/// The tree's editors, and what they share (DIL's globals of dil_textinput.cpp).
#[derive(Debug)]
#[derive(Default)]
pub(crate) struct EditState {
    all: Vec<ItemId>,
    notices: Vec<(ItemId, ImeNotice)>,
    /// `validator: IntValidator { }` written on a control built round an editor (a
    /// TextField) is its editor's: the control's root, what the screen gave, and the
    /// editor once the control said which it is (DIL's ValidatorHandOver).
    handovers: Vec<(ItemId, Option<Validator>, Option<ItemId>)>,
}


impl Tree {
    /// Makes a TextInput or a TextEdit, in no container yet.
    pub fn create_text_input(&mut self, input: TextInput) -> ItemId {
        let e = EditId(self.edits.insert(input));
        let it = self.create(Kind::TextInput(e));
        // (a TextInput is as big as its text both ways)
        if let Some(n) = self.get_mut(it) {
            n.w_mode = SizeMode::Content;
            n.h_mode = SizeMode::Content;
        }
        let press = Handler { item_like: true, ..Handler::editor(HandlerKind::MouseArea, EditPart::Press) };
        self.attach_handler(it, press);
        let loose = [(HandlerKind::Drag, EditPart::Grip(0)), (HandlerKind::Drag, EditPart::Grip(1)), (HandlerKind::Tap, EditPart::Menu)]
            .map(|(kind, part)| Some(self.insert_loose_handler(it, Handler { item_like: true, ..Handler::editor(kind, part) })));
        if let Some(t) = self.text_input_mut(it) {
            t.loose = loose;
        }
        self.watch_paint(it);
        self.edit_state.all.push(it);
        it
    }

    pub(crate) fn edit_id(&self, id: ItemId) -> Option<EditId> {
        match self.get(id)?.kind {
            Kind::TextInput(e) => Some(e),
            _ => None,
        }
    }

    /// The item's editor, when it is one.
    #[inline(always)]
    pub fn text_input(&self, id: ItemId) -> Option<&TextInput> {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.text_input_made(id) } else { None }
    }

    fn text_input_made(&self, id: ItemId) -> Option<&TextInput> {
        self.edits.get(self.edit_id(id)?.0)
    }

    /// ...to write its fields. A write that changes what it measures to is followed by
    /// [`Tree::relayout`], one that changes only how it draws by [`Tree::repaint`].
    #[inline(always)]
    pub fn text_input_mut(&mut self, id: ItemId) -> Option<&mut TextInput> {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.text_input_mut_made(id) } else { None }
    }

    fn text_input_mut_made(&mut self, id: ItemId) -> Option<&mut TextInput> {
        let e = self.edit_id(id)?;
        self.edits.get_mut(e.0)
    }

    /// What the node says of where the editor is.
    fn edit_sync(&mut self, id: ItemId) {
        let Some((frame, mirrored)) = self.get(id).map(|n| (n.frame, n.mirrored())) else { return };
        if let Some(t) = self.text_input_mut(id) {
            (t.frame, t.mirrored) = (frame, mirrored);
        }
    }

    /// What the editor asked for, done; its signals stay with it until
    /// [`flush_fires`] hands them over.
    fn edit_settle(&mut self, id: ItemId) {
        let Some(t) = self.text_input_mut(id) else { return };
        let relayout = std::mem::take(&mut t.fx.relayout);
        let request = std::mem::take(&mut t.fx.request_layout);
        let repaint = std::mem::take(&mut t.fx.repaint);
        let next = std::mem::take(&mut t.fx.next_frame);
        let ime = std::mem::take(&mut t.fx.ime);
        self.edit_state.notices.extend(ime.into_iter().map(|n| (id, n)));
        if relayout {
            self.relayout(id);
        }
        if request {
            self.request_layout();
        }
        if repaint {
            self.repaint(id);
        }
        if next {
            self.want_next_frame();
        }
    }

    /// The editor `id` is, for generated code.
    pub fn edit(&mut self, id: ItemId) -> &mut TextInput {
        self.text_input_mut(id).expect("a TextInput")
    }

    fn handover(&mut self, control_root: ItemId) -> usize {
        match self.edit_state.handovers.iter().position(|h| h.0 == control_root) {
            Some(at) => at,
            None => {
                self.edit_state.handovers.push((control_root, None, None));
                self.edit_state.handovers.len() - 1
            }
        }
    }

    /// The screen's: a validator written on a control built round an editor (DIL's
    /// validator_to). The editor takes it now, or when the control names it.
    pub fn validator_to(&mut self, control_root: ItemId, v: Option<Validator>) {
        let at = self.handover(control_root);
        self.edit_state.handovers[at].1 = v;
        if let Some(editor) = self.edit_state.handovers[at].2
            && let Some(t) = self.text_input_mut(editor)
        {
            t.validator = v;
        }
    }

    /// The control's, once it is built: which editor is its own (DIL's validator_take).
    pub fn validator_take(&mut self, control_root: ItemId, editor: ItemId) {
        let at = self.handover(control_root);
        self.edit_state.handovers[at].2 = Some(editor);
        if let Some(v) = self.edit_state.handovers[at].1
            && let Some(t) = self.text_input_mut(editor)
        {
            t.validator = Some(v);
        }
    }

    /// The control is going (DIL's validator_forget).
    pub fn validator_forget(&mut self, control_root: ItemId) {
        self.edit_state.handovers.retain(|h| h.0 != control_root);
    }

    /// The editor a control handed its validator to, for what the screen writes into the
    /// validator afterwards (`bottom`, `top`): the editor holds the validator itself here,
    /// where DIL's editor points at the screen's.
    pub fn validator_editor(&self, control_root: ItemId) -> Option<ItemId> {
        self.edit_state.handovers.iter().find(|h| h.0 == control_root).and_then(|h| h.2)
    }

    /// A validator written on a control round an editor (`validator:` on a TextField): the
    /// editor's once the control took it, else the one waiting for it -- what the screen's
    /// `bottom:`, `top:` write into, before the take or after.
    pub fn handed_validator(&mut self, control_root: ItemId) -> Option<&mut Validator> {
        let at = self.handover(control_root);
        match self.edit_state.handovers[at].2 {
            Some(editor) => self.text_input_mut(editor).and_then(|t| t.validator.as_mut()),
            None => self.edit_state.handovers[at].1.as_mut(),
        }
    }

    pub fn handed_int_validator(&mut self, control_root: ItemId) -> &mut crate::validator::IntValidator {
        match self.handed_validator(control_root) {
            Some(Validator::Int(v)) => v,
            _ => panic!("an IntValidator handed over"),
        }
    }

    pub fn handed_double_validator(&mut self, control_root: ItemId) -> &mut crate::validator::DoubleValidator {
        match self.handed_validator(control_root) {
            Some(Validator::Double(v)) => v,
            _ => panic!("a DoubleValidator handed over"),
        }
    }

    /// ...and its validator, as the kind the .dil wrote.
    pub fn int_validator(&mut self, id: ItemId) -> &mut crate::validator::IntValidator {
        match &mut self.edit(id).validator {
            Some(Validator::Int(v)) => v,
            _ => panic!("an IntValidator"),
        }
    }

    pub fn double_validator(&mut self, id: ItemId) -> &mut crate::validator::DoubleValidator {
        match &mut self.edit(id).validator {
            Some(Validator::Double(v)) => v,
            _ => panic!("a DoubleValidator"),
        }
    }

    /// Calls a method on the editor and carries out what it asked for. What generated code
    /// uses for `edit.clear()`, `text: ...` and the rest. A signal it raised waits for the
    /// next frame's routing.
    pub fn text_input_do<R>(&mut self, id: ItemId, f: impl FnOnce(&mut TextInput) -> R) -> Option<R> {
        self.edit_sync(id);
        let t = self.text_input_mut(id)?;
        let r = f(t);
        let fires = std::mem::take(&mut t.fx.fires);
        self.edit_settle(id);
        for (f, args) in fires {
            self.fire_later(f, args);
        }
        Some(r)
    }

    /// What the input method is to be told since the last call, oldest first.
    #[inline(always)]
    pub fn take_ime_notices(&mut self) -> Vec<(ItemId, ImeNotice)> {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.take_ime_notices_made() } else { Default::default() }
    }

    fn take_ime_notices_made(&mut self) -> Vec<(ItemId, ImeNotice)> {
        std::mem::take(&mut self.edit_state.notices)
    }

    #[inline(always)]
    pub fn ime_state(&self, id: ItemId) -> Option<ImeState> {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.ime_state_made(id) } else { None }
    }

    fn ime_state_made(&self, id: ItemId) -> Option<ImeState> {
        let t = self.text_input(id)?;
        Some(ImeState { text: utf8_of(t.buf.text()), sel_start: t.buf.sel_start(), sel_end: t.buf.sel_end(), input_method_hints: t.input_method_hints, multi_line: t.multi_line, echo_mode: t.echo_mode })
    }

    pub fn ime_preedit(&mut self, id: ItemId, preedit: &str) {
        self.text_input_do(id, |t| t.set_preedit(preedit));
    }

    /// Where the caret is, in window px, as it is drawn: what a desktop input method places
    /// its candidate list beside.
    pub fn ime_caret_rect(&mut self, id: ItemId) -> Rect {
        self.edit_sync(id);
        let Some(t) = self.text_input(id) else { return Rect::default() };
        let v = t.view();
        let r = if v.lines().is_empty() {
            Rect { x: t.frame.x, y: t.frame.y, w: 1.0, h: t.frame.h }
        } else {
            let at = v.cursor_caret();
            Rect { x: at.x, y: at.y, w: 1.0, h: t.line_px() }
        };
        drop(v);
        self.drawn(id, r)
    }

    #[inline(always)]
    pub(crate) fn edit_forget(&mut self, id: ItemId) {
        if <TextInput as rdil_core::used::Optional>::used().on() {
            self.edit_forget_made(id)
        }
    }

    fn edit_forget_made(&mut self, id: ItemId) {
        let Some(e) = self.edit_id(id) else { return };
        self.edit_state.notices.push((id, ImeNotice::Hide));
        rdil_core::vecmap::remove_all(&mut self.edit_state.all, id);
        if let Some(t) = self.edits.remove(e.0) {
            for h in t.loose.into_iter().flatten() {
                self.detach_handler(h);
            }
        }
    }

    // ---- layout and paint ----

    #[inline(always)]
    pub(crate) fn edit_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.edit_measure_content_made(id, c, con) } else { Default::default() }
    }

    fn edit_measure_content_made(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        self.edit_sync(id);
        self.text_input_mut(id).map_or(Size::default(), |t| t.measure_content(c, con))
    }

    /// A wrapping TextEdit's implicitHeight is its height at the width it has.
    #[inline(always)]
    pub(crate) fn edit_implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.edit_implicit_size_made(id, c) } else { Default::default() }
    }

    fn edit_implicit_size_made(&mut self, id: ItemId, c: &Ctx) -> Size {
        self.edit_sync(id);
        let Some(t) = self.text_input_mut(id) else { return Size::default() };
        let mut s = t.measure_content(c, Constraints::default());
        // measured last at the width it has, so that is the wrap width it is left with
        if t.multi_line && t.wrap_mode != WrapMode::NoWrap && t.frame.w > 0.0 {
            s.h = t.measure_content(c, Constraints { max_w: t.frame.w, ..Constraints::default() }).h;
        }
        self.get(id).map_or(s, |n: &Node| n.implicit_bounded(s))
    }

    #[inline(always)]
    pub(crate) fn edit_arrange(&mut self, id: ItemId, r: Rect) {
        if <TextInput as rdil_core::used::Optional>::used().on() {
            self.edit_arrange_made(id, r)
        }
    }

    fn edit_arrange_made(&mut self, id: ItemId, r: Rect) {
        if let Some(n) = self.get_mut(id) {
            n.frame = r;
        }
        self.edit_sync(id);
        if let Some(t) = self.text_input_mut(id) {
            t.arranged();
        }
    }

    #[inline(always)]
    pub(crate) fn edit_baseline(&self, id: ItemId) -> f32 {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.edit_baseline_made(id) } else { Default::default() }
    }

    fn edit_baseline_made(&self, id: ItemId) -> f32 {
        self.text_input(id).map_or(0.0, TextInput::baseline)
    }

    #[inline(always)]
    pub(crate) fn edit_paint_sig(&self, id: ItemId) -> u64 {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.edit_paint_sig_made(id) } else { Default::default() }
    }

    fn edit_paint_sig_made(&self, id: ItemId) -> u64 {
        self.text_input(id).map_or(0, TextInput::paint_sig)
    }

    #[inline(always)]
    pub(crate) fn edit_paint(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        if <TextInput as rdil_core::used::Optional>::used().on() {
            self.edit_paint_made(id, c, dl)
        }
    }

    fn edit_paint_made(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        self.edit_sync(id);
        if let Some(t) = self.text_input_mut(id) {
            t.paint(c, dl);
        }
    }

    // ---- keys ----

    #[inline(always)]
    pub(crate) fn edit_overrides_shortcut(&self, id: ItemId, key: i32, modifiers: i32) -> bool {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.edit_overrides_shortcut_made(id, key, modifiers) } else { false }
    }

    fn edit_overrides_shortcut_made(&self, id: ItemId, key: i32, modifiers: i32) -> bool {
        self.text_input(id).is_some_and(|t| t.overrides_shortcut(key, modifiers, keys::HOST_IS_MAC))
    }

    // ---- the handles and the bar ----

    /// Whether the line at `at` (a caret's top) shows: inside every clipping item that
    /// holds the field. The handles and the bar are drawn over everything.
    fn caret_in_view(&self, id: ItemId, at: Vec2, lh: f32) -> bool {
        let mut up = self.get(id).and_then(|n| n.parent);
        while let Some(it) = up {
            let Some(n) = self.get(it) else { break };
            if self.clips(it) {
                let f = n.frame;
                // by the middle of the caret's line
                if at.y + lh * 0.5 < f.y || at.y + lh * 0.5 > f.y + f.h || at.x < f.x - 1.0 || at.x > f.x + f.w + 1.0 {
                    return false;
                }
            }
            up = n.parent;
        }
        true
    }

    /// Where a handle is -- 0 the cursor's or the selection's start, 1 its end -- in the
    /// field's coordinates; empty when not shown.
    #[inline(always)]
    pub fn text_handle_rect(&self, id: ItemId, which: u8) -> Rect {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.text_handle_rect_made(id, which) } else { Default::default() }
    }

    fn text_handle_rect_made(&self, id: ItemId, which: u8) -> Rect {
        let Some(t) = self.text_input(id) else { return Rect::default() };
        if t.grips == Grips::None || !t.focused || t.buf.size() == 0 || (t.grips == Grips::Cursor && which != 0) {
            return Rect::default();
        }
        let pos = if t.grips == Grips::Cursor {
            t.buf.cursor()
        } else if which == 0 {
            t.buf.sel_start()
        } else {
            t.buf.sel_end()
        };
        let at = t.view().caret(t.display_pos(pos));
        let lh = t.line_px();
        let f = t.frame;
        if !t.multi_line && (at.x < f.x - 1.0 || at.x > f.x + f.w + 1.0) {
            return Rect::default(); // scrolled out of the field
        }
        if t.bounds.h > 0.0 && (at.y + lh < t.bounds.y || at.y > t.bounds.y + t.bounds.h) {
            return Rect::default(); // off the screen
        }
        if !self.caret_in_view(id, at, lh) {
            return Rect::default(); // scrolled out of what holds the field
        }
        let r = t.handle_r();
        let (hx, hy) = (at.x, at.y + lh);
        if t.grips == Grips::Cursor {
            return Rect { x: hx - r, y: hy, w: r * 2.0, h: r * 2.414 };
        }
        // the start's hangs to the left of its position, the end's to the right
        Rect { x: if which == 0 { hx - r * 2.0 } else { hx }, y: hy, w: r * 2.0, h: r * 2.0 }
    }

    fn menu_entries(&self, id: ItemId) -> Vec<(MenuAction, Rect)> {
        let Some(t) = self.text_input(id) else { return Vec::new() };
        if !t.menu_open || !t.focused {
            return Vec::new();
        }
        let normal = t.echo_mode == EchoMode::Normal;
        let sel = t.buf.has_selection();
        let all = sel && t.buf.sel_start() == 0 && t.buf.sel_end() == t.buf.size();
        let acts: Vec<MenuAction> = [
            (sel && normal && !t.read_only, MenuAction::Cut),
            (sel && normal, MenuAction::Copy),
            (!t.read_only && t.can_paste, MenuAction::Paste),
            (t.buf.size() > 0 && !all, MenuAction::SelectAll),
        ]
        .into_iter()
        .filter_map(|(on, a)| on.then_some(a))
        .collect();
        if acts.is_empty() {
            return Vec::new();
        }
        let px = t.menu_px();
        let pad = px * 0.9;
        let h = px * 3.0;
        let face = font::default_face();
        let widths: Vec<f32> = acts
            .iter()
            .map(|&a| {
                let (mut w, mut prev) = (0.0, 0);
                for ch in menu_label(a) {
                    w += font::advance(face, ch, px) + if prev != 0 { font::kern(face, prev, ch, px) } else { 0.0 };
                    prev = ch;
                }
                w + pad * 2.0
            })
            .collect();
        let total: f32 = widths.iter().sum();

        // Above the text, centred on the selection -- or on its start, when it runs over
        // lines -- or on the cursor; below the handles when there is no room above.
        let lh = t.line_px();
        let (first, last) = {
            let v = t.view();
            if sel { (v.caret(t.display_pos(t.buf.sel_start())), v.caret(t.display_pos(t.buf.sel_end()))) } else { (v.cursor_caret(), v.cursor_caret()) }
        };
        // neither end in sight: the bar goes with the handles
        if !self.caret_in_view(id, first, lh) && !self.caret_in_view(id, last, lh) {
            return Vec::new();
        }
        let centre = if first.y == last.y { (first.x + last.x) * 0.5 } else { first.x };
        let b = t.bounds;
        let known = b.w > 0.0 && b.h > 0.0;
        let margin = 8.0 * t.scale;
        let mut my = first.y - h - px * 0.6;
        if known && my < b.y {
            my = last.y + lh + t.handle_r() * 2.6;
        }
        let mut mx = centre - total * 0.5;
        if known {
            if mx + total > b.x + b.w - margin {
                mx = b.x + b.w - margin - total;
            }
            if mx < b.x + margin {
                mx = b.x + margin;
            }
        }
        acts.into_iter()
            .zip(widths)
            .map(|(a, w)| {
                let r = Rect { x: mx, y: my, w, h };
                mx += w;
                (a, r)
            })
            .collect()
    }

    #[inline(always)]
    pub fn text_menu_rect(&self, id: ItemId, action: MenuAction) -> Rect {
        if <TextInput as rdil_core::used::Optional>::used().on() { self.text_menu_rect_made(id, action) } else { Default::default() }
    }

    fn text_menu_rect_made(&self, id: ItemId, action: MenuAction) -> Rect {
        self.menu_entries(id).into_iter().find(|e| e.0 == action).map_or(Rect::default(), |e| e.1)
    }

    /// The handles and the bars of every editor under `root`, over everything: what a host
    /// calls after the root is rendered (DIL's overlay layer).
    pub fn paint_text_touch(&mut self, root: ItemId, dl: &mut DrawList) {
        for id in self.edit_state.all.clone() {
            if self.holds(Some(root), Some(id)) && self.effective_visible(id) {
                self.paint_touch(id, dl);
            }
        }
    }

    fn paint_touch(&mut self, id: ItemId, dl: &mut DrawList) {
        let Some(t) = self.text_input(id) else { return };
        if !t.focused || t.grips == Grips::None {
            return;
        }
        // worked out in the field's own coordinates, and drawn through its transform
        let through = self.world_transform(id);
        let turned = !through.identity();
        if turned {
            dl.push_transform(&through);
        }
        let r = t.handle_r();
        let hc = if t.handle_color.u32() != 0 { t.handle_color.u32() } else { t.selection_color.u32() | 0xFF00_0000 };
        for which in 0..2 {
            let h = self.text_handle_rect(id, which);
            if h.w <= 0.0 {
                continue;
            }
            if t.grips == Grips::Cursor {
                let (cx, cy) = (h.x + r, h.y + r * 1.414);
                dl.add_circle_filled(Vec2::new(cx, cy), r, hc, 24);
                dl.add_triangle_filled(Vec2::new(cx, h.y), Vec2::new(cx - r * 0.707, cy - r * 0.707), Vec2::new(cx + r * 0.707, cy - r * 0.707), hc);
            } else {
                dl.add_circle_filled(Vec2::new(h.x + r, h.y + r), r, hc, 24);
                let x = if which == 0 { h.x + r } else { h.x };
                TextInput::fill(dl, Vec2::new(x, h.y), Vec2::new(x + r, h.y + r), hc);
            }
        }
        let entries = self.menu_entries(id);
        if let (Some(first), Some(last)) = (entries.first(), entries.last()) {
            let px = t.menu_px();
            let bar = if t.menu_color.u32() != 0 { t.menu_color.u32() } else { t.color.u32() | 0xFF00_0000 };
            let mut words = t.menu_text_color.u32();
            if words == 0 {
                // Rec. 709 luma of the bar: a light bar takes near-black words
                let luma = 0.2126 * (bar & 0xFF) as f32 + 0.7152 * (bar >> 8 & 0xFF) as f32 + 0.0722 * (bar >> 16 & 0xFF) as f32;
                words = if luma > 140.0 { Color::rgba(0x1d, 0x1d, 0x26, 0xff).u32() } else { 0xFFFF_FFFF };
            }
            dl.add_rect_filled(first.1.tl(), last.1.br(), bar, Corners::all(px * 0.6), Flush::default());
            let face = font::default_face();
            for &(action, e) in &entries {
                let label = menu_label(action);
                font::draw_cps(dl, face, px, Vec2::new(e.x + px * 0.9, e.y + (e.h - px) * 0.5), words, &label, 0, label.len());
            }
        }
        if turned {
            dl.pop_transform();
        }
    }

    /// The grip or bar handler of the editor `id` under `p` (screen px).
    fn touch_part(&self, id: ItemId, roots: &[ItemId], p: Vec2) -> Option<HandlerId> {
        let t = self.text_input(id)?;
        if t.grips == Grips::None || !roots.iter().any(|&root| self.holds(Some(root), Some(id))) || !self.effective_visible(id) {
            return None;
        }
        let local = self.to_local(id, p);
        if self.menu_entries(id).iter().any(|e| inside(e.1, local, 0.0)) {
            return t.loose[2];
        }
        let slop = t.handle_r() * 0.5;
        let which = [1u8, 0].into_iter().find(|&which| {
            let h = self.text_handle_rect(id, which);
            h.w > 0.0 && inside(h, local, slop)
        })?;
        t.loose[usize::from(which)]
    }

    /// ...of any editor: what a hovering pointer or the wheel finds over everything.
    pub(crate) fn text_touch_at(&self, roots: &[ItemId], p: Vec2) -> Option<HandlerId> {
        self.edit_state.all.iter().find_map(|&id| self.touch_part(id, roots, p))
    }

    /// A press at `p` (screen px), before hit testing: the grip or bar handler under it,
    /// which is over everything; a press outside a field with handles puts them away.
    /// `roots`: the screen's, and those of what is open over it.
    pub(crate) fn text_touch_press(&mut self, roots: &[ItemId], p: Vec2) -> Option<HandlerId> {
        let mut hit = None;
        for id in self.edit_state.all.clone() {
            let part = self.touch_part(id, roots, p);
            if part.is_some() {
                hit = hit.or(part);
                continue;
            }
            let Some(t) = self.text_input(id) else { continue };
            if t.grips != Grips::None && roots.iter().any(|&root| self.holds(Some(root), Some(id))) && !inside(t.frame, self.to_local(id, p), 0.0) {
                self.text_input_do(id, |t| t.hide_grips());
            }
        }
        hit
    }

    /// Whatever scrolls around this editor is asked to show its caret line -- the whole of
    /// a single line -- with a little air below it.
    fn reveal_above_keyboard(&mut self, id: ItemId, c: &Ctx) {
        let Some(t) = self.text_input(id) else { return };
        let (frame, multi) = (t.frame, t.multi_line);
        // What the person sees as the field is the control around this: when the parent is
        // such a box, its padding is what a caret line is shown with. A multi-line editor
        // looks past those to the outermost such box.
        let holds = |p: Rect| p.w > 0.0 && p.h > 0.0 && p.y <= frame.y && p.y + p.h >= frame.y + frame.h && p.h <= frame.h + 80.0 * c.scale;
        let parent = self.get(id).and_then(|n| n.parent);
        let mut boxed = parent.filter(|&p| holds(self.frame(p)));
        if multi {
            while let Some(up) = boxed.and_then(|b| self.get(b).and_then(|n| n.parent)).filter(|&u| holds(self.frame(u))) {
                boxed = Some(up);
            }
        }
        let (pad_top, pad_bottom) = boxed.map_or((0.0, 0.0), |b| {
            let f = self.frame(b);
            (frame.y - f.y, f.y + f.h - (frame.y + frame.h))
        });
        let mut r = frame;
        let line = {
            let v = t.view();
            (multi && !v.lines().is_empty()).then(|| v.cursor_caret())
        };
        if let Some(at) = line {
            let lh = t.line_px();
            r = Rect { x: frame.x, y: at.y, w: frame.w, h: lh };
            // Lines that do not wrap run past the view that scrolls them: the caret itself
            // is what has to be in sight, not the whole of a line that may be many views
            // wide (a view that reveals sideways brings it there: Flickable::reveal_h).
            if t.wrap_mode == WrapMode::NoWrap {
                r.x = at.x;
                r.w = t.cursor_px();
            }
            if at.y <= frame.y + 0.5 {
                r.y -= pad_top;
                r.h += pad_top;
            }
            if at.y + lh >= frame.y + frame.h - 0.5 {
                r.h += pad_bottom;
            }
        } else {
            r.y -= pad_top;
            r.h += pad_top + pad_bottom;
        }
        let margin = 8.0 * c.scale;
        let mut up = parent;
        while let Some(p) = up {
            if self.flick_reveal(p, r, margin) {
                return;
            }
            up = self.get(p).and_then(|n| n.parent);
        }
    }
}

// ---- what routing, the tick and a host call, with the screen's dispatcher -----------------

/// Hands the editor's signals to the screen.
fn flush_fires(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let Some(t) = cx.tree.text_input_mut(id) else { return };
    for (f, mut args) in std::mem::take(&mut t.fx.fires) {
        if let Some(f) = f {
            d(cx, f, &mut args);
        }
    }
}

/// canPaste looked at again, when something asked.
fn look_paste(cx: &mut Cx, id: ItemId) {
    let Cx { tree, facts, .. } = cx;
    if let Some(t) = tree.text_input_mut(id)
        && std::mem::take(&mut t.fx.look_paste)
    {
        t.can_paste = clip_has_text(facts);
    }
}

/// cut(), copy(), paste() from a handler: a method that wants the clipboard. A signal it
/// raised waits for the next frame's routing.
pub fn clipboard_call(cx: &mut Cx, id: ItemId, f: impl FnOnce(&mut TextInput, &mut dyn Clipboard)) {
    cx.tree.edit_sync(id);
    let Cx { tree, facts, .. } = cx;
    let Some(t) = tree.text_input_mut(id) else { return };
    f(t, facts);
    let fires = std::mem::take(&mut t.fx.fires);
    look_paste(cx, id);
    cx.tree.edit_settle(id);
    for (f, args) in fires {
        cx.tree.fire_later(f, args);
    }
}

/// Runs `f` on the editor, carries out what it asked for, then tells the screen.
fn run<R>(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, f: impl FnOnce(&mut TextInput, &mut dyn Clipboard) -> R) -> Option<R> {
    cx.tree.edit_sync(id);
    let Cx { tree, facts, .. } = cx;
    let t = tree.text_input_mut(id)?;
    let r = f(t, facts);
    look_paste(cx, id);
    cx.tree.edit_settle(id);
    flush_fires(cx, d, id);
    Some(r)
}

/// A key press offered to the editor `id` (after its Keys, before KeyNavigation).
#[inline(always)]
pub(crate) fn key_press(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: ItemId, key: i32, modifiers: i32, text: &str) -> bool {
    if <TextInput as rdil_core::used::Optional>::used().on() { key_press_made(cx, d, c, id, key, modifiers, text) } else { false }
}

fn key_press_made(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: ItemId, key: i32, modifiers: i32, text: &str) -> bool {
    run(cx, d, id, |t, clip| t.key_press(c.time, Key { key, modifiers, text }, clip, keys::HOST_IS_MAC)).unwrap_or(false)
}

/// What the input method did: see [`TextInput`]'s composing. Positions in code points; a
/// composing region of -1 is none.
#[inline(always)]
pub fn ime_apply(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, text: &str, sel_start: i32, sel_end: i32, compose_start: i32, compose_end: i32) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        ime_apply_made(cx, d, id, text, sel_start, sel_end, compose_start, compose_end)
    }
}

fn ime_apply_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, text: &str, sel_start: i32, sel_end: i32, compose_start: i32, compose_end: i32) {
    let full = utf32_of(text);
    run(cx, d, id, |t, _| t.apply_ime(&full, sel_start, sel_end, compose_start, compose_end));
}

/// Text the input method commits in place of the selection, as typing it.
#[inline(always)]
pub fn ime_commit(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, text: &str) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        ime_commit_made(cx, d, id, text)
    }
}

fn ime_commit_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, text: &str) {
    run(cx, d, id, |t, _| t.commit_u32(&utf32_of(text)));
}

/// An editor action -- Done -- as Return is. A TextEdit's Enter arrives as a key.
#[inline(always)]
pub fn ime_action(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        ime_action_made(cx, d, id)
    }
}

fn ime_action_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    run(cx, d, id, |t, _| {
        if !t.multi_line {
            t.accept();
        }
    });
}

/// The screen no longer shows it, so no tick will notice focus going.
#[inline(always)]
pub fn blur(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        blur_made(cx, d, id)
    }
}

fn blur_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    run(cx, d, id, |t, _| {
        if std::mem::replace(&mut t.focused, false) {
            t.blur_done();
        }
    });
}

/// Hidden things are not ticked: an editor that has focus and can no longer hold it is
/// blurred here, as focus settles.
#[inline(always)]
pub(crate) fn settle(cx: &mut Cx, d: Dispatch<'_>, root: ItemId) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        settle_made(cx, d, root)
    }
}

fn settle_made(cx: &mut Cx, d: Dispatch<'_>, root: ItemId) {
    for id in cx.tree.edit_state.all.clone() {
        if cx.tree.text_input(id).is_some_and(|t| t.focused) && cx.tree.holds(Some(root), Some(id)) && !cx.tree.can_hold(id) {
            blur(cx, d, id);
            cx.tree.set_focus(id, false);
        }
    }
}

#[inline(always)]
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        tick_made(cx, d, id, c)
    }
}

fn tick_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    cx.tree.edit_sync(id);
    let focused = cx.tree.active_focus(id);
    let Cx { tree, facts: clip, .. } = cx;
    let Some(t) = tree.text_input_mut(id) else { return };
    t.now = c.time;
    // while it has focus the caret blinks, and the clipboard is looked at now and then
    // (one that is read only has no caret and can paste nothing, can_paste(): it asks for
    // no frame. It asked for the look at the clipboard, once a second for as long as it had
    // the focus -- a SpinBox's number after a click on it; controls audit 2027-01-01g.)
    let wake = (t.focused && !t.read_only).then(|| t.blink_from + (((c.time - t.blink_from) / BLINK_HALF).floor() + 1.0) * BLINK_HALF);
    if focused && !t.read_only && c.time - t.pasted_look >= PASTE_LOOK {
        t.pasted_look = c.time;
        t.can_paste = clip_has_text(clip);
    }
    let changed = focused != t.focused;
    // what this tick asks of what scrolls around it
    let mut reveals = 0;
    let mut next = false;
    if !changed {
        if focused {
            // The screen has less room than it had -- the keyboard came up -- and the
            // caret may be under what took it.
            if c.bounds != t.seen_bounds {
                t.seen_bounds = c.bounds;
                t.reveal_left = REVEAL_ASKS;
            }
            if t.reveal_left > 0 {
                t.reveal_left -= 1;
                reveals += 1;
                next |= t.reveal_left >= REVEAL_ASKS - REVEAL_FORCED;
            }
            if t.follow_left > 0 {
                t.follow_left -= 1;
                reveals += 1;
                next |= t.follow_left > 0;
            }
        }
    } else {
        t.focused = focused;
        t.blink_from = c.time;
        t.seen_bounds = c.bounds;
        t.reveal_left = if focused { REVEAL_ASKS } else { 0 };
        if !focused {
            t.blur_done();
        } else if !t.read_only {
            // (a read-only editor takes focus for copying, but asks for no keyboard)
            t.fx.ime.push(ImeNotice::Show);
        }
    }
    if let Some(at) = wake {
        cx.tree.want_frame_at(at);
    }
    for _ in 0..reveals {
        cx.tree.reveal_above_keyboard(id, c);
    }
    if next {
        cx.tree.want_next_frame();
    }
    look_paste(cx, id);
    cx.tree.edit_settle(id);
    flush_fires(cx, d, id);
}

// ---- the handlers ----

/// Whether the editor's press lets `by` take its point: a mouse dragged across the text
/// selects it, and nothing around takes that drag away to scroll.
#[inline(always)]
pub(crate) fn keeps_point(t: &Tree, h: &Handler) -> bool {
    if <TextInput as rdil_core::used::Optional>::used().on() { keeps_point_made(t, h) } else { false }
}

fn keeps_point_made(t: &Tree, h: &Handler) -> bool {
    let Some(e) = h.parent.and_then(|p| t.text_input(p)) else { return false };
    matches!(h.what, What::Edit(EditPart::Press)) && e.point >= 0 && e.mouse && e.select_by_mouse
}

/// A desktop's own fields: the I-beam where a mouse edits or selects, the hand over a
/// link that answers a click, and nothing of its own over text that can be neither
/// edited nor selected.
pub(crate) fn cursor_at(t: &Tree, h: &Handler, part: EditPart, at: Vec2) -> i32 {
    if part != EditPart::Press || !<TextInput as rdil_core::used::Optional>::used().on() {
        return -1;
    }
    let Some(id) = h.parent else { return -1 };
    let Some(e) = t.text_input(id) else { return -1 };
    if e.on_link_activated.is_some() && e.link_at_px(t.to_local(id, at)).is_some() {
        return 13; // Dil.PointingHandCursor
    }
    if e.read_only && !e.select_by_mouse {
        return -1;
    }
    4 // Dil.IBeamCursor
}

fn of(cx: &Cx, h: HandlerId) -> Option<(ItemId, EditPart)> {
    let hd = cx.tree.handler(h)?;
    match hd.what {
        What::Edit(part) => Some((hd.parent?, part)),
        _ => None,
    }
}

/// A tap, or a mouse press: focus, and the cursor where it landed.
fn place(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: ItemId, p: Vec2) {
    let Some(t) = cx.tree.text_input(id) else { return };
    let (take, read_only, focused) = (t.active_focus_on_press, t.read_only, t.focused);
    if take {
        cx.tree.force_active_focus(id);
    }
    // in the field's own coordinates: inside something scaled or turned
    let at = cx.tree.to_local(id, p);
    let modifiers = cx.tree.held_modifiers();
    let near = drag_threshold(c) * 2.0;
    run(cx, d, id, |t, _| {
        if focused && !read_only {
            t.fx.ime.push(ImeNotice::Show); // Done put the keyboard away; a tap brings it back
        }
        t.place(c.time, near, modifiers, at);
    });
}

#[inline(always)]
pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        press_made(cx, d, h, c, pi)
    }
}

fn press_made(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let Some((id, part)) = of(cx, h) else { return };
    let (point, device, pos) = {
        let p = &cx.tree.input.points[pi];
        (p.id, p.device, p.pos)
    };
    let local = cx.tree.to_local(id, pos);
    match part {
        EditPart::Press => {
            let Some(t) = cx.tree.text_input_mut(id) else { return };
            if t.point >= 0 {
                return;
            }
            t.point = point;
            t.moved_far = false;
            t.held = false;
            t.mouse = device == crate::input::PointerDevice::Mouse;
            t.now = c.time;
            // A mouse acts on the press; a finger on the release, so a finger that was
            // scrolling the list around the field neither focuses it nor moves its cursor.
            if t.mouse {
                place(cx, d, c, id, pos);
            }
            cx.tree.input.points[pi].accepted = true;
            grab_exclusive(cx, d, h, c, pi);
        }
        EditPart::Grip(which) => {
            // where on the handle it was held, from the position it marks
            let r = cx.tree.text_handle_rect(id, which);
            let Some(t) = cx.tree.text_input_mut(id) else { return };
            if t.grip_point >= 0 {
                return;
            }
            let mark_x = if t.grips == Grips::Cursor { r.x + r.w * 0.5 } else if which == 0 { r.x + r.w } else { r.x };
            let mark_y = r.y - t.line_px() * 0.5;
            t.grip_point = point;
            t.grip_moved = false;
            t.grip_offset = Vec2::new(local.x - mark_x, local.y - mark_y);
            t.menu_was_open = t.menu_open;
            cx.tree.input.points[pi].accepted = true;
            grab_exclusive(cx, d, h, c, pi);
        }
        EditPart::Menu => {
            let pressed = cx.tree.menu_entries(id).into_iter().find(|e| inside(e.1, local, 0.0)).map(|e| e.0);
            let Some(t) = cx.tree.text_input_mut(id) else { return };
            t.menu_pressed = pressed;
            if pressed.is_some() {
                cx.tree.input.points[pi].accepted = true;
                grab_exclusive(cx, d, h, c, pi);
            }
        }
    }
}

#[inline(always)]
pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    if <TextInput as rdil_core::used::Optional>::used().on() {
        hook_made(cx, d, h, c, pi, hook)
    }
}

fn hook_made(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let Some((id, part)) = of(cx, h) else { return };
    let (point, pos, far, press_frame) = {
        let p = &cx.tree.input.points[pi];
        (p.id, p.pos, p.distance_from_press() > drag_threshold(c), p.press_frame)
    };
    match part {
        EditPart::Press => press_hook(cx, d, c, id, hook, point, pos, far, press_frame),
        EditPart::Grip(which) => grip_hook(cx, d, id, which, hook, point, pos, far),
        EditPart::Menu => {
            let local = cx.tree.to_local(id, pos);
            let over = |cx: &Cx, a: MenuAction| inside(cx.tree.text_menu_rect(id, a), local, 0.0);
            match hook {
                Hook::Release => {
                    let Some(a) = cx.tree.text_input_mut(id).and_then(|t| t.menu_pressed.take()) else { return };
                    if over(cx, a) {
                        run(cx, d, id, |t, clip| t.menu_do(a, clip));
                    }
                }
                Hook::Cancel => {
                    if let Some(t) = cx.tree.text_input_mut(id) {
                        t.menu_pressed = None;
                    }
                }
                Hook::Move | Hook::Hold => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn press_hook(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: ItemId, hook: Hook, point: i32, pos: Vec2, far: bool, press_frame: f64) {
    cx.tree.edit_sync(id);
    let local = cx.tree.to_local(id, pos);
    let Some(t) = cx.tree.text_input_mut(id) else { return };
    if point != t.point {
        return;
    }
    match hook {
        Hook::Move => {
            t.moved_far |= far;
            // A mouse selects from its first move: one narrow letter could
            // not be picked without overshooting a drag threshold.
            if t.mouse && t.select_by_mouse {
                run(cx, d, id, |t, _| t.drag_to(local));
            }
        }
        Hook::Release => {
            t.point = -1;
            t.word = None;
            let tap = !t.moved_far && !t.held;
            if !t.mouse && tap {
                place(cx, d, c, id, pos);
            }
            if tap {
                run(cx, d, id, |t, _| {
                    if t.on_link_activated.is_some()
                        && let Some(link) = t.link_at_px(local).map(str::to_string)
                    {
                        t.fx.fires.push((t.on_link_activated, Args::Text(link)));
                    }
                });
            }
        }
        Hook::Cancel => {
            t.point = -1;
            t.word = None;
        }
        Hook::Hold => {
            if t.mouse || t.moved_far || t.held {
                return;
            }
            if c.time - press_frame < LONG_PRESS {
                cx.tree.want_frame_at(press_frame + LONG_PRESS);
                return;
            }
            t.held = true;
            if t.active_focus_on_press {
                cx.tree.force_active_focus(id);
            }
            run(cx, d, id, |t, _| {
                let at = t.view().position_at(local.x - t.frame.x, local.y - t.frame.y);
                t.select_word(at);
                t.show_grips(if t.buf.has_selection() { Grips::Selection } else { Grips::Cursor }, true);
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn grip_hook(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, which: u8, hook: Hook, point: i32, pos: Vec2, far: bool) {
    cx.tree.edit_sync(id);
    let local = cx.tree.to_local(id, pos);
    run(cx, d, id, |t, _| {
        if point != t.grip_point {
            return;
        }
        match hook {
            Hook::Move => {
                if !t.grip_moved && !far {
                    return;
                }
                t.grip_moved = true;
                t.menu_open = false;
                let mut at = t.view().position_at(local.x - t.grip_offset.x - t.frame.x, local.y - t.grip_offset.y - t.frame.y);
                if t.grips == Grips::Cursor {
                    t.buf.move_to(at, false);
                } else if which == 0 {
                    // a selection never closes to nothing
                    let end = t.buf.sel_end();
                    at = at.min(end - 1);
                    t.buf.select(end, at);
                } else {
                    let start = t.buf.sel_start();
                    at = at.max(start + 1);
                    t.buf.select(start, at);
                }
                t.moved();
            }
            Hook::Release => {
                t.grip_point = -1;
                if t.grips != Grips::Cursor {
                    t.menu_open = true;
                    t.fx.look_paste = true;
                } else if !t.grip_moved {
                    t.menu_open = !t.menu_was_open;
                    t.fx.look_paste |= t.menu_open;
                }
            }
            Hook::Cancel => {
                t.grip_point = -1;
                t.menu_open = t.grips == Grips::Selection;
            }
            Hook::Hold => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str) -> TextInput {
        let mut t = TextInput::default();
        t.set_text(text);
        t
    }

    fn area(text: &str) -> TextInput {
        let mut t = TextInput::text_edit();
        t.set_text(text);
        t
    }

    fn press(t: &mut TextInput, clip: &mut MemoryClipboard, key: i32, modifiers: i32, text: &str) -> bool {
        t.key_press(0.0, Key { key, modifiers, text }, clip, false)
    }

    fn typed(t: &mut TextInput, s: &str) {
        let mut clip = MemoryClipboard::default();
        for c in s.chars() {
            let mut b = [0; 4];
            press(t, &mut clip, i32::try_from(u32::from(c.to_ascii_uppercase())).unwrap_or(0), 0, c.encode_utf8(&mut b));
        }
    }

    #[test]
    fn set_text_cleans_and_places_the_cursor() {
        let t = input("a\r\nb\nc");
        assert_eq!((t.text(), t.cursor_position()), ("a b c", 5));
        let a = area("a\r\nb\rc\u{2028}d");
        assert_eq!((a.text(), a.cursor_position()), ("a\nb\nc\nd", 0));
        let mut m = TextInput { maximum_length: 3, ..TextInput::default() };
        m.set_text("ab\u{1F600}c");
        assert_eq!(m.text(), "ab"); // the emoji is two units, and goes whole
    }

    #[test]
    fn typing_selecting_and_the_clipboard() {
        let mut t = input("");
        let mut clip = MemoryClipboard::default();
        typed(&mut t, "hello world");
        assert_eq!(t.text(), "hello world");
        let (ctrl, shift) = (keys::ControlModifier, keys::ShiftModifier);
        assert!(press(&mut t, &mut clip, keys::Key_Left, ctrl | shift, ""));
        assert_eq!(t.selected_text(), "world");
        press(&mut t, &mut clip, i32::from(b'X'), ctrl, "");
        assert_eq!((t.text(), clip.0.as_str()), ("hello ", "world"));
        press(&mut t, &mut clip, keys::Key_Home, 0, "");
        press(&mut t, &mut clip, i32::from(b'V'), ctrl, "");
        assert_eq!(t.text(), "worldhello ");
        press(&mut t, &mut clip, i32::from(b'Z'), ctrl, "");
        assert_eq!(t.text(), "hello ");
        press(&mut t, &mut clip, i32::from(b'Y'), ctrl, "");
        assert_eq!(t.text(), "worldhello ");
        // at the end already, the arrow goes on
        press(&mut t, &mut clip, keys::Key_End, 0, "");
        assert!(!press(&mut t, &mut clip, keys::Key_Right, 0, ""));
    }

    #[test]
    fn backspace_takes_an_accent_but_a_whole_emoji() {
        let mut clip = MemoryClipboard::default();
        let mut t = input("e\u{301}\u{1F1E7}\u{1F1F7}");
        press(&mut t, &mut clip, keys::Key_Backspace, 0, "");
        assert_eq!(t.text(), "e\u{301}");
        press(&mut t, &mut clip, keys::Key_Backspace, 0, "");
        assert_eq!(t.text(), "e");
    }

    #[test]
    fn the_utf8_follows_every_edit() {
        let mut t = input("ação – 日本語");
        t.remove(1, 3);
        t.insert(1, "çã\u{1F600}");
        t.remove(0, 1);
        t.insert(t.length(), "é");
        assert_eq!(t.text(), utf8_of(t.buf.text()));
        t.undo();
        assert_eq!(t.text(), utf8_of(t.buf.text()));
    }

    #[test]
    fn insert_and_remove_keep_the_selection() {
        let mut t = input("abcdef");
        t.read_only = true;
        t.select(2, 4);
        t.insert(0, "XY");
        assert_eq!((t.text(), t.selected_text().as_str()), ("XYabcdef", "cd"));
        t.remove(0, 5);
        assert_eq!((t.text(), t.selected_text().as_str()), ("def", "d"));
        t.insert(99, "z");
        assert_eq!(t.text(), "def");
        typed(&mut t, "q");
        assert_eq!(t.text(), "def");
    }

    #[test]
    fn masks_and_validators() {
        let mut t = input("");
        t.set_input_mask("99/99");
        typed(&mut t, "12a3");
        assert_eq!((t.text(), t.acceptable_input()), ("12/3", false));
        typed(&mut t, "4");
        assert_eq!((t.text(), t.acceptable_input()), ("12/34", true));

        let mut v = input("");
        v.validator = Some(Validator::Int(crate::validator::IntValidator { bottom: 0, top: 50 }));
        typed(&mut v, "4x9");
        assert_eq!(v.text(), "49");
        // what a program wrote may be invalid, and can be edited out of
        v.set_text("12a");
        let mut clip = MemoryClipboard::default();
        press(&mut v, &mut clip, keys::Key_Backspace, 0, "");
        assert_eq!(v.text(), "12");
    }

    #[test]
    fn echo_modes() {
        let mut t = TextInput { echo_mode: EchoMode::Password, password_character: "*".into(), ..TextInput::default() };
        t.set_text("abc");
        assert_eq!((t.display_text().as_str(), t.text()), ("***", "abc"));
        t.select_all();
        let mut clip = MemoryClipboard::default();
        t.copy(&mut clip);
        assert_eq!(clip.0, "");
        t.echo_mode = EchoMode::NoEcho;
        assert_eq!(t.display_text(), "");
        let mut p = TextInput { echo_mode: EchoMode::PasswordEchoOnEdit, ..TextInput::default() };
        p.set_text("old");
        typed(&mut p, "n");
        assert_eq!((p.text(), p.display_text().as_str()), ("n", "n"));
    }

    #[test]
    fn the_input_method_composes_and_commits() {
        let mut t = area("ab");
        t.set_cursor_position(1);
        t.apply_ime(&utf32_of("aXYb"), 3, 3, 1, 3);
        assert_eq!((t.text(), t.preedit_text().as_str(), t.cursor_position()), ("ab", "XY", 1));
        assert_eq!(t.display_text(), "aXYb");
        t.apply_ime(&utf32_of("aZ\r\nb"), 4, 4, -1, -1);
        assert_eq!((t.text(), t.preedit_text().as_str(), t.cursor_position()), ("aZ\nb", "", 3));
    }

    #[test]
    fn clicks_take_a_word_then_the_paragraph() {
        // with no font loaded every position is where the advances put it: far to the
        // left is the first character of a line
        let mut t = area("one two\nthree");
        t.frame = Rect { x: 0.0, y: 0.0, w: 500.0, h: 100.0 };
        t.mouse = true;
        let at = Vec2::new(-50.0, 0.0);
        t.place(1.0, 16.0, 0, at);
        assert_eq!((t.selection_start(), t.selection_end()), (0, 0));
        t.place(1.1, 16.0, 0, at);
        assert_eq!(t.selected_text(), "one");
        t.place(1.2, 16.0, 0, at);
        assert_eq!(t.selected_text(), "one two");
    }

    #[test]
    fn shortcuts_the_editor_keeps() {
        let t = input("");
        assert!(t.overrides_shortcut(i32::from(b'C'), keys::ControlModifier, false));
        assert!(t.overrides_shortcut(i32::from(b'Q'), 0, false));
        assert!(!t.overrides_shortcut(keys::Key_Return, 0, false));
        assert!(area("").overrides_shortcut(keys::Key_Return, 0, false));
        assert!(!t.overrides_shortcut(i32::from(b'S'), keys::ControlModifier, false));
    }
}
