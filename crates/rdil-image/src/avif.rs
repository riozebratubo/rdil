//! An AVIF decoder (DIL's dil_avif.h / .cpp): rdil's own reading of the HEIF container
//! (`heif`) over dav1d, the AV1 decoder (crate rdil-dav1d).
//!
//! Stills (8, 10 and 12 bits, any chroma subsampling), alpha planes, grids, premultiplied
//! alpha, the clean aperture, rotation and mirroring, and image sequences (avis), played a
//! frame at a time. YUV comes to RGB through the matrix and range the file declares -- its
//! colr box, or failing that the AV1 sequence header -- with chroma upsampled bilinearly;
//! deeper than 8 bits is rounded to 8. HDR transfer functions are passed through, not
//! tone-mapped, as libavif passes them.
//!
//! Opt-in: compiled, with dav1d, only under the `image-avif` feature (DIL's IMAGE_AVIF).

use crate::frames::{FrameReader, FrameState, shown_delay_ms};
use crate::heif::{self, File, Item, Props};
use crate::png::Decoded;
use rdil_dav1d::{DecodeError, Decoder, Layout, Picture};

const MAX_PIXELS: u32 = 64 * 1024 * 1024;

fn open_decoder() -> Result<Decoder, String> {
    Decoder::open(MAX_PIXELS).ok_or_else(|| "the AV1 decoder did not start".to_string())
}

/// One temporal unit in, the frame it shows out.
fn decode<'a>(dec: &mut Decoder, data: &'a [u8]) -> Result<Picture<'a>, String> {
    dec.decode(data).map_err(|e| {
        match e {
            DecodeError::NotTaken => "AV1 data the decoder would not take",
            DecodeError::NoPicture => "AV1 data that shows no picture",
            DecodeError::Failed => "AV1 data that does not decode",
        }
        .to_string()
    })
}

/// An item's own bytes decoded. No bytes at all are data the decoder is never given (in
/// DIL an empty vector's null pointer, which dav1d refuses), not a unit with no picture.
fn decode_item_bytes<'a>(dec: &mut Decoder, bytes: &'a [u8]) -> Result<Picture<'a>, String> {
    if bytes.is_empty() {
        return Err("AV1 data the decoder would not take".to_string());
    }
    decode(dec, bytes)
}

/// How YUV becomes RGB: the container's colr if it has one, the AV1 sequence header's
/// colour description otherwise.
struct Colour {
    matrix: i32,
    primaries: i32,
    full: bool,
}

fn colour_of(props: &Props, p: &Picture) -> Colour {
    if props.has_nclx {
        Colour { matrix: props.matrix, primaries: props.primaries, full: props.full_range }
    } else if let Some(s) = p.seq_colour() {
        Colour { matrix: s.matrix, primaries: s.primaries, full: s.full_range }
    } else {
        Colour { matrix: 2, primaries: 2, full: false }
    }
}

fn to8(v: f32) -> u8 {
    let s = v * 255.0 + 0.5;
    if s <= 0.0 {
        0
    } else if s >= 255.0 {
        255
    } else if s.is_nan() {
        0 // (neither: C's cast of one, and 0 in a byte)
    } else {
        s as i32 as u8
    }
}

