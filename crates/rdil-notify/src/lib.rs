//! rdil-notify: system notifications, now and at a time, and the tap that comes back (DIL's
//! dil/notify; the app's NOTIFICATIONS, the facade's
//! `notifications` feature).
//!
//! ```ignore
//! let n = Notification { title: "Backup done".into(), body: "412 photos".into(), payload: "open:backups".into(), ..Default::default() };
//! let id = rdil_notify::show(cx, &n);
//! rdil_notify::schedule(cx, &n, now_ms + 3_600_000, 0); // in an hour, even if the app is gone
//! rdil_notify::set_tap_hook(cx, Some(|cx, t| route(cx, &t.payload)));
//! ```
//!
//! [`install`] puts the platform's backend under the context's Notification.* (rdil-ui's
//! screen::notify, where the types and the taps live): the app's start-up code calls it
//! (rdilc writes the call into `dil_init_modules` for an app built with NOTIFICATIONS).
//!
//! - Windows: WinRT toasts under the app's own AppUserModelID, registered per user on
//!   first use, and ScheduledToastNotification for one at a time; a tap starts the exe
//!   through a per-app URL protocol carrying this install's key, and is handed to the
//!   instance already running (win32.rs).
//! - Android: DilNotify.java in the APK's classes.dex (NotificationManager, AlarmManager, a
//!   receiver that posts a scheduled one with the process gone, one that arms them again
//!   after a reboot), the tap through a trampoline activity (android.rs).
//! - the Mac: UNUserNotificationCenter, in an app bundle (apple.rs, D91).
//! - Linux: org.freedesktop.Notifications on a connection of its own; a scheduled one is a
//!   systemd user timer starting the program with `--dil-notify-due <id>` (linux.rs).
//! - elsewhere: no backend; a notification is logged and toasted, schedule() says 0.

use rdil_ui::Cx;
pub use rdil_ui::screen::notify::{Backend, Channel, Importance, Notification, Tap};

#[cfg(target_os = "android")]
mod android;
#[cfg(windows)]
pub mod win32;
#[cfg(target_os = "macos")]
mod apple;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod linux;

/// The platform's backend under Notification.*: once, at start (dil_init_modules). On
/// Windows a launch by a toast's tap hands it to the instance already running and ends
/// this process before any window is made.
pub fn install(cx: &mut Cx) {
    #[cfg(windows)]
    win32::install(cx);
    #[cfg(target_os = "android")]
    android::install(cx);
    #[cfg(target_os = "macos")]
    apple::install(cx);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::install(cx);
    let _ = cx;
}

/// An Android channel (Android 8+); a no-op elsewhere.
pub fn create_channel(cx: &mut Cx, c: &Channel) {
    rdil_ui::screen::notify::create_channel(cx, c);
}

/// Shows it now: the id it went out under, 0 when it could not be shown. Without a
/// backend it is logged and toasted.
pub fn show(cx: &mut Cx, n: &Notification) -> i32 {
    rdil_ui::screen::notify::show_notification(cx, n)
}

/// At `at_unix_ms` (ms since 1970, UTC), and every `repeat_ms` after when that is not 0
/// (a minute at least). Kept by the system. 0 when scheduling is not available.
pub fn schedule(cx: &mut Cx, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
    rdil_ui::screen::notify::schedule_notification(cx, n, at_unix_ms, repeat_ms)
}

pub fn cancel(cx: &mut Cx, id: i32) {
    rdil_ui::screen::notify::cancel(cx, id);
}

pub fn cancel_all(cx: &mut Cx) {
    rdil_ui::screen::notify::cancel_all(cx);
}

/// Whether the app may post notifications at all.
pub fn permitted(cx: &Cx) -> bool {
    rdil_ui::screen::notify::permitted(cx)
}

/// Asks where the system has something to ask (Android 13's POST_NOTIFICATIONS; on
/// Windows the Settings page opens when they are off). Notification.permitted follows.
pub fn request_permission(cx: &mut Cx) {
    rdil_ui::screen::notify::request_permission(cx);
}

pub fn can_schedule_exact(cx: &Cx) -> bool {
    rdil_ui::screen::notify::can_schedule_exact(cx)
}

pub fn open_exact_alarm_settings(cx: &mut Cx) {
    rdil_ui::screen::notify::open_exact_alarm_settings(cx);
}

/// Runs on the frame thread for each tap; the ones that came before it (the tap that
/// started the app) are handed over now.
pub fn set_tap_hook(cx: &mut Cx, hook: Option<fn(&mut Cx, &Tap)>) {
    rdil_ui::screen::notify::set_tap_hook(cx, hook);
}

pub fn last_tap_payload(cx: &Cx) -> &str {
    rdil_ui::screen::notify::last_tap_payload(cx)
}

pub fn tap_count(cx: &Cx) -> u32 {
    rdil_ui::screen::notify::tap_count(cx)
}

/// What DIL's `notify::schedule_*` and the percent forms of a tap URI share: a string as
/// a URI component, unreserved characters as they are.
pub fn pct_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for c in s.bytes() {
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 15) as usize] as char);
        }
    }
    out
}

/// %XX read back; a broken escape is kept as it is (DIL's percent_decoded).
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Text for an attribute or an element of a toast's XML: what XML 1.0 has no place for --
/// C0 controls but tab, LF and CR, and U+FFFE / U+FFFF -- left out.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// A toast's XML (DIL's toast_xml): its launch URI, title and body, a progress bar, silent
/// when asked or when it has a bar, a reminder that stays when ongoing.
pub fn toast_xml(n: &Notification, launch: &str) -> String {
    let mut x = format!("<toast launch=\"{}\" activationType=\"protocol\"><visual><binding template=\"ToastGeneric\">", xml_escape(launch));
    x += &format!("<text>{}</text>", xml_escape(&n.title));
    if !n.body.is_empty() {
        x += &format!("<text>{}</text>", xml_escape(&n.body));
    }
    let bar = n.progress >= 0 || n.progress == -2;
    if bar {
        let v = if n.progress == -2 { "indeterminate".to_string() } else { format!("{:.6}", f64::from(n.progress) / f64::from(n.progress_max.max(1))) };
        x += &format!("<progress value=\"{v}\" status=\"\"/>");
    }
    x += "</binding></visual>";
    if n.silent || bar {
        x += "<audio silent=\"true\"/>";
    }
    if n.ongoing {
        x.insert_str(6, " scenario=\"reminder\""); // stays until acted on
    }
    x += "</toast>";
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_leaves_out_what_xml_cannot_hold() {
        assert_eq!(xml_escape("a\u{1}b<&>\"'\u{FFFE}\tc"), "ab&lt;&amp;&gt;&quot;&apos;\tc");
        let n = Notification { title: "T".into(), body: "B".into(), progress: 25, progress_max: 50, ongoing: true, ..Notification::default() };
        let x = toast_xml(&n, "dil-x:tap?id=1&p=a&k=z");
        assert!(x.starts_with("<toast scenario=\"reminder\" launch=\"dil-x:tap?id=1&amp;p=a&amp;k=z\""), "{x}");
        assert!(x.contains("<progress value=\"0.500000\" status=\"\"/>"));
        assert!(x.contains("<audio silent=\"true\"/>"));
    }

    #[test]
    fn percent_round_trips() {
        let s = "open:files/a b%c\u{e9}";
        assert_eq!(pct_decode(&pct_encode(s)), s);
        assert_eq!(pct_decode("50%"), "50%");
        assert_eq!(pct_decode("%zz"), "%zz");
    }
}
