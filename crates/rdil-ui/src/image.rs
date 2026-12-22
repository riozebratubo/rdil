//! Image and BorderImage (the second half of dil_image.cpp): how a picture meets the box
//! layout gave it. The pictures themselves are [`crate::pictures`]'.
//!
//! Image is an Item, and holds children as one does: a badge over a thumbnail, a
//! label over a photo. Its size is still the picture's. So the node keeps a Container
//! inline (its children are placed as an Item's are) and the picture's fields are in the
//! tree's side arena of images (DECISIONS D13).
//!
//! A source naming a registered vector icon (icons.rs) is drawn from its paths.
//! Left for the stages that bring them:
//! an Image as a ShaderEffect's source (R7e).

use crate::input::Dispatch;
use crate::Cx;
use crate::container::Container;
use crate::icons::{Built, VectorIcon};
use crate::item::{ItemId, Kind, Tree};
use crate::paint::{ZPass, paint_mix};
use crate::pictures::{self, FramePlayer, ImageStatus, LoadAsk, PictureId};
use crate::values::{Align, Color, Constraints, Ctx, Rect, Size, SizeMode, bounded};
use rdil_core::Idx;
use rdil_render::draw::{ClipRect, DrawList, Sampler, TextureId, Vec2, texture_version};
use rdil_render::gpu;

/// How an image fills the box layout gave it -- fillMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FillMode {
    /// the whole box, aspect ratio and all
    #[default]
    Stretch,
    /// as large as fits, the rest of the box left empty
    PreserveAspectFit,
    /// as large as covers, the overflow clipped away
    PreserveAspectCrop,
    /// repeated at its own size
    Tile,
    /// stretched across, repeated down
    TileVertically,
    /// repeated across, stretched down
    TileHorizontally,
    /// its own size, placed and clipped
    Pad,
}

/// How a BorderImage's edges and middle fill their room. Round: repeated, each copy shrunk
/// so a whole number of them fills the side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TileMode {
    #[default]
    Stretch,
    Repeat,
    Round,
}

/// A picture drawn as nine pieces: the four corners at their own size, the four edges
/// stretched or repeated along their side, and the middle filling what is left. The insets
/// are in the picture's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Border {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub h_tile: TileMode,
    pub v_tile: TileMode,
}

/// An AnimatedImage's own state. The frames are read one at a time, a frame ahead of the
/// one shown, on the decode workers: an animation costs a canvas and a texture, not all of
/// its frames. Setting the current frame backwards replays from the first frame to get
/// there, which is what composing frames means.
pub struct Animated {
    pub playing: bool,
    pub paused: bool,
    frame: i32,
    /// when the frame showing now runs out; < 0 not set
    due: f64,
    player: Option<FramePlayer>,
}

impl Default for Animated {
    fn default() -> Animated {
        Animated { playing: true, paused: false, frame: 0, due: -1.0, player: None }
    }
}

impl Clone for Animated {
    /// A copy plays from where this one is, with a reader of its own.
    fn clone(&self) -> Animated {
        Animated { playing: self.playing, paused: self.paused, frame: self.frame, due: -1.0, player: None }
    }
}

impl std::fmt::Debug for Animated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animated").field("playing", &self.playing).field("paused", &self.paused).field("frame", &self.frame).finish()
    }
}

impl Animated {
    pub fn current_frame(&self) -> i32 {
        self.frame
    }
}

/// The index of an Image's payload in the tree's images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageId(pub(crate) Idx<Image>);

/// What a literal source left: the compiler read the file at build time and put its bytes,
/// or its pixels, in the binary. Kept rather than decoded on the spot for the same reason
/// a path is -- `sourceSize` is written after `source`, and it has to be in before
/// anything is decoded.
#[derive(Clone, Debug)]
struct Embedded {
    key: String,
    bytes: &'static [u8],
    /// set when the bytes are RGBA
    rgba: Option<(i32, i32)>,
}

#[derive(Clone, Debug)]
pub struct Image {
    /// Drawn multiplied by this colour, which is what tints an icon. Fully transparent
    /// means untinted, so a picture keeps its own colours.
    pub tint: Color,
    pub fill_mode: FillMode,
    /// where it sits when it does not fill
    pub h_align: Align,
    pub v_align: Align,
    /// `mirror` (not the item's LayoutMirroring) and `mirrorVertically`.
    pub mirror_h: bool,
    pub mirror_v: bool,
    /// sourceClipRect: only this part of the picture, in its pixels (after sourceSize), as
    /// if it were the whole of it. Empty: all.
    pub source_clip: Rect,
    /// Decode no larger than this, in dp. 0 on an axis means "as large as it is" on that
    /// axis. What comes out is the smallest of 1/1, 1/2, 1/4 and 1/8 that is still at
    /// least that size.
    pub source_w: f32,
    pub source_h: f32,
    /// Decode on a worker thread, so a large picture does not cost a frame. The Image
    /// shows nothing until it is ready, and `status` says so.
    pub asynchronous: bool,
    /// `smooth` and `mipmap`: unfiltered, or filtered through mipmaps.
    pub smooth: bool,
    pub mipmap: bool,
    /// Set, this is a BorderImage.
    pub border: Option<Border>,
    /// Set, this is an AnimatedImage: a GIF -- or an animated AVIF, in an app that asked
    /// for them -- played.
    pub animated: Option<Animated>,

