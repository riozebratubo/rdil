//! Encoders, and decoding a whole sound at once (DIL's dil_audio_codec.h/.cpp,
//! dil_audio_opus.cpp, dil_audio_mp3enc.cpp).
//!
//! - encode_opus: PCM -> Ogg Opus (RFC 7845), on the vendored libopus (`opus`, which
//!   also lets Player, Clip and the elements play .opus).
//! - encode_mp3: PCM -> MP3 (no ID3), on the vendored shine encoder (`mp3enc`).
//! - decode_all: any file this build decodes -> PCM, in one call.
//!
//! PCM is interleaved float in [-1, 1]. Both encoders resample to a rate their codec
//! takes (the mixer's resampler) and mix down or up to the channels asked for. Any thread.

use crate::decode::{Decoder, Reader, open_decoder};
use crate::dsp::Resampler;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpusOptions {
    /// bits per second
    pub bitrate: i32,
    /// 1 or 2, what the file holds
    pub channels: i32,
    /// 8000, 12000, 16000, 24000 or 48000: what the input is resampled to
    pub coding_rate: i32,
    /// OPUS_APPLICATION_VOIP, else _AUDIO
    pub voice: bool,
    /// 0..10
    pub complexity: i32,
}

impl Default for OpusOptions {
    fn default() -> OpusOptions {
        OpusOptions { bitrate: 24000, channels: 1, coding_rate: 16000, voice: true, complexity: 10 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mp3Options {
    /// as MPEG allows for the rate: 32 is a good voice rate at 16 kHz
    pub bitrate_kbps: i32,
    /// 1 or 2
    pub channels: i32,
    /// an MPEG rate: 8000..48000
    pub sample_rate: i32,
}

impl Default for Mp3Options {
    fn default() -> Mp3Options {
        Mp3Options { bitrate_kbps: 32, channels: 1, sample_rate: 16000 }
    }
}

/// `frames` frames of `channels`-channel PCM at `in_rate` as `out_channels` at
/// `out_rate`. Empty for a rate or a channel count below 1.
pub fn convert(pcm: &[f32], frames: usize, in_rate: i32, channels: i32, out_rate: i32, out_channels: i32) -> Vec<f32> {
    if in_rate <= 0 || out_rate <= 0 || channels < 1 || out_channels < 1 || pcm.len() < frames * channels as usize {
        return Vec::new();
    }
    let (ch, och) = (channels as usize, out_channels as usize);
    let mut mixed = vec![0.0f32; frames * och];
    for f in 0..frames {
        let input = &pcm[f * ch..f * ch + ch];
        let o = &mut mixed[f * och..f * och + och];
        if och == ch {
            o.copy_from_slice(input);
        } else if och == 1 {
            o[0] = input.iter().sum::<f32>() / ch as f32;
        } else {
            for (c, x) in o.iter_mut().enumerate() {
                *x = input[c.min(ch - 1)];
            }
        }
    }
    if in_rate == out_rate || frames == 0 {
        return mixed;
    }
    let mut rs = Resampler::default();
    rs.setup(in_rate, out_rate, och);
    let mut at = 0usize;
    let mut pull = |out: &mut [f32], n: usize| -> usize {
        let take = n.min(frames - at);
        out[..take * och].copy_from_slice(&mixed[at * och..(at + take) * och]);
        at += take;
        take
    };
    let expect = (frames as f64 * f64::from(out_rate) / f64::from(in_rate)) as usize + 1;
    let mut out = vec![0.0f32; expect * och];
    let mut done = 0;
    while done < expect {
        let want = 4096.min(expect - done);
        let got = rs.process(&mut out[done * och..], want, &mut pull);
        if got == 0 {
            break;
        }
        done += got;
    }
    out.truncate(done * och);
    out
}

/// The whole of a sound, decoded: (pcm, rate, channels).
pub fn decode_all(source: Box<dyn Reader>) -> Result<(Vec<f32>, i32, i32), String> {
    let mut d = open_decoder(source)?;
    let (rate, ch) = (d.sample_rate(), d.channels());
    let mut pcm = Vec::new();
    let mut buf = vec![0.0f32; 4096 * ch as usize];
    loop {
        let got = d.read(&mut buf, 4096);
        if got == 0 {
            break;
        }
        pcm.extend_from_slice(&buf[..got * ch as usize]);
    }
    Ok((pcm, rate, ch))
}

// ---- Ogg (RFC 3533), as much as Opus needs ----

const fn crc_table() -> [u32; 256] {
    let mut v = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04c1_1db7 } else { r << 1 };
            k += 1;
        }
        v[i] = r;
        i += 1;
    }
    v
}

