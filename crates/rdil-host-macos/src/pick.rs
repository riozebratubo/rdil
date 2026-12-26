//! File picking on the Mac (DIL's dil_platform_macos.mm, the pickers): NSOpenPanel and
//! NSSavePanel as sheets on the window. They answer later, through the loop's events
//! ([`finish`]); what each request still has to do then (a copy, a suffix) waits here.

use rdil_sys::macos::appkit::ViewId;
use rdil_sys::macos::panels::{self, PanelSpec};
use rdil_ui::Cx;
use rdil_ui::pick::{FileFilter, FolderRequest, OpenRequest, PickHost, PickResult, SaveRequest};
use std::cell::RefCell;

/// What is left to do with an answer.
#[derive(Clone, Debug)]
enum Then {
    Open { dest: String, multiple: bool },
    Save { source: String, suffix: String, filter: Option<FileFilter> },
    Folder,
}

thread_local! {
    static WAITING: RefCell<Vec<(u32, Then)>> = const { RefCell::new(Vec::new()) };
}

/// "*.png" -> "png"; "*" and "*.*" -> any.
fn extensions(filters: &[FileFilter]) -> Vec<String> {
    let mut out = Vec::new();
    for f in filters {
        for p in &f.patterns {
            match p.strip_prefix("*.") {
                Some("*") | None => out.push("*".to_string()),
                Some(e) if !e.contains(['*', '?', '[']) => out.push(e.to_string()),
                Some(_) => out.push("*".to_string()),
            }
        }
    }
    out
}

fn file_part(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_string()
}

#[cfg_attr(not(feature = "camera"), allow(dead_code))]
pub struct Picker {
    /// the app's files directory, which a photo's path is under
    pub files: String,
    /// what the camera's answer comes back through
    pub poster: rdil_core::Poster<Cx>,
}

/// A picture being taken (one at a time): where it goes, its ticket, and the way back.
#[cfg(feature = "camera")]
static CAPTURE: std::sync::Mutex<Option<(String, u32, rdil_core::Poster<Cx>)>> = std::sync::Mutex::new(None);

#[cfg(feature = "camera")]
fn capture_answer(full: String, ticket: u32, poster: rdil_core::Poster<Cx>, r: PickResult) {
    let _ = full;
    poster.post(move |cx| {
        CAPTURE.lock().unwrap_or_else(|e| e.into_inner()).take();
        rdil_ui::pick::answer(cx, ticket, r);
    });
}

/// The camera's permission came back: the picture on a worker (it takes a second), or why not.
#[cfg(feature = "camera")]
fn camera_allowed(granted: bool) {
    let Some((full, ticket, poster)) = CAPTURE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if !granted {
        let r = PickResult { error: "the camera is not allowed (System Settings > Privacy & Security > Camera)".into(), ..PickResult::default() };
        capture_answer(full, ticket, poster, r);
        return;
    }
    std::thread::spawn(move || {
        let mut r = PickResult::default();
        match rdil_sys::macos::avcapture::capture_frame() {
            Ok((rgba, w, h)) => {
                if let Some(dir) = std::path::Path::new(&full).parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if rdil_image::encode::write_image_file(&full, &rgba, w as i32, h as i32, 90) {
                    r.ok = true;
                    r.name = file_part(&full);
                    r.path = full.clone();
                } else {
                    r.error = "the picture could not be written".into();
                }
            }
            Err(e) => r.error = e,
        }
        capture_answer(full, ticket, poster, r);
    });
}

/// Set by the first panel opened (D71): the loop's handling of a panel's answer is not in
/// an app that never opens one.
pub(crate) static OPENED: rdil_core::used::Used = rdil_core::used::Used::new();

fn wait(ticket: u32, then: Then) {
    OPENED.set();
    WAITING.with(|w| w.borrow_mut().push((ticket, then)));
}

