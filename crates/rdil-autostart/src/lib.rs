//! rdil-autostart: this app started when the user logs in (DIL's dil/autostart; the app's
//! AUTOSTART, the facade's `autostart` feature).
//!
//! ```ignore
//! let e = Entry { name: "an app Server".into(), args: vec!["--tray".into()], ..Default::default() };
//! rdil_autostart::set(true, &e)?;
//! let on = rdil_autostart::enabled(&e); // the system's answer, read each time
//! ```
//!
//! - Windows: the per-user Run key, a value named after the app's id; Task Manager's
//!   "disabled" switch (StartupApproved) reads as off, and set(true) clears it.
//! - Linux: an XDG autostart entry, $XDG_CONFIG_HOME/autostart/<app id>.desktop; an
//!   AppImage starts the image, not its mount.
//! - macOS: a LaunchAgent, ~/Library/LaunchAgents/<app id>.plist, RunAtLoad.
//! - Android, iOS: supported() is false.
//!
//! enabled() asks whether the entry there starts *this* executable with these arguments:
//! a copy moved elsewhere, or an older build, is not this one, and set(true) puts it right.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// shown by the system's list of startup programs; "" is the app's id
    pub name: String,
    /// Linux's Comment=
    pub comment: String,
    /// after the executable
    pub args: Vec<String>,
}

fn id_of() -> String {
    let id = rdil_sys::identity::app_id();
    if id.is_empty() { "app".into() } else { id }
}

#[allow(dead_code)]
fn name_of(e: &Entry) -> String {
    if e.name.is_empty() { id_of() } else { e.name.clone() }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod platform {
    use super::Entry;
    pub fn supported() -> bool {
        false
    }
    pub fn executable() -> String {
        String::new()
    }
    pub fn enabled(_e: &Entry) -> bool {
        false
    }
    pub fn set(_on: bool, _e: &Entry) -> Result<(), String> {
        Err("this system starts no app at login".into())
    }
}

#[cfg(windows)]
mod platform {
    use super::{Entry, id_of};
    use rdil_sys::win as w;

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

    /// Task Manager's switch: its first byte's low bit says disabled.
    fn disabled_by_windows(value: &str) -> bool {
        w::reg_binary(APPROVED, value, 16).is_some_and(|d| d.first().is_some_and(|b| b & 1 != 0))
    }

    /// One argument as CommandLineToArgvW reads it back.
    pub(crate) fn quote(a: &str) -> String {
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            return a.to_string();
        }
        let mut out = String::from("\"");
        let mut slashes = 0;
        for c in a.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            if c == '"' {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
            } else {
                out.push_str(&"\\".repeat(slashes));
            }
            slashes = 0;
            out.push(c);
        }
        out.push_str(&"\\".repeat(slashes * 2));
        out.push('"');
        out
    }

    fn command(e: &Entry) -> String {
        let mut c = format!("\"{}\"", executable());
        for a in &e.args {
            c.push(' ');
            c.push_str(&quote(a));
        }
        c
    }

    pub fn supported() -> bool {
        true
    }

    pub fn executable() -> String {
        w::exe_path()
    }

    pub fn enabled(e: &Entry) -> bool {
        let value = id_of();
        w::reg_string(false, RUN, &value).is_some_and(|have| have.eq_ignore_ascii_case(&command(e))) && !disabled_by_windows(&value)
    }

    pub fn set(on: bool, e: &Entry) -> Result<(), String> {
        let value = id_of();
        let ok = if on {
            w::reg_set_string(RUN, &value, &command(e))
        } else {
            // removing what is not there succeeds
            w::reg_delete_value(RUN, &value) || w::reg_string(false, RUN, &value).is_none()
        };
        if !ok {
            return Err(if on { "cannot write the Run key" } else { "cannot remove the Run key's entry" }.into());
        }
        // the app's own on clears Task Manager's off
        w::reg_delete_value(APPROVED, &value);
        Ok(())
    }
}

#[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
mod files {
    /// Written beside and moved over.
    pub fn write_file(path: &str, text: &str) -> Result<(), String> {
        if let Some(p) = std::path::Path::new(path).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let tmp = format!("{path}.tmp");
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {path}")
        })
    }

    pub fn remove_file(path: &str) -> Result<(), String> {
        if std::fs::remove_file(path).is_ok() || !std::path::Path::new(path).exists() { Ok(()) } else { Err(format!("cannot remove {path}")) }
    }

    pub fn env(n: &str) -> String {
        std::env::var(n).unwrap_or_default()
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::files::{env, remove_file, write_file};
    use super::{Entry, id_of, name_of};

    fn plist_path() -> String {
        format!("{}/Library/LaunchAgents/{}.plist", env("HOME"), id_of())
    }

    fn xml(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    fn program_arguments(e: &Entry) -> String {
        let mut s = format!("    <key>ProgramArguments</key>\n    <array>\n        <string>{}</string>\n", xml(&executable()));
        for a in &e.args {
            s += &format!("        <string>{}</string>\n", xml(a));
        }
        s + "    </array>\n"
    }

    /// No "--" inside a comment, none at its end.
    fn comment_text(t: &str) -> String {
        let mut out = String::new();
        for c in t.chars() {
            if c == '-' && out.ends_with('-') {
                out.push(' ');
            }
            out.push(c);
        }
        if out.ends_with('-') {
            out.push(' ');
        }
        out
    }

    pub fn supported() -> bool {
        true
    }

    pub fn executable() -> String {
        std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(&p).ok().or(Some(p))).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn enabled(e: &Entry) -> bool {
        std::fs::read_to_string(plist_path()).is_ok_and(|t| t.contains(&program_arguments(e)))
    }

    pub fn set(on: bool, e: &Entry) -> Result<(), String> {
        if !on {
            return remove_file(&plist_path());
        }
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <!-- {} -->\n    <key>Label</key>\n    <string>{}</string>\n{}    <key>RunAtLoad</key>\n    <true/>\n    <key>ProcessType</key>\n    <string>Interactive</string>\n</dict>\n</plist>\n",
            comment_text(&xml(&name_of(e))),
            xml(&id_of()),
            program_arguments(e)
        );
        write_file(&plist_path(), &text)
    }
}

