//! WebP (dil_webp.cpp): the RIFF container and the pictures' headers, which is what rdilc
//! asks of one (webp_info), always here; and with the `image-webp` feature (DIL's
//! IMAGE_WEBP) the decoders: lossy (VP8 key frames), lossless (VP8L), lossy with an alpha
//! plane (ALPH, raw or VP8L-compressed, every filter), and the extended format's animations
//! (ANMF: frame offsets, blending, disposal). Pixels come out as libwebp makes them -- the
//! same fancy chroma upsampling and fixed-point YUV-to-RGB, the same blending -- so a picture
//! looks here exactly as in DIL and in a browser.

/// The largest canvas a WebP may name (256 MB of RGBA).
const MAX_PIXELS: u64 = 64 * 1024 * 1024;

fn le16(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8)
}
fn le24(p: &[u8]) -> u32 {
    le16(p) | ((p[2] as u32) << 16)
}
fn le32(p: &[u8]) -> u32 {
    le24(p) | ((p[3] as u32) << 24)
}

/// One picture's bitstream: VP8 or VP8L, with VP8's alpha plane if it has one (offsets
/// into the file).
#[derive(Clone, Copy, Debug, Default)]
pub struct Image {
    pub bits: usize,
    pub bits_len: usize,
    pub lossless: bool,
    pub alph: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub duration: i32,
    /// over what is there, rather than replacing it
    pub blend: bool,
    /// its rectangle cleared once it has been shown
    pub dispose_bg: bool,
    pub has_alpha: bool,
    pub image: Image,
}

impl Default for Frame {
    fn default() -> Self {
        Frame { x: 0, y: 0, w: 0, h: 0, duration: 0, blend: true, dispose_bg: false, has_alpha: false, image: Image::default() }
    }
}

#[derive(Debug, Default)]
pub struct Container {
    pub width: i32,
    pub height: i32,
    pub animated: bool,
    pub frames: Vec<Frame>,
}

/// A VP8 (lossy) key frame's size.
fn lossy_size_of(d: &[u8]) -> Option<(i32, i32)> {
    if d.len() < 10 || d[0] & 1 != 0 || d[3] != 0x9D || d[4] != 0x01 || d[5] != 0x2A {
        return None;
    }
    let (w, h) = ((le16(&d[6..]) & 0x3FFF) as i32, (le16(&d[8..]) & 0x3FFF) as i32);
    (w > 0 && h > 0).then_some((w, h))
}

/// The picture's size and whether it has alpha.
fn image_size(data: &[u8], im: &Image) -> Option<(i32, i32, bool)> {
    let d = &data[im.bits..im.bits + im.bits_len];
    if im.lossless {
        if d.len() < 5 || d[0] != 0x2F {
            return None;
        }
        let v = le32(&d[1..]);
        let (w, h) = ((v & 0x3FFF) as i32 + 1, ((v >> 14) & 0x3FFF) as i32 + 1);
        return ((v >> 29) == 0).then_some((w, h, (v >> 28) & 1 != 0));
    }
    lossy_size_of(d).map(|(w, h)| (w, h, im.alph.is_some()))
}

/// The chunks from `p` to `end` that make one picture: an optional ALPH, then VP8 or VP8L;
/// anything else is skipped.
fn find_image(data: &[u8], mut p: usize, end: usize, im: &mut Image) -> bool {
    while end - p >= 8 {
        let n = le32(&data[p + 4..]) as usize;
        let body = p + 8;
        if end - body < n {
            return false;
        }
        let tag = &data[p..p + 4];
        if tag == b"ALPH" {
            if im.alph.is_none() {
                im.alph = Some((body, n));
            }
        } else if tag == b"VP8 " || tag == b"VP8L" {
            im.bits = body;
            im.bits_len = n;
            im.lossless = tag[3] == b'L';
            if im.lossless {
                im.alph = None;
            }
            return true;
        }
        let step = 8 + n + (n & 1);
        if end - p < step {
            break;
        }
        p += step;
    }
    false
}

pub fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

