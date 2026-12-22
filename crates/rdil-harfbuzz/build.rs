//! Compiles HarfBuzz as DIL does (dil/cmake/dil_text.cmake, `TEXT shaping`): the one
//! translation unit third_party/harfbuzz/dil_harfbuzz.cc, which names what is trimmed
//! away, with its own directory on the include path.

use std::path::PathBuf;

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let dir = here.join("..").join("..").join("third_party").join("harfbuzz");
    let unit = dir.join("dil_harfbuzz.cc");
    println!("cargo:rerun-if-changed={}", unit.display());
    let mut b = cc::Build::new();
    b.cpp(true).file(&unit).include(&dir);
    clang_cl(&mut b);
    // the upstream sources are left exactly as released, so their warnings are turned off
    let msvc = b.get_compiler().is_like_msvc();
    b.warnings(false).cargo_warnings(false).flag(if msvc { "/W0" } else { "-w" });
    if msvc {
        b.flag("/bigobj");
    } else {
        b.flag("-std=c++17");
    }
    // Linux: DIL's C++ flags (dil/CMakeLists.txt), with which HarfBuzz needs nothing of the C++
    // runtime, so none is linked: a shipped app may link only glibc (tools/linux/check-glibc.sh;
    // cc would otherwise add a dynamic libstdc++ and libgcc_s)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        b.flag("-fno-exceptions").flag("-fno-rtti").flag("-fno-threadsafe-statics");
        // its lock is glibc's pthread mutex, not std::mutex (which throws through libstdc++)
        b.define("HAVE_PTHREAD", None);
        b.cpp_link_stdlib(None);
    }
    no_unwind_tables(&mut b);
    b.compile("rdil_harfbuzz");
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
