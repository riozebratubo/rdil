//! The C++ namespace `cxx` of notifywork, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `ping` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn ping(cx: &mut rdil_ui::Cx, t: &mut rdil_work::Task) -> rdil_work::Result {
    // A network round trip, synchronous: the task runs on a thread of its own, so it may
    // block. Retry when there is no answer, so the system tries again.
    let r = rdil_net::send_blocking(&rdil_net::Request::new(rdil_net::Method::Get, "https://httpbin.org/get").timeout(15000, 15000), rdil_net::SyncHooks::default());
    crate::app::log("job", &format!("ping ({}): {}", t.data(), if r.ok() { format!("HTTP {}", r.status) } else { format!("failed: {}", r.message) }));
    if !r.ok() {
        return rdil_work::Result::Retry;
    }
    let mut n = rdil_notify::Notification::default();
    n.title = "Ping".to_string();
    n.body = format!("httpbin answered {} in {} ms ({})", r.status, r.elapsed_ms as i32, t.data());
    n.payload = "ping".to_string();
    n.silent = true;
    let _ = rdil_notify::show(cx, &n);
    rdil_work::Result::Success
}

/// C++: `download_done` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn download_done(cx: &mut rdil_ui::Cx, t: &mut rdil_work::Task) -> rdil_work::Result {
    let mut d: String = t.data().to_string();
    let mut d = d.replace('\n', " ");
    crate::app::log("job", &(format!("download-done: {}", &d)));
    let mut n = rdil_notify::Notification::default();
    n.title = "Download finished".to_string();
    n.body = d.clone();
    n.payload = "download".to_string();
    let _ = rdil_notify::show(cx, &n);
    return rdil_work::Result::Success;
}

/// C++: `push_task` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn push_task(_cx: &mut rdil_ui::Cx, t: &mut rdil_work::Task) -> rdil_work::Result {
    crate::app::log("job", &(format!("push-task: {}", t.data())));
    return rdil_work::Result::Success;
}

/// DIL's DIL_TASK lines: the tasks registered before anything runs (the app's start-up
/// and a task process's alike).
pub fn register_tasks() {
    rdil_work::register_task("ping", ping);
    rdil_work::register_task("download-done", download_done);
    rdil_work::register_task("push-task", push_task);
}
