//! Paths, text and failures.

use std::path::{Component, Path, PathBuf};

/// What went wrong, for the person at the prompt, and the exit code.
#[derive(Debug)]
pub struct Fail {
    pub what: String,
    pub code: u8,
}

pub type Res<T> = Result<T, Fail>;

impl From<String> for Fail {
    fn from(what: String) -> Fail {
        Fail { what, code: 1 }
    }
}

/// A command line that says nothing sensible.
pub fn usage(what: String) -> Fail {
    Fail { what: format!("{what}\nRun `rdil --help` for the options."), code: 2 }
}

/// An environment variable, "" when it is not set.
pub fn env(name: &str) -> String {
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The whole path, `.` and `..` worked out by name.
pub fn full(p: impl AsRef<Path>) -> PathBuf {
    let p = std::path::absolute(p.as_ref()).unwrap_or_else(|_| p.as_ref().to_path_buf());
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// A path as the person types one on this system.
pub fn shown(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) { s.trim_start_matches(r"\\?\").replace('/', "\\") } else { s.into_owned() }
}

pub fn read(p: &Path) -> Res<Vec<u8>> {
    std::fs::read(p).map_err(|e| format!("could not read {}: {e}", shown(p)).into())
}

pub fn read_text(p: &Path) -> Res<String> {
    Ok(String::from_utf8_lossy(&read(p)?).into_owned())
}

pub fn write(p: &Path, bytes: &[u8]) -> Res<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("could not make {}: {e}", shown(d)))?;
    }
    std::fs::write(p, bytes).map_err(|e| format!("could not write {}: {e}", shown(p)).into())
}

/// Every `from` in `s` to `to`, only where no letter, digit or _ touches it.
pub fn replace_words(s: &str, from: &str, to: &str) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while let Some(hit) = s[at..].find(from).filter(|_| !from.is_empty()).map(|i| at + i) {
        let end = hit + from.len();
        out.push_str(&s[at..hit]);
        out.push_str(if word(s[..hit].chars().next_back()) || word(s[end..].chars().next()) { from } else { to });
        at = end;
    }
    out.push_str(&s[at..]);
    out
}

/// The folder a `<name>.txt` at or above `dir` names (rdil-root.txt's format: the first line that is
/// neither empty nor a # comment, relative to the file's own folder or full). None without such a file.
pub fn named_by(file: &str, dir: &Path) -> Res<Option<PathBuf>> {
    for d in dir.ancestors() {
        let f = d.join(file);
        if f.is_file() {
            let text = read_text(&f)?;
            let line = text.trim_start_matches('\u{feff}').lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'));
            return match line {
                Some(l) => Ok(Some(full(d.join(l)))),
                None => Err(format!("{} names no folder", shown(&f)).into()),
            };
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words() {
        assert_eq!(replace_words("notes::Notes notes_x my-notes notes", "notes", "todo"), "todo::Notes notes_x my-todo todo");
        assert_eq!(replace_words("ação notes", "notes", "é"), "ação é");
        assert_eq!(replace_words("a", "", "b"), "a");
    }

    #[test]
    fn whole_paths() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(full("a/./b/../c/"), here.join("a").join("c"));
    }
}
