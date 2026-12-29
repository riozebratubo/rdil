//! dil::zip::Writer (DIL's dil_zip_writer.cpp): writes a ZIP archive.
//!
//! Each member is given whole (bytes, or a file read whole) and written at once: its CRC-32
//! and both sizes are known before its local header, so no data descriptors follow the
//! data. A file of more than 16 MB is streamed instead, 4 MB at a time, and its local header
//! patched once it is written (Auto then decides on the first 4 MB whether to deflate it).
//! [`Method::Auto`] deflates and keeps the result only when
//! it is smaller, else stores the bytes. A name with anything outside ASCII is marked UTF-8
//! (general purpose bit 11). ZIP64 records are written only where a size, an offset or the
//! member count does not fit the classic fields -- or everywhere, with `open(path, true)`,
//! which is how a test gets them without writing 4 GB.
//!
//! For a caller that does its own reading and deflating (an app's zip, D95): [`Writer::add_deflated`]
//! takes a member deflated elsewhere (on other threads), [`Writer::add_reader`] streams one from
//! any reader and gives that member up, not the archive, when its reading fails, and
//! [`Writer::set_time`] stamps the members after it.
//!
//! close() writes the central directory; an archive not closed is not an archive (dropping
//! one left open closes it). Nothing panics: a false, and error() says what went wrong.

use crate::crc32;
use rdil_image::deflate;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const END_SIG: u32 = 0x0605_4b50;
const END64_SIG: u32 = 0x0606_4b50;
const LOCATOR_SIG: u32 = 0x0706_4b50;
const MAX32: u64 = 0xFFFF_FFFF;
const MAX16: u64 = 0xFFFF;

/// Files up to this size are read whole; bigger ones are streamed a part at a time
/// (review 2026-11-21c: a file was held whole, and its deflated copy beside it).
const WHOLE_FILE: u64 = 16 << 20;
const PART: usize = 4 << 20;

/// How a member's bytes go in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// deflated when that makes them smaller, else stored
    #[default]
    Auto,
    Store,
    Deflate,
}

/// Little-endian fields into a byte buffer.
#[derive(Default)]
struct Out {
    b: Vec<u8>,
}

