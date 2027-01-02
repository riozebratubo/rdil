//! Which rdil checkout the tool works with, and RDIL_ROOT kept in the person's environment.

use crate::files::{Res, env, full, named_by, shown, usage};
use crate::say;
use std::path::{Path, PathBuf};

const LACKS: &str = "no rust-toolchain.toml, rdilc/Cargo.toml and crates/rdil/Cargo.toml in it";

/// What build.ps1 takes for a checkout (tools/rdil-root.ps1).
fn is_checkout(d: &Path) -> bool {
    ["rust-toolchain.toml", "rdilc/Cargo.toml", "crates/rdil/Cargo.toml"].iter().all(|f| d.join(f).is_file())
}

/// The nearest checkout that is `dir`, a folder above it, or a folder named rdil in one of those, up
/// to the root of the drive: the app's own build scripts' search.
fn above(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().flat_map(|d| [d.to_path_buf(), d.join("rdil")]).find(|d| is_checkout(d))
}

/// The checkout an app in `dir` builds with when nobody names one: the nearest rdil-root.txt's, else
/// the nearest there is.
pub fn of_app(dir: &Path) -> Res<Option<PathBuf>> {
    Ok(match named_by("rdil-root.txt", dir)? {
        Some(d) => Some(d).filter(|d| is_checkout(d)),
        None => above(dir),
    })
}

/// The checkout this program is in.
fn own() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // through a link on PATH, to the checkout the program is in
    let exe = if cfg!(windows) { exe } else { std::fs::canonicalize(&exe).unwrap_or(exe) };
    above(exe.parent()?)
}

/// `given` (--rdil-root), RDIL_ROOT, the checkout this program is in, else the one found from the
/// current folder up.
pub fn find(given: &str) -> Res<PathBuf> {
    let from_env = env("RDIL_ROOT");
    let (named, by) = if given.is_empty() { (from_env.as_str(), "RDIL_ROOT") } else { (given, "--rdil-root") };
    if !named.is_empty() {
        let d = full(named);
        return if is_checkout(&d) { Ok(d) } else { Err(format!("{by} names {}, which is not an rdil checkout ({LACKS})", shown(&d)).into()) };
    }
    if let Some(d) = own() {
        return Ok(d);
    }
    let here = std::env::current_dir().unwrap_or_default();
    of_app(&here)?.ok_or_else(|| {
        "no rdil checkout found: this program is not in one, and no folder from the current one up to the root is one \
         or has one in a folder named rdil.\nName it with --rdil-root <folder>, or in RDIL_ROOT."
            .to_string()
            .into()
    })
}

/// The checkout --set-rdil-root names: the folder given, else the one this program is in. Not
/// RDIL_ROOT's, which is what is being replaced.
pub fn to_keep(given: &str) -> Res<PathBuf> {
    if given.is_empty() {
        return own().ok_or_else(|| usage("--set-rdil-root: this program is not in an rdil checkout; give the folder of one".into()));
    }
    let d = full(given);
    if is_checkout(&d) { Ok(d) } else { Err(format!("{} is not an rdil checkout ({LACKS}); RDIL_ROOT was left as it is", shown(&d)).into()) }
}

/// Keeps RDIL_ROOT set in the user's own environment variables, as System Properties edits them.
/// RDIL_CLI_ENV_KEY: another registry key under HKEY_CURRENT_USER in their place, for the tests.
#[cfg(windows)]
pub fn keep(root: &Path) -> Res<()> {
    let other = env("RDIL_CLI_ENV_KEY");
    let path = shown(root);
    registry::set(if other.is_empty() { "Environment" } else { &other }, "RDIL_ROOT", &path)
        .map_err(|e| format!("could not write RDIL_ROOT to your environment variables (error {e})"))?;
    if other.is_empty() {
        registry::announce();
    }
    say(&format!(
        "RDIL_ROOT is {path}, in your user environment variables\n\
         Terminals and programs already open keep the old value. In this one:\n  \
         PowerShell  $env:RDIL_ROOT = '{}'\n  \
         cmd         set \"RDIL_ROOT={path}\"\n",
        path.replace('\'', "''")
    ));
    Ok(())
}

