//! The embedded host's loop on a board with no hardware (MemoryBoard): a screen drawn in
//! bands and into a framebuffer comes to the same pixels, an idle screen sends nothing
//! more, and one that moves sends only what moved.
//!
//! The screen here is written by hand -- it paints straight into the draw list -- because
//! the loop is what is under test, not a generated component.

use rdil_host_embedded::{Host, MemoryBoard, PixelFormat};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};
use rdil_render::gpu::{self, Format};
use rdil_ui::{Component, Ctx, Cx, ItemId};

/// A card, a bar that grows for its first `MOVING` frames, and nothing after.
struct Demo {
    frames: u32,
}

const MOVING: u32 = 5;

impl Component for Demo {
    fn new_root(_cx: &mut Cx) -> Demo {
        Demo { frames: 0 }
    }
    fn root(&self) -> ItemId {
        ItemId::default()
    }
    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {
        let v = Vec2::new;
        dl.push_clip(ClipRect::new(0.0, 0.0, c.bounds.w, c.bounds.h), false);
        dl.add_rect_filled(v(0.0, 0.0), v(c.bounds.w, c.bounds.h), 0xFFF4_EDE6, Corners::all(0.0), Flush::default());
        dl.add_rect_filled(v(20.0, 20.0), v(300.0, 120.0), 0xFFFF_FFFF, Corners::all(12.0), Flush::default());
        dl.add_rect_bordered(v(40.0, 150.0), v(280.0, 200.0), Corners::all(8.0), 2.0, 0xFFE0_F0FF, 0xFF30_60C0);
        let grown = self.frames.min(MOVING) as f32 * 20.0;
        dl.add_rect_filled(v(40.0, 60.0), v(60.0 + grown, 80.0), 0xFF30_60C0, Corners::all(0.0), Flush::default());
        dl.pop_clip();
        self.frames += 1;
        if self.frames <= MOVING {
            cx.tree.want_next_frame();
        }
    }
}

fn white_texture() {
    gpu::init();
    let white = gpu::create_texture(4, 4, Format::R8, Some(&[255u8; 16]));
    rdil_render::draw::set_draw_shared(|d| {
        d.white_tex = white;
        d.white_uv = Vec2::new(0.5, 0.5);
    });
}

fn run(format: PixelFormat, band_rows: i32) -> MemoryBoard {
    white_texture();
    let board = MemoryBoard::new(320, 240, format, band_rows).end_at(2.0);
    let mut host: Host<Demo, MemoryBoard> = Host::new(board).expect("a display");
    while host.step() {}
    host.board
}

#[test]
fn bands_and_a_framebuffer_come_to_the_same_pixels() {
    let bands = run(PixelFormat::Rgb565, 20);
    let whole = run(PixelFormat::Rgb565, 0);
    assert_eq!(bands.panel, whole.panel);
    // something was drawn: the card's white, the bar's blue
    let rgba = whole.rgba();
    let at = |x: usize, y: usize| -> [u8; 3] { rgba[(y * 320 + x) * 4..][..3].try_into().unwrap() };
    assert_eq!(at(160, 40), [255, 255, 255]);
    assert!(at(100, 70)[0] > 150 && at(100, 70)[2] < 100, "the bar at its full length: {:?}", at(100, 70));
}

#[test]
fn only_what_changed_is_sent_and_an_idle_screen_sends_nothing() {
    let b = run(PixelFormat::Rgb565, 20);
    // the first frame whole, then one a growth of the bar, then nothing for the rest of
    // the two seconds
    assert_eq!(b.shown as u32, 1 + MOVING, "frames shown: {:?}", b.changes);
    assert_eq!(b.changes[0], (0, 0, 320, 240));
    for c in &b.changes[1..] {
        // (what changed is found in tiles of 32 pixels: a growth of 20 is in two or three)
        assert!(c.2 <= 128 && c.3 <= 64, "a growth of the bar redrew {c:?}");
    }
    let whole_frame = 320 * 240 * 2;
    assert!(b.sent_bytes < whole_frame as u64 * 2, "{} bytes sent for one whole frame and five small ones", b.sent_bytes);
    // built no more often than it changed, but for the frame that found nothing new
    assert!(b.frames <= b.shown + 2, "{} frames built for {} shown", b.frames, b.shown);
}

#[test]
fn every_format_holds_the_same_picture() {
    let a = run(PixelFormat::Rgb565, 0).rgba();
    let b = run(PixelFormat::Bgrx8888, 16).rgba();
    let worst = a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap_or(0);
    // (five and six bits a channel: a level of 255 is up to 8 off, and the rounding one more)
    assert!(worst <= 12, "RGB565 and BGRX8888 are {worst} apart");
}

