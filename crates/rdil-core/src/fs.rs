//! The file calls `std::fs` does not have (DIL's `dil::fs`, dil_fs.h, less what `std::fs`
//! and `std::path` already are).
//!
//! ```text
//! use rdil_core::fs;
//! fs::replace_file(&path, text.as_bytes())?;     // whole, or not at all
//! fs::remove(&path)?;                            // Ok also when nothing was there
//! fs::remove_all(&folder)?;                      // a folder with what it holds, or a file
//! ```
//!
//! Everything else DIL's header holds is the standard library's here, and is not
//! repeated: `std::fs::read`, `read_to_string`, `write`, `create_dir_all`, `read_dir`,
//! `copy`, `rename`, `metadata`, and `Path`'s `join`, `parent`, `file_name`, `extension`,
//! `file_stem`. A path is a `Path` (any name the system allows, on every platform), and a
//! call that fails answers an `io::Error` that says why.
//!
//! Every call blocks for as long as the disk takes: off the frame thread for anything
//! that may be big or slow (`background::run`).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// `data` as the file's whole content, written beside it first and then put in its place:
/// after a crash or a full disk the file is the old one or the new one, never half of
/// one. For what must not be lost -- settings, a document. (`std::fs::write` truncates the
/// file and then writes it.)
pub fn replace_file(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    let beside = beside(path);
    let written = (|| {
        let mut f = std::fs::File::create(&beside)?;
        f.write_all(data.as_ref())?;
        f.sync_all()
    })();
    let placed = written.and_then(|()| std::fs::rename(&beside, path));
    if placed.is_err() {
        let _ = std::fs::remove_file(&beside);
        return placed;
    }
    // the folder's entry too, where the system has one to flush
    #[cfg(unix)]
    if let Some(dir) = path.parent().and_then(|p| std::fs::File::open(p).ok()) {
        let _ = dir.sync_all();
    }
    placed
}

/// The name written to first: the file's own with ".new~" after it, in the same folder
/// (so the rename stays on one volume).
fn beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".new~");
    PathBuf::from(name)
}

/// Deletes a file, or a folder with nothing in it. Ok when nothing is there afterwards --
/// also when nothing was. A link is removed, not followed; a read-only file is deleted as
/// any other is.
pub fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let done = if is_folder(&meta) { std::fs::remove_dir(path) } else { remove_one_file(path, &meta) };
    match done {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Deletes a folder and everything in it (or a file). A link inside is removed, not
/// followed. For good: nothing goes to the Recycle Bin. Ok when nothing was there.
pub fn remove_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if is_folder(&meta) {
        // (the first failure is the one said; the rest is still tried)
        let mut first = None;
        for entry in std::fs::read_dir(path)? {
            let r = entry.and_then(|e| remove_all(e.path()));
            if let (Err(e), None) = (r, &first) {
                first = Some(e);
            }
        }
        if let Some(e) = first {
            return Err(e);
        }
    }
    remove(path)
}

/// A real folder: a link to one (a symlink, a junction) is a link.
fn is_folder(meta: &std::fs::Metadata) -> bool {
    meta.is_dir() && !meta.file_type().is_symlink()
}

fn remove_one_file(path: &Path, meta: &std::fs::Metadata) -> io::Result<()> {
    // Windows refuses to delete a read-only file; a link to a folder is removed as the
    // folder it looks like there.
    #[cfg(windows)]
    {
        if meta.permissions().readonly() {
            let mut p = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            let _ = std::fs::set_permissions(path, p);
        }
        if meta.is_dir() {
            return std::fs::remove_dir(path);
        }
    }
    let _ = meta;
    std::fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test, gone when the test is.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("rdil-fs-test-{name}-{}", std::process::id()));
            let _ = remove_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
        fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = remove_all(&self.0);
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    #[test]
    fn replace_file_leaves_nothing_beside() {
        let s = Scratch::new("replace");
        let p = s.at("settings.json");
        replace_file(&p, "{\"a\":1}").unwrap();
        replace_file(&p, b"{\"a\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"a\":2}");
        assert_eq!(names(&s.0), vec!["settings.json"]);
        // into a folder that is not there: it fails, and leaves nothing
        assert!(replace_file(s.at("missing").join("x.json"), "x").is_err());
        assert_eq!(names(&s.0), vec!["settings.json"]);
        // a name outside ASCII
        let odd = s.at("caf\u{E9} \u{65E5}\u{672C}.txt");
        replace_file(&odd, "ok").unwrap();
        assert_eq!(std::fs::read_to_string(&odd).unwrap(), "ok");
    }

    #[test]
    fn remove_is_ok_when_nothing_is_there() {
        let s = Scratch::new("remove");
        let p = s.at("top.txt");
        std::fs::write(&p, "1").unwrap();
        remove(&p).unwrap();
        remove(&p).unwrap();
        assert!(!p.exists());
        remove(s.at("no").join("such").join("thing")).unwrap();

        // a folder with something in it is not remove()'s to delete; an empty one is
        let dir = s.at("a");
        std::fs::create_dir_all(dir.join("b")).unwrap();
        assert!(remove(&dir).is_err());
        assert!(dir.is_dir());
        remove(dir.join("b")).unwrap();
        remove(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn remove_all_takes_the_tree() {
        let s = Scratch::new("tree");
        let deep = s.at("a").join("b").join("c");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("f.txt"), "12345").unwrap();
        std::fs::write(s.at("a").join("g.txt"), "1").unwrap();
        remove_all(s.at("a")).unwrap();
        assert!(!s.at("a").exists());
        remove_all(s.at("a")).unwrap();
        // a file is taken too
        std::fs::write(s.at("one.txt"), "1").unwrap();
        remove_all(s.at("one.txt")).unwrap();
        assert!(names(&s.0).is_empty());
    }

    #[test]
    fn a_read_only_file_is_removed() {
        let s = Scratch::new("readonly");
        let p = s.at("locked.txt");
        std::fs::write(&p, "x").unwrap();
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&p, perm).unwrap();
        remove(&p).unwrap();
        assert!(!p.exists());
    }
}