static OGG_CRC: [u32; 256] = crc_table();

pub(crate) fn ogg_crc(p: &[u8]) -> u32 {
    p.iter().fold(0u32, |crc, &b| (crc << 8) ^ OGG_CRC[(((crc >> 24) ^ u32::from(b)) & 0xff) as usize])
}

fn put_le(s: &mut Vec<u8>, v: u64, bytes: usize) {
    for i in 0..bytes {
        s.push((v >> (8 * i)) as u8);
    }
}

#[allow(dead_code)]
struct OggWriter {
    out: Vec<u8>,
    serial: u32,
    seq: u32,
}

#[allow(dead_code)]
impl OggWriter {
    fn page(&mut self, packets: &[Vec<u8>], granule: i64, flags: u8) {
        let (mut lacing, mut body) = (Vec::new(), Vec::new());
        for p in packets {
            let mut n = p.len();
            while n >= 255 {
                lacing.push(255u8);
                n -= 255;
            }
            lacing.push(n as u8);
            body.extend_from_slice(p);
        }
        let mut pg = b"OggS".to_vec();
        pg.push(0);
        pg.push(flags);
        put_le(&mut pg, granule as u64, 8);
        put_le(&mut pg, u64::from(self.serial), 4);
        put_le(&mut pg, u64::from(self.seq), 4);
        self.seq += 1;
        put_le(&mut pg, 0, 4);
        pg.push(lacing.len() as u8);
        pg.extend_from_slice(&lacing);
        pg.extend_from_slice(&body);
        let crc = ogg_crc(&pg);
        pg[22..26].copy_from_slice(&crc.to_le_bytes());
        self.out.extend_from_slice(&pg);
    }
}

/// The first logical stream's packets and its last granule position.
#[cfg_attr(not(feature = "opus"), allow(dead_code))]
pub(crate) fn ogg_packets(d: &[u8]) -> Option<(Vec<Vec<u8>>, i64)> {
    let n = d.len();
    let (mut at, mut partial, mut packets) = (0usize, Vec::new(), Vec::new());
    let (mut serial, mut first, mut last) = (0u32, true, -1i64);
    while at + 27 <= n {
        if &d[at..at + 4] != b"OggS" {
            return None;
        }
        let segs = usize::from(d[at + 26]);
        let ser = u32::from_le_bytes([d[at + 14], d[at + 15], d[at + 16], d[at + 17]]);
        let granule = i64::from_le_bytes(d[at + 6..at + 14].try_into().ok()?);
        if at + 27 + segs > n {
            return None;
        }
        let body: usize = d[at + 27..at + 27 + segs].iter().map(|&x| usize::from(x)).sum();
        if at + 27 + segs + body > n {
            return None;
        }
        if first {
            serial = ser;
            first = false;
        }
        if ser == serial {
            let mut p = at + 27 + segs;
            for i in 0..segs {
                let l = usize::from(d[at + 27 + i]);
                partial.extend_from_slice(&d[p..p + l]);
                p += l;
                if l < 255 {
                    packets.push(std::mem::take(&mut partial));
                }
            }
            if granule >= 0 {
                last = granule;
            }
        }
        at += 27 + segs + body;
    }
    (!packets.is_empty()).then_some((packets, last))
}

#[cfg(feature = "opus")]
mod opus {
    use core::ffi::c_void;

    pub const OK: i32 = 0;
    pub const SET_BITRATE: i32 = 4002;
    pub const SET_COMPLEXITY: i32 = 4010;
    pub const SET_SIGNAL: i32 = 4024;
    pub const GET_LOOKAHEAD: i32 = 4027;
    pub const RESET_STATE: i32 = 4028;
    pub const APPLICATION_VOIP: i32 = 2048;
    pub const APPLICATION_AUDIO: i32 = 2049;
    pub const SIGNAL_VOICE: i32 = 3001;

