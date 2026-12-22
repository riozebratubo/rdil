//! rdil's WAV writer and reader (DIL's dil_wav.h), next to rdil-image's
//! PNG/JPEG encoders.
//!
//! ```ignore
//! let mut w = WavWriter::default();
//! w.open("take.wav", 2, 48000, Format::Pcm16);
//! w.write(&frames_bytes, frame_count);   // may be called more than once
//! w.close();                              // patches the RIFF/data sizes
//! let bytes = encode_wav(&frames_bytes, frame_count, 2, 48000, Format::Pcm16);
//! ```
//!
//! PCM16/PCM24/PCM32F only (format tags 1 and 3); samples interleaved and little-endian. The
//! reader walks RIFF/WAVE/fmt/data, skipping other chunks, and reads PCM (8/16/24/32-bit) and
//! IEEE float, plainly or as WAVE_FORMAT_EXTENSIBLE; 8-bit comes back as PCM16 and 32-bit
//! integers as PCM32F. The file readers read only the headers, and the data chunk when asked.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Pcm16,
    Pcm24,
    Pcm32F,
}

/// Bytes per sample of one channel: 2, 3, 4.
pub fn bytes_per_sample(format: Format) -> usize {
    match format {
        Format::Pcm16 => 2,
        Format::Pcm24 => 3,
        Format::Pcm32F => 4,
    }
}

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// The most data a RIFF file can describe: its size field (36 + data + the pad byte) is 32
/// bits.
const MAX_DATA: u64 = 0xFFFF_FFFF - 36 - 1;
/// KSDATAFORMAT_SUBTYPE_PCM / _IEEE_FLOAT past their first two bytes (the plain tag).
const SUBTYPE_TAIL: [u8; 14] = [0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];

