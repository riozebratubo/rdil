//! The user's launchd: a program started at a time, with the app closed (D92 stage 4;
//! DIL's dil_launch_agents.mm). What Task Scheduler is to the Windows builds of rdil-work
//! and rdil-alarm, and systemd's user timers to the Linux ones: a LaunchAgent property list
//! per tag, loaded into the user's GUI domain with `launchctl bootstrap gui/<uid>`.
//!
//! - A kept one (`persisted`) lives in ~/Library/LaunchAgents, so the next login loads it
//!   again; another lives in the app's own folder and goes at logout.
//! - A time is StartCalendarInterval's: the local month, day, hour and minute -- rounded up
//!   to the minute, and matched again a year later, so a one-shot removes itself when it
//!   has run. One already due is RunAtLoad. A sleeping Mac runs a missed one when it
//!   wakes; nothing wakes it.
//! - Every so often is StartInterval, in seconds (a minute at least).
//!
//! No condition on the mains or the network: the program looks when it runs. What the job
//! starts hands over to a copy of itself at once ([`leave_job`]), so that unloading a
//! one-shot (which would end the job's process) ends nothing.

use std::path::PathBuf;

/// One program to start later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// What makes it this app's and this one's: the label is made of it.
    pub tag: String,
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// ms since 1970; one at or before now starts at once
    pub at_unix_ms: i64,
    /// again every this long, when not 0
    pub period_ms: i64,
    /// kept across a logout
    pub persisted: bool,
    /// launchd's ProcessType: "Interactive" for an alarm's ring, "Background" for work
    pub interactive: bool,
}

/// The agent's label: "dil.<app id>.<tag>.<hash>", both made fit, a hash of the tag so two
/// that come out alike stay apart.
pub fn label(app_id: &str, tag: &str) -> String {
    let fit = |s: &str, n: usize| s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_') { c } else { '_' }).take(n).collect::<String>();
    let hash = tag.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    format!("dil.{}.{}.{hash:08x}", fit(app_id, 64), fit(tag, 48))
}

/// Text for a plist's <string>.
fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The C library's struct tm (the Mac's: with tm_gmtoff and tm_zone).
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: core::ffi::c_long,
    zone: *const core::ffi::c_char,
}

unsafe extern "C" {
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    fn getuid() -> u32;
}

/// The local calendar's (month, day, hour, minute) of a time, rounded up to its minute.
pub fn local_minute(unix_ms: i64) -> (i32, i32, i32, i32) {
    let secs = (unix_ms + 59_999).div_euclid(60_000) * 60;
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 1, mon: 0, year: 70, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: core::ptr::null() };
    // SAFETY: a time and a struct tm of the C library's layout, filled by the call.
    unsafe { localtime_r(&secs, &mut tm) };
    (tm.mon + 1, tm.mday, tm.hour, tm.min)
}