/// YUV to RGBA into `out` (the picture's own size, alpha set opaque). Chroma is upsampled
/// bilinearly, each output sample 9:3:3:1 of the four chroma samples around it.
fn to_rgba(p: &Picture, col: &Colour, out: &mut [u8]) {
    let (w, h, bpc) = (p.width() as usize, p.height() as usize, p.bpc());
    let maxv = ((1 << bpc) - 1) as f32;
    let s = (1 << (bpc - 8)) as f32;
    let layout = p.layout();
    let mono = layout == Layout::I400;
    let sx = (layout == Layout::I420 || layout == Layout::I422) as usize;
    let sy = (layout == Layout::I420) as usize;
    let (cw, ch) = ((w + sx) >> sx, (h + sy) >> sy);

    // Y and chroma to 0..1 and -0.5..0.5
    let y_off = if col.full { 0.0 } else { 16.0 * s };
    let y_div = if col.full { maxv } else { 219.0 * s };
    let c_off = if col.full { (1 << (bpc - 1)) as f32 } else { 128.0 * s };
    let c_div = if col.full { maxv } else { 224.0 * s };

    let (mut kr, mut kb) = (0.299f32, 0.114f32);
    let mut mode = 0; // 0 YCbCr, 1 identity (GBR), 2 YCgCo
    match col.matrix {
        0 => mode = 1,
        1 => (kr, kb) = (0.2126, 0.0722),
        4 => (kr, kb) = (0.30, 0.11),
        7 => (kr, kb) = (0.212, 0.087),
        8 => mode = 2,
        9 | 10 => (kr, kb) = (0.2627, 0.0593),
        // chromaticity-derived: what the primaries make it
        12 | 13 => {
            if col.primaries == 1 {
                (kr, kb) = (0.2126, 0.0722);
            } else if col.primaries == 9 {
                (kr, kb) = (0.2627, 0.0593);
            }
        }
        _ => {} // 5, 6 and unspecified: BT.601
    }
    let kg = 1.0 - kr - kb;

    // tables for what depends on one code value only; a chroma value is the 9:3:3:1 sum
    // over 16, so its table is indexed by the sum
    let codes = 1usize << bpc;
    let ylut: Vec<f32> = (0..codes).map(|v| (v as f32 - y_off) / y_div).collect();
    let clut: Vec<f32> = (0..codes * 16).map(|k| (k as f32 / 16.0 - c_off) / c_div).collect();
    // (a sample past the depth's range, which a sound stream has none of, reads the last)
    let yl = |v: u16| ylut[(v as usize).min(codes - 1)];
    let cl = |k: usize| clut[k.min(codes * 16 - 1)];
    let (mut ncol, mut fcol) = (vec![0usize; w], vec![0usize; w]);
    for x in 0..w {
        let nc = x >> sx;
        let mut fc = nc as isize;
        if sx != 0 {
            fc = if x & 1 != 0 { nc as isize + 1 } else { nc as isize - 1 };
            fc = fc.clamp(0, cw as isize - 1);
        }
        ncol[x] = nc;
        fcol[x] = fc as usize;
    }
    let (r_cr, b_cb) = (2.0 * (1.0 - kr), 2.0 * (1.0 - kb));
    let (g_cr, g_cb) = (2.0 * kr * (1.0 - kr), 2.0 * kb * (1.0 - kb));

    let (mut yr, mut un, mut uf, mut vn, mut vf) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for y in 0..h {
        let nr = y >> sy;
        let mut fr = nr as isize;
        if sy != 0 {
            fr = if y & 1 != 0 { nr as isize + 1 } else { nr as isize - 1 };
            fr = fr.clamp(0, ch as isize - 1);
        }
        p.row(0, y, &mut yr);
        let o = &mut out[y * w * 4..(y + 1) * w * 4];
        if mono {
            for x in 0..w {
                let g = to8(yl(yr[x]));
                o[x * 4..x * 4 + 4].copy_from_slice(&[g, g, g, 255]);
            }
            continue;
        }
        p.row(1, nr, &mut un);
        p.row(1, fr as usize, &mut uf);
        p.row(2, nr, &mut vn);
        p.row(2, fr as usize, &mut vf);
        for x in 0..w {
            // the chroma sum (16 x the value); 4:4:4 has the sample itself
            let (ku, kv);
            if sx == 0 && sy == 0 {
                ku = 16 * un[x] as usize;
                kv = 16 * vn[x] as usize;
            } else {
                let (nc, fc) = (ncol[x], fcol[x]);
                ku = 9 * un[nc] as usize + 3 * un[fc] as usize + 3 * uf[nc] as usize + uf[fc] as usize;
                kv = 9 * vn[nc] as usize + 3 * vn[fc] as usize + 3 * vf[nc] as usize + vf[fc] as usize;
            }
            let yy = yl(yr[x]);
            let (r, g, b);
            if mode == 1 {
                g = yy;
                b = (ku as f32 / 16.0 - y_off) / y_div;
                r = (kv as f32 / 16.0 - y_off) / y_div;
            } else {
                let (cb, cr) = (cl(ku), cl(kv));
                if mode == 2 {
                    let t = yy - cb;
                    g = yy + cb;
                    b = t - cr;
                    r = t + cr;
                } else {
                    r = yy + r_cr * cr;
                    b = yy + b_cb * cb;
                    g = yy - (g_cr * cr + g_cb * cb) / kg;
                }
            }
            o[x * 4..x * 4 + 4].copy_from_slice(&[to8(r), to8(g), to8(b), 255]);
        }
    }
}