    /// pixel size when last measured
    measured_px: Size,
    data: Option<PictureId>,
    /// what is named has not been looked at yet
    pending: bool,
    source: String,
    /// The `sourceSize` the picture was decoded at. A change after that decodes it again,
    /// as Image does.
    loaded: Option<(i32, i32)>,
    embed: Option<Embedded>,
    /// the source names a compiled icon: nothing to read or decode
    vector: Option<&'static VectorIcon>,
    built: Built,
    painted_w: f32,
    painted_h: f32,
    /// the texture make_mipmapped() was run on, in which generation and at which version
    mipped: (TextureId, i32, u32),
}

impl Image {
    /// A BorderImage: an Image drawn as nine pieces.
    pub fn border_image() -> Image {
        Image { border: Some(Default::default()), ..Image::default() }
    }
    /// An AnimatedImage: an Image that plays its frames.
    pub fn animated_image() -> Image {
        Image { animated: Some(Default::default()), ..Image::default() }
    }
}

impl Default for Image {
    fn default() -> Image {
        Image { tint: Color::new(0), fill_mode: FillMode::Stretch, h_align: Align::Center, v_align: Align::Center, mirror_h: false, mirror_v: false, source_clip: Rect::default(), source_w: 0.0, source_h: 0.0, asynchronous: false, smooth: true, mipmap: false, border: None, animated: None, measured_px: Size { w: -1.0, h: -1.0 }, data: None, pending: false, source: String::new(), loaded: None, embed: None, vector: None, built: Built::default(), painted_w: 0.0, painted_h: 0.0, mipped: (0, -1, 0) }
    }
}

/// Where the picture goes inside the frame, and which part of it is shown. Both in the
/// frame's coordinates; `uv` is 0..1 of the texture.
struct Placed {
    bx: Rect,
    uv0: Vec2,
    uv1: Vec2,
    clip: bool,
}

/// How far into `room` something `size` long starts, by `al`, in whole dp as
/// it is placed: centred is half the room left, cut towards zero (an int), at the
/// end the room rounded up (ceil). On half a pixel the picture would be sampled between
/// its texels, and smeared.
fn image_offset(al: Align, room: f32, size: f32, scale: f32) -> f32 {
    let k = if scale > 0.0 { scale } else { 1.0 };
    match al {
        Align::Center => ((room - size) / k * 0.5).trunc() * k,
        Align::End => ((room - size) / k).ceil() * k,
        _ => 0.0,
    }
}

/// A float as the int DIL's `(int)` makes of it on x86: a value that does not fit, or is
/// not a number, is the smallest int (where `as` would give the nearest), so a count of
/// tiles too large to mean anything is negative and draws none, as in DIL.
fn f2i(f: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&f) { f as i32 } else { i32::MIN }
}

fn clip_of(r: Rect) -> ClipRect {
    ClipRect { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h }
}

impl Image {
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn painted_width(&self) -> f32 {
        self.painted_w
    }
    pub fn painted_height(&self) -> f32 {
        self.painted_h
    }
    fn tint_u32(&self) -> u32 {
        if self.tint.u32() & 0xFF00_0000 != 0 { self.tint.u32() } else { 0xFFFF_FFFF }
    }
    fn asked(&self) -> (i32, i32) {
        (if self.source_w > 0.0 { self.source_w as i32 } else { 0 }, if self.source_h > 0.0 { self.source_h as i32 } else { 0 })
    }

    /// The picture shown now, as the cache knows it: (status, width, height, reloading).
    fn state(&self) -> Option<(ImageStatus, i32, i32, bool)> {
        let t = self.data?;
        pictures::with(|p| p.get(t).map(|d| (d.status, d.width, d.height, d.reloading)))
    }

    /// Its pixel size, or 0x0 if nothing has loaded. In image pixels, not dp. (After
    /// `ensure_loaded`.)
    fn pixel_size(&self) -> Size {
        if let Some(v) = self.vector {
            return Size { w: v.width, h: v.height };
        }
        match self.state() {
            Some((status, w, h, reloading)) if status == ImageStatus::Ready || reloading => Size { w: w as f32, h: h as f32 },
            _ => Size::default(),
        }
    }

