//! What macOS' getattrlistbulk writes: a folder's items, some at a time, each with what it is,
//! its dates and its size. The bytes alone, so every system's tests read them; the call itself
//! is `unixfs::BulkDir`.

/// An item of a folder as the list says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item<'a> {
    pub name: &'a [u8],
    /// None: to be asked by itself. The volume would not say all of it in the list; it is no
    /// file, folder or link; or it is a folder another volume is mounted on or stands in for
    /// (the list says the folder underneath).
    pub said: Option<Said>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Link,
}

/// Dates are seconds since 1970 and the nanoseconds after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said {
    pub kind: Kind,
    /// who may read, write and run it (the lowest twelve bits)
    pub mode: u32,
    /// UF_*, SF_*
    pub flags: u32,
    /// a file's or a link's bytes; 0 for a folder
    pub size: u64,
    pub written: (i64, i64),
    /// None: the volume keeps no such date
    pub created: Option<(i64, i64)>,
}

pub(crate) const CMN_NAME: u32 = 0x1;
pub(crate) const CMN_OBJTYPE: u32 = 0x8;
pub(crate) const CMN_CRTIME: u32 = 0x200;
pub(crate) const CMN_MODTIME: u32 = 0x400;
pub(crate) const CMN_ACCESSMASK: u32 = 0x2_0000;
pub(crate) const CMN_FLAGS: u32 = 0x4_0000;
pub(crate) const CMN_ERROR: u32 = 0x2000_0000;
pub(crate) const CMN_RETURNED_ATTRS: u32 = 0x8000_0000;
pub(crate) const DIR_MOUNTSTATUS: u32 = 0x4;
pub(crate) const FILE_DATALENGTH: u32 = 0x200;

/// The common attributes the call is to ask for: `items` reads these and no others.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const COMMON: u32 = CMN_RETURNED_ATTRS | CMN_NAME | CMN_ERROR | CMN_OBJTYPE | CMN_CRTIME | CMN_MODTIME | CMN_FLAGS | CMN_ACCESSMASK;

/// A record's fields one after the other, each four bytes from the last at the least.
struct Fields<'a> {
    rec: &'a [u8],
    at: usize,
}

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let b = self.rec.get(self.at..self.at + N)?.try_into().ok()?;
        self.at += N;
        Some(b)
    }
    fn word(&mut self) -> Option<u32> {
        self.take().map(u32::from_ne_bytes)
    }
    fn long(&mut self) -> Option<i64> {
        self.take().map(i64::from_ne_bytes)
    }
    fn moment(&mut self) -> Option<(i64, i64)> {
        Some((self.long()?, self.long()?))
    }
}

/// One record. Every common attribute asked for is in it, whether the volume could say it or
/// not (the first set says which it could): the error first, then by the bits' order; then a
/// folder's own or a file's own, by what the item is.
fn item(rec: &[u8]) -> Option<Item<'_>> {
    const SF_FIRMLINK: u32 = 0x80_0000;
    let mut f = Fields { rec, at: 4 };
    let [common, _volume, _dir, file, _fork] = [f.word()?, f.word()?, f.word()?, f.word()?, f.word()?];
    let failed = f.word()?;
    // (where the name is, from this very place, and its length with its NUL)
    let name_at = f.at.checked_add_signed(f.word()? as i32 as isize)?;
    let name = rec.get(name_at..name_at.checked_add(f.word()? as usize)?)?;
    let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
    let kind = match f.word()? {
        1 => Some(Kind::File),
        2 => Some(Kind::Folder),
        5 => Some(Kind::Link),
        _ => None,
    };
    let (created, written) = (f.moment()?, f.moment()?);
    let (mode, flags) = (f.word()?, f.word()?);
    let (mut size, mut whole) = (0, true);
    match kind {
        Some(Kind::Folder) => whole = f.word()? == 0 && flags & SF_FIRMLINK == 0,
        Some(k) => {
            size = f.long()?.max(0) as u64;
            whole = k == Kind::Link || file & FILE_DATALENGTH != 0;
        }
        None => {}
    }
    const NEED: u32 = CMN_NAME | CMN_OBJTYPE | CMN_MODTIME | CMN_FLAGS | CMN_ACCESSMASK;
    whole &= failed == 0 && common & NEED == NEED && written.0 != 0;
    let said = kind.filter(|_| whole).map(|kind| Said {
        kind,
        mode: mode & 0o7777,
        flags,
        size,
        written,
        // (one that keeps no such date says 1970)
        created: Some(created).filter(|c| common & CMN_CRTIME != 0 && c.0 != 0),
    });
    Some(Item { name, said })
}