    unsafe extern "C" {
        pub fn opus_decoder_create(fs: i32, channels: i32, err: *mut i32) -> *mut c_void;
        pub fn opus_decoder_destroy(d: *mut c_void);
        pub fn opus_decoder_ctl(d: *mut c_void, request: i32, ...) -> i32;
        pub fn opus_decode_float(d: *mut c_void, data: *const u8, len: i32, pcm: *mut f32, frame_size: i32, fec: i32) -> i32;
        pub fn opus_packet_get_nb_samples(data: *const u8, len: i32, fs: i32) -> i32;
        pub fn opus_encoder_create(fs: i32, channels: i32, application: i32, err: *mut i32) -> *mut c_void;
        pub fn opus_encoder_destroy(e: *mut c_void);
        pub fn opus_encoder_ctl(e: *mut c_void, request: i32, ...) -> i32;
        pub fn opus_encode_float(e: *mut c_void, pcm: *const f32, frame_size: i32, data: *mut u8, max: i32) -> i32;
    }

    pub fn nb_samples(p: &[u8]) -> i32 {
        // SAFETY: a packet's bytes, read only.
        unsafe { opus_packet_get_nb_samples(p.as_ptr(), p.len() as i32, 48000) }
    }
}

/// An Ogg Opus file's decoder (DIL's OpusFileDecoder): mono and stereo, 48 kHz out, the
/// pre-skip and output gain applied, seeks with 80 ms of pre-roll.
#[cfg(feature = "opus")]
struct OpusFile {
    dec: *mut core::ffi::c_void,
    channels: i32,
    gain: f32,
    preskip: u64,
    total: u64,
    packets: Vec<Vec<u8>>,
    start: Vec<u64>,
    frame: Vec<f32>,
    next: usize,
    off: usize,
    have: usize,
    skip: u64,
    pos: u64,
}

// SAFETY: the decoder state is used by one thread at a time.
#[cfg(feature = "opus")]
unsafe impl Send for OpusFile {}

#[cfg(feature = "opus")]
const PRE_ROLL: u64 = 3840;

#[cfg(feature = "opus")]
impl OpusFile {
    fn reset_to(&mut self, frame: u64) {
        // SAFETY: a live decoder; OPUS_RESET_STATE takes no argument.
        unsafe { opus::opus_decoder_ctl(self.dec, opus::RESET_STATE) };
        let want = frame + self.preskip;
        let from = want.saturating_sub(PRE_ROLL);
        let k = self.start.partition_point(|&s| s <= from).saturating_sub(1);
        self.next = k;
        self.skip = self.start.get(k).map_or(0, |&s| want - s);
        self.have = 0;
        self.off = 0;
        self.pos = frame;
    }

    fn decode_next(&mut self) -> bool {
        while self.next < self.packets.len() {
            let p = &self.packets[self.next];
            self.next += 1;
            if p.is_empty() {
                continue;
            }
            // SAFETY: the packet's bytes; room for 5760 frames of `channels`.
            let mut got = unsafe { opus::opus_decode_float(self.dec, p.as_ptr(), p.len() as i32, self.frame.as_mut_ptr(), 5760, 0) };
            if got < 0 {
                got = opus::nb_samples(p).clamp(0, 5760);
                self.frame[..got as usize * self.channels as usize].fill(0.0);
            }
            self.off = 0;
            self.have = got as usize;
            if self.skip > 0 {
                let d = self.skip.min(self.have as u64) as usize;
                self.off += d;
                self.have -= d;
                self.skip -= d as u64;
            }
            if self.have > 0 {
                return true;
            }
        }
        false
    }
}

