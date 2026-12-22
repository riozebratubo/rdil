//! Decoding (DIL's dil_audio_decode.cpp and its decoders): where the bytes come from (a
//! file read as needed, or a block of memory), what they are (by their first bytes, not
//! the name), and a decoder for each format this build has: WAV always; MP3 (minimp3),
//! Ogg Vorbis (stb_vorbis), FLAC (dr_flac) and Ogg Opus (libopus, the Ogg demuxed here)
//! with their features.

use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Unknown,
    Wav,
    Mp3,
    Ogg,
    Flac,
    Opus,
}

/// The bytes behind a source.
pub trait Reader: Send {
    fn read(&mut self, dst: &mut [u8]) -> usize;
    fn seek(&mut self, to: u64) -> bool;
    fn tell(&self) -> u64;
    fn size(&self) -> u64;
    /// The whole thing in memory, when it is: decoders that want a block take it here.
    fn data(&self) -> Option<&[u8]> {
        None
    }
}

struct FileReader {
    f: std::fs::File,
    at: u64,
    size: u64,
}

impl Reader for FileReader {
    fn read(&mut self, dst: &mut [u8]) -> usize {
        let mut got = 0;
        while got < dst.len() {
            match self.f.read(&mut dst[got..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        self.at += got as u64;
        got
    }
    fn seek(&mut self, to: u64) -> bool {
        let ok = self.f.seek(SeekFrom::Start(to)).is_ok();
        if ok {
            self.at = to;
        }
        ok
    }
    fn tell(&self) -> u64 {
        self.at
    }
    fn size(&self) -> u64 {
        self.size
    }
}

struct MemoryReader {
    d: Vec<u8>,
    at: usize,
}

impl Reader for MemoryReader {
    fn read(&mut self, dst: &mut [u8]) -> usize {
        let n = dst.len().min(self.d.len().saturating_sub(self.at));
        dst[..n].copy_from_slice(&self.d[self.at..self.at + n]);
        self.at += n;
        n
    }
    fn seek(&mut self, to: u64) -> bool {
        if to > self.d.len() as u64 {
            return false;
        }
        self.at = to as usize;
        true
    }
    fn tell(&self) -> u64 {
        self.at as u64
    }
    fn size(&self) -> u64 {
        self.d.len() as u64
    }
    fn data(&self) -> Option<&[u8]> {
        Some(&self.d)
    }
}

/// Bytes the reader owns.
pub fn memory_reader(bytes: Vec<u8>) -> Box<dyn Reader> {
    Box::new(MemoryReader { d: bytes, at: 0 })
}

fn open_file(path: &str) -> Option<Box<dyn Reader>> {
    let f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    Some(Box::new(FileReader { f, at: 0, size }))
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    !b.is_empty() && (b[0] == b'/' || b[0] == b'\\' || (b.len() > 2 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')))
}

/// `source` as the elements take it: an absolute path or "file://" URL is a file;
/// anything else an asset first (the APK's, or under an asset root on a desktop), then a
/// path relative to the working directory. "assets:/", "assets:/" and ":/" read as assets.
pub fn open_source(source: &str) -> Result<Box<dyn Reader>, String> {
    if source.is_empty() {
        return Err("no source".into());
    }
    let (s, asset_only) = if source.starts_with("file://") {
        (rdil_ui::pictures::local_path(source), false)
    } else if let Some(r) = source.strip_prefix("assets:/") {
        (r.to_string(), true)
    } else if let Some(r) = source.strip_prefix("assets:/") {
        (r.to_string(), true)
    } else if let Some(r) = source.strip_prefix(":/") {
        (r.to_string(), true)
    } else {
        (source.to_string(), false)
    };
    if !asset_only && is_absolute(&s) {
        return open_file(&s).ok_or_else(|| format!("cannot open {s}"));
    }
    for root in rdil_ui::desktop::asset_roots() {
        if let Some(r) = open_file(&format!("{root}/{s}")) {
            return Ok(r);
        }
    }
    if let Some(bytes) = rdil_ui::pictures::read_asset(&s).or_else(|| rdil_ui::desktop::pak_lookup(&s).map(<[u8]>::to_vec)) {
        return Ok(memory_reader(bytes));
    }
    if !asset_only && let Some(r) = open_file(&s) {
        return Ok(r);
    }
    Err(format!("no asset or file {s}"))
}

/// What the bytes are, by their first bytes.
pub fn sniff(r: &mut dyn Reader) -> Format {
    let mut h = [0u8; 12];
    let at = r.tell();
    let n = r.read(&mut h);
    r.seek(at);
    if n >= 12 && &h[..4] == b"RIFF" && &h[8..12] == b"WAVE" {
        return Format::Wav;
    }
    if n >= 4 && &h[..4] == b"fLaC" {
        return Format::Flac;
    }
    if n >= 4 && &h[..4] == b"OggS" {
        let mut p = [0u8; 64];
        r.read(&mut p);
        r.seek(at);
        for i in 0..p.len() - 6 {
            if &p[i..i + 7] == b"\x01vorbis" {
                return Format::Ogg;
            }
            if i + 8 <= p.len() && &p[i..i + 8] == b"OpusHead" {
                return Format::Opus;
            }
            if &p[i..i + 5] == b"\x7fFLAC" {
                return Format::Flac;
            }
        }
        return Format::Ogg;
    }
    if n >= 3 && &h[..3] == b"ID3" {
        return Format::Mp3;
    }
    if n >= 2 && h[0] == 0xFF && (h[1] & 0xE0) == 0xE0 && ((h[1] >> 1) & 3) == 1 {
        return Format::Mp3;
    }
    Format::Unknown
}

pub trait Decoder: Send {
    fn sample_rate(&self) -> i32;
    fn channels(&self) -> i32;
    /// 0 when the format cannot say without decoding it all.
    fn length(&self) -> u64;
    /// Interleaved float frames; fewer than asked at the end, 0 after it.
    fn read(&mut self, out: &mut [f32], frames: usize) -> usize;
    fn seek(&mut self, frame: u64) -> bool;
}

fn le16(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

struct WavDecoder {
    r: Box<dyn Reader>,
    tag: u16,
    ch: i32,
    rate: i32,
    bps: usize,
    frame: usize,
    data_at: u64,
    total: u64,
    pos: u64,
    tmp: Vec<u8>,
}

impl WavDecoder {
    fn open(mut r: Box<dyn Reader>) -> Result<WavDecoder, String> {
        let mut h = [0u8; 12];
        if r.read(&mut h) != 12 || &h[..4] != b"RIFF" || &h[8..] != b"WAVE" {
            return Err("not a WAV file".into());
        }
        let (mut tag, mut ch, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
        let (mut have_fmt, mut data_at, mut data_len) = (false, 0u64, 0u64);
        loop {
            let mut c = [0u8; 8];
            if r.read(&mut c) != 8 {
                break;
            }
            let mut len = u64::from(le32(&c[4..]));
            let body = r.tell();
            if &c[..4] == b"fmt " {
                let mut f = [0u8; 40];
                let want = (len as usize).min(f.len());
                if r.read(&mut f[..want]) != want || want < 16 {
                    break;
                }
                tag = le16(&f);
                ch = le16(&f[2..]);
                rate = le32(&f[4..]);
                bits = le16(&f[14..]);
                if tag == 0xFFFE && want >= 26 {
                    // the extensible format's sub-format
                    tag = le16(&f[24..]);
                }
                have_fmt = true;
            } else if &c[..4] == b"data" {
                data_at = body;
                if len == 0 || len == 0xFFFF_FFFF || body + len > r.size() {
                    len = r.size() - body;
                }
                data_len = len;
                break;
            }
            r.seek(body + len + (len & 1));
        }
        if !have_fmt || data_at == 0 {
            return Err("a WAV file without fmt/data".into());
        }
        let pcm = tag == 1 && matches!(bits, 8 | 16 | 24 | 32);
        let flt = tag == 3 && matches!(bits, 32 | 64);
        if !(pcm || flt) || !(1..=8).contains(&ch) || rate < 1000 {
            return Err("a WAV encoding this does not play (only PCM and float)".into());
        }
        let bps = usize::from(bits / 8);
        let frame = bps * usize::from(ch);
        r.seek(data_at);
        Ok(WavDecoder { r, tag, ch: i32::from(ch), rate: rate as i32, bps, frame, data_at, total: data_len / frame as u64, pos: 0, tmp: Vec::new() })
    }
}

impl Decoder for WavDecoder {
    fn sample_rate(&self) -> i32 {
        self.rate
    }
    fn channels(&self) -> i32 {
        self.ch
    }
    fn length(&self) -> u64 {
        self.total
    }
    fn read(&mut self, out: &mut [f32], frames: usize) -> usize {
        if self.pos >= self.total {
            return 0;
        }
        let frames = (frames as u64).min(self.total - self.pos) as usize;
        let bytes = frames * self.frame;
        if self.tmp.len() < bytes {
            self.tmp.resize(bytes, 0);
        }
        let got = self.r.read(&mut self.tmp[..bytes]);
        let n = got / self.frame;
        let samples = n * self.ch as usize;
        for (i, o) in out[..samples].iter_mut().enumerate() {
            let p = &self.tmp[i * self.bps..];
            *o = match (self.tag, self.bps) {
                (3, 4) => f32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                (3, _) => f64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]]) as f32,
                (_, 1) => (i32::from(p[0]) - 128) as f32 / 128.0,
                (_, 2) => f32::from(le16(p) as i16) / 32768.0,
                (_, 3) => ((((u32::from(p[0]) << 8) | (u32::from(p[1]) << 16) | (u32::from(p[2]) << 24)) as i32) >> 8) as f32 / 8_388_608.0,
                _ => (f64::from(le32(p) as i32) / 2_147_483_648.0) as f32,
            };
        }
        self.pos += n as u64;
        n
    }
    fn seek(&mut self, frame: u64) -> bool {
        let frame = frame.min(self.total);
        if !self.r.seek(self.data_at + frame * self.frame as u64) {
            return false;
        }
        self.pos = frame;
        true
    }
}

/// The whole source in memory: a block decoder's input.
fn whole(r: &mut Box<dyn Reader>) -> Option<Vec<u8>> {
    if let Some(d) = r.data() {
        return Some(d.to_vec());
    }
    let n = r.size() as usize;
    let mut v = vec![0u8; n];
    r.seek(0);
    (r.read(&mut v) == n).then_some(v)
}

/// A decoder for whatever `r` holds; Err when the format is unknown or not in this
/// build (it says which).
pub fn open_decoder(mut r: Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
    let d: Box<dyn Decoder> = match sniff(r.as_mut()) {
        Format::Wav => Box::new(WavDecoder::open(r)?),
        Format::Mp3 => codecs::mp3(r)?,
        Format::Ogg => codecs::vorbis(&mut r)?,
        Format::Flac => codecs::flac(r)?,
        Format::Opus => {
            let bytes = whole(&mut r).ok_or("the Opus file could not be read")?;
            crate::codec::opus_decoder(&bytes)?
        }
        Format::Unknown => return Err("not a sound file this knows (WAV, MP3, Ogg Vorbis, FLAC, Opus)".into()),
    };
    if !(1..=768_000).contains(&d.sample_rate()) || d.channels() < 1 {
        return Err(format!("a sample rate of {} Hz, which this does not play", d.sample_rate()));
    }
    Ok(d)
}

/// Which formats this build decodes ("wav mp3 ...").
pub fn formats() -> String {
    let mut s = String::from("wav");
    for (on, f) in [(cfg!(feature = "mp3"), " mp3"), (cfg!(feature = "ogg"), " ogg"), (cfg!(feature = "opus"), " opus"), (cfg!(feature = "flac"), " flac")] {
        if on {
            s.push_str(f);
        }
    }
    s
}

/// The C decoders behind their shims (c/*.c).
#[allow(unused_variables, unused_mut)]
mod codecs {
    #[cfg(feature = "ogg")]
    use super::whole;
    use super::{Decoder, Reader};

    #[cfg(feature = "mp3")]
    mod mp3 {
        use super::super::{Decoder, Reader};
        use core::ffi::c_void;

        type ReadFn = unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> usize;
        type SeekFn = unsafe extern "C" fn(u64, *mut c_void) -> i32;
        unsafe extern "C" {
            fn rdil_mp3_open(data: *const u8, size: usize, rd: Option<ReadFn>, sk: Option<SeekFn>, user: *mut c_void) -> *mut c_void;
            fn rdil_mp3_info(p: *mut c_void, hz: *mut i32, ch: *mut i32, samples: *mut u64);
            fn rdil_mp3_read(p: *mut c_void, out: *mut f32, samples: usize) -> usize;
            fn rdil_mp3_seek(p: *mut c_void, sample: u64) -> i32;
            fn rdil_mp3_close(p: *mut c_void);
        }

        unsafe extern "C" fn on_read(buf: *mut c_void, size: usize, user: *mut c_void) -> usize {
            // SAFETY: `user` is the decoder's boxed reader; `buf` has `size` bytes.
            unsafe { (*(user as *mut Box<dyn Reader>)).read(core::slice::from_raw_parts_mut(buf as *mut u8, size)) }
        }
        unsafe extern "C" fn on_seek(pos: u64, user: *mut c_void) -> i32 {
            // SAFETY: as on_read.
            if unsafe { (*(user as *mut Box<dyn Reader>)).seek(pos) } { 0 } else { -1 }
        }

        pub struct Mp3 {
            h: *mut c_void,
            hz: i32,
            ch: i32,
            samples: u64,
            /// what the decoder reads through (it keeps a pointer to it): a fixed address
            _r: Box<Box<dyn Reader>>,
        }

        // SAFETY: the decoder and its reader are used by one thread at a time.
        unsafe impl Send for Mp3 {}

        pub fn open(r: Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
            let mut r = Box::new(r);
            let (data, size) = r.data().map_or((core::ptr::null(), 0), |d| (d.as_ptr(), d.len()));
            let user = &mut *r as *mut Box<dyn Reader> as *mut c_void;
            // SAFETY: the reader (and a block from it) outlive the handle, both in Mp3.
            let h = unsafe { rdil_mp3_open(data, size, Some(on_read), Some(on_seek), user) };
            if h.is_null() {
                return Err("not an MP3 stream this can decode".into());
            }
            let (mut hz, mut ch, mut samples) = (0, 0, 0u64);
            // SAFETY: a live handle.
            unsafe { rdil_mp3_info(h, &mut hz, &mut ch, &mut samples) };
            Ok(Box::new(Mp3 { h, hz, ch, samples, _r: r }))
        }

        impl Decoder for Mp3 {
            fn sample_rate(&self) -> i32 {
                self.hz
            }
            fn channels(&self) -> i32 {
                self.ch
            }
            fn length(&self) -> u64 {
                self.samples / self.ch as u64
            }
            fn read(&mut self, out: &mut [f32], frames: usize) -> usize {
                let want = (frames * self.ch as usize).min(out.len());
                // SAFETY: `out` has room for `want` samples.
                let got = unsafe { rdil_mp3_read(self.h, out.as_mut_ptr(), want) };
                got / self.ch as usize
            }
            fn seek(&mut self, frame: u64) -> bool {
                // SAFETY: a live handle.
                unsafe { rdil_mp3_seek(self.h, frame * self.ch as u64) == 0 }
            }
        }

        impl Drop for Mp3 {
            fn drop(&mut self) {
                // SAFETY: closed once.
                unsafe { rdil_mp3_close(self.h) };
            }
        }
    }

    pub fn mp3(r: Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
        #[cfg(feature = "mp3")]
        return mp3::open(r);
        #[cfg(not(feature = "mp3"))]
        Err("MP3 is not in this build (AUDIO mp3)".into())
    }

    #[cfg(feature = "ogg")]
    mod vorbis {
        use super::super::Decoder;
        use core::ffi::c_void;

        unsafe extern "C" {
            fn rdil_vorbis_open(data: *const u8, size: i32, rate: *mut i32, ch: *mut i32, samples: *mut u32) -> *mut c_void;
            fn rdil_vorbis_read(v: *mut c_void, channels: i32, out: *mut f32, samples: i32) -> i32;
            fn rdil_vorbis_seek(v: *mut c_void, frame: u32) -> i32;
            fn rdil_vorbis_close(v: *mut c_void);
        }

        pub struct Vorbis {
            v: *mut c_void,
            rate: i32,
            ch: i32,
            length: u64,
            /// the bytes stb_vorbis reads from (it keeps a pointer into them)
            _bytes: Vec<u8>,
        }

        // SAFETY: one thread at a time.
        unsafe impl Send for Vorbis {}

        pub fn open(bytes: Vec<u8>) -> Result<Box<dyn Decoder>, String> {
            let (mut rate, mut ch, mut samples) = (0, 0, 0u32);
            // SAFETY: the bytes live in the decoder as long as the handle.
            let v = unsafe { rdil_vorbis_open(bytes.as_ptr(), bytes.len() as i32, &mut rate, &mut ch, &mut samples) };
            if v.is_null() {
                return Err("not an Ogg Vorbis stream this can decode".into());
            }
            if ch <= 0 || rate <= 0 {
                // SAFETY: closed once.
                unsafe { rdil_vorbis_close(v) };
                return Err("an Ogg Vorbis stream with no channels or no sample rate".into());
            }
            Ok(Box::new(Vorbis { v, rate, ch, length: u64::from(samples), _bytes: bytes }))
        }

        impl Decoder for Vorbis {
            fn sample_rate(&self) -> i32 {
                self.rate
            }
            fn channels(&self) -> i32 {
                self.ch
            }
            fn length(&self) -> u64 {
                self.length
            }
            fn read(&mut self, out: &mut [f32], frames: usize) -> usize {
                let ch = self.ch as usize;
                let mut done = 0;
                while done < frames {
                    // SAFETY: room for the rest of the frames asked.
                    let got = unsafe { rdil_vorbis_read(self.v, self.ch, out[done * ch..].as_mut_ptr(), ((frames - done) * ch) as i32) };
                    if got <= 0 {
                        break;
                    }
                    done += got as usize;
                }
                done
            }
            fn seek(&mut self, frame: u64) -> bool {
                // SAFETY: a live handle.
                unsafe { rdil_vorbis_seek(self.v, frame as u32) != 0 }
            }
        }

        impl Drop for Vorbis {
            fn drop(&mut self) {
                // SAFETY: closed once.
                unsafe { rdil_vorbis_close(self.v) };
            }
        }
    }

    pub fn vorbis(r: &mut Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
        #[cfg(feature = "ogg")]
        return vorbis::open(whole(r).ok_or("could not read the Ogg file")?);
        #[cfg(not(feature = "ogg"))]
        Err("Ogg Vorbis is not in this build (AUDIO ogg)".into())
    }

    #[cfg(feature = "flac")]
    mod flac {
        use super::super::{Decoder, Reader};
        use core::ffi::c_void;

        #[repr(C)]
        struct Io {
            rd: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> usize,
            sk: unsafe extern "C" fn(*mut c_void, i64, i32) -> i32,
            tl: unsafe extern "C" fn(*mut c_void, *mut i64) -> i32,
            user: *mut c_void,
        }

        unsafe extern "C" {
            fn rdil_flac_open(io: *mut Io, rate: *mut i32, ch: *mut i32, frames: *mut u64) -> *mut c_void;
            fn rdil_flac_read(f: *mut c_void, frames: u64, out: *mut f32) -> u64;
            fn rdil_flac_seek(f: *mut c_void, frame: u64) -> i32;
            fn rdil_flac_close(f: *mut c_void);
        }

        /// # Safety
        /// `user` is a decoder's boxed reader, alive for the call.
        unsafe fn reader<'a>(user: *mut c_void) -> &'a mut Box<dyn Reader> {
            // SAFETY: the caller's.
            unsafe { &mut *(user as *mut Box<dyn Reader>) }
        }
        unsafe extern "C" fn rd(user: *mut c_void, out: *mut c_void, n: usize) -> usize {
            // SAFETY: dr_flac passes the io's user and `n` bytes at `out`.
            unsafe { reader(user).read(core::slice::from_raw_parts_mut(out as *mut u8, n)) }
        }
        unsafe extern "C" fn sk(user: *mut c_void, off: i64, origin: i32) -> i32 {
            // SAFETY: as rd.
            let r = unsafe { reader(user) };
            let to = off + match origin {
                1 => r.tell() as i64,
                2 => r.size() as i64,
                _ => 0,
            };
            i32::from(to >= 0 && (to as u64) <= r.size() && r.seek(to as u64))
        }
        unsafe extern "C" fn tl(user: *mut c_void, at: *mut i64) -> i32 {
            // SAFETY: as rd; an i64 to write.
            unsafe { *at = reader(user).tell() as i64 };
            1
        }

        pub struct Flac {
            f: *mut c_void,
            rate: i32,
            ch: i32,
            frames: u64,
            _io: Box<Io>,
            _r: Box<Box<dyn Reader>>,
        }

        // SAFETY: one thread at a time.
        unsafe impl Send for Flac {}

        pub fn open(r: Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
            let mut r = Box::new(r);
            let mut io = Box::new(Io { rd, sk, tl, user: &mut *r as *mut Box<dyn Reader> as *mut c_void });
            let (mut rate, mut ch, mut frames) = (0, 0, 0u64);
            // SAFETY: the io block and the reader outlive the handle (both in Flac).
            let f = unsafe { rdil_flac_open(&mut *io, &mut rate, &mut ch, &mut frames) };
            if f.is_null() || ch < 1 || rate < 1 {
                if !f.is_null() {
                    // SAFETY: closed once.
                    unsafe { rdil_flac_close(f) };
                }
                return Err("not a FLAC stream this can decode".into());
            }
            Ok(Box::new(Flac { f, rate, ch, frames, _io: io, _r: r }))
        }

        impl Decoder for Flac {
            fn sample_rate(&self) -> i32 {
                self.rate
            }
            fn channels(&self) -> i32 {
                self.ch
            }
            fn length(&self) -> u64 {
                self.frames
            }
            fn read(&mut self, out: &mut [f32], frames: usize) -> usize {
                let frames = frames.min(out.len() / self.ch as usize);
                // SAFETY: room for `frames` frames.
                unsafe { rdil_flac_read(self.f, frames as u64, out.as_mut_ptr()) as usize }
            }
            fn seek(&mut self, frame: u64) -> bool {
                // SAFETY: a live handle.
                unsafe { rdil_flac_seek(self.f, frame) != 0 }
            }
        }

        impl Drop for Flac {
            fn drop(&mut self) {
                // SAFETY: closed once.
                unsafe { rdil_flac_close(self.f) };
            }
        }
    }

    pub fn flac(r: Box<dyn Reader>) -> Result<Box<dyn Decoder>, String> {
        #[cfg(feature = "flac")]
        return flac::open(r);
        #[cfg(not(feature = "flac"))]
        Err("FLAC is not in this build (AUDIO flac)".into())
    }
}
