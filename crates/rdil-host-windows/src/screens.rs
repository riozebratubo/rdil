//! The screens there are (DIL's dil_desktop_win32.cpp): one per monitor,
//! the primary first, in order. The origin is the monitor's in physical pixels and
//! the size in device-independent ones (the way of mixed DPI, so screens side by side
//! never overlap). The name is the device's (\\.\DISPLAY1); manufacturer, model and serial
//! number come from the monitor's EDID, which the display driver keeps in the registry.

use rdil_sys::win::{self as w, Hwnd};
use rdil_ui::screen::Info;
use rdil_ui::{Cx, ItemId};
use std::cell::RefCell;

#[derive(Default)]
struct Seen {
    /// in the order set_screens() was told
    monitors: Vec<isize>,
    /// the monitor each window was last on
    on: Vec<(Hwnd, isize)>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

fn edid_of(device: &str) -> Option<Vec<u8>> {
    // \\?\DISPLAY#DEL4066#5&1a2b3c&0&UID4353#{...}: the model's key, then the instance's
    let (id, _) = w::display_device(device, true)?;
    let parts: Vec<&str> = id.split('#').collect();
    if parts.len() < 3 {
        return None;
    }
    let key = format!("SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\{}\\{}\\Device Parameters", parts[1], parts[2]);
    w::reg_binary_machine(&key, "EDID").filter(|e| e.len() >= 128)
}

/// EDID 1.3: the manufacturer's PNP id, the display-name and serial descriptors (else the
/// serial number field), and the width in mm.
pub fn parse_edid(e: &[u8], s: &mut Info) -> i32 {
    let v = ((e[8] as u32) << 8) | e[9] as u32;
    s.manufacturer = [(v >> 10) & 31, (v >> 5) & 31, v & 31].iter().map(|&c| (b'A' - 1 + c as u8) as char).collect();
    let mm_wide = e[21] as i32 * 10;
    let mut d = 54;
    while d + 18 <= 126 {
        if e[d] == 0 && e[d + 1] == 0 && e[d + 2] == 0 {
            let t: String = e[d + 5..d + 18].iter().take_while(|&&c| c != 0x0A && c != 0).map(|&c| c as char).collect();
            let t = t.trim_end_matches(' ').to_string();
            match e[d + 3] {
                0xFC => s.model = t,
                0xFF => s.serial_number = t,
                _ => {}
            }
        }
        d += 18;
    }
    if s.serial_number.is_empty() {
        let n = u32::from_le_bytes([e[12], e[13], e[14], e[15]]);
        if n != 0 {
            s.serial_number = n.to_string();
        }
    }
    mm_wide
}

/// Reads the monitors and tells the runtime.
pub fn read(cx: &mut Cx) {
    let all = w::monitors();
    let mut kept = Vec::new();
    let mut list = Vec::new();
    for pass in 0..2 {
        for m in all.iter().filter(|m| m.primary == (pass == 0)) {
            let dpi = w::monitor_dpi(m.handle);
            let k = dpi as f32 / 96.0;
            let wpx = m.rect.width();
            let mut s = Info {
                name: m.device.clone(),
                x: m.rect.left as f32,
                y: m.rect.top as f32,
                width: wpx as f32 / k,
                height: m.rect.height() as f32 / k,
                avail_x: m.work.left as f32,
                avail_y: m.work.top as f32,
                avail_width: m.work.width() as f32 / k,
                avail_height: m.work.height() as f32 / k,
                device_pixel_ratio: k,
                ..Info::default()
            };
            let mm_wide = edid_of(&m.device).map_or(0, |e| parse_edid(&e, &mut s));
            if s.model.is_empty()
                && let Some((_, desc)) = w::display_device(&m.device, false)
            {
                s.model = desc;
            }
            s.pixel_density = if mm_wide > 0 { wpx as f32 / mm_wide as f32 } else { dpi as f32 / 25.4 };
            list.push(s);
            kept.push(m.handle);
        }
    }
    SEEN.with(|s| s.borrow_mut().monitors = kept);
    rdil_ui::screen::set_screens(cx, list);
}

/// Which screen each window is on now (main first: its root, then the Windows'), told to
/// the runtime when one moved; the list read again first when the displays changed.
pub fn check(cx: &mut Cx, displays_changed: bool, wins: &[(Hwnd, Option<ItemId>)]) {
    if displays_changed {
        read(cx);
    }
    let (monitors, was) = SEEN.with(|s| {
        let s = s.borrow();
        (s.monitors.clone(), s.on.clone())
    });
    let mut now = Vec::with_capacity(wins.len());
    for &(h, root) in wins {
        let Some(m) = w::monitor_of_window(h) else { continue };
        let moved = displays_changed || was.iter().find(|x| x.0 == h).is_none_or(|x| x.1 != m.handle);
        if moved && let Some(r) = root {
            let i = monitors.iter().position(|&x| x == m.handle).unwrap_or(0);
            rdil_ui::screen::set_window_screen(cx, r, i);
        }
        now.push((h, m.handle));
    }
    SEEN.with(|s| s.borrow_mut().on = now);
}

/// Into the other monitor's work area, as far from its corner as it was from this one's,
/// and kept inside it; a maximised window comes back maximised.
pub fn move_window(h: Hwnd, i: usize) {
    let Some(target) = SEEN.with(|s| s.borrow().monitors.get(i).copied()) else { return };
    let (Some(from), Some(to)) = (w::monitor_of_window(h), w::monitor_by_handle(target)) else { return };
    let zoomed = w::is_zoomed(h);
    if zoomed {
        w::show_window(h, w::SW_RESTORE);
    }
    let Some(r) = w::window_rect(h) else { return };
    let (ww, wh) = (r.width(), r.height());
    let mut x = to.work.left + (r.left - from.work.left);
    let mut y = to.work.top + (r.top - from.work.top);
    x = x.min(to.work.right - ww).max(to.work.left);
    y = y.min(to.work.bottom - wh).max(to.work.top);
    w::set_window_pos(h, 0, x, y, 0, 0, w::SWP_NOSIZE | w::SWP_NOZORDER | w::SWP_NOACTIVATE);
    if zoomed {
        w::show_window(h, w::SW_SHOWMAXIMIZED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edid_names() {
        let mut e = vec![0u8; 128];
        // "DEL": D=4, E=5, L=12
        let v: u16 = (4 << 10) | (5 << 5) | 12;
        e[8] = (v >> 8) as u8;
        e[9] = v as u8;
        e[21] = 60;
        e[12..16].copy_from_slice(&1234u32.to_le_bytes());
        e[54 + 3] = 0xFC;
        e[54 + 5..54 + 18].copy_from_slice(b"DELL U2720Q\n ");
        let mut s = Info::default();
        assert_eq!(parse_edid(&e, &mut s), 600);
        assert_eq!(s.manufacturer, "DEL");
        assert_eq!(s.model, "DELL U2720Q");
        assert_eq!(s.serial_number, "1234");
    }
}