impl Out {
    fn u16(&mut self, v: u64) {
        self.b.extend_from_slice(&(v as u16).to_le_bytes());
    }
    fn u32(&mut self, v: u64) {
        self.b.extend_from_slice(&(v as u32).to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, p: &[u8]) {
        self.b.extend_from_slice(p);
    }
}

/// What put() makes of a member's name: '/' separators, no leading '/', a directory's
/// ending in one. None when it is empty or too long.
fn member_name(raw: &str, dir: bool) -> Option<String> {
    let mut name = raw.replace('\\', "/");
    while name.starts_with('/') {
        name.remove(0);
    }
    if dir && !name.ends_with('/') {
        name.push('/');
    }
    (!name.is_empty() && name.len() as u64 <= MAX16).then_some(name)
}

/// Now, as MS-DOS stamps it (local time, two-second steps, from 1980).
fn dos_now() -> (u16, u16) {
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let local = rdil_sys::time::local_time(utc).map_or(utc, |l| l.local_ms);
    let secs = local.div_euclid(1000);
    let (days, sod) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil_from_days (Howard Hinnant's)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let mon = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (yoe + era * 400 + if mon <= 2 { 1 } else { 0 }).max(1980);
    let d = (((year - 1980) << 9) | (mon << 5) | day) as u16;
    let t = (((sod / 3600) << 11) | (((sod / 60) % 60) << 5) | ((sod % 60) / 2)) as u16;
    (t, d)
}

/// Why add_reader() did not add its member.
#[derive(Debug)]
pub enum AddError {
    /// the reader failed (a cancel, too, is the caller's reader failing): the member is
    /// given up, the archive goes on
    Read(std::io::Error),
    /// the reader ended before `size` bytes: given up too
    Short,
    /// the archive itself could not be written: error() says why, and it is done for
    Archive,
}

#[derive(Clone, Debug, Default)]
struct Member {
    name: String,
    size: u64,
    csize: u64,
    offset: u64,
    crc: u32,
    method: u16,
    flags: u16,
    dos_time: u16,
    dos_date: u16,
    dir: bool,
    mode: Option<u32>,
}

/// Writes a ZIP archive.
#[derive(Default)]
pub struct Writer {
    file: Option<File>,
    /// bytes written so far
    at: u64,
    zip64: bool,
    failed: bool,
    dos_time: u16,
    dos_date: u16,
    mode: Option<u32>,
    members: Vec<Member>,
    error: String,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.close();
    }
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    fn fail(&mut self, what: &str) -> bool {
        if !self.failed {
            self.error = what.to_string();
        }
        self.failed = true;
        false
    }

    fn write(&mut self, p: &[u8]) -> bool {
        let ok = p.is_empty() || self.file.as_mut().is_some_and(|f| f.write_all(p).is_ok());
        if !ok {
            return self.fail("the archive cannot be written (is the disk full?)");
        }
        self.at += p.len() as u64;
        true
    }

    /// Creates the file at `path`, replacing one that is there.
    pub fn open(&mut self, path: impl AsRef<Path>, force_zip64: bool) -> bool {
        self.start(path.as_ref(), force_zip64, false).is_ok()
    }

    /// Creates the file at `path`, which must not be there yet; Err says why it could not.
    pub fn open_new(&mut self, path: impl AsRef<Path>, force_zip64: bool) -> std::io::Result<()> {
        self.start(path.as_ref(), force_zip64, true)
    }

    fn start(&mut self, path: &Path, force_zip64: bool, new: bool) -> std::io::Result<()> {
        self.close();
        self.error.clear();
        self.failed = false;
        self.members.clear();
        self.at = 0;
        self.zip64 = force_zip64;
        self.mode = None;
        if path.as_os_str().is_empty() {
            self.fail("there is no file name");
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        match if new { File::create_new(path) } else { File::create(path) } {
            Ok(f) => self.file = Some(f),
            Err(e) => {
                self.fail("the file cannot be created");
                return Err(e);
            }
        }
        (self.dos_time, self.dos_date) = dos_now();
        Ok(())
    }

    /// The MS-DOS time and date the members after this are stamped with (open() stamps
    /// them with its own moment).
    pub fn set_time(&mut self, dos_time: u16, dos_date: u16) {
        (self.dos_time, self.dos_date) = (dos_time, dos_date);
    }

    /// The mode the members after this are given, its kind in the bits above the permissions
    /// (0o100644, 0o040755): they are then said to be made on Unix, which is where unzip looks
    /// for it. None (as open() leaves it): none, as an MS-DOS archive has.
    pub fn set_mode(&mut self, mode: Option<u32>) {
        self.mode = mode;
    }

    /// Where the archive's next byte goes (its size so far).
    pub fn written(&self) -> u64 {
        self.at
    }

    pub fn is_open(&self) -> bool {
        self.file.is_some()
    }
    pub fn count(&self) -> usize {
        self.members.len()
    }
    pub fn error(&self) -> &str {
        &self.error
    }

    /// The bytes as the member `name`.
    pub fn add(&mut self, name: &str, data: &[u8], method: Method, level: i32) -> bool {
        self.put(name, data, method, level, false)
    }

    /// A directory entry: "name/", no data.
    pub fn add_dir(&mut self, name: &str) -> bool {
        self.put(name, &[], Method::Store, 0, true)
    }

    /// A member deflated elsewhere: `data` is its raw deflate stream, `size` and `crc` what
    /// it inflates to.
    pub fn add_deflated(&mut self, name: &str, data: &[u8], size: u64, crc: u32) -> bool {
        self.put_member(name, data, size, crc, 8, false)
    }

    /// `size` bytes of `r` as the member `name`, a part at a time (stored, or deflated as one
    /// stream of parts; Auto decides on the first). Only `size` bytes are read. When the
    /// reader fails or ends short, the member is given up and the archive left as it was
    /// before it: the next member goes where it would have.
    pub fn add_reader(&mut self, name: &str, r: &mut dyn Read, size: u64, method: Method, level: i32) -> Result<(), AddError> {
        let start = self.at;
        match self.put_stream(name, &mut r.take(size), size, method, level, true) {
            Ok(()) => Ok(()),
            Err(AddError::Archive) => Err(AddError::Archive),
            Err(e) => {
                // back to where the member began; close() cuts what is past the archive's end
                let back = self.file.as_mut().is_some_and(|f| f.seek(SeekFrom::Start(start)).is_ok());
                if !back {
                    self.fail("the archive cannot be written (is the disk full?)");
                    return Err(AddError::Archive);
                }
                self.at = start;
                Err(e)
            }
        }
    }

    /// The file at `path`, as the member `name` (streamed past 16 MB).
    pub fn add_file(&mut self, name: &str, path: impl AsRef<Path>, method: Method, level: i32) -> bool {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return self.fail("there is no file name");
        }
        let Ok(mut f) = File::open(path) else { return self.fail("a file to add cannot be opened") };
        let size = f.metadata().map_or(0, |m| m.len());
        if size > WHOLE_FILE {
            return match self.put_stream(name, &mut f, size, method, level, false) {
                Ok(()) => true,
                Err(AddError::Archive) => false,
                Err(_) => self.fail("a file to add cannot be read"),
            };
        }
        let mut data = Vec::new();
        if f.read_to_end(&mut data).is_err() {
            return self.fail("a file to add cannot be read");
        }
        self.put(name, &data, method, level, false)
    }

    fn put(&mut self, raw_name: &str, data: &[u8], method: Method, level: i32, dir: bool) -> bool {
        if self.file.is_none() {
            return self.fail("the archive is not open");
        }
        if self.failed {
            return false;
        }
        let size = if dir { 0 } else { data.len() };
        let crc = if dir || size == 0 { 0 } else { crc32(data, 0) };
        // The bytes that go in: deflated when asked, or when Auto finds that deflating makes
        // them smaller.
        let packed;
        let mut body: &[u8] = if dir { &[] } else { data };
        let mut method_id = 0;
        if !dir && size > 0 && method != Method::Store {
            packed = deflate::compress(data, level);
            if method == Method::Deflate || packed.len() < size {
                method_id = 8;
                body = &packed;
            }
        }
        self.put_member(raw_name, body, size as u64, crc, method_id, dir)
    }

    /// A member whose bytes are ready as they go in (`body`: stored, or deflated with
    /// `method` 8), and what they come to.
    fn put_member(&mut self, raw_name: &str, body: &[u8], size: u64, crc: u32, method: u16, dir: bool) -> bool {
        if self.file.is_none() {
            return self.fail("the archive is not open");
        }
        if self.failed {
            return false;
        }
        let Some(name) = member_name(raw_name, dir) else { return self.fail("a member needs a name (of fewer than 65536 bytes)") };
        let mut m = Member {
            offset: self.at,
            size,
            crc,
            method,
            flags: if name.is_ascii() { 0 } else { 0x0800 }, // bit 11: the name is UTF-8
            dos_time: self.dos_time,
            dos_date: self.dos_date,
            dir,
            mode: self.mode,
            ..Member::default()
        };
        m.csize = body.len() as u64;
        let sizes64 = self.zip64 || m.size >= MAX32 || m.csize >= MAX32;
        let mut h = Out::default();
        h.u32(LOCAL_SIG as u64);
        h.u16(if sizes64 { 45 } else { 20 });
        h.u16(m.flags as u64);
        h.u16(m.method as u64);
        h.u16(m.dos_time as u64);
        h.u16(m.dos_date as u64);
        h.u32(m.crc as u64);
        h.u32(if sizes64 { MAX32 } else { m.csize });
        h.u32(if sizes64 { MAX32 } else { m.size });
        h.u16(name.len() as u64);
        h.u16(if sizes64 { 20 } else { 0 });
        h.bytes(name.as_bytes());
        if sizes64 {
            // The ZIP64 extra field: in a local header both sizes, always.
            h.u16(0x0001);
            h.u16(16);
            h.u64(m.size);
            h.u64(m.csize);
        }
        if !self.write(&h.b) || !self.write(body) {
            return false;
        }
        m.name = name;
        self.members.push(m);
        true
    }

    /// A big file, a part at a time: its local header first with what is not yet known left
    /// zero, the parts after it -- stored, or deflated as one stream of compress_part()s --
    /// and the CRC and sizes patched into the header once the last part is written. Auto
    /// decides on the first part.
    /// `exact`: the reader is to give `size` bytes, and fewer is AddError::Short.
    fn put_stream(&mut self, raw_name: &str, f: &mut dyn Read, size: u64, method: Method, level: i32, exact: bool) -> Result<(), AddError> {
        if self.file.is_none() {
            self.fail("the archive is not open");
            return Err(AddError::Archive);
        }
        if self.failed {
            return Err(AddError::Archive);
        }
        let Some(name) = member_name(raw_name, false) else {
            self.fail("a member needs a name (of fewer than 65536 bytes)");
            return Err(AddError::Archive);
        };
        let mut m = Member { offset: self.at, flags: if name.is_ascii() { 0 } else { 0x0800 }, dos_time: self.dos_time, dos_date: self.dos_date, method: if method == Method::Store { 0 } else { 8 }, mode: self.mode, ..Member::default() };
        // The sizes go in the ZIP64 extra field when either may reach 4 GB.
        let sizes64 = self.zip64 || size >= 0xF000_0000;
        let mut h = Out::default();
        h.u32(LOCAL_SIG as u64);
        h.u16(if sizes64 { 45 } else { 20 });
        h.u16(m.flags as u64);
        let method_at = h.b.len() as u64;
        h.u16(m.method as u64);
        h.u16(m.dos_time as u64);
        h.u16(m.dos_date as u64);
        let crc_at = h.b.len() as u64;
        h.u32(0); // the CRC and the two sizes: patched below
        h.u32(if sizes64 { MAX32 } else { 0 });
        h.u32(if sizes64 { MAX32 } else { 0 });
        h.u16(name.len() as u64);
        h.u16(if sizes64 { 20 } else { 0 });
        h.bytes(name.as_bytes());
        let extra_at = h.b.len() as u64 + 4;
        if sizes64 {
            h.u16(0x0001);
            h.u16(16);
            h.u64(0);
            h.u64(0);
        }
        if !self.write(&h.b) {
            return Err(AddError::Archive);
        }
        let mut part = vec![0u8; PART];
        let (mut done, mut packed, mut crc, mut first) = (0u64, 0u64, 0u32, true);
        loop {
            // a whole part unless the file ends
            let mut n = 0;
            while n < PART {
                match f.read(&mut part[n..]) {
                    Ok(0) => break,
                    Ok(k) => n += k,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(AddError::Read(e)),
                }
            }
            done += n as u64;
            if n > 0 {
                crc = crc32(&part[..n], crc);
            }
            let last = n < PART || done >= size;
            if m.method == 8 {
                let z = deflate::compress_part(&part[..n], level, last);
                if first && method == Method::Auto && z.len() >= n {
                    m.method = 0; // it did not shrink: stored, this part and the rest
                } else {
                    if !self.write(&z) {
                        return Err(AddError::Archive);
                    }
                    packed += z.len() as u64;
                }
            }
            if m.method == 0 {
                if !self.write(&part[..n]) {
                    return Err(AddError::Archive);
                }
                packed += n as u64;
            }
            first = false;
            if last {
                break;
            }
        }
        if exact && done < size {
            return Err(AddError::Short);
        }
        if !sizes64 && (done >= MAX32 || packed >= MAX32) {
            self.fail("a file to add grew past 4 GB while it was added");
            return Err(AddError::Archive);
        }
        (m.size, m.csize, m.crc) = (done, packed, crc);
        // The header's blanks, filled in; then back to the end.
        let mut p = Out::default();
        p.u32(m.crc as u64);
        p.u32(if sizes64 { MAX32 } else { m.csize });
        p.u32(if sizes64 { MAX32 } else { m.size });
        let mut x = Out::default();
        x.u64(m.size);
        x.u64(m.csize);
        let (at, offset) = (self.at, m.offset);
        let method_bytes = m.method.to_le_bytes();
        let patched = self.file.as_mut().is_some_and(|w| {
            w.seek(SeekFrom::Start(offset + method_at)).is_ok()
                && w.write_all(&method_bytes).is_ok()
                && w.seek(SeekFrom::Start(offset + crc_at)).is_ok()
                && w.write_all(&p.b).is_ok()
                && (!sizes64 || (w.seek(SeekFrom::Start(offset + extra_at)).is_ok() && w.write_all(&x.b).is_ok()))
                && w.seek(SeekFrom::Start(at)).is_ok()
        });
        if !patched {
            self.fail("the archive cannot be written (is the disk full?)");
            return Err(AddError::Archive);
        }
        m.name = name;
        self.members.push(m);
        Ok(())
    }

    /// Writes the central directory and closes the file. True when the whole archive was
    /// written.
    pub fn close(&mut self) -> bool {
        if self.file.is_none() {
            return !self.failed;
        }
        let cd_offset = self.at;
        let members = std::mem::take(&mut self.members);
        for m in &members {
            let size64 = self.zip64 || m.size >= MAX32;
            let csize64 = self.zip64 || m.csize >= MAX32;
            let offset64 = self.zip64 || m.offset >= MAX32;
            let extra = (if size64 { 8 } else { 0 }) + (if csize64 { 8 } else { 0 }) + (if offset64 { 8 } else { 0 });
            let any64 = extra > 0;
            let mut c = Out::default();
            c.u32(CENTRAL_SIG as u64);
            // made by: this version, on MS-DOS -- or Unix (3), where the member has a mode
            c.u16(if any64 { 45 } else { 20 } | if m.mode.is_some() { 3 << 8 } else { 0 });
            c.u16(if any64 { 45 } else { 20 }); // needed to extract
            c.u16(m.flags as u64);
            c.u16(m.method as u64);
            c.u16(m.dos_time as u64);
            c.u16(m.dos_date as u64);
            c.u32(m.crc as u64);
            c.u32(if csize64 { MAX32 } else { m.csize });
            c.u32(if size64 { MAX32 } else { m.size });
            c.u16(m.name.len() as u64);
            c.u16(if any64 { extra + 4 } else { 0 });
            c.u16(0); // comment
            c.u16(0); // disk
            c.u16(0); // internal attributes
            // external: MS-DOS's directory bit, and the mode in the high half
            c.u32(if m.dir { 0x10 } else { 0 } | (m.mode.unwrap_or(0) as u64 & 0xFFFF) << 16);
            c.u32(if offset64 { MAX32 } else { m.offset });
            c.bytes(m.name.as_bytes());
            if any64 {
                // Only the fields that overflowed, in this order.
                c.u16(0x0001);
                c.u16(extra);
                if size64 {
                    c.u64(m.size);
                }
                if csize64 {
                    c.u64(m.csize);
                }
                if offset64 {
                    c.u64(m.offset);
                }
            }
            if !self.write(&c.b) {
                break;
            }
        }
        let cd_size = self.at - cd_offset;
        let count = members.len() as u64;
        self.members = members;
        let end64 = self.zip64 || count >= MAX16 || cd_offset >= MAX32 || cd_size >= MAX32;
        let mut e = Out::default();
        if end64 {
            let end64_at = self.at;
            e.u32(END64_SIG as u64);
            e.u64(44); // the size of what follows this field
            e.u16(45);
            e.u16(45);
            e.u32(0);
            e.u32(0);
            e.u64(count);
            e.u64(count);
            e.u64(cd_size);
            e.u64(cd_offset);
            e.u32(LOCATOR_SIG as u64);
            e.u32(0);
            e.u64(end64_at);
            e.u32(1);
        }
        e.u32(END_SIG as u64);
        e.u16(0);
        e.u16(0);
        e.u16(if end64 { MAX16 } else { count });
        e.u16(if end64 { MAX16 } else { count });
        e.u32(if end64 { MAX32 } else { cd_size });
        e.u32(if end64 { MAX32 } else { cd_offset });
        e.u16(0); // comment
        if !self.failed {
            self.write(&e.b);
        }
        // (cut where the archive ends: a member given up past its last one left bytes there)
        let end = self.at;
        let flushed = self.file.take().is_some_and(|mut f| f.flush().is_ok() && f.set_len(end).is_ok());
        if !flushed {
            self.fail("the archive cannot be written (is the disk full?)");
        }
        !self.failed
    }
}