    /// The part of it that is shown, in its pixels: source_clip inside the picture, or all
    /// of it.
    fn shown_px(&self) -> Rect {
        let px = self.pixel_size();
        let sc = self.source_clip;
        if !(sc.w > 0.0 && sc.h > 0.0) {
            return Rect { x: 0.0, y: 0.0, w: px.w, h: px.h };
        }
        // clipRect is whole pixels, kept inside the picture
        let (x0, y0) = (sc.x.floor().max(0.0), sc.y.floor().max(0.0));
        let (x1, y1) = (px.w.min((sc.x + sc.w).floor()), px.h.min((sc.y + sc.h).floor()));
        if x1 <= x0 || y1 <= y0 {
            return Rect::default();
        }
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    fn place(&self, c: &Ctx, frame: Rect) -> Placed {
        let mut out = Placed { bx: frame, uv0: Vec2::new(0.0, 0.0), uv1: Vec2::new(1.0, 1.0), clip: false };
        let px = self.shown_px();
        if px.w <= 0.0 || px.h <= 0.0 || frame.w <= 0.0 || frame.h <= 0.0 {
            return out;
        }
        // the picture's own size on this screen: a pixel is a dp
        let (nw, nh) = (px.w * c.scale, px.h * c.scale);
        let align_x = |w: f32| frame.x + image_offset(self.h_align, frame.w, w, c.scale);
        let align_y = |h: f32| frame.y + image_offset(self.v_align, frame.h, h, c.scale);
        match self.fill_mode {
            FillMode::Stretch => {} // the whole frame, which out.bx already is
            FillMode::PreserveAspectFit => {
                let k = (frame.w / nw).min(frame.h / nh);
                out.bx = Rect { x: align_x(nw * k), y: align_y(nh * k), w: nw * k, h: nh * k };
            }
            FillMode::PreserveAspectCrop => {
                // Scaled to cover, then only the part that lands in the frame is asked for
                // -- so the texture is sampled inside its own edges rather than the
                // overflow being clipped away, which keeps it to one quad.
                let k = (frame.w / nw).max(frame.h / nh);
                let (fw, fh) = (frame.w / (nw * k), frame.h / (nh * k)); // of the picture
                let part = |a: Align, f: f32| match a {
                    Align::Start => 0.0,
                    Align::End => 1.0 - f,
                    _ => (1.0 - f) * 0.5,
                };
                let (ox, oy) = (part(self.h_align, fw), part(self.v_align, fh));
                out.uv0 = Vec2::new(ox, oy);
                out.uv1 = Vec2::new(ox + fw, oy + fh);
            }
            FillMode::Pad => {
                // At its own size where the alignment puts it. Along a side the box is
                // shorter than, only the part inside the box is asked for, as
                // PreserveAspectCrop does: `mirror` then turns over what shows, not the
                // whole picture before the box cuts it.
                let (mut x, mut w, mut u0, mut u1) = (align_x(nw), nw, 0.0, 1.0);
                if nw > frame.w {
                    u0 = (frame.x - x) / nw;
                    u1 = u0 + frame.w / nw;
                    x = frame.x;
                    w = frame.w;
                }
                let (mut y, mut h, mut v0, mut v1) = (align_y(nh), nh, 0.0, 1.0);
                if nh > frame.h {
                    v0 = (frame.y - y) / nh;
                    v1 = v0 + frame.h / nh;
                    y = frame.y;
                    h = frame.h;
                }
                out.bx = Rect { x, y, w, h };
                out.uv0 = Vec2::new(u0, v0);
                out.uv1 = Vec2::new(u1, v1);
            }
            FillMode::Tile | FillMode::TileVertically | FillMode::TileHorizontally => out.clip = true,
        }
        // the shown part's fractions are the whole picture's for sourceClipRect
        let whole = self.pixel_size();
        if px.w != whole.w || px.h != whole.h {
            let u = |f: f32| (px.x + f * px.w) / whole.w;
            let v = |f: f32| (px.y + f * px.h) / whole.h;
            out.uv0 = Vec2::new(u(out.uv0.x), v(out.uv0.y));
            out.uv1 = Vec2::new(u(out.uv1.x), v(out.uv1.y));
        }
        if self.mirror_h {
            std::mem::swap(&mut out.uv0.x, &mut out.uv1.x);
        }
        if self.mirror_v {
            std::mem::swap(&mut out.uv0.y, &mut out.uv1.y);
        }
        out
    }

    /// `tex` drawn as the picture: the sampler `smooth` and `mipmap` ask for (mipmaps only
    /// when `mipmaps`), fillMode's tiles, the tint.
    fn paint_texture(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect, tex: TextureId, mipmaps: bool) {
        // `smooth: false` and `mipmap: true`: how the texture is sampled, for what this
        // paints. Mipmaps are made once per texture.
        let mut smp = if self.smooth { Sampler::Linear } else { Sampler::Nearest };
        if mipmaps && self.smooth && self.mipmap {
            // By its version too: a picture let go and another made can be given the same
            // name, with no mipmaps, and GL samples a texture that has none through a
            // mipmapping sampler as black.
            let now = (tex, gpu::generation(), texture_version(tex));
            if self.mipped != now {
                self.mipped = (if gpu::make_mipmapped(tex) { tex } else { 0 }, now.1, now.2);
            }
            if self.mipped.0 == tex {
                smp = Sampler::Mipmap;
            }
        }
        let sampled = smp != Sampler::Linear;
        if sampled {
            dl.set_sampler(smp);
        }
        self.paint_sampled(c, dl, frame, tex);
        if sampled {
            dl.set_sampler(Sampler::Linear);
        }
    }

    fn paint_sampled(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect, tex: TextureId) {
        let px = self.shown_px();
        let p = self.place(c, frame);
        let tint = self.tint_u32();
        let (tl, br) = (frame.tl(), frame.br());
        if matches!(self.fill_mode, FillMode::Tile | FillMode::TileVertically | FillMode::TileHorizontally) {
            let tw = if self.fill_mode == FillMode::TileVertically { frame.w } else { px.w * c.scale };
            let th = if self.fill_mode == FillMode::TileHorizontally { frame.h } else { px.h * c.scale };
            if tw <= 0.5 || th <= 0.5 {
                return;
            }
            // Where one tile sits, by the alignment along each axis that tiles: there is a
            // whole tile where the picture alone would go (centred by default), in whole
            // dp, and repeats it out from there.
            let mut ox = if self.fill_mode == FillMode::TileVertically { 0.0 } else { image_offset(self.h_align, frame.w, tw, c.scale) };
            let mut oy = if self.fill_mode == FillMode::TileHorizontally { 0.0 } else { image_offset(self.v_align, frame.h, th, c.scale) };
            // `mirror` turns over all that shows, not each tile where it lies: swap the
            // two ends of what the box shows of the tiling, so the tile the alignment
            // placed is as far from the other side. Each tile's own picture is turned by
            // `p`'s corners.
            if self.mirror_h && self.fill_mode != FillMode::TileVertically {
                ox = frame.w - ox - tw;
            }
            if self.mirror_v && self.fill_mode != FillMode::TileHorizontally {
                oy = frame.h - oy - th;
            }
            ox -= (ox / tw).ceil() * tw; // back to the tile at or before the edge
            oy -= (oy / th).ceil() * th;
            // Bounded: a one-pixel tile over a whole screen would be a hundred thousand
            // quads, and nobody meant that.
            let across = f2i(((frame.w - ox) / tw).ceil());
            let down = f2i(((frame.h - oy) / th).ceil());
            if across as i64 * down as i64 > 4096 {
                dl.add_image(tex, tl, br, p.uv0, p.uv1, tint);
                return;
            }
            dl.push_clip(clip_of(frame), true);
            for row in 0..down {
                for col in 0..across {
                    dl.add_image(tex, Vec2::new(frame.x + ox + col as f32 * tw, frame.y + oy + row as f32 * th), Vec2::new(frame.x + ox + (col + 1) as f32 * tw, frame.y + oy + (row + 1) as f32 * th), p.uv0, p.uv1, tint);
                }
            }
            dl.pop_clip();
            self.painted_w = frame.w / c.scale;
            self.painted_h = frame.h / c.scale;
            return;
        }
        if p.clip {
            dl.push_clip(clip_of(frame), true);
        }
        dl.add_image(tex, p.bx.tl(), p.bx.br(), p.uv0, p.uv1, tint);
        if p.clip {
            dl.pop_clip();
        }
        self.painted_w = (if p.clip { p.bx.w.min(frame.w) } else { p.bx.w }) / c.scale;
        self.painted_h = (if p.clip { p.bx.h.min(frame.h) } else { p.bx.h }) / c.scale;
    }

    fn paint_border(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect, tex: TextureId, b: Border) {
        // the part shown (sourceClipRect) is the picture the slices are cut from
        let px = self.shown_px();
        let whole = self.pixel_size();
        if px.w <= 0.0 || px.h <= 0.0 || frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        // `smooth: false`: unfiltered, as an Image's
        if !self.smooth {
            dl.set_sampler(Sampler::Nearest);
        }
        // the slices, in the picture's own pixels, so that two facing ones cannot together
        // be wider than the picture
        let (mut l, mut r, mut t, mut bt) = (b.left, b.right, b.top, b.bottom);
        if l + r > px.w {
            let k = px.w / (l + r);
            l *= k;
            r *= k;
        }
        if t + bt > px.h {
            let k = px.h / (t + bt);
            t *= k;
            bt *= k;
        }
        // and the corners cannot together be larger than the box they go in
        let (mut cl, mut cr, mut ct, mut cb) = (l * c.scale, r * c.scale, t * c.scale, bt * c.scale);
        if cl + cr > frame.w {
            let k = frame.w / (cl + cr);
            cl *= k;
            cr *= k;
        }
        if ct + cb > frame.h {
            let k = frame.h / (ct + cb);
            ct *= k;
            cb *= k;
        }
        let xs = [frame.x, frame.x + cl, frame.x + frame.w - cr, frame.x + frame.w];
        let ys = [frame.y, frame.y + ct, frame.y + frame.h - cb, frame.y + frame.h];
        let us = [px.x / whole.w, (px.x + l) / whole.w, (px.x + px.w - r) / whole.w, (px.x + px.w) / whole.w];
        let vs = [px.y / whole.h, (px.y + t) / whole.h, (px.y + px.h - bt) / whole.h, (px.y + px.h) / whole.h];
        // `mirror`: the whole nine-patch turned about the box's middle, as a node
        // mirrors its finished geometry -- the left slice lands on the right.
        // `mirrorVertically` the same, top for bottom.
        let (flip, flip_v) = (2.0 * frame.x + frame.w, 2.0 * frame.y + frame.h);
        let (mirror_h, mirror_v, scale) = (self.mirror_h, self.mirror_v, c.scale);
        // one piece: corners a..b of the box, a..b of the texture
        let piece = |dl: &mut DrawList, q: [f32; 8]| {
            let [mut ax, mut ay, mut bx, mut by, mut au, mut av, mut bu, mut bv] = q;
            if bx <= ax || by <= ay {
                return;
            }
            if mirror_h {
                (ax, bx) = (flip - bx, flip - ax);
                std::mem::swap(&mut au, &mut bu);
            }
            if mirror_v {
                (ay, by) = (flip_v - by, flip_v - ay);
                std::mem::swap(&mut av, &mut bv);
            }
            dl.add_image(tex, Vec2::new(ax, ay), Vec2::new(bx, by), Vec2::new(au, av), Vec2::new(bu, bv), 0xFFFF_FFFF);
        };
        // A side repeated rather than stretched: whole copies along it, the last one cut
        // short by a clip so nothing spills -- or, Round, each copy shrunk so that a whole
        // number of them fills it: ceil(side / copy).
        let run = |dl: &mut DrawList, q: [f32; 8], rep: [bool; 2], round: [bool; 2]| {
            let [ax, ay, bx, by, au, av, bu, bv] = q;
            if bx <= ax || by <= ay {
                return;
            }
            if !rep[0] && !rep[1] {
                piece(dl, q);
                return;
            }
            let mut tw = if rep[0] { (bu - au) * whole.w * scale } else { bx - ax };
            let mut th = if rep[1] { (bv - av) * whole.h * scale } else { by - ay };
            if round[0] && tw > 0.5 {
                tw = (bx - ax) / ((bx - ax) / tw - 1e-4).ceil().max(1.0);
            }
            if round[1] && th > 0.5 {
                th = (by - ay) / ((by - ay) / th - 1e-4).ceil().max(1.0);
            }
            if tw <= 0.5 || th <= 0.5 {
                piece(dl, q);
                return;
            }
            let across = f2i(((bx - ax) / tw).ceil());
            let down = f2i(((by - ay) / th).ceil());
            if across as i64 * down as i64 > 2048 {
                piece(dl, q);
                return;
            }
            dl.push_clip(ClipRect { x0: if mirror_h { flip - bx } else { ax }, y0: if mirror_v { flip_v - by } else { ay }, x1: if mirror_h { flip - ax } else { bx }, y1: if mirror_v { flip_v - ay } else { by } }, true);
            for y in 0..down {
                for x in 0..across {
                    piece(dl, [ax + x as f32 * tw, ay + y as f32 * th, ax + (x + 1) as f32 * tw, ay + (y + 1) as f32 * th, au, av, bu, bv]);
                }
            }
            dl.pop_clip();
        };
        let cell = |i: usize, j: usize| [xs[i], ys[j], xs[i + 1], ys[j + 1], us[i], vs[j], us[i + 1], vs[j + 1]];
        let (rx, ry) = (b.h_tile != TileMode::Stretch, b.v_tile != TileMode::Stretch);
        let (ox, oy) = (b.h_tile == TileMode::Round, b.v_tile == TileMode::Round);
        // the four corners, at their own size
        for (i, j) in [(0, 0), (2, 0), (0, 2), (2, 2)] {
            piece(dl, cell(i, j));
        }
        // the four edges, along their side
        run(dl, cell(1, 0), [rx, false], [ox, false]);
        run(dl, cell(1, 2), [rx, false], [ox, false]);
        run(dl, cell(0, 1), [false, ry], [false, oy]);
        run(dl, cell(2, 1), [false, ry], [false, oy]);
        // and the middle
        run(dl, cell(1, 1), [rx, ry], [ox, oy]);
        if !self.smooth {
            dl.set_sampler(Sampler::Linear);
        }
        self.painted_w = frame.w / c.scale;
        self.painted_h = frame.h / c.scale;
    }
}

impl Tree {
    /// Makes an Image (or, with `border` set, a BorderImage), in no container yet.
    pub fn create_image(&mut self, image: Image) -> ItemId {
        let payload = ImageId(self.images.insert(image));
        let id = self.create(Kind::Image(Container::default(), payload));
        self.watch_content(id); // a picture landing changes what it measures to
        self.watch_paint(id); // ...and what it draws: its texture is uploaded as it paints
        id
    }

