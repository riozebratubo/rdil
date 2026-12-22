//! GIF (dil_gif.cpp).
//!
//! The file is a canvas size, a palette, and a list of blocks: an image descriptor with
//! LZW-coded indices, or an extension. A graphic control extension before an image says how
//! long to hold it, which index is transparent, and what to do with the area afterwards --
//! leave it, clear it to the background, or put back what was underneath. Every frame comes
//! out as the whole canvas, already composed.

use crate::frames::{FrameReader, FrameState, shown_delay_ms};

const MAX_CODES: usize = 4096;
/// A guard on how much a file may ask for: a canvas and a frame count whose product is more
/// than this is refused rather than allocated.
const MAX_PIXELS: usize = 32 * 1024 * 1024; // 128 MB of RGBA

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
    bad: bool,
}

impl Reader<'_> {
    fn has(&self, n: usize) -> bool {
        self.d.len() - self.p >= n
    }
    fn u8(&mut self) -> u8 {
        if self.p >= self.d.len() {
            self.bad = true;
            return 0;
        }
        self.p += 1;
        self.d[self.p - 1]
    }
    fn u16(&mut self) -> u16 {
        let (a, b) = (self.u8(), self.u8());
        a as u16 | ((b as u16) << 8)
    }
}

#[derive(Clone, Copy, Default)]
struct Colour {
    r: u8,
    g: u8,
    b: u8,
}

/// The sub-block chain an extension or an image's data is written as: a length byte, that
/// many bytes, and so on until a zero length.
fn gather(r: &mut Reader, out: &mut Vec<u8>) -> bool {
    loop {
        let n = r.u8() as usize;
        if r.bad {
            return false;
        }
        if n == 0 {
            return true;
        }
        if !r.has(n) {
            return false;
        }
        out.extend_from_slice(&r.d[r.p..r.p + n]);
        r.p += n;
    }
}

fn skip_blocks(r: &mut Reader) -> bool {
    loop {
        let n = r.u8() as usize;
        if r.bad {
            return false;
        }
        if n == 0 {
            return true;
        }
        if !r.has(n) {
            return false;
        }
        r.p += n;
    }
}

/// The dictionary LZW builds, kept by the reader from frame to frame.
struct LzwTables {
    prefix: [u16; MAX_CODES],
    suffix: [u8; MAX_CODES],
    first: [u8; MAX_CODES],
}

/// LZW, as GIF codes it: least significant bit first, a clear code that resets the
/// dictionary, and codes that grow a bit at a time up to twelve.
fn lzw(input: &[u8], min_code_size: i32, out: &mut Vec<u8>, want: usize, t: &mut LzwTables) -> bool {
    if !(1..=8).contains(&min_code_size) {
        return false;
    }
    let clear_code = 1usize << min_code_size;
    let end_code = clear_code + 1;
    // Only the roots need setting: a code past them is read only once it has been made.
    for i in 0..clear_code {
        t.suffix[i] = i as u8;
        t.first[i] = i as u8;
    }
    let mut next_code = end_code + 1;
    let mut code_size = min_code_size as u32 + 1;
    let mut prev: Option<usize> = None;
    let (mut bits, mut have, mut at) = (0u32, 0u32, 0usize);
    let mut stack = [0u8; MAX_CODES];
    out.clear();
    out.reserve(want);

    loop {
        while have < code_size {
            if at >= input.len() {
                // Ran out: what has been decoded stands, which is what every other decoder
                // does with a GIF whose last block is short.
                out.resize(want, 0);
                return true;
            }
            bits |= (input[at] as u32) << have;
            at += 1;
            have += 8;
        }
        let code = (bits & ((1u32 << code_size) - 1)) as usize;
        bits >>= code_size;
        have -= code_size;

        if code == clear_code {
            next_code = end_code + 1;
            code_size = min_code_size as u32 + 1;
            prev = None;
            continue;
        }
        if code == end_code {
            break;
        }
        let mut c = code;
        let mut n = 0;
        if code > next_code {
            return false; // a code that was never made
        }
        if code == next_code {
            let Some(p) = prev else { return false };
            stack[n] = t.first[p];
            n += 1;
            c = p;
        }
        while c >= clear_code {
            if n >= MAX_CODES {
                return false; // a cycle in the dictionary
            }
            stack[n] = t.suffix[c];
            n += 1;
            c = t.prefix[c] as usize;
        }
        stack[n] = c as u8;
        n += 1;
        let head = c as u8;
        while n > 0 && out.len() < want {
            n -= 1;
            out.push(stack[n]);
        }
        if let Some(p) = prev
            && next_code < MAX_CODES
        {
            t.prefix[next_code] = p as u16;
            t.suffix[next_code] = head;
            t.first[next_code] = t.first[p];
            next_code += 1;
            if next_code == (1 << code_size) && code_size < 12 {
                code_size += 1;
            }
        }
        prev = Some(code);
        if out.len() >= want {
            break;
        }
    }
    out.resize(want, 0);
    true
}

