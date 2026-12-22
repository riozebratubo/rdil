//! Runs the selftest programs (`selftest/`, built by `cargo test` as examples) and
//! compares what they write with `tests/expected/` (DIL's check_output.cmake): stdout,
//! or the file `-o` wrote; and the exit code (the number of failed tests).
//!
//! Times change from run to run and are normalised on both sides ("12ms" -> "Nms",
//! time="0.012" -> time="N", "ms": 1.5 -> "ms": N), as are CRLF line ends.
//! `RDIL_UPDATE_EXPECTED=1` writes the expected files instead: review the diff.

use std::path::PathBuf;
use std::process::Command;

fn example(name: &str) -> PathBuf {
    // CARGO_TARGET_TMPDIR is <target>/tmp; the examples are <target>/<profile>/examples
    // (cargo's test binaries themselves may live elsewhere, under its build dir).
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).parent().unwrap().to_path_buf();
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let p = target.join(profile).join("examples").join(&file);
    assert!(p.exists(), "{} was not built (cargo test builds the examples)", p.display());
    p
}

fn expected_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("expected")
}

fn normalise(s: &str) -> String {
    let s = s.replace("\r\n", "\n");
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // "<digits>ms" -> "Nms"; time="<num>" -> time="N"; "ms": <num> -> "ms": N
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b'e' || b[i] == b'-' || b[i] == b'+') {
                i += 1;
            }
            let before = &s[..start];
            let after = &s[i..];
            if after.starts_with("ms") && !before.ends_with(|c: char| c.is_ascii_alphanumeric()) {
                out.push('N');
                continue;
            }
            if before.ends_with("time=\"") || before.ends_with("\"ms\": ") {
                out.push('N');
                continue;
            }
            out.push_str(&s[start..i]);
            continue;
        }
        let c = s[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Runs `prog args`, compares (stdout or the file at `output`) with `expected`, and the
/// exit code with `exit`.
fn check(prog: &str, args: &[&str], expected: &str, exit: i32, output: Option<&str>) {
    let exe = example(prog);
    let out_dir = std::env::temp_dir().join("rdil-selftest");
    std::fs::create_dir_all(&out_dir).unwrap();
    let args: Vec<String> = args
        .iter()
        .map(|a| a.replace("{out}", &out_dir.to_string_lossy().replace('\\', "/")))
        .collect();
    let out_file = output.map(|o| out_dir.join(o));
    if let Some(f) = &out_file {
        let _ = std::fs::remove_file(f);
    }
    let r = Command::new(&exe).args(&args).current_dir(&out_dir).output().unwrap();
    let got = match &out_file {
        Some(f) => std::fs::read_to_string(f).unwrap_or_else(|_| panic!("{prog} did not write {}", f.display())),
        None => String::from_utf8_lossy(&r.stdout).into_owned(),
    };
    let got = normalise(&got);
    let path = expected_dir().join(expected);
    if std::env::var("RDIL_UPDATE_EXPECTED").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(expected_dir()).unwrap();
        std::fs::write(&path, &got).unwrap();
    } else {
        let want = normalise(&std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("no {}", path.display())));
        assert_eq!(got, want, "{prog} {args:?}: output differs from {expected}");
    }
    assert_eq!(r.status.code(), Some(exit), "{prog} {args:?}: exit code\nstdout:\n{}", String::from_utf8_lossy(&r.stdout));
}

#[test]
fn pass_runs_clean() {
    let r = Command::new(example("selftest_pass")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(r.status.code(), Some(0), "selftest_pass failed:\n{out}");
    assert!(out.contains("Totals: "), "{out}");
    assert!(!out.contains("FAIL!"), "{out}");
}

#[test]
fn fail_txt() {
    check("selftest_fail", &[], "fail.txt", 23, None);
}

#[test]
fn fail_silent() {
    check("selftest_fail", &["-silent"], "fail_silent.txt", 23, None);
}

#[test]
fn fail_junit() {
    check("selftest_fail", &["-o", "{out}/fail.xml,junit"], "fail.junit.xml", 23, Some("fail.xml"));
}

#[test]
fn fail_tap() {
    check("selftest_fail", &["-o", "tap,{out}/fail.tap"], "fail.tap", 23, Some("fail.tap"));
}

#[test]
fn fail_json() {
    check("selftest_fail", &["-o", "{out}/fail.json,json"], "fail.json", 23, Some("fail.json"));
}

#[test]
fn fail_filter() {
    check("selftest_fail", &["Fail/compare_*", "-Fail/compare_n*", "FailRows/*:bad"], "fail_filter.txt", 7, None);
}

#[test]
fn fail_v2() {
    check("selftest_fail", &["-v2", "Fail/xpass", "Pass/*"], "fail_v2.txt", 1, None);
}

#[test]
fn pass_functions() {
    check("selftest_pass", &["-functions"], "pass_functions.txt", 0, None);
}

#[test]
fn pass_datatags() {
    check("selftest_pass", &["-datatags", "Rows/*", "-Rows/doubles:neg"], "pass_datatags.txt", 0, None);
}

#[test]
fn bad_option() {
    check("selftest_pass", &["-no-such-option"], "bad_option.txt", 127, None);
}

#[test]
fn shuffle_and_repeat_run_everything() {
    let r = Command::new(example("selftest_pass")).args(["-shuffle", "-seed", "7", "-repeat", "2"]).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(r.status.code(), Some(0), "{out}");
    assert!(out.contains("Config: shuffled, -seed 7"), "{out}");
}