#[cfg(feature = "opus")]
impl Decoder for OpusFile {
    fn sample_rate(&self) -> i32 {
        48000
    }
    fn channels(&self) -> i32 {
        self.channels
    }
    fn length(&self) -> u64 {
        self.total
    }
    fn read(&mut self, out: &mut [f32], frames: usize) -> usize {
        let ch = self.channels as usize;
        let mut done = 0;
        while done < frames && self.pos < self.total {
            if self.have == 0 {
                if !self.decode_next() {
                    break;
                }
                continue;
            }
            let n = self.have.min(frames - done).min((self.total - self.pos) as usize);
            let src = &self.frame[self.off * ch..(self.off + n) * ch];
            for (d, s) in out[done * ch..(done + n) * ch].iter_mut().zip(src) {
                *d = s * self.gain;
            }
            self.off += n;
            self.have -= n;
            done += n;
            self.pos += n as u64;
        }
        done
    }
    fn seek(&mut self, frame: u64) -> bool {
        self.reset_to(frame.min(self.total));
        true
    }
}

#[cfg(feature = "opus")]
impl Drop for OpusFile {
    fn drop(&mut self) {
        // SAFETY: destroyed once.
        unsafe { opus::opus_decoder_destroy(self.dec) };
    }
}

/// The decoder for an Ogg Opus file's bytes.
pub(crate) fn opus_decoder(d: &[u8]) -> Result<Box<dyn Decoder>, String> {
    #[cfg(not(feature = "opus"))]
    {
        let _ = d;
        Err("Opus is not in this build (AUDIO opus)".into())
    }
    #[cfg(feature = "opus")]
    {
        let (packets, last) = ogg_packets(d).ok_or("not an Ogg Opus file")?;
        if packets.len() < 2 || packets[0].len() < 19 || &packets[0][..8] != b"OpusHead" {
            return Err("not an Ogg Opus file".into());
        }
        let head = &packets[0];
        let channels = i32::from(head[9]);
        let preskip = u64::from(u16::from_le_bytes([head[10], head[11]]));
        if !(1..=2).contains(&channels) || head[18] != 0 {
            return Err("an Opus layout this does not play (only mono and stereo)".into());
        }
        let mut err = 0;
        // SAFETY: a plain constructor.
        let dec = unsafe { opus::opus_decoder_create(48000, channels, &mut err) };
        if dec.is_null() || err != opus::OK {
            return Err("the Opus decoder could not start".into());
        }
        let gain_q8 = i16::from_le_bytes([head[16], head[17]]);
        let gain = if gain_q8 != 0 { 10f32.powf(f32::from(gain_q8) / (20.0 * 256.0)) } else { 1.0 };
        let mut audio: Vec<Vec<u8>> = packets.into_iter().skip(2).collect();
        let mut start = Vec::with_capacity(audio.len());
        let mut at = 0u64;
        for p in &mut audio {
            let ns = opus::nb_samples(p);
            start.push(at);
            if ns > 0 {
                at += ns as u64;
            } else {
                // damaged: nothing to decode
                p.clear();
            }
        }
        let mut total = at.saturating_sub(preskip);
        if last > preskip as i64 && (last as u64) - preskip < total {
            total = last as u64 - preskip;
        }
        let mut f = OpusFile { dec, channels, gain, preskip, total, packets: audio, start, frame: vec![0.0; 5760 * channels as usize], next: 0, off: 0, have: 0, skip: 0, pos: 0 };
        f.reset_to(0);
        Ok(Box::new(f))
    }
}