/// The rows an interlaced GIF is written in: every eighth from 0, every eighth from 4,
/// every fourth from 2, every second from 1.
fn interlaced_row(i: i32, h: i32) -> i32 {
    const START: [i32; 4] = [0, 4, 2, 1];
    const STEP: [i32; 4] = [8, 8, 4, 2];
    let mut y = i;
    for pass in 0..4 {
        let rows = (h - START[pass] + STEP[pass] - 1) / STEP[pass];
        if y < rows {
            return START[pass] + y * STEP[pass];
        }
        y -= rows;
    }
    0
}

/// Where an image descriptor's data starts, and what its graphic control extension said.
#[derive(Clone, Copy)]
struct FrameIndex {
    /// the byte after the 0x2C
    at: usize,
    delay_ms: i32,
    transparent: i32,
    disposal: i32,
}

impl Default for FrameIndex {
    fn default() -> Self {
        FrameIndex { at: 0, delay_ms: 100, transparent: -1, disposal: 0 }
    }
}

pub struct GifReader<D: AsRef<[u8]>> {
    st: FrameState,
    /// the file: borrowed for a decode that ends with the call, owned for a reader that
    /// outlives it
    data: D,
    bg_index: i32,
    global: Vec<Colour>,
    frames: Vec<FrameIndex>,
    /// under the last frame, its rectangle only (disposal 3)
    saved: Vec<u8>,
    lzw_in: Vec<u8>,
    indices: Vec<u8>,
    lzw: Box<LzwTables>,
    last_disposal: i32,
    last_x: i32,
    last_y: i32,
    last_w: i32,
    last_h: i32,
    last_bg: [u8; 4],
}

impl<D: AsRef<[u8]>> GifReader<D> {
    /// Walks the file's blocks once: every frame is found and its sub-blocks checked, so a
    /// file cut short fails here rather than halfway through playing. `max_frames` greater
    /// than 0 stops after that many. Err("") for bytes that are not a GIF.
    fn open(data: D, max_frames: i32) -> Result<Self, String> {
        if !is_gif(data.as_ref()) {
            return Err(String::new());
        }
        let mut g = GifReader {
            st: FrameState { index: -1, ..FrameState::default() },
            data,
            bg_index: 0,
            global: Vec::new(),
            frames: Vec::new(),
            saved: Vec::new(),
            lzw_in: Vec::new(),
            indices: Vec::new(),
            lzw: Box::new(LzwTables { prefix: [0; MAX_CODES], suffix: [0; MAX_CODES], first: [0; MAX_CODES] }),
            last_disposal: 0,
            last_x: 0,
            last_y: 0,
            last_w: 0,
            last_h: 0,
            last_bg: [0; 4],
        };
        let mut r = Reader { d: g.data.as_ref(), p: 6, bad: false };
        g.st.width = r.u16() as i32;
        g.st.height = r.u16() as i32;
        let flags = r.u8();
        g.bg_index = r.u8() as i32;
        r.u8(); // pixel aspect ratio, which nothing has used in thirty years
        if g.st.width <= 0 || g.st.height <= 0 || r.bad {
            return Err("a GIF with no canvas".into());
        }
        if g.st.width as usize * g.st.height as usize > MAX_PIXELS {
            return Err("a GIF too large to decode".into());
        }
        if flags & 0x80 != 0 {
            let n = 2usize << (flags & 7);
            g.global = (0..n).map(|_| Colour { r: r.u8(), g: r.u8(), b: r.u8() }).collect();
        }
        if r.bad {
            return Err("a GIF whose colour table is cut short".into());
        }

        // From the graphic control extension before the next image.
        let mut next = FrameIndex::default();
        loop {
            let block = r.u8();
            if r.bad || block == 0x3B {
                break; // (0x3B: the trailer)
            }
            if block == 0x21 {
                // extension
                let kind = r.u8();
                if kind == 0xF9 {
                    let n = r.u8();
                    if n != 4 || !r.has(5) {
                        return Err("a graphic control extension that is not four bytes".into());
                    }
                    let gflags = r.u8();
                    next.delay_ms = r.u16() as i32 * 10;
                    let t = r.u8();
                    next.transparent = if gflags & 1 != 0 { t as i32 } else { -1 };
                    r.u8(); // the block terminator
                    next.disposal = ((gflags >> 2) & 7) as i32;
                    // What every browser does with a delay too short to show.
                    next.delay_ms = shown_delay_ms(next.delay_ms);
                } else if !skip_blocks(&mut r) {
                    return Err("an extension block that is cut short".into());
                }
                continue;
            }
            if block != 0x2C {
                continue; // not an image descriptor: nothing else is valid
            }
            next.at = r.p;
            r.u16();
            r.u16();
            let fw = r.u16() as usize;
            let fh = r.u16() as usize;
            let iflags = r.u8();
            if r.bad {
                return Err("an image descriptor that is cut short".into());
            }
            if fw == 0 || fh == 0 {
                return Err("a frame with no size".into());
            }
            if iflags & 0x80 != 0 {
                let n = (2usize << (iflags & 7)) * 3;
                if !r.has(n) {
                    return Err("a GIF whose colour table is cut short".into());
                }
                r.p += n;
            } else if g.global.is_empty() {
                return Err("a GIF frame with no colour table".into());
            }
            r.u8(); // the LZW minimum code size
            if !skip_blocks(&mut r) {
                return Err("image data that is cut short".into());
            }
            if fw * fh > MAX_PIXELS {
                return Err("a GIF frame too large to decode".into());
            }
            g.frames.push(next);
            g.st.delays.push(next.delay_ms);
            if max_frames > 0 && g.frames.len() as i32 >= max_frames {
                break;
            }
            // The next frame brings its own control extension, or none at all.
            next = FrameIndex::default();
        }
        if g.frames.is_empty() {
            return Err("a GIF with no frames in it".into());
        }
        Ok(g)
    }
}