fn u16_at(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn u32_at(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

fn header(channels: usize, sample_rate: u32, format: Format, data_bytes: u64, pad: u64) -> Vec<u8> {
    let bps = bytes_per_sample(format);
    let block_align = (channels * bps) as u16;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&((36 + data_bytes + pad) as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&(if format == Format::Pcm32F { FORMAT_FLOAT } else { FORMAT_PCM }).to_le_bytes());
    h.extend_from_slice(&(channels as u16).to_le_bytes());
    h.extend_from_slice(&sample_rate.to_le_bytes());
    h.extend_from_slice(&(sample_rate * block_align as u32).to_le_bytes());
    h.extend_from_slice(&block_align.to_le_bytes());
    h.extend_from_slice(&((bps * 8) as u16).to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(data_bytes as u32).to_le_bytes());
    h
}

/// A streaming writer: open() writes a placeholder header, write() appends interleaved
/// sample bytes any number of times, close() patches the RIFF and data sizes. Dropping one
/// still open closes it.
#[derive(Debug, Default)]
pub struct WavWriter {
    f: Option<File>,
    channels: usize,
    format: Format,
    data_bytes: u64,
}

impl Drop for WavWriter {
    fn drop(&mut self) {
        self.close();
    }
}

impl WavWriter {
    pub fn open(&mut self, path: &str, channels: usize, sample_rate: u32, format: Format) -> bool {
        self.close();
        if channels < 1 || sample_rate == 0 {
            return false;
        }
        let Ok(mut f) = File::create(path) else { return false };
        if f.write_all(&header(channels, sample_rate, format, 0, 0)).is_err() {
            return false;
        }
        (self.f, self.channels, self.format, self.data_bytes) = (Some(f), channels, format, 0);
        true
    }

    pub fn is_open(&self) -> bool {
        self.f.is_some()
    }

    /// `frames` frames of `data` (frames * channels * bytes_per_sample bytes, already in the
    /// writer's format). Refuses what would take the data past 4 GB.
    pub fn write(&mut self, data: &[u8], frames: usize) -> bool {
        let Some(f) = self.f.as_mut() else { return false };
        if frames == 0 {
            return true;
        }
        let per = (self.channels * bytes_per_sample(self.format)) as u64;
        if frames as u64 > (MAX_DATA - self.data_bytes) / per {
            return false; // past what a RIFF size can say
        }
        let bytes = frames as u64 * per;
        if (data.len() as u64) < bytes || f.write_all(&data[..bytes as usize]).is_err() {
            return false;
        }
        self.data_bytes += bytes;
        true
    }

    /// Patches the header and closes the file; safe to call more than once. False when the
    /// header could not be patched or the file not flushed (a full disk).
    pub fn close(&mut self) -> bool {
        let Some(mut f) = self.f.take() else { return true };
        // An odd data chunk is followed by a pad byte, which the RIFF size counts and the
        // data size does not (24-bit mono, an odd number of frames).
        let pad = self.data_bytes & 1;
        let mut ok = pad == 0 || f.write_all(&[0]).is_ok();
        ok = ok && f.seek(SeekFrom::Start(4)).is_ok() && f.write_all(&((36 + self.data_bytes + pad) as u32).to_le_bytes()).is_ok();
        ok = ok && f.seek(SeekFrom::Start(40)).is_ok() && f.write_all(&(self.data_bytes as u32).to_le_bytes()).is_ok();
        ok && f.flush().is_ok()
    }
}

/// One call: an interleaved buffer wrapped in a WAV file image, in memory.
pub fn encode_wav(data: &[u8], frames: usize, channels: usize, sample_rate: u32, format: Format) -> Vec<u8> {
    if channels < 1 || sample_rate == 0 {
        return Vec::new();
    }
    let per = (channels * bytes_per_sample(format)) as u64;
    if frames as u64 > MAX_DATA / per {
        return Vec::new();
    }
    let data_bytes = frames as u64 * per;
    if (data.len() as u64) < data_bytes {
        return Vec::new();
    }
    let pad = data_bytes & 1;
    let mut out = header(channels, sample_rate, format, data_bytes, pad);
    out.extend_from_slice(&data[..data_bytes as usize]);
    if pad == 1 {
        out.push(0);
    }
    out
}

/// The same, written straight to a file.
pub fn write_wav_file(path: &str, data: &[u8], frames: usize, channels: usize, sample_rate: u32, format: Format) -> bool {
    let mut w = WavWriter::default();
    if !w.open(path, channels, sample_rate, format) {
        return false;
    }
    let ok = w.write(data, frames);
    w.close() && ok
}

// ---- reader ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WavInfo {
    pub ok: bool,
    pub channels: usize,
    pub sample_rate: u32,
    pub format: Format,
    pub frame_count: u64,
}

/// What the chunk walk found. Every bound is checked by subtraction (review 2026-11-02h).
#[derive(Default)]
struct Chunks {
    format_tag: u16,
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
    have_fmt: bool,
    data_at: u64,
    data_bytes: u64,
    have_data: bool,
}

/// The fmt chunk's body (at least 16 bytes).
fn read_fmt(body: &[u8], c: &mut Chunks) {
    c.format_tag = u16_at(body);
    c.channels = u16_at(&body[2..]);
    c.sample_rate = u32_at(&body[4..]);
    c.bits_per_sample = u16_at(&body[14..]);
    c.have_fmt = true;
    // WAVE_FORMAT_EXTENSIBLE: cbSize 22, then valid bits, the channel mask and the subformat
    // GUID, whose first two bytes are the tag.
    if c.format_tag == FORMAT_EXTENSIBLE {
        c.format_tag = if body.len() >= 40 && body[26..40] == SUBTYPE_TAIL { u16_at(&body[24..]) } else { 0 };
    }
}

/// The chunks of a WAV image, or of a file read a header at a time (`read(at, n)`).
fn walk(size: u64, mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>, c: &mut Chunks) -> bool {
    let Some(head) = read(0, 12).filter(|_| size >= 12) else { return false };
    if &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return false;
    }
    let mut pos = 12u64;
    while size - pos >= 8 {
        let Some(ch) = read(pos, 8) else { break };
        let body = pos + 8;
        let n = (u32_at(&ch[4..]) as u64).min(size - body); // a truncated last chunk: what is there
        if &ch[..4] == b"fmt " && n >= 16 {
            match read(body, n.min(40) as usize) {
                Some(fmt) => read_fmt(&fmt, c),
                None => return false,
            }
        } else if &ch[..4] == b"data" && !c.have_data {
            (c.data_at, c.data_bytes, c.have_data) = (body, n, true);
        }
        // Chunks are word-aligned; past the end, the walk is over.
        let step = n + (n & 1);
        if step >= size - body {
            break;
        }
        pos = body + step;
    }
    true
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Convert {
    #[default]
    None,
    U8ToPcm16,
    S32ToFloat,
}

#[derive(Default)]
struct Layout {
    info: WavInfo,
    convert: Convert,
    /// per sample, in the file
    stored_bytes: usize,
}

fn layout_of(c: &Chunks) -> Layout {
    let mut l = Layout::default();
    if !c.have_fmt || !c.have_data || c.channels == 0 || c.sample_rate == 0 {
        return l;
    }
    let fmt = match (c.format_tag, c.bits_per_sample) {
        (FORMAT_PCM, 16) => Format::Pcm16,
        (FORMAT_PCM, 24) => Format::Pcm24,
        (FORMAT_FLOAT, 32) => Format::Pcm32F,
        (FORMAT_PCM, 8) => {
            l.convert = Convert::U8ToPcm16;
            Format::Pcm16
        }
        // 32-bit integers, and 24 valid bits in a 32-bit container: the same samples.
        (FORMAT_PCM, 32) => {
            l.convert = Convert::S32ToFloat;
            Format::Pcm32F
        }
        _ => return l, // an encoding this reader does not know
    };
    l.stored_bytes = c.bits_per_sample as usize / 8;
    l.info = WavInfo { ok: true, channels: c.channels as usize, sample_rate: c.sample_rate, format: fmt, frame_count: c.data_bytes / (c.channels as u64 * l.stored_bytes as u64) };
    l
}

/// The data chunk's whole frames, widened as the layout says.
fn converted(p: &[u8], l: &Layout) -> Vec<u8> {
    let samples = (l.info.frame_count * l.info.channels as u64) as usize;
    match l.convert {
        Convert::None => p[..samples * l.stored_bytes].to_vec(),
        Convert::U8ToPcm16 => p[..samples].iter().flat_map(|&b| (((b as i32 - 128) * 256) as i16).to_le_bytes()).collect(),
        Convert::S32ToFloat => p[..samples * 4].chunks_exact(4).flat_map(|s| (u32_at(s) as i32 as f32 / 2_147_483_648.0).to_le_bytes()).collect(),
    }
}

fn walk_bytes(bytes: &[u8], c: &mut Chunks) -> bool {
    walk(bytes.len() as u64, |at, n| bytes.get(at as usize..at as usize + n).map(<[u8]>::to_vec), c)
}

pub fn read_wav_info(bytes: &[u8]) -> WavInfo {
    let mut c = Chunks::default();
    if walk_bytes(bytes, &mut c) { layout_of(&c).info } else { WavInfo::default() }
}

/// The data chunk's whole frames (empty, with `info.ok` false, on a file this reader does not
/// recognise), and what they are.
pub fn read_wav_pcm(bytes: &[u8]) -> (Vec<u8>, WavInfo) {
    let mut c = Chunks::default();
    let l = if walk_bytes(bytes, &mut c) { layout_of(&c) } else { Layout::default() };
    if !l.info.ok {
        return (Vec::new(), l.info);
    }
    (converted(&bytes[c.data_at as usize..], &l), l.info)
}

fn walk_file(f: &mut File, c: &mut Chunks) -> bool {
    let size = f.metadata().map_or(0, |m| m.len());
    walk(
        size,
        |at, n| {
            let mut b = vec![0u8; n];
            (f.seek(SeekFrom::Start(at)).is_ok() && f.read_exact(&mut b).is_ok()).then_some(b)
        },
        c,
    )
}

/// Only the headers are read (review 2026-11-21c).
pub fn read_wav_info_file(path: &str) -> WavInfo {
    let Ok(mut f) = File::open(path) else { return WavInfo::default() };
    let mut c = Chunks::default();
    if walk_file(&mut f, &mut c) { layout_of(&c).info } else { WavInfo::default() }
}

/// Only the data chunk is read, once.
pub fn read_wav_pcm_file(path: &str) -> (Vec<u8>, WavInfo) {
    let Ok(mut f) = File::open(path) else { return (Vec::new(), WavInfo::default()) };
    let mut c = Chunks::default();
    let l = if walk_file(&mut f, &mut c) { layout_of(&c) } else { Layout::default() };
    if !l.info.ok {
        return (Vec::new(), WavInfo::default());
    }
    let bytes = l.info.frame_count * l.info.channels as u64 * l.stored_bytes as u64;
    let mut raw = vec![0u8; bytes as usize];
    if bytes > 0 && (f.seek(SeekFrom::Start(c.data_at)).is_err() || f.read_exact(&mut raw).is_err()) {
        return (Vec::new(), WavInfo::default());
    }
    if l.convert == Convert::None {
        return (raw, l.info);
    }
    (converted(&raw, &l), l.info)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> String {
        let d = std::env::temp_dir().join("rdil-wav-test");
        let _ = std::fs::create_dir_all(&d);
        d.join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn round_trips_every_format_in_memory_and_on_disk() {
        for (fmt, ch) in [(Format::Pcm16, 2), (Format::Pcm24, 1), (Format::Pcm32F, 2)] {
            let frames = 7; // odd: 24-bit mono has a pad byte
            let data: Vec<u8> = (0..frames * ch * bytes_per_sample(fmt)).map(|i| (i * 37 + 5) as u8).collect();
            let img = encode_wav(&data, frames, ch, 44100, fmt);
            let (pcm, info) = read_wav_pcm(&img);
            assert!(info.ok);
            assert_eq!((info.channels, info.sample_rate, info.format, info.frame_count), (ch, 44100, fmt, frames as u64));
            assert_eq!(pcm, data);
            assert_eq!(img.len() % 2, 0, "the pad byte");
            let path = tmp(&format!("rt-{fmt:?}.wav"));
            let mut w = WavWriter::default();
            assert!(w.open(&path, ch, 44100, fmt));
            let half = frames / 2;
            let cut = half * ch * bytes_per_sample(fmt);
            assert!(w.write(&data[..cut], half) && w.write(&data[cut..], frames - half));
            assert!(w.close() && w.close());
            assert_eq!(std::fs::read(&path).unwrap_or_default(), img, "streamed = one call");
            assert_eq!(read_wav_info_file(&path), info);
            assert_eq!(read_wav_pcm_file(&path), (data.clone(), info));
        }
    }

    #[test]
    fn reads_other_chunks_extensible_8_and_32_bit_and_truncation() {
        // a LIST chunk before fmt, 8-bit mono
        let mut b = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        b.extend_from_slice(&[1, 0, 1, 0, 0x44, 0xAC, 0, 0, 0x44, 0xAC, 0, 0, 1, 0, 8, 0]);
        b.extend_from_slice(b"data\x03\0\0\0");
        b.extend_from_slice(&[0, 128, 255, 0]);
        let (pcm, info) = read_wav_pcm(&b);
        assert!(info.ok && info.format == Format::Pcm16 && info.frame_count == 3);
        assert_eq!(pcm, [0x00, 0x80, 0x00, 0x00, 0x00, 0x7F]); // -32768, 0, 32512
        // EXTENSIBLE, 32-bit integer stereo -> float
        let mut e = b"RIFF\0\0\0\0WAVEfmt \x28\0\0\0".to_vec();
        e.extend_from_slice(&[0xFE, 0xFF, 2, 0, 0x80, 0xBB, 0, 0, 0, 0, 0, 0, 8, 0, 32, 0, 22, 0, 32, 0, 3, 0, 0, 0, 1, 0]);
        e.extend_from_slice(&SUBTYPE_TAIL);
        e.extend_from_slice(b"data\x10\0\0\0");
        for v in [i32::MIN, 0, 1 << 30, -(1 << 30)] {
            e.extend_from_slice(&v.to_le_bytes());
        }
        let (pcm, info) = read_wav_pcm(&e);
        assert!(info.ok && info.format == Format::Pcm32F && info.channels == 2 && info.frame_count == 2);
        let f: Vec<f32> = pcm.chunks_exact(4).map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]])).collect();
        assert_eq!(f, [-1.0, 0.0, 0.5, -0.5]);
        // a data chunk claiming more than the file holds: what is there, whole frames
        let mut t = encode_wav(&[1, 2, 3, 4, 5, 6, 7, 8], 4, 1, 8000, Format::Pcm16);
        t.truncate(t.len() - 3);
        let (pcm, info) = read_wav_pcm(&t);
        assert!(info.ok && info.frame_count == 2 && pcm == [1, 2, 3, 4]);
        // not a WAV
        assert!(!read_wav_info(b"RIFF\0\0\0\0AVI ").ok);
        assert!(!read_wav_info(&[]).ok);
        assert!(!read_wav_info_file(&tmp("no-such.wav")).ok);
    }
}
