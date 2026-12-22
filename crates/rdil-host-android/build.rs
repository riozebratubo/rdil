// The Java the library carries as dex (DIL's dex_to_cpp.cmake): every class of
// java/embedded, by javac and d8, into $OUT_DIR/input.dex, which the bridges load from
// memory -- so the APK has no classes.dex for them and the manifest may say
// hasCode="false".
//
// build.ps1 says where the tools are: RDIL_JAVAC, RDIL_D8 and RDIL_ANDROID_JAR. Without
// a JDK the dex is empty: the app still builds, its editors hear raw key events instead of
// an input method, and TalkBack sees an empty window.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(what: &str, c: &mut Command) {
    let out = c.output().unwrap_or_else(|e| panic!("{what} could not be run: {e}"));
    assert!(out.status.success(), "{what} failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn classes(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("the classes").flatten() {
        if e.path().is_dir() {
            classes(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

fn main() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dex = out.join("input.dex");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=java/embedded");
    let tool = |name: &str| {
        println!("cargo:rerun-if-env-changed={name}");
        std::env::var_os(name).filter(|v| !v.is_empty())
    };
    let (javac, d8, jar) = (tool("RDIL_JAVAC"), tool("RDIL_D8"), tool("RDIL_ANDROID_JAR"));
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        std::fs::write(&dex, []).expect("input.dex");
        return;
    }
    let (Some(javac), Some(d8), Some(jar)) = (javac, d8, jar) else {
        println!("cargo:warning=no JDK (RDIL_JAVAC, RDIL_D8, RDIL_ANDROID_JAR; build.ps1 sets them): the app has no input method bridge");
        std::fs::write(&dex, []).expect("input.dex");
        return;
    };
    let mut java = vec!["java/embedded/dil/DilInputView.java"];
    if std::env::var_os("CARGO_FEATURE_ACCESSIBILITY").is_some() {
        java.push("java/embedded/dil/DilAccessView.java"); // TalkBack's bridge
    }
    if std::env::var_os("CARGO_FEATURE_SYSTEM_TOAST").is_some() {
        java.push("java/embedded/dil/DilSystemToast.java"); // SystemToast.show()
    }
    let work = out.join("classes");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("the classes' folder");
    run("javac", Command::new(javac).args(["-source", "8", "-target", "8", "-Xlint:-options", "-nowarn", "-encoding", "UTF-8", "-bootclasspath"]).arg(&jar).arg("-d").arg(&work).args(java));
    let mut files = Vec::new();
    classes(&work, &mut files);
    files.sort();
    run("d8", Command::new(d8).args(["--release", "--min-api", "24", "--lib"]).arg(&jar).arg("--output").arg(&out).args(files));
    std::fs::rename(out.join("classes.dex"), &dex).expect("d8's classes.dex");
}