/// Ogg Opus bytes for `frames` frames of `channels`-channel PCM at `rate`.
pub fn encode_opus(pcm: &[f32], frames: usize, rate: i32, channels: i32, o: &OpusOptions) -> Result<Vec<u8>, String> {
    if !(1..=768_000).contains(&rate) || channels < 1 {
        return Err("the PCM given has no rate or no channels".into());
    }
    #[cfg(not(feature = "opus"))]
    {
        let _ = (pcm, frames, o);
        Err("Opus is not in this build (AUDIO opus)".into())
    }
    #[cfg(feature = "opus")]
    {
        let r = o.coding_rate;
        let ch = if o.channels == 2 { 2 } else { 1 };
        if ![8000, 12000, 16000, 24000, 48000].contains(&r) {
            return Err("Opus codes at 8, 12, 16, 24 or 48 kHz".into());
        }
        let input = convert(pcm, frames, rate, channels, r, ch);
        let n = input.len() / ch as usize;
        let mut err = 0;
        // SAFETY: a plain constructor; destroyed on every way out below.
        let enc = unsafe { opus::opus_encoder_create(r, ch, if o.voice { opus::APPLICATION_VOIP } else { opus::APPLICATION_AUDIO }, &mut err) };
        if enc.is_null() || err != opus::OK {
            return Err("the Opus encoder could not start".into());
        }
        let mut lookahead = 0i32;
        // SAFETY: each request with the argument it takes (an int, or an int to write).
        unsafe {
            opus::opus_encoder_ctl(enc, opus::SET_BITRATE, o.bitrate);
            opus::opus_encoder_ctl(enc, opus::SET_COMPLEXITY, o.complexity);
            if o.voice {
                opus::opus_encoder_ctl(enc, opus::SET_SIGNAL, opus::SIGNAL_VOICE);
            }
            opus::opus_encoder_ctl(enc, opus::GET_LOOKAHEAD, &mut lookahead as *mut i32);
        }
        let preskip = (i64::from(lookahead) * 48000 / i64::from(r)) as i32;
        let mut w = OggWriter { out: Vec::new(), serial: 0x4F50_5553, seq: 0 };
        let mut head = b"OpusHead".to_vec();
        head.push(1);
        head.push(ch as u8);
        put_le(&mut head, preskip as u64, 2);
        // the input's rate, as a player may want to report it
        put_le(&mut head, rate as u64, 4);
        put_le(&mut head, 0, 2);
        head.push(0);
        w.page(&[head], 0, 0x02);
        let mut tags = b"OpusTags".to_vec();
        let vendor = b"libopus 1.5.2";
        put_le(&mut tags, vendor.len() as u64, 4);
        tags.extend_from_slice(vendor);
        put_le(&mut tags, 0, 4);
        w.page(&[tags], 0, 0);
        // 20 ms
        let frame = (r / 50) as usize;
        let chu = ch as usize;
        let mut buf = vec![0.0f32; frame * chu];
        let mut packet = vec![0u8; 4000];
        let mut pending: Vec<Vec<u8>> = Vec::new();
        let (mut pending_bytes, mut pending_segs) = (0usize, 0usize);
        let mut granule = 0i64;
        let total48 = n as i64 * 48000 / i64::from(r);
        let need48 = i64::from(preskip) + total48;
        let mut made48 = 0i64;
        let mut at = 0usize;
        loop {
            buf.fill(0.0);
            let take = if at < n { frame.min(n - at) } else { 0 };
            if take > 0 {
                buf[..take * chu].copy_from_slice(&input[at * chu..(at + take) * chu]);
            }
            // SAFETY: a frame of PCM in, room for 4000 bytes out.
            let bytes = unsafe { opus::opus_encode_float(enc, buf.as_ptr(), frame as i32, packet.as_mut_ptr(), packet.len() as i32) };
            if bytes < 0 {
                // SAFETY: destroyed once.
                unsafe { opus::opus_encoder_destroy(enc) };
                return Err("the Opus encoder failed".into());
            }
            let segs = bytes as usize / 255 + 1;
            if !pending.is_empty() && pending_segs + segs > 255 {
                w.page(&pending, granule, 0);
                pending.clear();
                pending_bytes = 0;
                pending_segs = 0;
            }
            pending.push(packet[..bytes as usize].to_vec());
            pending_bytes += bytes as usize;
            pending_segs += segs;
            granule += 960;
            made48 += 960;
            let last = made48 >= need48;
            if last || pending.len() >= 50 || pending_bytes > 60000 {
                let g = if last { i64::from(preskip) + total48 } else { granule };
                w.page(&pending, g, if last { 0x04 } else { 0 });
                pending.clear();
                pending_bytes = 0;
                pending_segs = 0;
            }
            if last {
                break;
            }
            at += frame;
        }
        // SAFETY: destroyed once.
        unsafe { opus::opus_encoder_destroy(enc) };
        Ok(w.out)
    }
}

#[cfg(feature = "mp3enc")]
mod shine {
    use core::ffi::c_void;