    fn image_id(&self, id: ItemId) -> Option<ImageId> {
        match self.nodes.get(id.0)?.kind {
            Kind::Image(_, i) => Some(i),
            _ => None,
        }
    }

    /// The item's Image, when it is one.
    pub fn image(&self, id: ItemId) -> Option<&Image> {
        self.images.get(self.image_id(id)?.0)
    }

    /// ...to write its fields. `source` goes through [`Tree::set_image_source`].
    pub fn image_mut(&mut self, id: ItemId) -> Option<&mut Image> {
        let i = self.image_id(id)?;
        self.images.get_mut(i.0)
    }

    /// Points the Image at a picture, or at none, and keeps the picture's count of the
    /// Images showing it: pictures found while running are dropped when nobody shows them
    /// and the cache is over its budget. `t` comes already held for this Image (the
    /// cache's load functions hold it before they decode).
    fn image_bind(&mut self, id: ItemId, t: Option<PictureId>) {
        let Some(old) = self.image(id).map(|i| i.data) else { return };
        if t == old {
            // (the same picture found again: the one hold it has is enough)
            if let Some(t) = t {
                pictures::with(|p| p.release(t));
            }
            return;
        }
        // another picture, another size
        self.relayout(id);
        if let Some(old) = old {
            pictures::with(|p| p.release(old));
        }
        if let Some(i) = self.image_mut(id) {
            i.data = t;
        }
    }

