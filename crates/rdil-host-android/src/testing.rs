//! The `main` of a test APK (DIL's dil/test/dil_test_android_main.cpp): there is no screen
//! to show. The platform is attached as it is for an app, so a suite that touches JNI sees
//! a real activity and env; what the runner prints goes to logcat under "RdilTest", a line
//! an entry; and the last line is "RDIL_TEST_EXIT <n>", which the driving script waits for.
//!
//! The arguments come from `files/rdil_test_args.txt`, one a line: an activity is started
//! by an intent, not with a command line. Without the file every suite runs.

use rdil_sys::android::{glue, ndk};
use std::io::BufRead;
use std::process::ExitCode;

/// Straight to logcat, past rdil's log: the runner hooks that, and prints what it hears to
/// the very pipe this is read from.
fn say(line: &str) {
    ndk::log_write(ndk::Priority::Info, "RdilTest", line);
}

/// Runs the suites on the activity's frame thread and ends the process with the number
/// that failed. Build the APK with -Debug: a failed check is a panic the runner catches,
/// and a release build aborts on one.
pub fn run(tests: fn(&[String]) -> i32) -> ExitCode {
    crate::diag::install();
    let Some(app) = glue::take_app() else { return ExitCode::FAILURE };
    crate::activity::new_instance();
    crate::activity::attach();

    if let Some(out) = ndk::redirect_stdio() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim_end().to_string();
                if !line.is_empty() {
                    say(&line);
                }
            }
        });
    }
    let mut args = vec!["rdil-test-device".to_string()];
    if let Ok(t) = std::fs::read_to_string(format!("{}/rdil_test_args.txt", crate::activity::files_dir())) {
        args.extend(t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string));
    }

    // The main thread waits for this one to take its commands (a window, a resume), so the
    // suites run on a thread of their own while this one answers.
    let w = std::thread::Builder::new().name("rdil-tests".into()).stack_size(8 << 20).spawn(move || {
        let failed = tests(&args);
        // the last of what was printed reaches the log first
        use std::io::Write;
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_millis(300));
        say(&format!("RDIL_TEST_EXIT {failed}"));
        std::thread::sleep(std::time::Duration::from_millis(200));
        std::process::exit(failed);
    });
    if w.is_err() {
        say("RDIL_TEST_EXIT 127");
        return ExitCode::FAILURE;
    }
    let mut app = app;
    while !app.destroy_requested() {
        match app.poll(-1) {
            Some(glue::Source::Cmd) => {
                if let Some(c) = app.next_cmd() {
                    app.begin(c);
                    app.end(c);
                }
            }
            Some(glue::Source::Input) => while app.next_input().is_some() {},
            None => {}
        }
    }
    ExitCode::SUCCESS
}

/// The phone's fonts made the font system's, as an app's are: for a suite that measures or
/// draws text.
pub fn use_system_fonts() -> bool {
    crate::fonts::use_system_fonts(16.0 * crate::config::scale())
}

/// Whether /system/fonts has a face for a character the UI face lacks.
pub fn face_with_glyph(c: char) -> bool {
    rdil_render::font::with(|f| crate::fonts::fallback(f, c as u32)).is_some()
}

/// The Android platform under a context, as an app's has it: for a suite that calls what
/// rdil-ui hands to the host.
pub fn install_platform(cx: &mut rdil_ui::Cx) {
    crate::platform::install(cx);
}