impl<D: AsRef<[u8]>> FrameReader for GifReader<D> {
    fn state(&self) -> &FrameState {
        &self.st
    }

    fn next(&mut self) -> Result<(), String> {
        let i = if self.st.index + 1 >= self.frames.len() as i32 { 0 } else { self.st.index + 1 };
        let width = self.st.width;
        let pixels = width as usize * self.st.height as usize;
        let at = |x: i32, y: i32| (y as usize * width as usize + x as usize) * 4;
        if i == 0 {
            self.st.canvas = vec![0; pixels * 4];
            self.saved.clear();
        } else if self.last_disposal == 2 {
            // Back to the background, which is transparent when the GIF said a transparent
            // index and the background colour otherwise.
            if self.last_w > 0 {
                for row in 0..self.last_h {
                    let s = at(self.last_x, self.last_y + row);
                    for px in self.st.canvas[s..s + self.last_w as usize * 4].as_chunks_mut::<4>().0 {
                        px.copy_from_slice(&self.last_bg);
                    }
                }
            }
        } else if self.last_disposal == 3 && !self.saved.is_empty() {
            // What was under the last frame, put back: only its rectangle was kept.
            let row_bytes = self.last_w as usize * 4;
            for row in 0..self.last_h {
                let s = at(self.last_x, self.last_y + row);
                self.st.canvas[s..s + row_bytes].copy_from_slice(&self.saved[row as usize * row_bytes..][..row_bytes]);
            }
        }

        let f = self.frames[i as usize];
        let mut r = Reader { d: self.data.as_ref(), p: f.at, bad: false };
        let fx = r.u16() as i32;
        let fy = r.u16() as i32;
        let fw = r.u16() as i32;
        let fh = r.u16() as i32;
        let iflags = r.u8();
        // A frame reaching past the canvas is cut to it, as browsers do, rather than
        // refused. The indices are still decoded whole; only what lands inside is drawn.
        let draw_w = if fx >= width { 0 } else if fx + fw > width { width - fx } else { fw };
        let height = self.st.height;
        let draw_h = if fy >= height { 0 } else if fy + fh > height { height - fy } else { fh };

        let local: Vec<Colour> = if iflags & 0x80 != 0 { (0..2usize << (iflags & 7)).map(|_| Colour { r: r.u8(), g: r.u8(), b: r.u8() }).collect() } else { Vec::new() };
        let palette = if local.is_empty() { &self.global } else { &local };

        let min_code_size = r.u8() as i32;
        self.lzw_in.clear();
        if !gather(&mut r, &mut self.lzw_in) {
            return Err("image data that is cut short".into());
        }
        if !lzw(&self.lzw_in, min_code_size, &mut self.indices, fw as usize * fh as usize, &mut self.lzw) {
            return Err("image data that does not decode".into());
        }

        // What this frame's disposal will want back: the rectangle it draws over.
        if f.disposal == 3 {
            let row_bytes = draw_w.max(0) as usize * 4;
            self.saved.resize(row_bytes * draw_h.max(0) as usize, 0);
            if row_bytes > 0 {
                for row in 0..draw_h {
                    let s = at(fx, fy + row);
                    self.saved[row as usize * row_bytes..][..row_bytes].copy_from_slice(&self.st.canvas[s..s + row_bytes]);
                }
            }
        }

        let interlaced = iflags & 0x40 != 0;
        for row in 0..fh {
            let fr = if interlaced { interlaced_row(row, fh) } else { row };
            if fr >= draw_h || draw_w <= 0 {
                continue;
            }
            let src = &self.indices[row as usize * fw as usize..];
            let d0 = at(fx, fy + fr);
            for x in 0..draw_w as usize {
                let idx = src[x] as i32;
                if idx == f.transparent {
                    continue; // what is underneath stays
                }
                let c = palette[if (idx as usize) < palette.len() { idx as usize } else { 0 }];
                self.st.canvas[d0 + x * 4..d0 + x * 4 + 4].copy_from_slice(&[c.r, c.g, c.b, 255]);
            }
        }

        // What this frame leaves for the next one to undo.
        self.last_disposal = f.disposal;
        self.last_x = fx;
        self.last_y = fy;
        self.last_w = draw_w;
        self.last_h = draw_h;
        // The background index is the logical screen's, so it names a colour of the global
        // table, never a frame's local one (review 2026-11-20c).
        self.last_bg = if f.transparent >= 0 || self.bg_index >= self.global.len() as i32 {
            [0; 4]
        } else {
            let c = self.global[self.bg_index as usize];
            [c.r, c.g, c.b, 255]
        };
        if f.disposal != 3 {
            self.saved.clear(); // held only while a frame may want it back
        }
        self.st.index = i;
        Ok(())
    }