    /// Reloads only when the path actually changes, so a binding that recomputes the same
    /// string every frame costs a string compare.
    pub fn set_image_source(&mut self, id: ItemId, path: &str) {
        let Some(i) = self.image(id) else { return };
        if path == i.source && (i.data.is_some() || i.vector.is_some() || i.pending || path.is_empty()) {
            return;
        }
        self.image_bind(id, None);
        if let Some(i) = self.image_mut(id) {
            i.source = path.to_string();
            i.embed = None; // a path replaces whatever was embedded
            i.vector = None;
            i.built = Built::default();
            i.pending = !path.is_empty();
        }
    }

    /// A literal source that names a compiled icon.
    pub fn set_image_vector(&mut self, id: ItemId, icon: &'static VectorIcon, name: &str) {
        self.image_bind(id, None);
        if let Some(i) = self.image_mut(id) {
            i.source = name.to_string();
            i.vector = Some(icon);
            i.built = Built::default();
            i.embed = None;
            i.pending = false;
        }
        self.relayout(id);
    }

    /// A literal source the compiler decoded at build time: its RGBA, in the binary.
    pub fn embed_image_rgba(&mut self, id: ItemId, key: &str, rgba: &'static [u8], width: i32, height: i32) {
        self.image_embed(id, Embedded { key: key.to_string(), bytes: rgba, rgba: Some((width, height)) });
    }