impl PickHost for Picker {
    /// The default camera through AVFoundation, written as a JPEG (CAMERA; DIL's
    /// dil_platform_macos.mm hook_photo).
    #[cfg(feature = "camera")]
    fn capture_photo(&mut self, path_under_files_dir: &str, ticket: u32) -> bool {
        if path_under_files_dir.is_empty() || path_under_files_dir.contains("..") {
            return false;
        }
        // without its usage string TCC ends the app at first use: said instead
        if !rdil_sys::macos::avcapture::has_usage("NSCameraUsageDescription") {
            rdil_core::log::error("dil", "the camera needs a usage string: MacManifest.json \"usage\": { \"camera\": \"...\" }");
            return false;
        }
        {
            let mut c = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
            if c.is_some() {
                return false;
            }
            *c = Some((format!("{}/{}", self.files, path_under_files_dir), ticket, self.poster.clone()));
        }
        rdil_sys::macos::avcapture::request_access(rdil_sys::macos::avcapture::Media::Camera, camera_allowed);
        true
    }

    #[cfg(feature = "camera")]
    fn can_capture_photo(&self) -> bool {
        true
    }

    fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: q.multiple, folder: q.start_dir.clone(), ..PanelSpec::default() };
        if !panels::open(&spec, false, ticket, ViewId::MAIN) {
            return false;
        }
        wait(ticket, Then::Open { dest: q.dest_path.clone(), multiple: q.multiple });
        true
    }

    fn save_file(&mut self, q: &SaveRequest, ticket: u32) -> bool {
        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: false, name: q.suggested_name.clone(), folder: q.start_dir.clone(), ..PanelSpec::default() };
        if !panels::save(&spec, ticket, ViewId::MAIN) {
            return false;
        }
        wait(ticket, Then::Save { source: q.source_path.clone(), suffix: q.default_suffix.clone(), filter: q.filters.first().cloned() });
        true
    }

    fn pick_folder(&mut self, q: &FolderRequest, ticket: u32) -> bool {
        let spec = PanelSpec { title: q.title.clone(), folder: q.start_dir.clone(), accept: q.accept_label.clone(), ..PanelSpec::default() };
        if !panels::open(&spec, true, ticket, ViewId::MAIN) {
            return false;
        }
        wait(ticket, Then::Folder);
        true
    }
}

/// A panel came back with `paths` (empty: cancelled): the request's answer.
pub(crate) fn finish(cx: &mut Cx, ticket: u32, paths: Vec<String>) {
    let Some(then) = WAITING.with(|w| {
        let mut w = w.borrow_mut();
        let k = w.iter().position(|x| x.0 == ticket)?;
        Some(w.remove(k).1)
    }) else {
        return;
    };
    let mut r = PickResult::default();
    match then {
        Then::Open { dest, multiple } => {
            if multiple {
                r.ok = !paths.is_empty();
                if let Some(p) = paths.first() {
                    r.path = p.clone();
                    r.name = file_part(p);
                }
                r.paths = paths;
            } else if let Some(p) = paths.into_iter().next() {
                r.name = file_part(&p);
                if dest.is_empty() {
                    r.ok = true;
                    r.path = p;
                } else {
                    match std::fs::copy(&p, &dest) {
                        Ok(_) => {
                            r.ok = true;
                            r.path = dest;
                        }
                        Err(e) => r.error = format!("cannot copy to {dest} ({e})"),
                    }
                }
            }
        }
        Then::Save { source, suffix, filter } => {
            if let Some(p) = paths.into_iter().next() {
                let p = rdil_ui::pick::with_default_suffix(&p, &suffix, filter.as_ref());
                r.name = file_part(&p);
                if source.is_empty() || source == p || std::fs::copy(&source, &p).is_ok() {
                    r.ok = true;
                    r.path = p;
                } else {
                    r.error = format!("cannot write {p}");
                }
            }
        }
        Then::Folder => {
            if let Some(p) = paths.into_iter().next() {
                r.ok = true;
                r.name = file_part(&p);
                r.path = p;
            }
        }
    }
    rdil_ui::pick::answer(cx, ticket, r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_extensions() {
        let f = |p: &[&str]| FileFilter { label: String::new(), patterns: p.iter().map(|s| s.to_string()).collect() };
        assert_eq!(extensions(&[f(&["*.png", "*.jpg"])]), vec!["png", "jpg"]);
        assert_eq!(extensions(&[f(&["*.*"])]), vec!["*"]);
        assert!(extensions(&[]).is_empty());
    }
}
