//! The Windows path end to end, with no window: `work_probe schedule` registers a one-shot
//! Task Scheduler task for this very exe (run at once), which Task Scheduler starts as
//! `work_probe --dil-task probe --dil-task-data <base64> --dil-task-tag <tag> --dil-task-once`;
//! that launch runs the task (a file written) and exits, and the one-shot deletes itself.
//! The first run waits for the file and says what it found.
//!
//!     cargo run -p rdil-work --example work_probe -- schedule

fn dir() -> String {
    std::env::temp_dir().join("rdil-work-probe").to_string_lossy().into_owned()
}

fn probe(_cx: &mut rdil_ui::Cx, t: &mut rdil_work::Task) -> rdil_work::Result {
    match std::fs::write(format!("{}\\ran.txt", dir()), t.data()) {
        Ok(()) => rdil_work::Result::Success,
        Err(_) => rdil_work::Result::Failure,
    }
}

fn main() {
    let _ = std::fs::create_dir_all(dir());
    rdil_work::set_files_dir(&dir());
    rdil_work::register_task("probe", probe);
    // a launch by Task Scheduler: the task, and out
    #[cfg(windows)]
    rdil_work::win32::run_launch_for_test();
    if std::env::args().nth(1).as_deref() != Some("schedule") {
        return;
    }
    let file = format!("{}\\ran.txt", dir());
    let _ = std::fs::remove_file(&file);
    let stamp = format!("scheduled by {}", std::process::id());
    let ok = rdil_work::schedule(&rdil_work::Request { task: "probe".into(), data: stamp.clone(), tag: "rdil work probe".into(), ..Default::default() });
    println!("scheduled: {ok}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < until {
        if let Ok(t) = std::fs::read_to_string(&file) {
            println!("ran: {}", t == stamp);
            println!("still scheduled: {}", rdil_work::scheduled("rdil work probe"));
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    println!("ran: false (timed out)");
    rdil_work::cancel("rdil work probe");
}
