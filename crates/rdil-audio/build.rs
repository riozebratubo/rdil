//! The codecs DIL's AUDIO keywords name, compiled from third_party as
//! dil/cmake/dil_audio.cmake builds them: minimp3 (mp3), stb_vorbis (ogg), dr_flac (flac)
//! behind small C shims (c/), libopus 1.5.2's plain-C float build (opus) and shine 3.1.1
//! (mp3enc). Each only with its feature.

use std::path::{Path, PathBuf};
use std::process::Command;

fn third_party() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party")
}

fn quiet(b: &mut cc::Build) {
    let msvc = b.get_compiler().is_like_msvc();
    b.warnings(false).cargo_warnings(false).flag(if msvc { "/w" } else { "-w" });
}

/// The files a vendored sources.cmake lists (`"${CMAKE_CURRENT_LIST_DIR}/x.c"` lines).
fn listed(dir: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(dir.join("sources.cmake")).expect("sources.cmake");
    println!("cargo:rerun-if-changed={}", dir.join("sources.cmake").display());
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("\"${CMAKE_CURRENT_LIST_DIR}/"))
        .map(|l| dir.join(l.trim_end_matches('"')))
        .filter(|p| p.extension().is_some_and(|e| e == "c"))
        .collect()
}

fn shim(name: &str) {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = here.join("c").join(format!("{name}.c"));
    println!("cargo:rerun-if-changed={}", src.display());
    let mut b = cc::Build::new();
    b.file(&src).include(third_party().join("audio"));
    clang_cl(&mut b);
    quiet(&mut b);
    no_unwind_tables(&mut b);
    b.compile(&format!("rdil_audio_{name}"));
}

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

/// DilAudioFocus.java as dex for Android (DIL's embedded dex, a copy of
/// dil/audio/android/DilAudioFocus.java): by javac and d8, into $OUT_DIR/focus.dex, which
/// src/focus_android.rs loads from memory. Empty without a JDK (RDIL_JAVAC, RDIL_D8,
/// RDIL_ANDROID_JAR: build.ps1 sets them); then focus is not asked for.
fn focus_dex() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dex = out.join("focus.dex");
    println!("cargo:rerun-if-changed=java");
    let tool = |name: &str| {
        println!("cargo:rerun-if-env-changed={name}");
        std::env::var_os(name).filter(|v| !v.is_empty())
    };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    let (Some(javac), Some(d8), Some(jar)) = (tool("RDIL_JAVAC"), tool("RDIL_D8"), tool("RDIL_ANDROID_JAR")) else {
        println!("cargo:warning=no JDK (RDIL_JAVAC, RDIL_D8, RDIL_ANDROID_JAR; build.ps1 sets them): audio focus is not asked for");
        std::fs::write(&dex, []).expect("focus.dex");
        return;
    };
    let work = out.join("focus-classes");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("the classes' folder");
    run("javac", Command::new(javac).args(["-source", "8", "-target", "8", "-Xlint:-options", "-nowarn", "-encoding", "UTF-8", "-bootclasspath"]).arg(&jar).arg("-d").arg(&work).arg("java/dil/DilAudioFocus.java"));
    let mut files = Vec::new();
    classes(&work, &mut files);
    files.sort();
    let dexed = out.join("focus-dex");
    let _ = std::fs::remove_dir_all(&dexed);
    std::fs::create_dir_all(&dexed).expect("the dex folder");
    run("d8", Command::new(d8).args(["--release", "--min-api", "24", "--lib"]).arg(&jar).arg("--output").arg(&dexed).args(files));
    std::fs::rename(dexed.join("classes.dex"), &dex).expect("d8's classes.dex");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    focus_dex();
    let on = |f: &str| std::env::var_os(format!("CARGO_FEATURE_{}", f.to_uppercase())).is_some();
    if on("mp3") {
        shim("mp3");
    }
    if on("ogg") {
        shim("vorbis");
    }
    if on("flac") {
        shim("flac");
    }
    if on("opus") {
        let o = third_party().join("opus");
        let mut b = cc::Build::new();
        clang_cl(&mut b);
        b.files(listed(&o)).include(o.join("include")).include(&o).include(o.join("celt")).include(o.join("silk")).include(o.join("silk/float"));
        b.define("OPUS_BUILD", None).define("USE_ALLOCA", None);
        if !b.get_compiler().is_like_msvc() {
            b.define("HAVE_LRINTF", None).define("HAVE_LRINT", None);
        }
        quiet(&mut b);
        no_unwind_tables(&mut b);
        b.compile("rdil_opus");
    }
    if on("mp3enc") {
        let s = third_party().join("shine");
        let mut b = cc::Build::new();
        clang_cl(&mut b);
        b.files(listed(&s)).include(&s);
        if b.get_compiler().is_like_msvc() {
            // shine marks a few parameters __attribute__((unused)), GCC's spelling
            let compat = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("c/shine_compat.h");
            b.flag(format!("/FI{}", compat.display()));
        } else {
            // shine declares `void f();` for functions that take arguments: C23 (GCC 15's
            // default) reads that as `f(void)` and refuses the definitions
            b.flag_if_supported("-std=gnu17");
        }
        quiet(&mut b);
        no_unwind_tables(&mut b);
        b.compile("rdil_shine");
    }
}

/// DIL's release flags for C (dil/CMakeLists.txt): no unwind tables on Android and Linux, where
/// nothing walks a C frame (a panic aborts, and a native crash report reads the stack without
/// them). Measured on an app's Android library: -93 KB, SQLite's .eh_frame and its
/// outlined pieces. Debug builds keep them. DECISIONS D90.
fn no_unwind_tables(b: &mut cc::Build) {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if (os == "android" || os == "linux") && std::env::var("PROFILE").as_deref() == Ok("release") {
        b.flag("-fno-unwind-tables").flag("-fno-asynchronous-unwind-tables");
    }
}

/// Windows release builds: clang-cl at -Oz when build.ps1 found Visual Studio's (RDIL_CLANG_CL),
/// as DIL builds its C; MSVC's cl otherwise. An app's exe: -32 KB. DECISIONS D93.
fn clang_cl(b: &mut cc::Build) {
    println!("cargo:rerun-if-env-changed=RDIL_CLANG_CL");
    let windows = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if let Some(clang) = std::env::var_os("RDIL_CLANG_CL").map(std::path::PathBuf::from)
        && windows
        && std::env::var("PROFILE").as_deref() == Ok("release")
        && clang.is_file()
    {
        b.compiler(clang).flag("/clang:-Oz");
    }
}
