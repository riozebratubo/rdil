//! What a program that drives the desktop needs on Linux (DIL's an app pal_linux.cpp):
//! keys and text through XTest, other programs' windows through EWMH, processes through
//! /proc. The X server's, or XWayland's: a native Wayland compositor gives a program no such
//! access.

use super::x11::{Connection, Event, NONE, PROPERTY_CHANGE_MASK, SUBSTRUCTURE_NOTIFY_MASK, SUBSTRUCTURE_REDIRECT_MASK, XA_CARDINAL, Xid};
use core::ffi::{c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::time::Duration;

super::dl::library! {
    struct Xlib = ["libX11.so.6"] {
        fn XSync(*mut c_void, c_int) -> c_int;
        fn XFree(*mut c_void) -> c_int;
        fn XKeysymToKeycode(*mut c_void, c_ulong) -> c_uchar;
        fn XDisplayKeycodes(*mut c_void, *mut c_int, *mut c_int) -> c_int;
        fn XGetKeyboardMapping(*mut c_void, c_uchar, c_int, *mut c_int) -> *mut c_ulong;
        fn XChangeKeyboardMapping(*mut c_void, c_int, c_int, *const c_ulong, c_int) -> c_int;
    }
}

super::dl::library! {
    struct Xtst = ["libXtst.so.6"] {
        fn XTestFakeKeyEvent(*mut c_void, c_uint, c_int, c_ulong) -> c_int;
    }
}

pub const XA_WINDOW: c_ulong = 33;

/// A character's keysym: Latin-1 is its own code, the rest 0x01000000 + code.
pub fn keysym_for(c: char) -> u64 {
    match c {
        '\n' | '\r' => 0xFF0D, // Return
        '\t' => 0xFF09,        // Tab
        ' '..='~' | '\u{A0}'..='\u{FF}' => u64::from(u32::from(c)),
        _ => 0x0100_0000 | u64::from(u32::from(c)),
    }
}

/// A connection of the caller's own: the host may be a Wayland client.
#[derive(Debug)]
pub struct Desk {
    c: Connection,
    x: &'static Xlib,
    test: Option<&'static Xtst>,
    /// keycodes with no keysym at all: the ones characters are mapped onto to be typed
    spare: Vec<u8>,
}

impl Desk {
    /// None without an X server (or $DISPLAY).
    pub fn open() -> Option<Desk> {
        std::env::var_os("DISPLAY").filter(|d| !d.is_empty())?;
        let x = Xlib::get()?;
        let mut d = Desk { c: Connection::open()?, x, test: Xtst::get(), spare: Vec::new() };
        d.spare = d.spare_keycodes();
        Some(d)
    }

    /// Whether keys can be sent (libXtst is there).
    pub fn has_keys(&self) -> bool {
        self.test.is_some()
    }

    /// Done by the server, and what it sent us meanwhile dropped: nobody reads this
    /// connection's events (each mapping change is one).
    fn sync(&self) {
        // SAFETY: the open connection.
        unsafe { (self.x.XSync)(self.c.display_ptr(), 1) };
    }

    // ---- keys ----

    fn spare_keycodes(&self) -> Vec<u8> {
        let (mut lo, mut hi, mut per) = (0, 0, 0);
        // SAFETY: the open connection and three values of ours; the map holds `per` keysyms
        // for each keycode asked, and is freed once.
        unsafe {
            (self.x.XDisplayKeycodes)(self.c.display_ptr(), &mut lo, &mut hi);
            let map = (self.x.XGetKeyboardMapping)(self.c.display_ptr(), lo as c_uchar, hi - lo + 1, &mut per);
            if map.is_null() || per <= 0 {
                return Vec::new();
            }
            let syms = core::slice::from_raw_parts(map, (hi - lo + 1) as usize * per as usize);
            let spare = syms.chunks_exact(per as usize).zip(lo..).filter(|(k, _)| k.iter().all(|&s| s == 0)).map(|(_, code)| code as u8).collect();
            (self.x.XFree)(map.cast());
            spare
        }
    }

    /// The key that makes `keysym` on this layout.
    pub fn keycode(&self, keysym: u64) -> Option<u8> {
        // SAFETY: the open connection.
        let code = unsafe { (self.x.XKeysymToKeycode)(self.c.display_ptr(), keysym as c_ulong) };
        (code != 0).then_some(code)
    }

    /// A key pressed or let go. False without libXtst.
    pub fn key(&self, code: u8, down: bool) -> bool {
        // SAFETY: the open connection; 0 is CurrentTime.
        let ok = self.test.is_some_and(|t| unsafe { (t.XTestFakeKeyEvent)(self.c.display_ptr(), c_uint::from(code), c_int::from(down), 0) != 0 });
        self.c.flush();
        ok
    }

    fn map(&self, code: u8, keysym: u64) {
        let both = [keysym as c_ulong; 2];
        // SAFETY: two keysyms for one keycode.
        unsafe { (self.x.XChangeKeyboardMapping)(self.c.display_ptr(), c_int::from(code), 2, both.as_ptr(), 1) };
    }

    /// Types `text`, whatever the layout, through keycodes that have no keysym: each is
    /// given a character, pressed and let go.
    ///
    /// The program that gets the keys looks their characters up when it reads them, not when
    /// they were pressed: the codes keep their characters until it has had time to, and as
    /// many characters go at once as there are codes.
    pub fn type_text(&self, text: &str) -> bool {
        let text = text.replace("\r\n", "\n");
        let chars: Vec<char> = text.chars().collect();
        if self.test.is_none() || (self.spare.is_empty() && !chars.is_empty()) {
            return false;
        }
        let (mut ok, mut used) = (true, 0);
        let mut rest = &chars[..];
        while !rest.is_empty() {
            // as far as the codes go: one a character, however often it comes
            let mut given: Vec<char> = Vec::new();
            let n = rest.iter().take_while(|&&c| matches!(c, '\n' | '\r' | '\t') || given.contains(&c) || (given.len() < self.spare.len() && { given.push(c); true })).count();
            let (now, later) = rest.split_at(n);
            rest = later;
            for (&c, &code) in given.iter().zip(&self.spare) {
                self.map(code, keysym_for(c));
            }
            self.sync();
            for &c in now {
                let code = match given.iter().position(|&g| g == c) {
                    Some(i) => Some(self.spare[i]),
                    None => self.keycode(keysym_for(c)), // Return and Tab, which every layout has
                };
                ok = code.is_some_and(|code| self.key(code, true) && self.key(code, false)) && ok;
            }
            self.sync();
            used = used.max(given.len());
            if !given.is_empty() {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        for &code in &self.spare[..used] {
            self.map(code, 0);
        }
        self.sync();
        ok
    }

    // ---- windows ----

    fn numbers(&self, w: Xid, name: &str, kind: c_ulong) -> Vec<c_ulong> {
        self.c.property(w, self.c.atom(name), kind, 1 << 20, false).map_or_else(Vec::new, super::x11::Property::longs)
    }

    /// The windows the window manager has, the oldest first.
    pub fn windows(&self) -> Vec<Xid> {
        self.numbers(self.c.root(), "_NET_CLIENT_LIST", XA_WINDOW)
    }

    pub fn active_window(&self) -> Option<Xid> {
        self.numbers(self.c.root(), "_NET_ACTIVE_WINDOW", XA_WINDOW).first().copied().filter(|&w| w != NONE)
    }

    pub fn title(&self, w: Xid) -> String {
        let text = |name: &str, kind: &str| self.c.property(w, self.c.atom(name), self.c.atom(kind), 1 << 16, false).map_or_else(Vec::new, super::x11::Property::bytes);
        let new = text("_NET_WM_NAME", "UTF8_STRING");
        if !new.is_empty() {
            return String::from_utf8_lossy(&new).into_owned();
        }
        // WM_NAME of type STRING is Latin-1
        text("WM_NAME", "STRING").iter().map(|&b| char::from(b)).collect()
    }

    /// WM_CLASS: the window's instance and class names.
    pub fn class(&self, w: Xid) -> Vec<String> {
        let names = self.c.property(w, self.c.atom("WM_CLASS"), self.c.atom("STRING"), 1 << 10, false).map_or_else(Vec::new, super::x11::Property::bytes);
        names.split(|&b| b == 0).filter(|n| !n.is_empty()).map(|n| String::from_utf8_lossy(n).into_owned()).collect()
    }

    pub fn pid(&self, w: Xid) -> Option<u32> {
        self.numbers(w, "_NET_WM_PID", XA_CARDINAL).first().map(|&p| p as u32).filter(|&p| p != 0)
    }

    /// Asks the window manager, as the root's client messages do.
    fn ask(&self, w: Xid, what: &str, data: [c_long; 5]) {
        self.c.send_client_message(self.c.root(), w, self.c.atom(what), data, SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK);
    }

    fn state(&self, w: Xid, on: bool, first: &str, second: Option<&str>) {
        let second = second.map_or(0, |s| self.c.atom(s) as c_long);
        self.ask(w, "_NET_WM_STATE", [c_long::from(on), self.c.atom(first) as c_long, second, 2, 0]);
    }

    /// To the front, out of the taskbar if it was there. Source indication 2: a pager, which
    /// window managers do not refuse.
    pub fn activate(&self, w: Xid) {
        self.ask(w, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
        self.c.map(w, true);
        self.c.flush();
    }

    pub fn minimise(&self, w: Xid) {
        self.c.iconify(w);
        self.c.flush();
    }

    pub fn maximise(&self, w: Xid, on: bool) {
        self.state(w, on, "_NET_WM_STATE_MAXIMIZED_VERT", Some("_NET_WM_STATE_MAXIMIZED_HORZ"));
    }

    /// Neither maximised nor minimised.
    pub fn restore(&self, w: Xid) {
        self.maximise(w, false);
        self.c.map(w, true);
        self.c.flush();
    }

    pub fn keep_on_top(&self, w: Xid, on: bool) {
        self.state(w, on, "_NET_WM_STATE_ABOVE", None);
    }

    pub fn close(&self, w: Xid) {
        self.ask(w, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0]);
    }

    pub fn show_desktop(&self) {
        self.ask(self.c.root(), "_NET_SHOWING_DESKTOP", [1, 0, 0, 0, 0]);
    }

    // ---- watching ----

    /// From now on [`Desk::front_changed`] hears the window in front change.
    pub fn watch_front(&self) {
        self.c.select_input(self.c.root(), PROPERTY_CHANGE_MASK);
        self.c.flush();
    }

    pub fn fd(&self) -> i32 {
        self.c.fd()
    }

    /// Whether what arrived says that another window may be in front.
    pub fn front_changed(&self) -> bool {
        let active = self.c.atom("_NET_ACTIVE_WINDOW");
        let mut changed = false;
        while self.c.pending() {
            changed |= matches!(self.c.next_event(), Some(Event::Property { atom, .. }) if atom == active);
        }
        changed
    }
}

// ---- processes ----

/// Every process's id.
pub fn pids() -> Vec<u32> {
    std::fs::read_dir("/proc").map_or_else(|_| Vec::new(), |d| d.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
}

/// The program a process runs: its executable's file name, or its own short name when the
/// executable cannot be read (another user's).
pub fn program_of(pid: u32) -> Option<String> {
    if let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        let name = exe.file_name()?.to_string_lossy().into_owned();
        // a replaced binary reads "name (deleted)"
        return Some(name.strip_suffix(" (deleted)").map_or(name.clone(), str::to_string));
    }
    short_name(pid)
}

/// What the process calls itself, 15 letters at most.
pub fn short_name(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|c| c.trim_end().to_string()).filter(|c| !c.is_empty())
}

/// (its parent, when it started in clock ticks since the machine did): the second tells a
/// recycled id from the original.
pub fn parent_and_start(pid: u32) -> Option<(u32, u64)> {
    parse_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// "12 (a name) S 1 ...": the name may hold anything, so the fields are counted from its
/// last parenthesis; state is the 3rd, the parent the 4th and the start the 22nd.
fn parse_stat(text: &str) -> Option<(u32, u64)> {
    let mut fields = text[text.rfind(')')? + 1..].split_whitespace();
    let parent = fields.nth(1)?.parse().ok()?;
    Some((parent, fields.nth(17)?.parse().ok()?))
}

/// SIGKILL, or with `gently` SIGTERM. False when the process is not ours to end, or is gone.
pub fn end_process(pid: u32, gently: bool) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: c_int) -> c_int;
    }
    // (0 and below name whole groups)
    // SAFETY: a plain system call on one process id.
    i32::try_from(pid).is_ok_and(|p| p > 0 && unsafe { kill(p, if gently { 15 } else { 9 }) } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms() {
        assert_eq!(keysym_for('a'), 0x61);
        assert_eq!(keysym_for('é'), 0xE9);
        assert_eq!(keysym_for('€'), 0x0100_20AC);
        assert_eq!(keysym_for('\n'), 0xFF0D);
    }

    #[test]
    fn stat_lines() {
        let line = "42 (odd ) name) S 7 42 42 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 1 0 987654 1 2 3";
        assert_eq!(parse_stat(line), Some((7, 987_654)));
        assert_eq!(parse_stat("42"), None);
    }

    #[test]
    fn this_process() {
        let me = std::process::id();
        assert!(pids().contains(&me));
        assert!(program_of(me).is_some_and(|n| !n.is_empty()));
        assert!(parent_and_start(me).is_some_and(|(parent, started)| parent > 0 && started > 0));
        assert!(!end_process(0, true));
    }
}