/// Two blocks, off centre and off square.
struct Tapped {
    area: ItemId,
}

impl Component for Tapped {
    fn new_root(_cx: &mut Cx) -> Tapped {
        Tapped { area: ItemId::default() }
    }
    fn root(&self) -> ItemId {
        self.area
    }
    fn build(&mut self, _cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {
        let v = Vec2::new;
        dl.push_clip(ClipRect::new(0.0, 0.0, c.bounds.w, c.bounds.h), false);
        dl.add_rect_filled(v(0.0, 0.0), v(c.bounds.w, c.bounds.h), 0xFFF4_EDE6, Corners::all(0.0), Flush::default());
        // off centre and off square, so that every turn is a different picture
        dl.add_rect_filled(v(20.0, 30.0), v(200.0, 90.0), 0xFF30_60C0, Corners::all(10.0), Flush::default());
        dl.add_rect_filled(v(250.0, 180.0), v(300.0, 200.0), 0xFF20_A040, Corners::all(0.0), Flush::default());
        dl.pop_clip();
    }
}

fn turned(degrees: i32) -> (MemoryBoard, (i32, i32)) {
    white_texture();
    let (w, h) = if degrees % 180 == 0 { (320, 240) } else { (240, 320) };
    let board = MemoryBoard::new(w, h, PixelFormat::Rgba8888, 0).rotation(degrees).end_at(0.5);
    let mut host: Host<Tapped, MemoryBoard> = Host::new(board).expect("a display");
    let size = host.size();
    while host.step() {}
    (host.board, size)
}

#[test]
fn a_turned_panel_holds_the_same_picture_turned() {
    let (straight, _) = turned(0);
    let s = straight.rgba();
    for degrees in [90, 180, 270] {
        let (b, size) = turned(degrees);
        assert_eq!(size, (320, 240), "the app's size on a panel turned {degrees}");
        let t = b.rgba();
        let (pw, ph) = if degrees == 180 { (320usize, 240usize) } else { (240, 320) };
        for ly in 0..240usize {
            for lx in 0..320usize {
                let (px, py) = match degrees {
                    90 => (pw - 1 - ly, lx),
                    180 => (pw - 1 - lx, ph - 1 - ly),
                    _ => (ly, ph - 1 - lx),
                };
                assert_eq!(s[(ly * 320 + lx) * 4..][..4], t[(py * pw + px) * 4..][..4], "turned {degrees}: ({lx}, {ly})");
            }
        }
        // and all of it was said to have changed, in the panel's own shape
        assert_eq!(b.changes[0], (0, 0, pw as i32, ph as i32));
    }
}

#[test]
fn a_mouse_has_an_arrow_and_moving_it_puts_back_what_was_under() {
    // nothing moves but the mouse: after it has gone to a corner, the place it crossed is
    // as it was with no mouse at all, and where it is now is not
    let plain = turned(0).0.rgba();
    for degrees in [0, 90] {
        white_texture();
        let (w, h) = if degrees == 0 { (320, 240) } else { (240, 320) };
        // (the board's own coordinates: on the turned one, the app's (100, 100) and (300, 220))
        let (a, b) = if degrees == 0 { ((100.0, 100.0), (300.0, 220.0)) } else { ((140.0, 100.0), (20.0, 300.0)) };
        let board = MemoryBoard::new(w, h, PixelFormat::Rgba8888, 0).rotation(degrees).mouse(0.1, a.0, a.1).mouse(0.3, b.0, b.1).end_at(0.6);
        let mut host: Host<Tapped, MemoryBoard> = Host::new(board).expect("a display");
        while host.step() {}
        let got = host.board.rgba();
        let at = |pic: &[u8], lx: usize, ly: usize| -> [u8; 3] {
            let (px, py) = if degrees == 0 { (lx, ly) } else { (240 - 1 - ly, lx) };
            pic[(py * w as usize + px) * 4..][..3].try_into().unwrap()
        };
        let straight = |lx: usize, ly: usize| -> [u8; 3] { plain[(ly * 320 + lx) * 4..][..3].try_into().unwrap() };
        for (lx, ly) in [(100, 100), (102, 106), (104, 110)] {
            assert_eq!(at(&got, lx, ly), straight(lx, ly), "turned {degrees}: the arrow's old place ({lx}, {ly})");
        }
        // inside the arrow, a few pixels down from its tip: black
        assert_eq!(at(&got, 302, 228), [0, 0, 0], "turned {degrees}: the arrow");
        assert_ne!(straight(302, 228), [0, 0, 0]);
    }
}
