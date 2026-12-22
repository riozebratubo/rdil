//! The log (DIL's dil_app_macos.mm): "I/tag: text" to stderr when it is a terminal or
//! there is no file, and with --log to ~/Library/Logs/<id>/<id>.log (rolled past a
//! megabyte: the previous run's lines survive as <id>.1.log).

use rdil_core::log::Level;
use std::io::{IsTerminal, Write};
use std::sync::Mutex;

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn hook(level: Level, tag: &str, text: &str) -> bool {
    let l = match level {
        Level::Debug => "D",
        Level::Info => "I",
        Level::Warning => "W",
        Level::Error => "E",
    };
    let line = format!("{l}/{tag}: {text}\n");
    let mut file = FILE.lock().unwrap_or_else(|p| p.into_inner());
    if std::io::stderr().is_terminal() || file.is_none() {
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
    if let Some(f) = file.as_mut() {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
    }
    true
}

fn open_log_file(id: &str) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let dir = format!("{home}/Library/Logs/{id}");
    let _ = std::fs::create_dir_all(&dir);
    let path = format!("{dir}/{id}.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > (1 << 20)) {
        let _ = std::fs::rename(&path, format!("{dir}/{id}.1.log"));
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        *FILE.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
    }
}

pub fn install(id: &str, to_file: bool) {
    if to_file || cfg!(debug_assertions) {
        open_log_file(id);
    }
    rdil_core::log::set_hook(Some(hook));
}
