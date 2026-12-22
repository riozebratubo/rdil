// rdil-work on the phone (R14g; DIL's dil::work on Android): a task registered by name,
// scheduled through JobScheduler (dil.DilWork), run by DilWorkService -- which loads this
// library with System.loadLibrary(), whose JNI_OnLoad registered its natives -- on a job
// thread, with a context of its own. Silent: no notification, no sound.
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs WorkPhone

use rdil_test::*;
use rdil_ui::Cx;
use rdil_work::{Request, Result, Task};

fn probe_file() -> String {
    format!("{}/work_probe.txt", rdil::host::activity::files_dir())
}

fn probe(_cx: &mut Cx, t: &mut Task) -> Result {
    match std::fs::write(probe_file(), t.data()) {
        Ok(()) => Result::Success,
        Err(_) => Result::Failure,
    }
}

rdil_test!(WorkPhone, a_job_runs_the_task_by_name, {
    let _ = std::fs::remove_file(probe_file());
    rdil_work::set_files_dir(&rdil::host::activity::files_dir());
    verify!(rdil_work::register_task("probe", probe));
    let stamp = format!("ran {}", std::process::id());
    verify!(rdil_work::schedule(&Request { task: "probe".into(), data: stamp.clone(), tag: "probe-phone".into(), ..Request::default() }));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(90);
    let mut got = None;
    while std::time::Instant::now() < until {
        if let Ok(t) = std::fs::read_to_string(probe_file()) {
            got = Some(t);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    compare!(got, Some(stamp));
    rdil_work::cancel("probe-phone");
});

rdil_test!(WorkPhone, the_scheduler_is_there, {
    verify!(rdil_work::scheduled("nothing-by-this-tag") == false);
});