    /// A literal source the compiler put in the binary as the file holds it.
    pub fn embed_image_bytes(&mut self, id: ItemId, key: &str, bytes: &'static [u8]) {
        self.image_embed(id, Embedded { key: key.to_string(), bytes, rgba: None });
    }

    fn image_embed(&mut self, id: ItemId, e: Embedded) {
        self.image_bind(id, None);
        if let Some(i) = self.image_mut(id) {
            i.embed = Some(e);
            i.vector = None;
            i.pending = true;
        }
    }

    /// Reads and decodes what `source` names, if that has not happened yet.
    ///
    /// Deferred rather than done as the source is written because a screen writes its
    /// properties in the order they are written in the file: `sourceSize` after `source`
    /// would otherwise arrive after the picture had already been decoded at its full size.
    /// By the time anything asks how big the picture is -- measuring, painting -- every
    /// property for the frame is in.
    fn image_ensure_loaded(&mut self, id: ItemId) {
        let Some(i) = self.image(id) else { return };
        let asked = i.asked();
        if !i.pending {
            // loaded already: again only when `sourceSize` moved since
            if i.vector.is_some() || i.loaded.is_none() || (i.source.is_empty() && i.embed.is_none()) || i.loaded == Some(asked) {
                return;
            }
            self.image_bind(id, None);
        }
        // a name that an icon was compiled under
        let icon = self.image(id).filter(|i| i.embed.is_none()).and_then(|i| crate::icons::find_vector_icon(&self.icons, &i.source));
        let Some(i) = self.image_mut(id) else { return };
        i.pending = false;
        i.loaded = Some(asked);
        if icon.is_some() {
            i.vector = icon;
            return;
        }
        let (mw, mh) = asked;
        let (embed, source, asynchronous) = (i.embed.clone(), i.source.clone(), i.asynchronous);
        // whether every frame of an animation is wanted, or only the first: an Image shows
        // a still, an AnimatedImage plays it
        let frames = i.animated.is_some();
        let t = if let Some(e) = embed {
            Some(pictures::with(|p| p.load_embedded(&e.key, e.bytes, e.rgba, mw, mh, frames, asynchronous)))
        } else if source.is_empty() {
            None
        } else {
            Some(pictures::with(|p| p.load_source(&LoadAsk { source: &source, mw, mh, frames, asynchronous })))
        };
        self.image_bind(id, t);
    }

    /// Takes a decode the worker has finished. tick() does it for an Image on screen;
    /// status does it too, so an Image kept hidden until it is Ready still gets there, as
    /// an Image loads whether or not it is visible.
    fn image_collect(&mut self, id: ItemId) {
        self.image_ensure_loaded(id);
        let Some(t) = self.image(id).and_then(|i| i.data) else { return };
        let mut wants_frame = false;
        pictures::with(|p| p.collect(t, &mut wants_frame));
        if wants_frame {
            self.want_next_frame();
        }
    }

    /// What the picture is doing: Image.status.
    pub fn image_status(&mut self, id: ItemId) -> ImageStatus {
        self.image_collect(id);
        if self.image(id).is_some_and(|i| i.vector.is_some()) {
            return ImageStatus::Ready;
        }
        match self.image(id).and_then(|i| i.state()) {
            // decoded again after the context went: still the picture it was
            Some((_, _, _, true)) => ImageStatus::Ready,
            Some((status, ..)) => status,
            None => ImageStatus::Null,
        }
    }

    /// The picture's own size, in its pixels (sourceSize as read back): 0 x 0 while
    /// nothing has loaded.
    pub fn image_natural_size(&mut self, id: ItemId) -> Size {
        self.image_ensure_loaded(id);
        self.image(id).map_or(Size::default(), |i| i.pixel_size())
    }

    pub(crate) fn image_content_changed(&mut self, id: ItemId) -> bool {
        self.image_ensure_loaded(id);
        self.image(id).is_some_and(|i| {
            let px = i.shown_px();
            px.w != i.measured_px.w || px.h != i.measured_px.h
        })
    }

    pub(crate) fn image_tick(&mut self, id: ItemId) {
        // The frame is where the graphics context is known to be current, and where
        // pictures whose decode outlived their Image are looked for.
        pictures::with(|p| {
            p.flush_doomed();
            p.sweep();
        });
        self.image_collect(id);
    }

    /// An AnimatedImage's own step, after what it holds has ticked (DIL's order).
    pub(crate) fn image_tick_after(&mut self, id: ItemId, c: &Ctx) {
        if self.image(id).is_some_and(|i| i.animated.is_some()) {
            self.animated_tick(id, c);
        }
    }

    /// How many frames an AnimatedImage's picture has: 0 while nothing is loaded, 1 for a
    /// still.
    pub fn image_frame_count(&mut self, id: ItemId) -> i32 {
        self.image_ensure_loaded(id);
        self.image(id).and_then(|i| i.data).map_or(0, |t| pictures::with(|p| p.frame_count(t)))
    }

    /// AnimatedImage.currentFrame written: that frame, as soon as the worker has it.
    pub fn set_image_current_frame(&mut self, id: ItemId, i: i32) {
        let n = self.image_frame_count(id);
        if n <= 0 {
            return;
        }
        if let Some(a) = self.image_mut(id).and_then(|im| im.animated.as_mut()) {
            a.frame = i.clamp(0, n - 1);
            a.due = -1.0;
        }
    }

