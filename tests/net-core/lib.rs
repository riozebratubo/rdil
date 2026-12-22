//! What DIL's tests/net-core suites share: a context that counts its wakes, the loop a
//! host runs, and a work folder.

use rdil_core::PostHost;
use rdil_net::Handle;
use rdil_ui::Cx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A context with a wake counter, the fake backend installed.
pub fn cx() -> (Cx, Arc<AtomicUsize>) {
    rdil_net::fake::install();
    let mut cx = Cx::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    cx.posted().set_wake(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    (cx, wakes)
}

/// What a host does at the top of a frame: posted tasks, then the frame-task hooks.
pub fn frame(cx: &mut Cx) {
    rdil_net::pump(cx);
    rdil_core::frame::run_frame_tasks(cx);
}

/// Pumps until the request is over (at most `ms`), then once more for its Done.
pub fn run_for(cx: &mut Cx, h: &Handle, ms: u64) {
    let mut waited = 0;
    while waited < ms && !h.finished() {
        rdil_net::pump(cx);
        std::thread::sleep(Duration::from_millis(5));
        waited += 5;
    }
    std::thread::sleep(Duration::from_millis(2));
    rdil_net::pump(cx);
}

pub fn run(cx: &mut Cx, h: &Handle) {
    run_for(cx, h, 5000)
}

/// A file in target/net-core-work, made as needed.
pub fn work_file(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/net-core-work");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name).to_string_lossy().into_owned()
}

pub const HOST: &str = "https://fake.test";

pub fn url_for(path: &str) -> String {
    format!("{HOST}{path}")
}