/// The `count` items the call wrote to `buf`, "." and ".." left out. A record that is not whole
/// ends them (never: the system writes whole ones).
pub fn items(buf: &[u8], count: usize, each: &mut dyn FnMut(Item)) {
    let mut rest = buf;
    for _ in 0..count {
        let Some(len) = rest.first_chunk().map(|b| u32::from_ne_bytes(*b) as usize).filter(|&n| n >= 4 && n <= rest.len()) else { return };
        let (rec, after) = rest.split_at(len);
        rest = after;
        if let Some(it) = item(rec).filter(|i| !matches!(i.name, b"" | b"." | b"..")) {
            each(it);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rec {
        name: &'static str,
        kind: u32,
        common: u32,
        file: u32,
        failed: u32,
        made: i64,
        written: i64,
        mode: u32,
        flags: u32,
        /// a folder's mount status, a file's length
        own: i64,
    }

    const PLAIN: Rec = Rec { name: "a", kind: 1, common: COMMON, file: FILE_DATALENGTH, failed: 0, made: 100, written: 200, mode: 0o100_644, flags: 0, own: 7 };

    fn put(out: &mut Vec<u8>, r: &Rec) {
        let mut b = vec![0u8; 4];
        for w in [r.common, 0, DIR_MOUNTSTATUS, r.file, 0, r.failed] {
            b.extend(w.to_ne_bytes());
        }
        let name_ref = b.len();
        b.extend([0; 8]);
        b.extend(r.kind.to_ne_bytes());
        for t in [r.made, 1, r.written, 2] {
            b.extend(t.to_ne_bytes());
        }
        b.extend(r.mode.to_ne_bytes());
        b.extend(r.flags.to_ne_bytes());
        if r.kind == 2 { b.extend((r.own as u32).to_ne_bytes()) } else { b.extend(r.own.to_ne_bytes()) }
        let off = (b.len() - name_ref) as i32;
        b[name_ref..name_ref + 4].copy_from_slice(&off.to_ne_bytes());
        b[name_ref + 4..name_ref + 8].copy_from_slice(&(r.name.len() as u32 + 1).to_ne_bytes());
        b.extend(r.name.as_bytes());
        b.push(0);
        b.resize(b.len().next_multiple_of(8), 0);
        let len = b.len() as u32;
        b[..4].copy_from_slice(&len.to_ne_bytes());
        out.extend(b);
    }

    fn read(recs: &[Rec]) -> Vec<(String, Option<Said>)> {
        let mut buf = Vec::new();
        recs.iter().for_each(|r| put(&mut buf, r));
        let mut out = Vec::new();
        items(&buf, recs.len(), &mut |i| out.push((String::from_utf8(i.name.to_vec()).unwrap(), i.said)));
        out
    }

    #[test]
    fn files_folders_and_links() {
        let got = read(&[
            PLAIN,
            Rec { name: ".", kind: 2, own: 0, ..PLAIN },
            Rec { name: "dir.app", kind: 2, mode: 0o40_755, flags: 0x8000, own: 0, ..PLAIN },
            Rec { name: "caf\u{e9}", kind: 5, file: 0, own: 3, ..PLAIN },
            Rec { name: "undated", made: 0, ..PLAIN },
        ]);
        let said = Said { kind: Kind::File, mode: 0o644, flags: 0, size: 7, written: (200, 2), created: Some((100, 1)) };
        assert_eq!(
            got,
            [
                ("a".into(), Some(said)),
                ("dir.app".into(), Some(Said { kind: Kind::Folder, mode: 0o755, flags: 0x8000, size: 0, ..said })),
                ("caf\u{e9}".into(), Some(Said { kind: Kind::Link, size: 3, ..said })),
                ("undated".into(), Some(Said { created: None, ..said })),
            ]
        );
    }

    #[test]
    fn what_is_asked_by_itself() {
        let alone = [
            Rec { failed: 13, ..PLAIN },
            Rec { kind: 7, ..PLAIN },                          // a pipe
            Rec { kind: 2, own: 1, ..PLAIN },                  // a volume is mounted there
            Rec { kind: 2, own: 0, flags: 0x80_0000, ..PLAIN }, // a firmlink
            Rec { file: 0, ..PLAIN },                          // no length said
            Rec { common: COMMON & !CMN_MODTIME, ..PLAIN },
            Rec { written: 0, ..PLAIN },
        ];
        for (i, r) in alone.into_iter().enumerate() {
            assert_eq!(read(&[r, PLAIN]).iter().map(|g| g.1.is_some()).collect::<Vec<_>>(), [false, true], "{i}");
        }
    }

    #[test]
    fn a_record_cut_short_ends_them() {
        let mut buf = Vec::new();
        put(&mut buf, &PLAIN);
        let one = buf.len();
        put(&mut buf, &PLAIN);
        for end in [one, one + 3, one + 20, buf.len() - 1] {
            let mut n = 0;
            items(&buf[..end], 2, &mut |_| n += 1);
            assert_eq!(n, 1, "{end}");
        }
        // a name said to be outside its own record
        let mut buf = Vec::new();
        put(&mut buf, &PLAIN);
        buf[32..36].copy_from_slice(&5000u32.to_ne_bytes());
        items(&buf, 1, &mut |_| panic!("read outside"));
    }
}