    fn animated_tick(&mut self, id: ItemId, c: &Ctx) {
        let n = self.image_frame_count(id);
        let Some(im) = self.image_mut(id) else { return };
        let data = im.data;
        let Some(a) = im.animated.as_mut() else { return };
        let mut next_frame = false;
        let mut frame_at: Option<f64> = None;
        pictures::with(|p| {
            let anim = data.filter(|&t| n > 1 && p.get(t).is_some_and(|d| d.anim.is_some()));
            let Some(t) = anim else {
                if let Some(old) = a.player.take() {
                    p.let_go(old);
                }
                a.frame = 0;
                return;
            };
            if a.frame >= n {
                a.frame = 0;
            }
            // a reader of its own over the picture's file, made again if the picture it was
            // made for is not the one shown any more
            if a.player.as_ref().is_some_and(|pl| !p.player_fits(pl, t))
                && let Some(old) = a.player.take()
            {
                p.let_go(old);
            }
            if a.player.is_none() {
                a.player = p.open_player(t);
            }
            let Some(pl) = a.player.as_mut() else { return };
            if pl.busy() {
                // looked at again when the worker is done, which wakes the host -- or, for a
                // host that cannot be woken, in the frame straight after this
                next_frame = !pictures::host_wakes();
                return;
            }
            if let Some(first) = pl.failure() {
                if let Some(why) = first {
                    rdil_core::log::error("dil", &format!("{}: {why}", p.key(t)));
                }
                return;
            }
            let have = pl.have();
            // What is on screen: the player's texture once it has one up, the picture's own
            // first frame before that (or after the texture was lost).
            let showing = if pl.texture().is_some() { pl.shown() } else { 0 };
            if showing != a.frame {
                // asked for a frame (currentFrame was set), or the texture went with the
                // graphics context: that frame, as soon as the worker has it
                if have == a.frame {
                    p.upload_player(pl);
                    a.due = -1.0;
                } else {
                    pl.request(a.frame);
                    return;
                }
            }
            if !a.playing || a.paused {
                return;
            }
            if a.due < 0.0 {
                a.due = c.time + p.frame_delay(t, a.frame) as f64 / 1000.0;
            }
            let next = (a.frame + 1) % n;
            if have != next {
                // the frame after the one shown, read while this one is up
                pl.request(next);
                frame_at = Some(a.due);
                return;
            }
            // One frame at a time, however long the app was away: a GIF that was not drawn
            // for a second should not race through fifty frames catching up.
            if c.time >= a.due {
                p.upload_player(pl);
                a.frame = next;
                a.due = c.time + p.frame_delay(t, a.frame) as f64 / 1000.0;
                pl.request((a.frame + 1) % n);
            }
            frame_at = Some(a.due);
        });
        if next_frame {
            self.want_next_frame();
        }
        if let Some(at) = frame_at {
            self.want_frame_at(at);
        }
    }

    pub(crate) fn image_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        self.image_ensure_loaded(id);
        let Some((w_mode, h_mode)) = self.nodes.get(id.0).map(|n| (n.w_mode, n.h_mode)) else { return Size::default() };
        let Some(i) = self.image_mut(id) else { return Size::default() };
        // a pixel is a dp: the image covers the same fraction of every screen, and a
        // denser one simply draws it into more physical pixels
        let px = i.shown_px();
        i.measured_px = Size { w: px.w, h: px.h };
        let mut s = Size { w: px.w * c.scale, h: px.h * c.scale };
        // (its own size, as an Image has, though a BorderImage is meant to be given one)
        if i.border.is_some() {
            return s;
        }
        // PreserveAspectFit with one side given and the other left to the picture: a side
        // given smaller than the picture's makes the other as small, in proportion -- what
        // The implicit size is there. Given larger, the picture is not enlarged,
        // and the other side stays its own.
        if i.fill_mode == FillMode::PreserveAspectFit && s.w > 0.0 && s.h > 0.0 {
            let w_given = w_mode != SizeMode::Content && bounded(con.max_w);
            let h_given = h_mode != SizeMode::Content && bounded(con.max_h);
            if w_given && !h_given && con.max_w < s.w {
                s.h = s.h * con.max_w / s.w;
            } else if h_given && !w_given && con.max_h < s.h {
                s.w = s.w * con.max_h / s.h;
            }
        }
        s
    }

    /// The texture to draw this frame, uploading or re-uploading as needed.
    pub(crate) fn image_ready_texture(&mut self, id: ItemId) -> TextureId {
        self.image_ensure_loaded(id);
        let Some(i) = self.image(id) else { return 0 };
        let (Some(t), Some((status, w, ..))) = (i.data, i.state()) else { return 0 };
        if status != ImageStatus::Ready || w <= 0 {
            return 0;
        }
        let serial = self.frame_serial();
        pictures::with(|p| p.texture_of(t, serial))
    }

