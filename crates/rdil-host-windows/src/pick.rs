//! File picking on Windows (DIL's dil_desktop_pick.cpp): the common Open dialog, the
//! shell's Save and folder dialogs. Modal -- the loop waits while one is up, as a desktop
//! app's does -- and the answer goes back through the host after the frame, so `done`
//! never runs inside the call, as on Android.

use rdil_sys::shell::{self, Filter};
use rdil_sys::win;
use rdil_ui::pick::{FolderRequest, OpenRequest, PickHost, PickResult, SaveRequest};
use std::cell::RefCell;
use std::rc::Rc;

/// Answers waiting to be handed to the runtime: (ticket, result).
pub type Answers = Rc<RefCell<Vec<(u32, PickResult)>>>;

pub struct Picker {
    pub answers: Answers,
    /// what a worker's answer (the camera's) comes back through
    pub poster: rdil_core::Poster<rdil_ui::Cx>,
    /// the app's files directory, which a photo's path is under
    pub files: String,
}

/// One capture at a time.
#[cfg(feature = "camera")]
static CAPTURING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn filters(f: &[rdil_ui::pick::FileFilter]) -> Vec<Filter> {
    f.iter().map(|f| Filter { label: f.label.clone(), patterns: f.patterns.clone() }).collect()
}

fn file_part(p: &str) -> String {
    p.rsplit(['\\', '/']).next().unwrap_or(p).to_string()
}

impl PickHost for Picker {
    /// The first camera, on a worker (it takes a second), written as a JPEG (CAMERA; DIL's
    /// dil_platform_win32.cpp photo_hook).
    #[cfg(feature = "camera")]
    fn capture_photo(&mut self, path_under_files_dir: &str, ticket: u32) -> bool {
        use std::sync::atomic::Ordering;
        if path_under_files_dir.is_empty() || path_under_files_dir.contains("..") || CAPTURING.swap(true, Ordering::AcqRel) {
            return false;
        }
        let full = format!("{}\\{}", self.files, path_under_files_dir.replace('/', "\\"));
        let poster = self.poster.clone();
        std::thread::spawn(move || {
            let mut r = PickResult::default();
            match rdil_sys::camera::capture_frame() {
                Ok(f) => {
                    for n in &f.notes {
                        rdil_core::log::info("rdil", n);
                    }
                    if let Some(dir) = std::path::Path::new(&full).parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if rdil_image::encode::write_image_file(&full, &f.rgba, f.width, f.height, 90) {
                        r.ok = true;
                        r.name = file_part(&full);
                        r.path = full;
                    } else {
                        r.error = "the picture could not be written".into();
                    }
                }
                Err(e) => r.error = e,
            }
            poster.post(move |cx| {
                CAPTURING.store(false, Ordering::Release);
                rdil_ui::pick::answer(cx, ticket, r);
            });
        });
        true
    }

    #[cfg(feature = "camera")]
    fn can_capture_photo(&self) -> bool {
        true
    }

    fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        let got = shell::open_file(win::active_window(), &q.title, &filters(&q.filters), q.multiple, &q.start_dir.replace('/', "\\"));
        let mut r = PickResult { error: got.error, ..PickResult::default() };
        if q.multiple {
            r.paths = got.paths;
            r.ok = !r.paths.is_empty();
            if r.ok {
                r.path = r.paths[0].clone();
                r.name = file_part(&r.path);
            }
        } else if let Some(p) = got.paths.into_iter().next() {
            r.name = file_part(&p);
            if q.dest_path.is_empty() {
                r.ok = true;
                r.path = p;
            } else {
                match std::fs::copy(&p, &q.dest_path) {
                    Ok(_) => {
                        r.ok = true;
                        r.path = q.dest_path.clone();
                    }
                    Err(e) => r.error = format!("cannot copy to {} ({e})", q.dest_path),
                }
            }
        }
        self.answers.borrow_mut().push((ticket, r));
        true
    }

    fn save_file(&mut self, q: &SaveRequest, ticket: u32) -> bool {
        let got = shell::save_file(win::active_window(), &q.title, &filters(&q.filters), &q.default_suffix, &q.suggested_name, q.confirm_overwrite, &q.start_dir.replace('/', "\\"));
        let mut r = PickResult { error: got.error, ..PickResult::default() };
        if let Some(p) = got.paths.into_iter().next() {
            r.name = file_part(&p);
            if q.source_path.is_empty() {
                // nothing to copy: the place is the answer, for the app to write
                r.ok = true;
                r.path = p;
            } else if q.source_path.eq_ignore_ascii_case(&p) || std::fs::copy(&q.source_path, &p).is_ok() {
                r.ok = true;
                r.path = p;
            } else {
                r.error = format!("cannot write {p}");
            }
        }
        self.answers.borrow_mut().push((ticket, r));
        true
    }

    fn pick_folder(&mut self, q: &FolderRequest, ticket: u32) -> bool {
        let got = shell::pick_folder(win::active_window(), &q.title, &q.start_dir.replace('/', "\\"), &q.accept_label);
        let mut r = PickResult { error: got.error, ..PickResult::default() };
        if let Some(p) = got.paths.into_iter().next() {
            r.ok = true;
            r.name = file_part(&p);
            r.path = p;
        }
        self.answers.borrow_mut().push((ticket, r));
        true
    }
}