    #[repr(C)]
    pub struct Wave {
        pub channels: i32,
        pub samplerate: i32,
    }
    #[repr(C)]
    pub struct Mpeg {
        pub mode: i32,
        pub bitr: i32,
        pub emph: i32,
        pub copyright: i32,
        pub original: i32,
    }
    #[repr(C)]
    pub struct Config {
        pub wave: Wave,
        pub mpeg: Mpeg,
    }

    pub const PCM_MONO: i32 = 1;
    pub const PCM_STEREO: i32 = 2;
    pub const JOINT_STEREO: i32 = 1;
    pub const MONO: i32 = 3;

    unsafe extern "C" {
        pub fn shine_set_config_mpeg_defaults(mpeg: *mut Mpeg);
        pub fn shine_check_config(freq: i32, bitr: i32) -> i32;
        pub fn shine_initialise(config: *mut Config) -> *mut c_void;
        pub fn shine_samples_per_pass(s: *mut c_void) -> i32;
        pub fn shine_encode_buffer_interleaved(s: *mut c_void, data: *mut i16, written: *mut i32) -> *mut u8;
        pub fn shine_flush(s: *mut c_void, written: *mut i32) -> *mut u8;
        pub fn shine_close(s: *mut c_void);
    }
}

/// MP3 bytes (MPEG-1/2 layer III, no ID3) for the PCM given.
pub fn encode_mp3(pcm: &[f32], frames: usize, rate: i32, channels: i32, o: &Mp3Options) -> Result<Vec<u8>, String> {
    if !(1..=768_000).contains(&rate) || channels < 1 {
        return Err("the PCM given has no rate or no channels".into());
    }
    #[cfg(not(feature = "mp3enc"))]
    {
        let _ = (pcm, frames, o);
        Err("MP3 encoding is not in this build (AUDIO mp3enc)".into())
    }
    #[cfg(feature = "mp3enc")]
    {
        let ch = if o.channels == 2 { 2 } else { 1 };
        // SAFETY: a plain check.
        if unsafe { shine::shine_check_config(o.sample_rate, o.bitrate_kbps) } < 0 {
            return Err("MP3 has no such rate and bitrate together".into());
        }
        let input = convert(pcm, frames, rate, channels, o.sample_rate, ch);
        let n = input.len() / ch as usize;
        let mut config = shine::Config { wave: shine::Wave { channels: if ch == 2 { shine::PCM_STEREO } else { shine::PCM_MONO }, samplerate: o.sample_rate }, mpeg: shine::Mpeg { mode: 0, bitr: 0, emph: 0, copyright: 0, original: 0 } };
        // SAFETY: the defaults written into the struct shine reads; then the encoder made
        // from it, closed below; each buffer it hands back is read before the next call.
        unsafe {
            shine::shine_set_config_mpeg_defaults(&mut config.mpeg);
            config.mpeg.mode = if ch == 2 { shine::JOINT_STEREO } else { shine::MONO };
            config.mpeg.bitr = o.bitrate_kbps;
            let s = shine::shine_initialise(&mut config);
            if s.is_null() {
                return Err("the MP3 encoder could not start".into());
            }
            // frames per call
            let per = shine::shine_samples_per_pass(s) as usize;
            let chu = ch as usize;
            let mut buf = vec![0i16; per * chu];
            let mut out = Vec::new();
            let mut at = 0;
            while at < n {
                buf.fill(0);
                let take = per.min(n - at);
                for i in 0..take * chu {
                    buf[i] = (input[at * chu + i].clamp(-1.0, 1.0) * 32767.0) as i16;
                }
                let mut written = 0;
                let data = shine::shine_encode_buffer_interleaved(s, buf.as_mut_ptr(), &mut written);
                if !data.is_null() && written > 0 {
                    out.extend_from_slice(core::slice::from_raw_parts(data, written as usize));
                }
                at += per;
            }
            let mut written = 0;
            let data = shine::shine_flush(s, &mut written);
            if !data.is_null() && written > 0 {
                out.extend_from_slice(core::slice::from_raw_parts(data, written as usize));
            }
            shine::shine_close(s);
            Ok(out)
        }
    }
}
