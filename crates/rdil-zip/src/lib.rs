//! rdil's ZIP (DIL's dil/zip, dil_zip.h): a read-only [`Archive`], enough for what apps
//! open -- EPUB books, APK-like bundles, any archive that arrives as a file or as bytes --
//! and a [`Writer`].
//!
//! Opening reads the central directory and nothing else; a member is read, and inflated,
//! only when asked for. Members are stored or deflated (rdil-image's inflate, the one under
//! the PNG decoder), their sizes and CRC-32 are checked, ZIP64 sizes and archives with
//! something prepended are understood. Encrypted members, and the rarer compression methods
//! (bzip2, LZMA, deflate64, ...), are refused by name rather than read wrongly.
//!
//! Archives are untrusted. The directory is bounds-checked, an entry's declared size is
//! never believed past what its deflate stream can hold, and read() takes a `max_size` so a
//! hostile member cannot ask for the address space.
//!
//! [`Archive::read_to`] streams a member to a sink instead, through rdil-image's streaming
//! inflater, for members bigger than memory; each entry keeps its name's bytes as stored and
//! its flags, for a caller that decodes names without the UTF-8 flag in a code page of its
//! own (an app's zip, D95).
//!
//! Nothing panics: every failure is a false, and error() says what was wrong in a sentence.
//! Pay for use: a crate of its own, linked only by an app that names it. An Archive is not
//! shared between threads (it keeps one file position); open one per thread.

mod writer;

pub use writer::{AddError, Method, Writer};

/// Raw deflate, as a member holds it (rdil-image's compressor): for a member deflated ahead
/// and given to [`Writer::add_deflated`]. `level` 1 fast .. 9 small.
pub fn deflate(data: &[u8], level: i32) -> Vec<u8> {
    rdil_image::deflate::compress(data, level)
}

/// Raw deflate undone, whole: None for a stream that is damaged, cut short, or comes to more
/// than `max_size` bytes (0: any). A zlib stream is this after its two first bytes.
pub fn inflate(data: &[u8], max_size: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    rdil_image::inflate::inflate(data, &mut out, max_size, max_size).map(|_| out)
}

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// One member, as the central directory describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// as stored: UTF-8 in every archive worth opening (read lossily when it is not; the
    /// Info-ZIP UTF-8 name record's when there is one)
    pub name: String,
    /// the name's bytes as the directory has them
    pub raw_name: Vec<u8>,
    /// the general purpose flags (bit 11: the name is UTF-8)
    pub flags: u16,
    /// the external attributes (MS-DOS's in the low 16 bits: 0x10 a directory)
    pub external_attrs: u32,
    /// the system it was made on: 0 MS-DOS (and Windows), 3 Unix, 19 macOS
    pub made_on: u8,
    /// uncompressed
    pub size: u64,
    pub compressed_size: u64,
    pub crc32: u32,
    /// 0 stored, 8 deflate
    pub method: u16,
    pub is_dir: bool,
    pub encrypted: bool,
    /// where the member's local header is, from the start of the archive
    pub offset: u64,
    /// MS-DOS date and time, as stored; [`dos_to_unix`] turns them into seconds
    pub dos_date: u16,
    pub dos_time: u16,
}

impl Entry {
    /// The item's mode as Unix writes it, its kind in the bits above the permissions (0o040000
    /// a folder, 0o100000 a file, 0o120000 a link); None: not made on Unix.
    pub fn mode(&self) -> Option<u32> {
        (self.made_on == 3).then_some(self.external_attrs >> 16)
    }
}

fn le16(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}
fn le64(p: &[u8]) -> u64 {
    le32(p) as u64 | ((le32(&p[4..]) as u64) << 32)
}

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_EOCD64: u32 = 0x0606_4b50;
const SIG_LOCATOR64: u32 = 0x0706_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_LOCAL: u32 = 0x0403_4b50;
const MAX_ENTRIES: u64 = 1 << 20;

/// Slicing by 8: t[0] is the usual byte table, and t[k][i] is byte i's CRC followed by k zero
/// bytes, so eight bytes are folded in with eight independent lookups.
static CRC: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut i = 0;
    while i < 256 {
        let mut k = 1;
        while k < 8 {
            t[k][i] = t[0][(t[k - 1][i] & 0xFF) as usize] ^ (t[k - 1][i] >> 8);
            k += 1;
        }
        i += 1;
    }
    t
};