pub fn parse(data: &[u8]) -> Result<Container, String> {
    if !is_webp(data) {
        return Err("not a WebP".into());
    }
    let mut c = Container::default();
    let riff = le32(&data[4..]) as usize + 8;
    let end = data.len().min(riff); // anything after the RIFF is not ours
    let mut p = 12;
    if end < p + 8 {
        return Err("a WebP cut short".into());
    }

    if &data[p..p + 4] != b"VP8X" {
        // The simple format: one picture, nothing else.
        let mut f = Frame::default();
        if !find_image(data, p, end, &mut f.image) {
            return Err("a WebP with no picture in it".into());
        }
        f.image.alph = None; // only the extended format may carry one
        let Some((w, h, a)) = image_size(data, &f.image) else {
            return Err("a WebP picture with a header DIL cannot read".into());
        };
        (f.w, f.h, f.has_alpha) = (w, h, a);
        // The header allows 16384 x 16384: refused here, before a reader allocates the
        // canvas, as the VP8X path below does.
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err("a WebP too large to decode".into());
        }
        c.width = w;
        c.height = h;
        c.frames.push(f);
        return Ok(c);
    }

    if le32(&data[p + 4..]) < 10 || end - p < 18 {
        return Err("a WebP with a broken VP8X chunk".into());
    }
    let flags = data[p + 8];
    c.width = le24(&data[p + 12..]) as i32 + 1;
    c.height = le24(&data[p + 15..]) as i32 + 1;
    c.animated = flags & 0x02 != 0;
    // In 64 bits: the canvas's sides are 24-bit numbers (review 2026-11-05c).
    if c.width as u64 * c.height as u64 > MAX_PIXELS {
        return Err("a WebP too large to decode".into());
    }
    // Past the VP8X chunk, bounded first: its size is the file's word (review 2026-11-02h).
    {
        let n = le32(&data[p + 4..]) as usize;
        let avail = end - p - 8; // >= 10: checked above
        if n > avail || (n & 1) > avail - n {
            return Err("a WebP with a broken VP8X chunk".into());
        }
        p += 8 + n + (n & 1);
    }

    if !c.animated {
        let mut f = Frame::default();
        let size = if find_image(data, p, end, &mut f.image) { image_size(data, &f.image) } else { None };
        let Some((w, h, a)) = size else { return Err("a WebP with no picture in it".into()) };
        (f.w, f.h, f.has_alpha) = (w, h, a);
        if f.w != c.width || f.h != c.height {
            return Err("a WebP whose picture is not the size of its canvas".into());
        }
        c.frames.push(f);
        return Ok(c);
    }

    while end - p >= 8 {
        let n = le32(&data[p + 4..]) as usize;
        let body = p + 8;
        if end - body < n {
            return Err("a WebP animation cut short".into());
        }
        if &data[p..p + 4] == b"ANMF" {
            if n < 16 {
                return Err("a WebP animation frame with a broken header".into());
            }
            let b = &data[body..];
            let mut f = Frame {
                x: 2 * le24(b) as i32,
                y: 2 * le24(&b[3..]) as i32,
                w: le24(&b[6..]) as i32 + 1,
                h: le24(&b[9..]) as i32 + 1,
                duration: le24(&b[12..]) as i32,
                blend: b[15] & 0x02 == 0,
                dispose_bg: b[15] & 0x01 != 0,
                ..Frame::default()
            };
            let size = if find_image(data, body + 16, body + n, &mut f.image) { image_size(data, &f.image) } else { None };
            let Some((iw, ih, a)) = size else { return Err("a WebP animation frame with no picture in it".into()) };
            f.has_alpha = a;
            if iw != f.w || ih != f.h || f.x + f.w > c.width || f.y + f.h > c.height {
                return Err("a WebP animation frame that does not fit its canvas".into());
            }
            c.frames.push(f);
        }
        let step = 8 + n + (n & 1);
        if end - p < step {
            break;
        }
        p += step;
    }
    if c.frames.is_empty() {
        return Err("a WebP animation with no frames".into());
    }
    Ok(c)
}

/// A WebP's size and frame count, read from its headers alone.
#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub width: i32,
    pub height: i32,
    pub frames: i32,
}

