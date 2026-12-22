//! One instance, file associations, and the files the system asks the app to open (DIL's
//! dil_platform_win32.cpp: Instance::acquire, on_copydata, register_associations,
//! unregister_associations).
//!
//! A second launch of a single-instance app finds the first one's window (it may still be
//! starting), hands it the file in a WM_COPYDATA marked 'DILF', brings it forward, and
//! goes. The file types the manifest names are registered per user, once per version: a
//! ProgID `<id>.<ext>` with the exe's icon and an "Open with <name>" command, listed under
//! the type's OpenWithProgids, and made the type's default only when it has none.

use rdil_sys::win::{self as w, Hwnd};

/// What a file handed over in WM_COPYDATA is marked with.
pub const COPYDATA_FILE: usize = 0x4449_4C46; // 'DILF'

const CLASSES: &str = "Software\\Classes\\";

/// True when this is the instance (or the first's window cannot be found: the mutex
/// outlived a crash); false when the first one has the file now and this one should go.
pub fn acquire(window_class: &str, app_id: &str, file: &str) -> bool {
    if w::hold_named_mutex(&format!("Local\\dilapp-{app_id}")) {
        return true;
    }
    let mut first = Hwnd::NULL;
    for _ in 0..50 {
        first = w::find_window(window_class);
        if !first.is_null() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if first.is_null() {
        return true;
    }
    if !file.is_empty() {
        let mut data = file.as_bytes().to_vec();
        data.push(0);
        w::send_copy_data(first, Hwnd::NULL, COPYDATA_FILE, &data);
    }
    if !w::is_visible(first) {
        w::show_window(first, w::SW_SHOW); // an alarm's launch with no window: now the app
    }
    if w::is_iconic(first) {
        w::show_window(first, w::SW_RESTORE);
    }
    // the system allows a foreground change to the process the user just launched
    w::allow_set_foreground_any();
    w::set_foreground(first);
    false
}

/// A link for the app (LINKS) handed to the running instance, which is brought forward:
/// false when none is running. A link means the app, not another window of it, single
/// instance or not.
pub fn forward_link(window_class: &str, url: &str) -> bool {
    let first = w::find_window(window_class);
    if first.is_null() {
        return false;
    }
    let mut data = url.as_bytes().to_vec();
    data.push(0);
    // marked as a file is: the first instance tells a link from a file by its scheme
    w::send_copy_data(first, Hwnd::NULL, COPYDATA_FILE, &data);
    if !w::is_visible(first) {
        w::show_window(first, w::SW_SHOW);
    }
    if w::is_iconic(first) {
        w::show_window(first, w::SW_RESTORE);
    }
    w::allow_set_foreground_any();
    w::set_foreground(first);
    true
}

/// LINKS' schemes registered per user: a key of its own under Classes, "URL Protocol"
/// marking it one, "DilApp" saying whose it is.
pub fn register_schemes(app_id: &str, app_name: &str, schemes: &[String], exe: &str) {
    for s in schemes {
        let key = format!("{CLASSES}{s}");
        w::reg_set_string(&key, "", &format!("URL:{app_name}"));
        w::reg_set_string(&key, "URL Protocol", "");
        w::reg_set_string(&key, "DilApp", app_id);
        w::reg_set_string(&format!("{key}\\DefaultIcon"), "", &format!("\"{exe}\",0"));
        w::reg_set_string(&format!("{key}\\shell\\open\\command"), "", &format!("\"{exe}\" \"%1\""));
    }
}

/// Every scheme this app registered (by its "DilApp"), another app's left alone; found
/// by looking, so --unregister needs no list of them.
pub fn unregister_schemes(app_id: &str) {
    let classes = CLASSES.trim_end_matches('\\');
    for k in w::reg_subkeys(classes) {
        let key = format!("{CLASSES}{k}");
        if w::reg_string(false, &key, "DilApp").as_deref() == Some(app_id) && w::reg_string(false, &key, "URL Protocol").is_some() {
            w::reg_delete_tree(&key);
        }
    }
}

/// A WM_COPYDATA's file, when it was one of ours.
pub fn copied_file(number: usize, data: &[u8]) -> Option<String> {
    if number != COPYDATA_FILE || data.is_empty() {
        return None;
    }
    let body = &data[..data.len() - 1];
    Some(String::from_utf8_lossy(body).into_owned())
}

fn progid(app_id: &str, ext: &str) -> String {
    format!("{app_id}.{}", ext.trim_start_matches('.'))
}

/// (".epub", "EPUB book", "application/epub+zip") for each type.
pub fn register_associations(app_id: &str, app_name: &str, list: &[(&str, &str, &str)], exe: &str) {
    for &(ext, name, mime) in list {
        let pid = progid(app_id, ext);
        let prog = format!("{CLASSES}{pid}");
        w::reg_set_string(&prog, "", name);
        w::reg_set_string(&format!("{prog}\\DefaultIcon"), "", &format!("\"{exe}\",0"));
        w::reg_set_string(&format!("{prog}\\shell\\open"), "", &format!("Open with {app_name}"));
        w::reg_set_string(&format!("{prog}\\shell\\open\\command"), "", &format!("\"{exe}\" \"%1\""));
        // listed under "Open with" for the type; the default only if the type has none
        let extkey = format!("{CLASSES}{ext}");
        w::reg_set_none(&format!("{extkey}\\OpenWithProgids"), &pid);
        if w::reg_classes_default(ext).is_none() {
            w::reg_set_string(&extkey, "", &pid);
        }
        if !mime.is_empty() {
            w::reg_set_string(&extkey, "Content Type", mime);
        }
    }
    w::associations_changed();
}

pub fn unregister_associations(app_id: &str, list: &[(&str, &str, &str)]) {
    for &(ext, _, _) in list {
        let pid = progid(app_id, ext);
        w::reg_delete_tree(&format!("{CLASSES}{pid}"));
        let extkey = format!("{CLASSES}{ext}");
        w::reg_delete_value(&format!("{extkey}\\OpenWithProgids"), &pid);
        // our default, if that is what it is
        if w::reg_string(false, &extkey, "").as_deref() == Some(pid.as_str()) {
            w::reg_delete_value(&extkey, "");
        }
    }
    w::associations_changed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_files() {
        assert_eq!(copied_file(COPYDATA_FILE, b"C:\\a b.epub\0").as_deref(), Some("C:\\a b.epub"));
        assert_eq!(copied_file(1, b"x\0"), None);
        assert_eq!(copied_file(COPYDATA_FILE, b""), None);
        assert_eq!(progid("org.x.reader", ".epub"), "org.x.reader.epub");
    }
}
