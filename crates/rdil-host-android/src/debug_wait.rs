//! Waiting for a debugger before the app starts (DIL's dil_debug_wait.h), in debug builds
//! only: `adb shell setprop debug.dil.wait <package>` before the start, and the app holds
//! at the top of its frame thread until one has attached -- or a minute has passed, so a
//! forgotten property costs a pause rather than a hung app.

#[cfg(debug_assertions)]
pub(crate) fn hold() {
    use crate::logi;
    let want = rdil_sys::time::system_property("debug.dil.wait").unwrap_or_default();
    if want.is_empty() {
        return;
    }
    // the process's name is the package: /proc/self/cmdline up to the first NUL
    let me = std::fs::read("/proc/self/cmdline").unwrap_or_default();
    let me = String::from_utf8_lossy(me.split(|b| *b == 0).next().unwrap_or(&[])).into_owned();
    if want != me && want != "*" {
        return;
    }
    let traced = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("TracerPid:").map(|v| v.trim() != "0"))).unwrap_or(false);
    logi(&format!("waiting for a debugger (debug.dil.wait={want})"));
    for _ in 0..1200 {
        if traced() {
            logi("debugger attached");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    logi("no debugger came; running");
}

#[cfg(not(debug_assertions))]
pub(crate) fn hold() {}
