//! The log (DIL's dil_app_win32.cpp log_hook / open_log_file): every line to the debugger
//! (OutputDebugString), to `%LOCALAPPDATA%\<id>\logs\<id>.log` with --log (rolled past a
//! megabyte: the previous run's lines survive as <id>.1.log), and to the console with
//! --console.

use crate::app::AppInfo;
use crate::options::Options;
use rdil_core::log::Level;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static CONSOLE: AtomicBool = AtomicBool::new(false);

fn hook(level: Level, tag: &str, text: &str) -> bool {
    let l = match level {
        Level::Debug => "D",
        Level::Info => "I",
        Level::Warning => "W",
        Level::Error => "E",
    };
    let line = format!("{l}/{tag}: {text}\n");
    rdil_sys::win::debug_output(&line);
    if let Some(f) = FILE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
    }
    if CONSOLE.load(Ordering::Relaxed) {
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
    true
}

fn open_log_file(id: &str) {
    let dir = format!("{}\\logs", crate::platform::base_dir(id));
    let _ = std::fs::create_dir_all(&dir);
    let path = format!("{dir}\\{id}.log");
    let old = format!("{dir}\\{id}.1.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > (1 << 20)) {
        let _ = std::fs::rename(&path, &old);
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        *FILE.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
    }
}

pub fn install(opt: &Options, info: &AppInfo) {
    CONSOLE.store(opt.console, Ordering::Relaxed);
    if opt.log_file {
        open_log_file(info.id);
    }
    rdil_core::log::set_hook(Some(hook));
}
