//! The user's systemd: a program started at a time, with the app closed (DIL's
//! dil_user_timers.cpp). What Task Scheduler is to the Windows builds of rdil-work,
//! rdil-alarm and rdil-notify: a timer and a service in the user's own unit folder
//! ($XDG_CONFIG_HOME/systemd/user), started (and, to outlive a reboot, enabled) through
//! org.freedesktop.systemd1. Nothing needs root; nothing wakes a sleeping machine (that
//! would).
//!
//! A timer's time is UTC on the calendar, so a change of the clock's zone moves nothing;
//! `Persistent=` makes one that came due while the machine was off go at the next start.
//! One every so often is `OnUnitActiveSec=` from its first run.

use crate::{Connection, Message, Value};
use std::path::PathBuf;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// One program to start later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// What makes it this app's and this one's: a unit name is made of it.
    pub tag: String,
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// ms since 1970, UTC; one at or before now starts at once
    pub at_unix_ms: i64,
    /// again every this long after it ran, when not 0
    pub period_ms: i64,
    /// only while the machine is on mains power
    pub on_mains: bool,
    /// kept across a reboot (enabled), as the work's `persisted` says
    pub persisted: bool,
    /// what `systemctl --user list-timers` shows
    pub description: String,
}

/// The unit's name, without ".timer" or ".service": the app's id and the tag, both made fit
/// for a unit name, and a hash of the tag so two that come out alike stay apart.
pub fn unit_stem(app_id: &str, tag: &str) -> String {
    let fit = |s: &str, n: usize| s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_') { c } else { '_' }).take(n).collect::<String>();
    // FNV-1a, 32 bits: stable across builds and versions
    let hash = tag.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    format!("dil-{}-{}-{hash:08x}", fit(app_id, 64), fit(tag, 48))
}

/// "2026-12-17 08:30:00 UTC"
pub fn calendar_utc(unix_ms: i64) -> String {
    let secs = unix_ms.div_euclid(1000);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // the civil date of a day count (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rest / 3600, rest / 60 % 60, rest % 60)
}

/// One argument of an ExecStart= line: quoted, its backslashes and quotes escaped, and the
/// two characters systemd expands itself (% and $) doubled.
pub fn exec_word(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What the two unit files say. `now_ms` decides whether the time is still to come.
pub fn unit_texts(s: &Start, stem: &str, now_ms: i64) -> (String, String) {
    let first = if s.at_unix_ms > now_ms + 1000 { format!("OnCalendar={}\nPersistent=true\n", calendar_utc(s.at_unix_ms)) } else { "OnActiveSec=1\n".to_string() };
    let again = if s.period_ms > 0 { format!("OnUnitActiveSec={}s\n", (s.period_ms / 1000).max(60)) } else { String::new() };
    let timer = format!("[Unit]\nDescription={}\n\n[Timer]\n{first}{again}AccuracySec=1s\nUnit={stem}.service\n\n[Install]\nWantedBy=timers.target\n", s.description);
    let mains = if s.on_mains { "ConditionACPower=true\n" } else { "" };
    let exec: Vec<String> = s.argv.iter().map(|a| exec_word(a)).collect();
    let service = format!("[Unit]\nDescription={}\n{mains}\n[Service]\nType=exec\nExecStart={}\n", s.description, exec.join(" "));
    (timer, service)
}

/// The user's unit folder.
fn unit_dir() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("systemd/user"))
}

fn call(bus: &mut Connection, member: &str, body: Vec<Value>) -> Result<Message, String> {
    let r = bus.call(Message::call(SYSTEMD, PATH, MANAGER, member, body), 10_000)?;
    if r.is_error() { Err(format!("systemd {member}: {}", r.error_text())) } else { Ok(r) }
}