/// What the property list says. `now_ms` decides whether the time is still to come;
/// `minute` is the local calendar's (month, day, hour, minute) for it.
pub fn plist_text(s: &Start, label: &str, now_ms: i64, minute: (i32, i32, i32, i32)) -> String {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n");
    x += &format!("  <key>Label</key><string>{}</string>\n  <key>ProgramArguments</key>\n  <array>\n", xml(label));
    for a in &s.argv {
        x += &format!("    <string>{}</string>\n", xml(a));
    }
    x += "  </array>\n";
    let due = s.at_unix_ms <= now_ms + 1000;
    if s.period_ms > 0 {
        x += &format!("  <key>StartInterval</key><integer>{}</integer>\n", (s.period_ms / 1000).max(60));
    } else if !due {
        let (mo, d, h, mi) = minute;
        x += &format!("  <key>StartCalendarInterval</key>\n  <dict><key>Month</key><integer>{mo}</integer><key>Day</key><integer>{d}</integer><key>Hour</key><integer>{h}</integer><key>Minute</key><integer>{mi}</integer></dict>\n");
    }
    x += &format!("  <key>RunAtLoad</key><{}/>\n", if due { "true" } else { "false" });
    x += &format!("  <key>ProcessType</key><string>{}</string>\n", if s.interactive { "Interactive" } else { "Background" });
    // what the job starts hands over to a copy of itself and ends (leave_job): the copy is
    // not killed with the job, and may unload it
    x += "  <key>AbandonProcessGroup</key><true/>\n";
    x += "</dict>\n</plist>\n";
    x
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Where a label's plist is: the user's LaunchAgents for a kept one, else the app's own
/// folder (`app_id`'s Application Support).
fn plist_paths(app_id: &str, label: &str) -> Option<[PathBuf; 2]> {
    let h = home()?;
    Some([h.join(format!("Library/LaunchAgents/{label}.plist")), h.join(format!("Library/Application Support/{app_id}/dil_launchd/{label}.plist"))])
}

fn domain() -> String {
    // SAFETY: a plain call that cannot fail.
    format!("gui/{}", unsafe { getuid() })
}

fn launchctl(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("/bin/launchctl").args(args).output().map_err(|e| format!("launchctl: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("launchctl {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim())) }
}

/// Whether there is a launchd to ask.
pub fn available() -> bool {
    std::path::Path::new("/bin/launchctl").exists()
}

/// Puts `s` in place, replacing one of the same tag.
pub fn set(app_id: &str, s: &Start) -> Result<(), String> {
    let label = label(app_id, &s.tag);
    let paths = plist_paths(app_id, &label).ok_or("no home folder")?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let text = plist_text(s, &label, now, local_minute(s.at_unix_ms));
    remove_label(&label, &paths);
    let file = &paths[usize::from(!s.persisted)];
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    launchctl(&["bootstrap", &domain(), &file.to_string_lossy()])
}

fn remove_label(label: &str, paths: &[PathBuf; 2]) {
    if paths.iter().any(|p| p.exists()) {
        let _ = launchctl(&["bootout", &format!("{}/{label}", domain())]);
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Takes it out: unloaded, its plist gone. Harmless when there is none. The program it
/// started, if it runs now, goes on (bootout of a job whose program runs would end it: a
/// launch removing its own agent does it last).
pub fn remove(app_id: &str, tag: &str) {
    let label = label(app_id, tag);
    if let Some(paths) = plist_paths(app_id, &label) {
        remove_label(&label, &paths);
    }
}

/// Whether one of the tag is in place.
pub fn exists(app_id: &str, tag: &str) -> bool {
    let label = label(app_id, tag);
    plist_paths(app_id, &label).is_some_and(|p| p.iter().any(|f| f.exists()))
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> super::cf::CFTypeRef;
    fn IOPSGetProvidingPowerSourceType(snapshot: super::cf::CFTypeRef) -> super::cf::CFStringRef;
}

/// Whether the Mac runs on the mains (a desktop always does): what a work's `charging` is
/// looked at with when it runs.
pub fn on_mains() -> bool {
    // SAFETY: a snapshot this call owns, released by Cf; the type string is the snapshot's.
    let snap = super::cf::Cf(unsafe { IOPSCopyPowerSourcesInfo() });
    if snap.is_null() {
        return true;
    }
    let kind = super::cf::string_of(unsafe { IOPSGetProvidingPowerSourceType(snap.0) });
    kind.is_empty() || kind == "AC Power"
}

/// Called first by a launch an agent made: this process starts a copy of itself, with the
/// same arguments, and ends -- the job is over, so the copy may unload it (bootout of a
/// running job would end its process). Nothing in the copy, nor in a launch of another kind.
pub fn leave_job() {
    if std::env::var_os("DIL_LAUNCHD_CHILD").is_some() || !std::env::var("XPC_SERVICE_NAME").is_ok_and(|s| s.starts_with("dil.")) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if std::process::Command::new(exe).args(std::env::args_os().skip(1)).env("DIL_LAUNCHD_CHILD", "1").spawn().is_ok() {
        std::process::exit(0);
    }
}

/// The program an agent starts: this executable (inside the app's bundle).
pub fn program() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_plists() {
        assert!(label("org.dil.clock", "alarm 3").starts_with("dil.org.dil.clock.alarm_3."));
        assert_ne!(label("a", "x/y"), label("a", "x:y"));
        let s = Start { tag: "t".into(), argv: vec!["/Applications/A & B.app/Contents/MacOS/a".into(), "--dil-alarm".into(), "3".into()], at_unix_ms: 10_000_000, period_ms: 0, persisted: true, interactive: true };
        let p = plist_text(&s, "dil.a.t.0", 0, (12, 17, 8, 30));
        assert!(p.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/a</string>"), "{p}");
        assert!(p.contains("<key>Month</key><integer>12</integer><key>Day</key><integer>17</integer><key>Hour</key><integer>8</integer><key>Minute</key><integer>30</integer>"));
        assert!(p.contains("<key>RunAtLoad</key><false/>") && p.contains("Interactive") && p.contains("<key>AbandonProcessGroup</key><true/>"));
        // already due: at load, no calendar
        let p = plist_text(&s, "l", 10_000_000, (1, 1, 0, 0));
        assert!(p.contains("<key>RunAtLoad</key><true/>") && !p.contains("StartCalendarInterval"));
        let p = plist_text(&Start { period_ms: 30_000, ..s }, "l", 0, (1, 1, 0, 0));
        assert!(p.contains("<key>StartInterval</key><integer>60</integer>"));
    }
}