/// An alpha picture's luma into the alpha of `out`.
fn put_alpha(a: &Picture, out: &mut [u8], w: i32, h: i32) -> Result<(), String> {
    if a.width() != w || a.height() != h {
        return Err("an AVIF whose alpha is not the size of its picture".into());
    }
    let full = a.seq_colour().is_none_or(|s| s.full_range);
    let s = (1 << (a.bpc() - 8)) as f32;
    let maxv = ((1 << a.bpc()) - 1) as f32;
    let lut: Vec<u8> = (0..1usize << a.bpc())
        .map(|i| {
            let v = i as f32;
            to8(if full { v / maxv } else { (v - 16.0 * s) / (219.0 * s) })
        })
        .collect();
    let mut row = Vec::new();
    for y in 0..h as usize {
        a.row(0, y, &mut row);
        for x in 0..w as usize {
            out[(y * w as usize + x) * 4 + 3] = lut[(row[x] as usize).min(lut.len() - 1)];
        }
    }
    Ok(())
}

/// Colour that was stored multiplied by its alpha, divided out again.
fn unpremultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as i32;
        if a == 255 || a == 0 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((*c as i32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
}

/// The RGBA being made, and its size.
#[derive(Default)]
struct Canvas {
    rgba: Vec<u8>,
    w: i32,
    h: i32,
}

/// One coded item (av01) into RGBA; `alpha` true writes its luma as alpha.
fn decode_coded_item(f: &File, it: &Item, colour_props: &Props, data: &[u8], alpha: bool, c: &mut Canvas) -> Result<(), String> {
    if &it.ty != b"av01" {
        let ty: Vec<u8> = it.ty.iter().copied().take_while(|&b| b != 0).collect();
        return Err(format!("an AVIF item of a kind DIL cannot decode ({})", String::from_utf8_lossy(&ty)));
    }
    let bytes = heif::item_bytes(f, it, data)?;
    let mut dec = open_decoder()?;
    let pic = decode_item_bytes(&mut dec, &bytes)?;
    if !alpha {
        c.w = pic.width();
        c.h = pic.height();
        c.rgba = vec![255; c.w as usize * c.h as usize * 4];
        to_rgba(&pic, &colour_of(colour_props, &pic), &mut c.rgba);
        return Ok(());
    }
    put_alpha(&pic, &mut c.rgba, c.w, c.h)
}

/// A picture item -- coded, or a grid of coded tiles -- into RGBA, or its alpha into an
/// RGBA already the right size.
fn decode_item(f: &File, it: &Item, data: &[u8], alpha: bool, c: &mut Canvas) -> Result<(), String> {
    if &it.ty != b"grid" {
        return decode_coded_item(f, it, &it.props, data, alpha, c);
    }
    let g = match heif::item_bytes(f, it, data) {
        Ok(gb) => heif::parse_grid(&gb).ok_or_else(|| "an AVIF grid that does not read".to_string())?,
        Err(e) => return Err(if e.is_empty() { "an AVIF grid that does not read".into() } else { e }),
    };
    if g.rows as usize * g.cols as usize != it.tiles.len() {
        return Err("an AVIF grid with the wrong number of tiles".into());
    }
    if g.width as u64 * g.height as u64 > MAX_PIXELS as u64 {
        return Err("an AVIF too large to decode".into());
    }
    if !alpha {
        c.w = g.width as i32;
        c.h = g.height as i32;
        c.rgba = vec![255; c.w as usize * c.h as usize * 4];
    }
    let (w, h) = (c.w as usize, c.h as usize);
    let (mut tw, mut th) = (0usize, 0usize);
    // one decoder for every tile, flushed between them: each tile is a picture of its own
    let mut dec = open_decoder()?;
    for (k, &tile_id) in it.tiles.iter().enumerate() {
        let t = f.item(tile_id).ok_or_else(|| "an AVIF grid tile that is missing".to_string())?;
        let bytes = heif::item_bytes(f, t, data)?;
        if k > 0 {
            dec.flush();
        }
        let pic = decode_item_bytes(&mut dec, &bytes)?;
        if k == 0 {
            tw = pic.width() as usize;
            th = pic.height() as usize;
        } else if pic.width() as usize != tw || pic.height() as usize != th {
            return Err("an AVIF grid whose tiles differ in size".into());
        }
        let mut tile = vec![255u8; tw * th * 4];
        if alpha {
            put_alpha(&pic, &mut tile, tw as i32, th as i32)?;
        } else {
            // the grid's own colr, if it has one, speaks for every tile
            to_rgba(&pic, &colour_of(if it.props.has_nclx { &it.props } else { &t.props }, &pic), &mut tile);
        }
        let (col, row) = (k % g.cols as usize, k / g.cols as usize);
        for y in 0..th {
            let oy = row * th + y;
            if oy >= h {
                break;
            }
            for x in 0..tw {
                let ox = col * tw + x;
                if ox >= w {
                    break;
                }
                let (o, s) = ((oy * w + ox) * 4, (y * tw + x) * 4);
                if alpha {
                    c.rgba[o + 3] = tile[s + 3];
                } else {
                    c.rgba[o..o + 3].copy_from_slice(&tile[s..s + 3]);
                }
            }
        }
    }
    Ok(())
}

fn decode_primary(f: &File, data: &[u8]) -> Result<Canvas, String> {
    let it = f.item(f.primary).ok_or_else(|| "an AVIF with no primary picture".to_string())?;
    let mut c = Canvas::default();
    decode_item(f, it, data, false, &mut c)?;
    if let Some(a) = f.alpha_of(it.id) {
        decode_item(f, a, data, true, &mut c)?;
        if it.prem_by == a.id {
            unpremultiply(&mut c.rgba);
        }
    }
    heif::apply_transforms(&it.props, &mut c.rgba, &mut c.w, &mut c.h);
    Ok(c)
}

/// A sequence, a sample at a time; a still, one frame.
struct AvifReader<D: AsRef<[u8]>> {
    /// the file: borrowed, or held by a reader that outlives the call that opened it
    data: D,
    f: File,
    st: FrameState,
    /// the picture track, as an index into the file's tracks; None for a still
    track: Option<usize>,
    alpha: Option<usize>,
    colour: Option<Decoder>,
    alpha_dec: Option<Decoder>,
    opened: bool,
    still: Vec<u8>,
}

impl<D: AsRef<[u8]>> AvifReader<D> {
    fn open(data: D) -> Result<AvifReader<D>, String> {
        let f = heif::parse(data.as_ref())?;
        let mut r = AvifReader { data, f, st: FrameState { index: -1, ..FrameState::default() }, track: None, alpha: None, colour: None, alpha_dec: None, opened: false, still: Vec::new() };
        let track = r.f.picture_track().map(|t| t.id).and_then(|id| r.f.tracks.iter().position(|t| t.id == id));
        // a sequence of one frame is still read as a sequence when there is no primary
        // item to fall back on
        let has_primary = r.f.item(r.f.primary).is_some();
        if let Some(ti) = track {
            let t = &r.f.tracks[ti];
            if !t.samples.is_empty() && (!has_primary || (t.samples.len() > 1 && r.f.sequence)) {
                r.alpha = r.f.alpha_track_of(t.id).map(|a| a.id).and_then(|id| r.f.tracks.iter().position(|x| x.id == id));
                if !t.props.has_size {
                    return Err("an AVIF sequence that does not say its size".into());
                }
                r.st.width = t.props.width as i32;
                r.st.height = t.props.height as i32;
                for s in &t.samples {
                    // held to what an i32 says, rather than cast past it
                    let ms = (s.duration as u64 * 1000).checked_div(t.timescale as u64).unwrap_or(0);
                    r.st.delays.push(shown_delay_ms(if ms > 0x7FFF_FFFF { 0x7FFF_FFFF } else { ms as i32 }));
                }
                r.track = Some(ti);
                return Ok(r);
            }
        }
        // a still: one frame, decoded now (the size is the decoded one's)
        if !has_primary {
            return Err("an AVIF with no picture in it".into());
        }
        let c = decode_primary(&r.f, r.data.as_ref())?;
        r.still = c.rgba;
        r.st.width = c.w;
        r.st.height = c.h;
        r.st.delays.push(100);
        Ok(r)
    }
}

impl<D: AsRef<[u8]>> FrameReader for AvifReader<D> {
    fn state(&self) -> &FrameState {
        &self.st
    }

    fn next(&mut self) -> Result<(), String> {
        let Some(ti) = self.track else {
            self.st.canvas = self.still.clone();
            self.st.index = 0;
            return Ok(());
        };
        let track = &self.f.tracks[ti];
        let alpha = self.alpha.map(|a| &self.f.tracks[a]);
        let n = track.samples.len() as i32;
        let i = if self.st.index + 1 >= n { 0 } else { self.st.index + 1 };
        if i == 0 || !self.opened {
            // from the start: the decoders hold the frames the next one is predicted
            // from, and frame 0 needs none
            self.colour = Some(open_decoder()?);
            if alpha.is_some() {
                self.alpha_dec = Some(open_decoder()?);
            }
            self.opened = true;
        }
        let missing = || "an AVIF sequence whose samples are not in the file".to_string();
        let data: &[u8] = self.data.as_ref();
        let size = data.len() as u64;
        let s = track.samples[i as usize];
        if s.offset > size || s.size as u64 > size - s.offset {
            return Err(missing());
        }
        let (w, h) = (self.st.width, self.st.height);
        let pic = decode(self.colour.as_mut().expect("opened"), &data[s.offset as usize..s.offset as usize + s.size as usize])?;
        if pic.width() != w || pic.height() != h {
            return Err("an AVIF sequence whose frames change size".into());
        }
        self.st.canvas = vec![255; w as usize * h as usize * 4];
        to_rgba(&pic, &colour_of(&track.props, &pic), &mut self.st.canvas);
        if let Some(a) = alpha
            && let Some(asmp) = a.samples.get(i as usize) {
                if asmp.offset > size || asmp.size as u64 > size - asmp.offset {
                    return Err(missing());
                }
                let ap = decode(self.alpha_dec.as_mut().expect("opened"), &data[asmp.offset as usize..asmp.offset as usize + asmp.size as usize])?;
                put_alpha(&ap, &mut self.st.canvas, w, h)?;
            }
        self.st.index = i;
        Ok(())
    }

    fn rewind(&mut self) {
        self.st.index = -1;
    }
}

/// The primary picture, RGBA -- for a sequence with no still of its own, its first frame.
pub fn decode_avif(data: &[u8]) -> Result<Decoded, String> {
    let f = heif::parse(data)?;
    if f.item(f.primary).is_some() {
        let c = decode_primary(&f, data)?;
        return Ok(Decoded { rgba: c.rgba, width: c.w, height: c.h });
    }
    // a sequence and nothing else: its first frame
    let mut r = AvifReader::open(data)?;
    r.next()?;
    Ok(Decoded { width: r.st.width, height: r.st.height, rgba: std::mem::take(&mut r.st.canvas) })
}

/// A sequence's frames one at a time; a still is one frame. Borrows `data`.
pub fn open_avif(data: &[u8]) -> Result<Box<dyn FrameReader + '_>, String> {
    Ok(Box::new(AvifReader::open(data)?))
}

/// The same over bytes the reader holds itself: it may outlive the caller, and move to
/// another thread.
pub fn open_avif_owned(data: crate::frames::Bytes) -> Result<Box<dyn FrameReader + Send>, String> {
    Ok(Box::new(AvifReader::open(data)?))
}