    /// What it draws beyond its fields: which picture, how far along it is, and the
    /// texture it was given -- a picture landing or uploading draws anew.
    pub(crate) fn image_paint_sig(&self, id: ItemId) -> u64 {
        let Some(i) = self.image(id) else { return 0 };
        let mut h = paint_mix(0, i.data.map_or(0, |t| t.bits()));
        h = paint_mix(h, i.vector.map_or(0, |v| std::ptr::from_ref(v) as usize as u64));
        h = paint_mix(h, i.pending as u64);
        if let Some(t) = i.data {
            let serial = self.frame_serial();
            pictures::with(|p| {
                if let Some(d) = p.get(t) {
                    h = paint_mix(h, d.status as u64);
                    h = paint_mix(h, d.id as u64);
                    h = paint_mix(h, d.generation as u32 as u64);
                    // waiting its turn to upload: different every frame, so it is painted
                    // (and asks again) until it has its texture
                    if d.upload_wait {
                        h = paint_mix(h, serial);
                    }
                }
            });
        }
        // The picture and which frame of it: a playing animation draws anew when its frame
        // moves (and uploads it as it paints), not on every frame of the screen.
        if let Some(a) = &i.animated {
            h = paint_mix(h, a.frame as u64);
        }
        h
    }

    pub(crate) fn image_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get(id.0) else { return };
        let frame = n.frame;
        let border = cx.tree.image(id).and_then(|i| i.border);
        if let Some(b) = border {
            // (DIL's BorderImage paints the nine pieces and nothing it holds)
            let tex = cx.tree.image_ready_texture(id);
            if tex != 0 && let Some(i) = cx.tree.image_mut(id) {
                i.paint_border(c, dl, frame, tex, b);
            }
            return;
        }
        if cx.tree.image(id).is_some_and(|i| i.animated.is_some()) {
            // (DIL's AnimatedImage paints its frame and nothing it holds.) The player's
            // texture once it has a frame up, the picture's own first frame before that.
            // No mipmaps: the texture is written again with every frame.
            let own = cx.tree.image(id).and_then(|i| i.animated.as_ref()).and_then(|a| a.player.as_ref()).and_then(|pl| pl.texture());
            let tex = match own {
                Some(tex) => tex,
                None => cx.tree.image_ready_texture(id),
            };
            if tex != 0 && let Some(i) = cx.tree.image_mut(id) {
                i.paint_texture(c, dl, frame, tex, false);
            }
            return;
        }
        // What it holds over the picture -- but one with a negative z under it
        // draws it (a Panel draws nothing of its own here).
        let below = cx.tree.any_below(id);
        if below {
            Tree::paint_kids(cx, id, c, dl, ZPass::Below, &mut *d);
        }
        let tex = cx.tree.image_ready_texture(id);
        if cx.tree.image(id).is_some_and(|i| i.vector.is_some()) {
            cx.tree.image_paint_vector(id, c, dl, frame);
        } else if tex != 0 && let Some(i) = cx.tree.image_mut(id) {
            i.paint_texture(c, dl, frame, tex, true);
        }
        Tree::paint_kids(cx, id, c, dl, if below { ZPass::Above } else { ZPass::All }, &mut *d);
    }

    fn image_paint_vector(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList, frame: Rect) {
        let Some(i) = self.image_mut(id) else { return };
        let Some(icon) = i.vector else { return };
        let p = i.place(c, frame);
        // Where the whole icon would land: `place` says which part of it the box shows,
        // as a fraction, and Crop shows less than all of it.
        let (x0, x1) = (p.uv0.x.min(p.uv1.x), p.uv0.x.max(p.uv1.x));
        let (y0, y1) = (p.uv0.y.min(p.uv1.y), p.uv0.y.max(p.uv1.y));
        if x1 - x0 <= 0.0001 || y1 - y0 <= 0.0001 || p.bx.w <= 0.0 || p.bx.h <= 0.0 {
            return;
        }
        let full = Rect { x: p.bx.x - x0 * p.bx.w / (x1 - x0), y: p.bx.y - y0 * p.bx.h / (y1 - y0), w: p.bx.w / (x1 - x0), h: p.bx.h / (y1 - y0) };
        let crop = p.clip || x1 - x0 < 0.999 || y1 - y0 < 0.999;
        let mirror = p.uv0.x > p.uv1.x;
        let tint = if i.tint.u32() & 0xFF00_0000 != 0 { i.tint.u32() } else { 0 };
        let mut built = std::mem::take(&mut i.built);
        i.painted_w = (if crop { p.bx.w.min(frame.w) } else { p.bx.w }) / c.scale;
        i.painted_h = (if crop { p.bx.h.min(frame.h) } else { p.bx.h }) / c.scale;
        if crop {
            dl.push_clip(clip_of(frame), true);
        }
        crate::icons::paint_icon(self, dl, icon, full, mirror, tint, &mut built);
        if crop {
            dl.pop_clip();
        }
        if let Some(i) = self.image_mut(id) {
            i.built = built;
        }
    }

    /// The tree going away: every Image in it lets go of its picture, as each would if it
    /// were destroyed.
    pub(crate) fn images_forget_all(&mut self) {
        let held: Vec<PictureId> = self.images.iter().filter_map(|(_, i)| i.data).collect();
        let players: Vec<FramePlayer> = self.images.iter_mut().filter_map(|(_, i)| i.animated.as_mut().and_then(|a| a.player.take())).collect();
        self.images.clear();
        pictures::with(|p| {
            for pl in players {
                p.let_go(pl);
            }
            for t in held {
                p.release(t);
            }
        });
    }

    pub(crate) fn image_forget(&mut self, id: ItemId) {
        // what held it may be gone already; nothing is told it changed
        if let Some(i) = self.image_id(id)
            && let Some(mut img) = self.images.remove(i.0)
        {
            pictures::with(|p| {
                if let Some(pl) = img.animated.as_mut().and_then(|a| a.player.take()) {
                    p.let_go(pl);
                }
                if let Some(t) = img.data {
                    p.release(t);
                }
            });
        }
    }
}