#[cfg(windows)]
mod registry {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegCreateKeyExW(key: isize, sub: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: *const c_void, out: *mut isize, disposition: *mut u32) -> i32;
        fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SendMessageTimeoutW(window: isize, message: u32, w: usize, l: *const u16, flags: u32, ms: u32, result: *mut usize) -> isize;
    }

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Writes a string value under HKEY_CURRENT_USER\`key`, or the error's number.
    pub fn set(key: &str, name: &str, value: &str) -> Result<(), i32> {
        let (key, name, value) = (wide(key), wide(name), wide(value));
        let mut h = 0;
        // SAFETY: the strings end in a NUL and outlive the call; `h` is written on success.
        let rc = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut h, null_mut()) };
        if rc != 0 {
            return Err(rc);
        }
        // SAFETY: `h` is the key opened above; the data is `value`'s own bytes, its NUL included.
        let rc = unsafe { RegSetValueExW(h, name.as_ptr(), 0, REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        // SAFETY: opened above, closed once.
        unsafe { RegCloseKey(h) };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }

    /// Explorer takes the change up now, and hands it to what it starts.
    pub fn announce() {
        const HWND_BROADCAST: isize = 0xffff;
        const WM_SETTINGCHANGE: u32 = 0x001a;
        const SMTO_ABORTIFHUNG: u32 = 0x0002;
        let what = wide("Environment");
        let mut ignored = 0;
        // SAFETY: `what` ends in a NUL and outlives the call, which waits for the answers.
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr(), SMTO_ABORTIFHUNG, 2000, &mut ignored) };
    }
}

#[cfg(any(not(windows), test))]
const MARK: &str = "# set by rdil --set-rdil-root";

/// `text` with `line` as its last, in place of the one an earlier run wrote.
#[cfg(any(not(windows), test))]
fn with_our_line(text: &str, line: &str) -> String {
    let mut out: String = text.lines().filter(|l| !l.contains(MARK)).map(|l| format!("{l}\n")).collect();
    out.push_str(&format!("{line} {MARK}\n"));
    out
}

/// The line that sets RDIL_ROOT, for sh, bash and zsh, and for fish. In single quotes nothing is
/// special but the quote itself (and, for fish, the backslash).
#[cfg(any(not(windows), test))]
fn shell_lines(root: &str) -> (String, String) {
    (format!("export RDIL_ROOT='{}'", root.replace('\'', r"'\''")), format!("set -gx RDIL_ROOT '{}'", root.replace('\\', r"\\").replace('\'', r"\'")))
}

/// Keeps RDIL_ROOT set in the files the shells read as they start: those of the login shell, made when
/// missing, and of the others there are. On a Mac also in the running session, for programs started
/// from the Dock.
#[cfg(not(windows))]
pub fn keep(root: &Path) -> Res<()> {
    use crate::files::{read_text, write};
    let home = PathBuf::from(env("HOME"));
    if home.as_os_str().is_empty() {
        return Err("HOME is not set: there is no telling where your shell's files are".to_string().into());
    }
    let shell = env("SHELL");
    let shell = shell.rsplit('/').next().unwrap_or_default();
    let (sh_line, fish_line) = shell_lines(&root.to_string_lossy());

    // each file, and whether it is made when missing
    let wanted: &[(&str, bool)] = if cfg!(target_os = "macos") {
        // (Terminal's shells are login ones)
        &[(".zshenv", shell == "zsh" || shell.is_empty()), (".bash_profile", shell == "bash"), (".bashrc", false)]
    } else {
        // (.profile: the desktop session, on most systems; bash reads .bash_profile in place of it)
        &[(".profile", true), (".bash_profile", false), (".bashrc", shell == "bash" || shell.is_empty()), (".zshenv", shell == "zsh")]
    };
    let mut files: Vec<PathBuf> = wanted.iter().filter(|(f, make)| *make || home.join(f).is_file()).map(|(f, _)| home.join(f)).collect();
    let fish = home.join(".config/fish");
    if shell == "fish" || fish.is_dir() {
        files.push(fish.join("conf.d/rdil.fish"));
    }

    say(&format!("RDIL_ROOT is {}, in:\n", root.display()));
    for f in &files {
        let had = if f.is_file() { read_text(f)? } else { String::new() };
        let now = with_our_line(&had, if f.extension().is_some_and(|e| e == "fish") { &fish_line } else { &sh_line });
        if now != had {
            write(f, now.as_bytes())?;
        }
        say(&format!("  {}\n", f.display()));
    }
    if cfg!(target_os = "macos") && !std::process::Command::new("launchctl").args(["setenv", "RDIL_ROOT"]).arg(root).status().is_ok_and(|s| s.success()) {
        say("(launchctl refused it: programs started from the Dock do not have it)\n");
    }
    say(&format!("Terminals already open keep the old value. In this one:\n  {}\n", if shell == "fish" { fish_line } else { sh_line }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_line_is_replaced() {
        let (old, _) = shell_lines("/x/old");
        let (new, fish) = shell_lines("/home/me/my rdil's $x");
        let once = with_our_line("alias a=b\nlast", &old);
        assert_eq!(once, format!("alias a=b\nlast\nexport RDIL_ROOT='/x/old' {MARK}\n"));
        assert_eq!(with_our_line(&once, &new), format!("alias a=b\nlast\nexport RDIL_ROOT='/home/me/my rdil'\\''s $x' {MARK}\n"));
        assert_eq!(fish, r"set -gx RDIL_ROOT '/home/me/my rdil\'s $x'");
    }
}