pub fn webp_info(data: &[u8]) -> Result<Info, String> {
    let c = parse(data)?;
    Ok(Info { width: c.width, height: c.height, frames: c.frames.len() as i32 })
}

/// One picture into RGBA, `w * h * 4` bytes, straight (not premultiplied).
#[cfg(feature = "image-webp")]
fn decode_image(data: &[u8], im: &Image, w: i32, h: i32, rgba: &mut Vec<u8>) -> Result<(), String> {
    rgba.clear();
    rgba.resize(w as usize * h as usize * 4, 0);
    let bits = &data[im.bits..im.bits + im.bits_len];
    if im.lossless {
        let (argb, lw, lh, _) = crate::webp_lossless::decode(bits)?;
        if lw != w || lh != h {
            return Err("a WebP picture that is not the size it says".into());
        }
        for (o, v) in rgba.chunks_exact_mut(4).zip(argb) {
            o.copy_from_slice(&[(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8]);
        }
        return Ok(());
    }
    let p = crate::webp_lossy::decode(bits)?;
    if p.width != w || p.height != h {
        return Err("a WebP picture that is not the size it says".into());
    }
    crate::webp_lossy::planes_to_rgba(&p, rgba, w as usize * 4);
    match im.alph {
        Some((at, n)) => {
            let alpha = crate::webp_lossy::decode_alpha(&data[at..at + n], w, h)?;
            for (o, a) in rgba.chunks_exact_mut(4).zip(alpha) {
                o[3] = a;
            }
        }
        None => {
            for o in rgba.chunks_exact_mut(4) {
                o[3] = 255;
            }
        }
    }
    Ok(())
}

/// libwebp's blend of a straight-alpha pixel over another.
#[cfg(feature = "image-webp")]
fn blend_px(src: u32, dst: u32) -> u32 {
    let src_a = src >> 24;
    if src_a == 0 {
        return dst;
    }
    let dst_a = dst >> 24;
    let dst_factor_a = (dst_a * (256 - src_a)) >> 8;
    let blend_a = src_a + dst_factor_a;
    let scale = (1u32 << 24) / blend_a;
    let mut out = blend_a << 24;
    for s in (0..24).step_by(8) {
        let (sc, dc) = ((src >> s) & 0xff, (dst >> s) & 0xff);
        let v = ((sc * src_a + dc * dst_factor_a) * scale) >> 24;
        out |= (v & 0xff) << s;
    }
    out
}

#[cfg(feature = "image-webp")]
fn load_px(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// An animation, composed the way libwebp's WebPAnimDecoder composes it (a still is one
/// frame).
#[cfg(feature = "image-webp")]
pub struct WebpReader<D: AsRef<[u8]>> {
    st: crate::frames::FrameState,
    data: D,
    c: Container,
    frame: Vec<u8>,
    prev: i32,
    prev_key: bool,
}

#[cfg(feature = "image-webp")]
impl<D: AsRef<[u8]>> WebpReader<D> {
    pub fn open(data: D) -> Result<WebpReader<D>, String> {
        let c = parse(data.as_ref())?;
        let st = crate::frames::FrameState {
            width: c.width,
            height: c.height,
            delays: c.frames.iter().map(|f| crate::frames::shown_delay_ms(f.duration)).collect(),
            canvas: Vec::new(),
            index: -1,
        };
        Ok(WebpReader { st, data, c, frame: Vec::new(), prev: -1, prev_key: false })
    }

    fn is_key(&self, i: usize) -> bool {
        if i == 0 {
            return true;
        }
        let f = &self.c.frames[i];
        let p = &self.c.frames[self.prev as usize];
        let full = f.w == self.st.width && f.h == self.st.height;
        if (!f.has_alpha || !f.blend) && full {
            return true;
        }
        p.dispose_bg && ((p.w == self.st.width && p.h == self.st.height) || self.prev_key)
    }
}

#[cfg(feature = "image-webp")]
impl<D: AsRef<[u8]>> crate::frames::FrameReader for WebpReader<D> {
    fn state(&self) -> &crate::frames::FrameState {
        &self.st
    }

    fn next(&mut self) -> Result<(), String> {
        let n = self.c.frames.len() as i32;
        let i = if self.st.index + 1 >= n { 0 } else { self.st.index + 1 };
        if i == 0 {
            self.prev = -1;
            self.prev_key = false;
        }
        let i = i as usize;
        let width = self.st.width as usize;
        let pixels = width * self.st.height as usize;
        if self.st.canvas.len() != pixels * 4 {
            self.st.canvas = vec![0; pixels * 4];
        }
        let key = self.is_key(i);
        if key {
            self.st.canvas.fill(0);
        } else if self.prev >= 0 && self.c.frames[self.prev as usize].dispose_bg {
            // What the frame before asked for once it had been shown.
            let p = self.c.frames[self.prev as usize];
            for y in 0..p.h as usize {
                let at = ((p.y as usize + y) * width + p.x as usize) * 4;
                self.st.canvas[at..at + p.w as usize * 4].fill(0);
            }
        }
        let f = self.c.frames[i];
        decode_image(self.data.as_ref(), &f.image, f.w, f.h, &mut self.frame)?;

        let blend = i > 0 && f.blend && !key;
        let p = if self.prev >= 0 { Some(self.c.frames[self.prev as usize]) } else { None };
        let fw = f.w as usize;
        for y in 0..f.h as usize {
            let cy = f.y as usize + y;
            let src = &self.frame[y * fw * 4..(y + 1) * fw * 4];
            let at = (cy * width + f.x as usize) * 4;
            let dst = &mut self.st.canvas[at..at + fw * 4];
            if !blend {
                dst.copy_from_slice(src);
                continue;
            }
            // After a frame cleared to the background, what lies inside its rectangle is
            // transparent and taken as it is, unblended.
            let skip_prev = p.is_some_and(|p| p.dispose_bg && cy as i32 >= p.y && (cy as i32) < p.y + p.h);
            for x in 0..fw {
                let cx = (f.x as usize + x) as i32;
                let mut s = load_px(&src[x * 4..]);
                let inside = skip_prev && p.is_some_and(|p| cx >= p.x && cx < p.x + p.w);
                if !inside && (s >> 24) != 0xff {
                    s = blend_px(s, load_px(&dst[x * 4..]));
                }
                dst[x * 4..x * 4 + 4].copy_from_slice(&s.to_le_bytes());
            }
        }
        self.prev_key = key;
        self.prev = i as i32;
        self.st.index = i as i32;
        Ok(())
    }

    fn rewind(&mut self) {
        self.st.index = -1;
        self.prev = -1;
        self.prev_key = false;
    }
}

/// The picture, RGBA, or an animation's first frame: (rgba, width, height).
#[cfg(feature = "image-webp")]
pub fn decode_webp(data: &[u8]) -> Result<crate::png::Decoded, String> {
    use crate::frames::FrameReader;
    // The first frame is a key frame: copied over a cleared canvas. One that covers the
    // canvas is the picture, so it is decoded straight into the result without a canvas.
    let c = parse(data)?;
    let f = c.frames[0];
    if f.x == 0 && f.y == 0 && f.w == c.width && f.h == c.height {
        let mut rgba = Vec::new();
        decode_image(data, &f.image, f.w, f.h, &mut rgba)?;
        return Ok(crate::png::Decoded { rgba, width: c.width, height: c.height });
    }
    let mut r = WebpReader::open(data)?;
    r.next()?;
    let (w, h) = (r.width(), r.height());
    Ok(crate::png::Decoded { rgba: r.canvas()[..w as usize * h as usize * 4].to_vec(), width: w, height: h })
}

/// The frames one at a time (a still is one frame); the reader borrows `data`.
#[cfg(feature = "image-webp")]
pub fn open_webp(data: &[u8]) -> Result<Box<dyn crate::frames::FrameReader + '_>, String> {
    Ok(Box::new(WebpReader::open(data)?))
}

/// ...over bytes the reader holds itself: it may outlive the caller, and move to another
/// thread.
#[cfg(feature = "image-webp")]
pub fn open_webp_owned(data: crate::frames::Bytes) -> Result<Box<dyn crate::frames::FrameReader + Send>, String> {
    Ok(Box::new(WebpReader::open(data)?))
}