/// The program a timer starts: the AppImage when it is one (what runs is inside its mount,
/// gone when it ends), else this executable.
pub fn program() -> String {
    std::env::var("APPIMAGE").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Whether there is a user manager to ask.
pub fn available() -> bool {
    Connection::session().is_ok_and(|mut b| call(&mut b, "GetUnit", vec![Value::Str("default.target".into())]).is_ok() || call(&mut b, "ListUnitFiles", Vec::new()).is_ok())
}

/// Puts `s` in place, replacing one of the same tag.
pub fn set(app_id: &str, s: &Start) -> Result<(), String> {
    let stem = unit_stem(app_id, &s.tag);
    let dir = unit_dir().ok_or("no home folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let (timer, service) = unit_texts(s, &stem, now);
    let mut bus = Connection::session()?;
    // the old one stopped first: its next run would otherwise stand
    let _ = call(&mut bus, "StopUnit", vec![Value::Str(format!("{stem}.timer")), Value::Str("replace".into())]);
    for (ext, text) in [("service", &service), ("timer", &timer)] {
        let file = dir.join(format!("{stem}.{ext}"));
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    call(&mut bus, "Reload", Vec::new())?;
    let timer_file = Value::strings(&[format!("{stem}.timer")]);
    if s.persisted {
        call(&mut bus, "EnableUnitFiles", vec![timer_file, Value::Bool(false), Value::Bool(true)])?;
    } else {
        let _ = call(&mut bus, "DisableUnitFiles", vec![timer_file, Value::Bool(false)]);
    }
    call(&mut bus, "StartUnit", vec![Value::Str(format!("{stem}.timer")), Value::Str("replace".into())])?;
    Ok(())
}

/// Takes it out: stopped, no longer enabled, its files gone. Harmless when there is none.
/// The program it started, if it runs now, goes on.
pub fn remove(app_id: &str, tag: &str) {
    let stem = unit_stem(app_id, tag);
    let Some(dir) = unit_dir() else { return };
    let there = ["timer", "service"].map(|ext| dir.join(format!("{stem}.{ext}")));
    if !there.iter().any(|f| f.exists()) {
        return;
    }
    if let Ok(mut bus) = Connection::session() {
        let _ = call(&mut bus, "StopUnit", vec![Value::Str(format!("{stem}.timer")), Value::Str("replace".into())]);
        let _ = call(&mut bus, "DisableUnitFiles", vec![Value::strings(&[format!("{stem}.timer")]), Value::Bool(false)]);
        for f in &there {
            let _ = std::fs::remove_file(f);
        }
        let _ = call(&mut bus, "Reload", Vec::new());
    } else {
        for f in &there {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Whether one of the tag is in place.
pub fn exists(app_id: &str, tag: &str) -> bool {
    unit_dir().is_some_and(|d| d.join(format!("{}.timer", unit_stem(app_id, tag))).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_times_and_words() {
        assert_eq!(unit_stem("org.dil.clock", "alarm 3"), format!("dil-org.dil.clock-alarm_3-{:08x}", "alarm 3".bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))));
        assert_ne!(unit_stem("a", "x/y"), unit_stem("a", "x:y"));
        assert_eq!(calendar_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(calendar_utc(1_766_046_600_000), "2025-12-18 08:30:00 UTC");
        assert_eq!(calendar_utc(951_782_400_000), "2000-02-29 00:00:00 UTC");
        assert_eq!(exec_word("a \"b\" 100% $HOME\\"), r#""a \"b\" 100%% $$HOME\\""#);
    }

    #[test]
    fn unit_files() {
        let s = Start { tag: "sync".into(), argv: vec!["/opt/app".into(), "--dil-task".into(), "sync".into()], at_unix_ms: 10_000_000, period_ms: 3_600_000, on_mains: true, persisted: true, description: "sync".into() };
        let (timer, service) = unit_texts(&s, "dil-x-sync-0", 0);
        assert!(timer.contains("OnCalendar=1970-01-01 02:46:40 UTC\nPersistent=true\nOnUnitActiveSec=3600s\n"), "{timer}");
        assert!(timer.contains("Unit=dil-x-sync-0.service"));
        assert!(service.contains("ConditionACPower=true") && service.contains(r#"ExecStart="/opt/app" "--dil-task" "sync""#), "{service}");
        // already due: at once
        assert!(unit_texts(&s, "s", 10_000_000).0.contains("OnActiveSec=1\n"));
    }
}