/// CRC-32 (IEEE, the one zip and PNG use). `seed` continues an earlier result.
pub fn crc32(data: &[u8], seed: u32) -> u32 {
    let mut c = !seed;
    let mut chunks = data.chunks_exact(8);
    for p in &mut chunks {
        let lo = c ^ le32(p);
        let hi = le32(&p[4..]);
        c = CRC[7][(lo & 0xFF) as usize]
            ^ CRC[6][((lo >> 8) & 0xFF) as usize]
            ^ CRC[5][((lo >> 16) & 0xFF) as usize]
            ^ CRC[4][(lo >> 24) as usize]
            ^ CRC[3][(hi & 0xFF) as usize]
            ^ CRC[2][((hi >> 8) & 0xFF) as usize]
            ^ CRC[1][((hi >> 16) & 0xFF) as usize]
            ^ CRC[0][(hi >> 24) as usize];
    }
    for &b in chunks.remainder() {
        c = CRC[0][((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// An entry's DOS date and time as seconds since 1970 (local time taken as UTC: a zip does
/// not say which zone it was made in).
pub fn dos_to_unix(dos_date: u16, dos_time: u16) -> i64 {
    let year = 1980 + (dos_date >> 9) as i64;
    let mut mon = ((dos_date >> 5) & 15) as i64;
    let mut day = (dos_date & 31) as i64;
    if !(1..=12).contains(&mon) {
        mon = 1;
    }
    if day < 1 {
        day = 1;
    }
    let hour = (dos_time >> 11) as i64;
    let min = ((dos_time >> 5) & 63) as i64;
    let sec = ((dos_time & 31) * 2) as i64;
    // Days since 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = year - if mon <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (mon + if mon > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + hour * 3600 + min * 60 + sec
}

enum Source<'a> {
    None,
    Memory(&'a [u8]),
    File(File),
}

/// A read-only ZIP archive, over a file or over bytes the caller holds (`'a`).
pub struct Archive<'a> {
    src: Source<'a>,
    length: u64,
    /// bytes before the archive proper (a stub, an SFX)
    base: u64,
    open: bool,
    error: String,
    entries: Vec<Entry>,
    index: Option<HashMap<String, usize>>,
}

impl Default for Archive<'_> {
    fn default() -> Self {
        Archive { src: Source::None, length: 0, base: 0, open: false, error: String::new(), entries: Vec::new(), index: None }
    }
}

impl<'a> Archive<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    fn fail(&mut self, what: &str) -> bool {
        self.error = what.to_string();
        false
    }

    /// Opens the file at `path` and reads its directory. The file stays open, so reads are
    /// cheap and memory stays small; close() lets go of it.
    pub fn open(&mut self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        self.close();
        self.error.clear();
        if path.as_os_str().is_empty() {
            return self.fail("there is no file name");
        }
        let Ok(mut f) = File::open(path) else { return self.fail("the file cannot be opened") };
        let Ok(size) = f.seek(SeekFrom::End(0)) else { return self.fail("the file cannot be read") };
        self.src = Source::File(f);
        self.length = size;
        self.finish_open()
    }

    /// The same over bytes the caller holds. They are not copied.
    pub fn open_memory(&mut self, data: &'a [u8]) -> bool {
        self.close();
        self.error.clear();
        self.src = Source::Memory(data);
        self.length = data.len() as u64;
        self.finish_open()
    }

    fn finish_open(&mut self) -> bool {
        if !self.read_directory() {
            let why = std::mem::take(&mut self.error);
            self.close();
            self.error = why;
            return false;
        }
        self.open = true;
        true
    }

    pub fn close(&mut self) {
        self.src = Source::None;
        self.length = 0;
        self.base = 0;
        self.open = false;
        self.index = None;
        self.entries.clear();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
    /// What went wrong with the last open() or read(), in words for a person.
    pub fn error(&self) -> &str {
        &self.error
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> bool {
        let n = dst.len() as u64;
        if offset > self.length || n > self.length - offset {
            return false;
        }
        match &mut self.src {
            Source::Memory(m) => {
                dst.copy_from_slice(&m[offset as usize..(offset + n) as usize]);
                true
            }
            Source::File(f) => f.seek(SeekFrom::Start(offset)).is_ok() && (n == 0 || f.read_exact(dst).is_ok()),
            Source::None => false,
        }
    }

    fn read_directory(&mut self) -> bool {
        self.entries.clear();
        if self.length < 22 {
            return self.fail("it is too small to be a zip archive");
        }
        // The end record is in the last 22 + 65535 bytes.
        let tail_size = self.length.min(22 + 65535) as usize;
        let mut tail = vec![0u8; tail_size];
        if !self.read_at(self.length - tail_size as u64, &mut tail) {
            return self.fail("it cannot be read");
        }
        let mut at = None;
        for i in (0..=tail_size - 22).rev() {
            if le32(&tail[i..]) == SIG_EOCD && i + 22 + le16(&tail[i + 20..]) as usize <= tail_size {
                at = Some(i);
                break;
            }
        }
        let Some(at) = at else { return self.fail("it is not a zip archive (no end-of-directory record)") };
        let e = &tail[at..];
        let eocd_pos = self.length - tail_size as u64 + at as u64;
        let mut total = le16(&e[10..]) as u64;
        let mut cd_size = le32(&e[12..]) as u64;
        let mut cd_off = le32(&e[16..]) as u64;
        let mut end_of_cd = eocd_pos; // where the directory stops, for a prefix
        if le16(&e[4..]) != 0 || le16(&e[6..]) != 0 {
            return self.fail("it is one part of a split archive, which DIL does not read");
        }
        if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_off == 0xFFFF_FFFF {
            let mut loc = [0u8; 20];
            let has_locator = eocd_pos >= 20 && self.read_at(eocd_pos - 20, &mut loc) && le32(&loc) == SIG_LOCATOR64;
            if has_locator {
                let mut z64 = le64(&loc[8..]);
                let mut rec = [0u8; 56];
                if !self.read_at(z64, &mut rec) || le32(&rec) != SIG_EOCD64 {
                    // A stub before the archive moves it: the record normally sits right
                    // before the locator.
                    z64 = eocd_pos.saturating_sub(76);
                    if eocd_pos < 76 || !self.read_at(z64, &mut rec) || le32(&rec) != SIG_EOCD64 {
                        return self.fail("its directory is damaged (a ZIP64 record is missing)");
                    }
                }
                total = le64(&rec[32..]);
                cd_size = le64(&rec[40..]);
                cd_off = le64(&rec[48..]);
                end_of_cd = z64;
            } else if cd_size == 0xFFFF_FFFF || cd_off == 0xFFFF_FFFF {
                return self.fail("its directory is damaged (a ZIP64 record is missing)");
            }
            // else: exactly 65535 members, which the classic record holds.
        }
        if cd_size > self.length || total > MAX_ENTRIES || total > cd_size / 46 + 1 {
            return self.fail("its directory is damaged (the sizes do not add up)");
        }
        // Something before the archive -- a self-extractor's stub -- shifts every offset in
        // it by the same amount, which is how far the directory is from where it says it is.
        self.base = 0;
        if end_of_cd >= cd_size && end_of_cd - cd_size > cd_off {
            self.base = end_of_cd - cd_size - cd_off;
        }
        let mut cd = vec![0u8; cd_size as usize];
        if !self.read_at(self.base + cd_off, &mut cd) {
            return self.fail("its directory runs past the end of the file");
        }
        self.entries.reserve(total as usize);
        let mut pos = 0usize;
        while pos + 46 <= cd.len() && le32(&cd[pos..]) == SIG_CENTRAL {
            let h = &cd[pos..];
            let (nlen, elen, clen) = (le16(&h[28..]) as usize, le16(&h[30..]) as usize, le16(&h[32..]) as usize);
            if pos + 46 + nlen + elen + clen > cd.len() {
                return self.fail("its directory is damaged (an entry runs past its end)");
            }
            let flags = le16(&h[8..]);
            let mut en = Entry {
                method: le16(&h[10..]),
                dos_time: le16(&h[12..]),
                dos_date: le16(&h[14..]),
                crc32: le32(&h[16..]),
                compressed_size: le32(&h[20..]) as u64,
                size: le32(&h[24..]) as u64,
                offset: le32(&h[42..]) as u64,
                encrypted: flags & 0x0001 != 0 || flags & 0x0040 != 0,
                flags,
                external_attrs: le32(&h[38..]),
                made_on: h[5],
                ..Entry::default()
            };
            let raw_name = &h[46..46 + nlen];
            en.raw_name = raw_name.to_vec();
            en.name = String::from_utf8_lossy(raw_name).into_owned();
            // The extra field: ZIP64 numbers for whatever overflowed, and the Info-ZIP
            // record that carries the name in UTF-8 when the archive's own is in some other
            // encoding.
            let mut x = &h[46 + nlen..46 + nlen + elen];
            while x.len() >= 4 {
                let (id, sz) = (le16(x), le16(&x[2..]) as usize);
                if 4 + sz > x.len() {
                    break;
                }
                let d = &x[4..4 + sz];
                if id == 0x0001 {
                    let mut k = 0;
                    if le32(&h[24..]) == 0xFFFF_FFFF && k + 8 <= sz {
                        en.size = le64(&d[k..]);
                        k += 8;
                    }
                    if le32(&h[20..]) == 0xFFFF_FFFF && k + 8 <= sz {
                        en.compressed_size = le64(&d[k..]);
                        k += 8;
                    }
                    if le32(&h[42..]) == 0xFFFF_FFFF && k + 8 <= sz {
                        en.offset = le64(&d[k..]);
                    }
                } else if id == 0x7075 && sz > 5 && d[0] == 1 && le32(&d[1..]) == crc32(raw_name, 0) {
                    en.name = String::from_utf8_lossy(&d[5..]).into_owned();
                }
                x = &x[4 + sz..];
            }
            en.offset += self.base;
            en.is_dir = en.name.ends_with('/');
            self.entries.push(en);
            pos += 46 + nlen + elen + clen;
            if self.entries.len() as u64 > MAX_ENTRIES {
                return self.fail("it has more members than DIL will open");
            }
        }
        if pos != cd.len() && (self.entries.len() as u64) < total {
            return self.fail("its directory is damaged (it stops before its last entry)");
        }
        true
    }

    /// The index of the member with exactly this name, or None. The first of two members
    /// with the same name.
    pub fn find(&mut self, name: &str) -> Option<usize> {
        let entries = &self.entries;
        let index = self.index.get_or_insert_with(|| {
            let mut m = HashMap::with_capacity(entries.len());
            for (i, e) in entries.iter().enumerate() {
                m.entry(e.name.clone()).or_insert(i); // the first of a duplicated name stays
            }
            m
        });
        index.get(name).copied()
    }

    /// The member's bytes, inflated and checked against its size and CRC-32. `max_size`,
    /// when it is not 0, refuses a member that inflates to more.
    pub fn read_named(&mut self, name: &str, out: &mut Vec<u8>, max_size: u64) -> bool {
        out.clear();
        match self.find(name) {
            Some(i) => self.read(i, out, max_size),
            None => {
                self.error = format!("there is no member called {name}");
                false
            }
        }
    }

    /// The member at `index` handed to `sink` a part at a time, inflated as it is read, and
    /// checked against its size and CRC-32 at its end (the sink has had all of it by then:
    /// a false here after that means what it was given was wrong). `sink` returning false
    /// stops it, and error() says "stopped".
    pub fn read_to(&mut self, index: usize, sink: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        if !self.open {
            return self.fail("the archive is not open");
        }
        let Some(e) = self.entries.get(index).cloned() else { return self.fail("there is no such member") };
        if e.encrypted {
            return self.fail("the member is encrypted, which DIL does not read");
        }
        if e.method != 0 && e.method != 8 {
            self.error = format!("the member is compressed with method {}, which DIL does not read (only stored and deflate)", e.method);
            return false;
        }
        let mut lh = [0u8; 30];
        if !self.read_at(e.offset, &mut lh) || le32(&lh) != SIG_LOCAL {
            return self.fail("the member's header is damaged");
        }
        let data_at = e.offset + 30 + le16(&lh[26..]) as u64 + le16(&lh[28..]) as u64;
        if data_at > self.length || e.compressed_size > self.length - data_at {
            return self.fail("the member runs past the end of the file");
        }
        if e.method == 0 && e.compressed_size != e.size {
            return self.fail("a stored member whose two sizes differ");
        }
        // the member's bytes, as a reader
        let mut mem: &[u8] = &[];
        let mut file = None;
        match &mut self.src {
            Source::Memory(m) => mem = &m[data_at as usize..(data_at + e.compressed_size) as usize],
            Source::File(f) => {
                if f.seek(SeekFrom::Start(data_at)).is_err() {
                    return self.fail("the member cannot be read");
                }
                file = Some(f.take(e.compressed_size));
            }
            Source::None => return self.fail("the archive is not open"),
        }
        let src: &mut dyn Read = match file.as_mut() {
            Some(r) => r,
            None => &mut mem,
        };
        let (mut crc, mut got, mut stopped) = (0u32, 0u64, false);
        let mut pass = |p: &[u8]| {
            crc = crc32(p, crc);
            got += p.len() as u64;
            if got > e.size || !sink(p) {
                stopped = got <= e.size;
                return false;
            }
            true
        };
        let ok = if e.method == 0 {
            let mut buf = vec![0u8; (1usize << 20).min(e.size as usize)];
            let mut left = e.size;
            let mut ok = true;
            while left > 0 {
                let n = (left as usize).min(buf.len());
                if src.read_exact(&mut buf[..n]).is_err() {
                    ok = false;
                    break;
                }
                if !pass(&buf[..n]) {
                    ok = false;
                    break;
                }
                left -= n as u64;
            }
            ok
        } else {
            rdil_image::inflate::inflate_to(src, &mut pass, e.size.max(1)).is_ok()
        };
        drop(file);
        if stopped {
            return self.fail("stopped");
        }
        if !ok {
            return self.fail("the member's data is damaged");
        }
        if got != e.size {
            return self.fail("the member inflates to a different size than the directory says");
        }
        if crc != e.crc32 {
            return self.fail("the member's checksum does not match its data");
        }
        true
    }

    /// The member at `index`, as read_named.
    pub fn read(&mut self, index: usize, out: &mut Vec<u8>, max_size: u64) -> bool {
        out.clear();
        if !self.open {
            return self.fail("the archive is not open");
        }
        let Some(e) = self.entries.get(index).cloned() else { return self.fail("there is no such member") };
        if e.encrypted {
            return self.fail("the member is encrypted, which DIL does not read");
        }
        if e.method != 0 && e.method != 8 {
            self.error = format!("the member is compressed with method {}, which DIL does not read (only stored and deflate)", e.method);
            return false;
        }
        if max_size != 0 && e.size > max_size {
            return self.fail("the member is larger than the limit given");
        }
        if e.size > (usize::MAX / 2) as u64 {
            return self.fail("the member is too large for memory");
        }
        if e.size == 0 {
            if e.crc32 != 0 {
                return self.fail("the member's checksum does not match its data");
            }
            return true;
        }
        let mut lh = [0u8; 30];
        if !self.read_at(e.offset, &mut lh) || le32(&lh) != SIG_LOCAL {
            return self.fail("the member's header is damaged");
        }
        let data_at = e.offset + 30 + le16(&lh[26..]) as u64 + le16(&lh[28..]) as u64;
        if data_at > self.length || e.compressed_size > self.length - data_at {
            return self.fail("the member runs past the end of the file");
        }
        if e.method == 0 {
            if e.compressed_size != e.size {
                return self.fail("a stored member whose two sizes differ");
            }
            out.resize(e.size as usize, 0);
            if !self.read_at(data_at, out) {
                out.clear();
                return self.fail("the member cannot be read");
            }
        } else {
            let packed;
            let src: &[u8] = match &self.src {
                Source::Memory(m) => &m[data_at as usize..(data_at + e.compressed_size) as usize],
                _ => {
                    let mut p = vec![0u8; e.compressed_size as usize];
                    if !self.read_at(data_at, &mut p) {
                        return self.fail("the member cannot be read");
                    }
                    packed = p;
                    &packed
                }
            };
            if rdil_image::inflate::inflate(src, out, e.size as usize, e.size as usize).is_none() {
                out.clear();
                return self.fail("the member's data is damaged");
            }
            if out.len() as u64 != e.size {
                out.clear();
                return self.fail("the member inflates to a different size than the directory says");
            }
        }
        if crc32(out, 0) != e.crc32 {
            out.clear();
            return self.fail("the member's checksum does not match its data");
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_dates() {
        assert_eq!(crc32(b"123456789", 0), 0xCBF4_3926);
        assert_eq!(crc32(b"6789", crc32(b"12345", 0)), 0xCBF4_3926);
        // 2024-02-29 13:45:10
        let d = ((2024 - 1980) << 9) | (2 << 5) | 29;
        let t = (13 << 11) | (45 << 5) | 5;
        assert_eq!(dos_to_unix(d, t), 1_709_214_310);
    }

    #[test]
    fn modes() {
        let path = std::env::temp_dir().join(format!("rdil-zip-modes-{}.zip", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut w = Writer::new();
        w.open_new(&path, false).unwrap();
        assert!(w.add("plain.txt", b"x", Method::Store, 0));
        w.set_mode(Some(0o100755));
        assert!(w.add("run.sh", b"y", Method::Store, 0));
        w.add_reader("read.sh", &mut &b"zz"[..], 2, Method::Store, 0).unwrap();
        w.set_mode(Some(0o040700));
        assert!(w.add_dir("d") && w.close());
        let mut a = Archive::new();
        assert!(a.open(&path));
        let got: Vec<_> = a.entries().iter().map(|e| (e.made_on, e.mode(), e.is_dir)).collect();
        assert_eq!(got, [(0, None, false), (3, Some(0o100755), false), (3, Some(0o100755), false), (3, Some(0o040700), true)]);
        assert_eq!(a.entries()[3].external_attrs & 0xFFFF, 0x10);
        a.close();
        std::fs::remove_file(&path).unwrap();
    }

    /// A reader that fails after `ok` bytes.
    struct Failing {
        ok: usize,
    }

    impl Read for Failing {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.ok == 0 {
                return Err(std::io::Error::other("cancelled"));
            }
            let n = buf.len().min(self.ok);
            buf[..n].fill(b'x');
            self.ok -= n;
            Ok(n)
        }
    }

    #[test]
    fn the_additions() {
        let dir = std::env::temp_dir().join(format!("rdil-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.zip");
        let _ = std::fs::remove_file(&path);
        let text: Vec<u8> = (0..(5u32 << 20)).map(|i| b"abcabd"[(i % 6) as usize] ^ (i / 99991) as u8).collect();
        let small = b"hello hello hello hello";
        {
            let mut w = Writer::new();
            w.open_new(&path, false).unwrap();
            w.set_time(0x6000, 0x5821);
            assert!(w.add_dir("d"));
            let packed = rdil_image::deflate::compress(small, 6);
            assert!(w.add_deflated("d/s.txt", &packed, small.len() as u64, crc32(small, 0)));
            // given up part of the way, and one that ends short: neither is in the archive
            let before = w.written();
            assert!(matches!(w.add_reader("gone.bin", &mut Failing { ok: 6 << 20 }, 8 << 20, Method::Deflate, 1), Err(AddError::Read(_))));
            assert_eq!(w.written(), before);
            assert!(matches!(w.add_reader("short.bin", &mut &small[..], 100, Method::Store, 0), Err(AddError::Short)));
            w.add_reader("big.txt", &mut &text[..], text.len() as u64, Method::Auto, 1).unwrap();
            assert!(w.add("\u{e9}t\u{e9}.txt", b"", Method::Store, 0));
            assert!(w.close());
        }
        // a second open_new of a file there is refused
        assert!(Writer::new().open_new(&path, false).is_err());
        let mut a = Archive::new();
        assert!(a.open(&path), "{}", a.error());
        let names: Vec<&str> = a.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["d/", "d/s.txt", "big.txt", "\u{e9}t\u{e9}.txt"]);
        assert_eq!((a.entries()[1].dos_time, a.entries()[1].dos_date), (0x6000, 0x5821));
        assert_eq!(a.entries()[3].flags & 0x0800, 0x0800);
        assert_eq!(a.entries()[3].raw_name, "\u{e9}t\u{e9}.txt".as_bytes());
        for (i, want) in [(1usize, &small[..]), (2, &text[..])] {
            let mut got = Vec::new();
            assert!(a.read_to(i, &mut |p: &[u8]| {
                got.extend_from_slice(p);
                true
            }), "{}", a.error());
            assert!(got == want, "member {i}");
        }
        assert!(!a.read_to(2, &mut |_: &[u8]| false));
        assert_eq!(a.error(), "stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