#[cfg(all(unix, not(any(target_os = "android", target_os = "ios", target_os = "macos"))))]
mod platform {
    use super::files::{env, remove_file, write_file};
    use super::{Entry, id_of, name_of};

    fn entry_path() -> String {
        let mut base = env("XDG_CONFIG_HOME");
        if base.is_empty() {
            base = format!("{}/.config", env("HOME"));
        }
        format!("{base}/autostart/{}.desktop", id_of())
    }

    /// A .desktop string value, escaped.
    fn string_value(v: &str) -> String {
        let mut o = String::new();
        for (i, c) in v.chars().enumerate() {
            match c {
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\t' => o.push_str("\\t"),
                '\r' => o.push_str("\\r"),
                ' ' if i == 0 => o.push_str("\\s"),
                c => o.push(c),
            }
        }
        o
    }

    /// One argument of Exec=, quoted when it has to be.
    pub(crate) fn exec_arg(a: &str) -> String {
        if !a.is_empty() && !a.contains([' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')', '`', '%']) {
            return a.to_string();
        }
        let mut o = String::from("\"");
        for c in a.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                o.push('\\');
            }
            if c == '%' {
                o.push('%');
            }
            o.push(c);
        }
        o + "\""
    }

    fn exec_line(e: &Entry) -> String {
        let mut s = exec_arg(&executable());
        for a in &e.args {
            s.push(' ');
            s.push_str(&exec_arg(a));
        }
        format!("Exec={}", string_value(&s))
    }

    pub fn supported() -> bool {
        true
    }

    pub fn executable() -> String {
        let image = env("APPIMAGE");
        if !image.is_empty() {
            return image;
        }
        std::fs::read_link("/proc/self/exe").map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn enabled(e: &Entry) -> bool {
        std::fs::read_to_string(entry_path()).is_ok_and(|t| t.contains(&format!("{}\n", exec_line(e))) && !t.contains("\nHidden=true") && !t.contains("\nX-GNOME-Autostart-enabled=false"))
    }

    pub fn set(on: bool, e: &Entry) -> Result<(), String> {
        if !on {
            return remove_file(&entry_path());
        }
        let mut text = format!("[Desktop Entry]\nType=Application\nName={}\n", string_value(&name_of(e)));
        if !e.comment.is_empty() {
            text += &format!("Comment={}\n", string_value(&e.comment));
        }
        text += &format!("{}\nX-GNOME-Autostart-enabled=true\nTerminal=false\n", exec_line(e));
        write_file(&entry_path(), &text)
    }
}

/// Whether this system has a place for it at all.
pub fn supported() -> bool {
    platform::supported()
}

/// Whether the entry starts this executable with `e.args`.
pub fn enabled(e: &Entry) -> bool {
    platform::enabled(e)
}

/// Adds or replaces the entry (on), or removes it (off); why not, when it could not.
pub fn set(on: bool, e: &Entry) -> Result<(), String> {
    platform::set(on, e)
}

/// This executable, as an entry would start it ("" when it cannot say).
pub fn executable() -> String {
    platform::executable()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DIL's desktop-system autostart case, against this machine, under a test id.
    #[test]
    fn set_reads_back_and_goes() {
        rdil_sys::identity::set_app_id("rdil.autostart.test");
        assert!(supported());
        assert!(!executable().is_empty());
        let e = Entry { name: "rdil autostart test".into(), comment: String::new(), args: vec!["--tray".into(), "a b".into()] };
        let _ = set(false, &e);
        assert!(!enabled(&e), "off to begin with");
        assert_eq!(set(true, &e), Ok(()));
        assert!(enabled(&e), "reads back as this executable with these arguments");
        let other = Entry { args: vec!["--other".into()], ..e.clone() };
        assert!(!enabled(&other), "other arguments are not this entry");
        #[cfg(windows)]
        {
            let approved = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
            assert!(rdil_sys::win::reg_set_binary(approved, "rdil.autostart.test", &[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
            assert!(!enabled(&e), "off in Task Manager reads as off");
            assert_eq!(set(true, &e), Ok(()));
            assert!(enabled(&e), "the app's on clears Task Manager's off");
            assert!(rdil_sys::win::reg_binary(approved, "rdil.autostart.test", 16).is_none(), "Task Manager's value is gone");
            assert_eq!(platform::quote("a \"b\\"), "\"a \\\"b\\\\\"");
        }
        assert_eq!(set(false, &e), Ok(()));
        assert!(!enabled(&e), "off again");
        assert_eq!(set(false, &e), Ok(()), "removing what is not there succeeds");
    }
}