    fn rewind(&mut self) {
        self.st.index = -1;
    }
}

pub fn is_gif(data: &[u8]) -> bool {
    data.len() >= 6 && &data[..4] == b"GIF8" && (data[4] == b'7' || data[4] == b'9') && data[5] == b'a'
}

/// One frame of a GIF: the whole canvas, width * height * 4.
#[derive(Debug)]
pub struct GifFrame {
    pub rgba: Vec<u8>,
    pub delay_ms: i32,
}

#[derive(Debug, Default)]
pub struct DecodedGif {
    pub frames: Vec<GifFrame>,
    pub width: i32,
    pub height: i32,
}

/// Every frame (or the first `max_frames`, when it is above 0), composed. Err("") for bytes
/// that are not a GIF.
pub fn decode_gif(data: &[u8], max_frames: i32) -> Result<DecodedGif, String> {
    let mut r = GifReader::open(data, max_frames)?;
    let pixels = r.width() as usize * r.height() as usize;
    let mut frames = Vec::new();
    for i in 0..r.frame_count() {
        // Counted before the copy is made, not after.
        if (frames.len() + 1) * pixels > MAX_PIXELS {
            return Err("a GIF with more frames than DIL will hold".into());
        }
        r.next()?;
        frames.push(GifFrame { rgba: r.canvas()[..pixels * 4].to_vec(), delay_ms: r.delay_ms(i) });
    }
    Ok(DecodedGif { frames, width: r.width(), height: r.height() })
}

/// A reader that makes one frame at a time.
pub fn open_gif(data: &[u8]) -> Result<Box<dyn FrameReader + '_>, String> {
    match GifReader::open(data, 0) {
        Ok(r) => Ok(Box::new(r)),
        Err(e) if e.is_empty() => Err("not a GIF".into()),
        Err(e) => Err(e),
    }
}

/// The same over bytes the reader holds itself: it may outlive the caller, and move to
/// another thread.
pub fn open_gif_owned(data: crate::frames::Bytes) -> Result<Box<dyn FrameReader + Send>, String> {
    match GifReader::open(data, 0) {
        Ok(r) => Ok(Box::new(r)),
        Err(e) if e.is_empty() => Err("not a GIF".into()),
        Err(e) => Err(e),
    }
}
