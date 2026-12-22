//! PDFium's prebuilt library, found, fetched and linked (DIL's dil/pdfium/dil_pdfium.cmake).
//!
//! Where the binaries come from: RDIL_PDFIUM_DIR (one subdirectory per platform), by
//! default rdil's own third_party/pdfium (git-ignored). A platform's directory that is not
//! there yet is fetched once by from-dil/dil/pdfium/fetch_pdfium.cmake (DIL's, copied;
//! `cmake -P`), which pins the release and
//! each archive's SHA-256: one list of hashes for both runtimes.
//!
//! The shared library goes next to what is built: on the desktop beside the binary (and
//! in deps/, for tests), on Android into `rdil_shared_libs/`, which
//! tools/android/build_android.py packs into lib/<abi>/ beside libmain.so.

use std::path::{Path, PathBuf};

fn platform(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("android", "aarch64") => "android-arm64",
        ("android", "arm") => "android-arm",
        ("android", "x86_64") => "android-x64",
        ("windows", "x86_64") => "win-x64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", _) => "mac-univ",
        ("ios", "aarch64") => "ios-device-arm64",
        ("ios", "x86_64") => "ios-simulator-x64",
        _ => return None,
    })
}

/// The file that says a platform's directory is complete (fetch_pdfium.cmake's marker).
fn marker(platform: &str) -> &'static str {
    if platform == "win-x64" {
        "bin/pdfium.dll"
    } else if platform.starts_with("mac-") || platform.starts_with("ios-") {
        "lib/libpdfium.dylib"
    } else {
        "lib/libpdfium.so"
    }
}

/// The CMakes to try, in order: $CMAKE, the one on PATH, the Android SDK's, Visual
/// Studio's (DIL's builds reach it through vcvars, which a cargo build does not run).
fn cmakes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("CMAKE").map(PathBuf::from).into_iter().collect();
    v.push(PathBuf::from("cmake"));
    let exe = if cfg!(windows) { "cmake.exe" } else { "cmake" };
    for sdk in ["ANDROID_SDK_ROOT", "ANDROID_HOME"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain(std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Android/Sdk"))) {
        if let Ok(rd) = std::fs::read_dir(sdk.join("cmake")) {
            let mut vers: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("bin").join(exe)).filter(|p| p.exists()).collect();
            vers.sort();
            v.extend(vers.into_iter().rev());
        }
    }
    if cfg!(windows) {
        let vswhere = PathBuf::from(std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into())).join("Microsoft Visual Studio/Installer/vswhere.exe");
        if let Ok(o) = std::process::Command::new(vswhere).args(["-latest", "-products", "*", "-property", "installationPath"]).output() {
            let vs = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !vs.is_empty() {
                v.push(PathBuf::from(vs).join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe"));
            }
        }
    }
    v
}

/// What goes beside the program when an app ships (DIL's gen/dil_shared_libs.txt):
/// `name<TAB>file` lines in OUT_DIR/rdil_ship.txt, which build.ps1 and the Linux/macOS
/// builders find through cargo's build-script messages.
fn ship(out: &Path, lines: &[(String, PathBuf)]) {
    let text: String = lines.iter().map(|(n, f)| format!("{n}\t{}\n", f.display())).collect();
    let to = out.join("rdil_ship.txt");
    if std::fs::read_to_string(&to).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(to, text);
    }
}

/// `src` copied into `out` with its install name @rpath/libpdfium.dylib (and signed again,
/// ad hoc: renaming invalidates the signature an arm64 library must carry). Every time the
/// build script runs (only when its inputs change): a copy's time says nothing, as the Mac's
/// copy keeps the source's.
fn renamed_dylib(src: &Path, out: &Path) -> PathBuf {
    let to = out.join("libpdfium.dylib");
    let _ = std::fs::create_dir_all(out);
    let _ = std::fs::remove_file(&to);
    std::fs::copy(src, &to).unwrap_or_else(|e| panic!("rdil-pdfium: cannot copy {} ({e})", src.display()));
    let ok = std::process::Command::new("install_name_tool").args(["-id", "@rpath/libpdfium.dylib"]).arg(&to).status().is_ok_and(|s| s.success());
    if !ok {
        panic!("rdil-pdfium: install_name_tool could not rename {}", to.display());
    }
    let _ = std::process::Command::new("codesign").args(["--force", "--sign", "-"]).arg(&to).status();
    to
}

fn copy_into(file: &Path, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    if let Some(name) = file.file_name() {
        let to = dir.join(name);
        // (a copy in use by a running test cannot be replaced: the one there is the same; by
        // its bytes, not its size -- the Mac's renamed library is the size of the original)
        let same = std::fs::metadata(&to).map(|m| m.len()).ok() == std::fs::metadata(file).map(|m| m.len()).ok() && std::fs::read(&to).ok() == std::fs::read(file).ok();
        if !same {
            let _ = std::fs::copy(file, to);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RDIL_PDFIUM_DIR");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let Some(platform) = platform(&os, &arch) else {
        panic!("rdil-pdfium: no PDFium binary is pinned for {os}/{arch}");
    };
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    // rdil's own: third_party/pdfium (git-ignored), fetched by its copy of DIL's fetch_pdfium.cmake
    let repo = manifest.join("../..");
    let root = std::env::var("RDIL_PDFIUM_DIR").map(PathBuf::from).unwrap_or_else(|_| repo.join("third_party/pdfium"));
    let dir = root.join(platform);
    if !dir.join(marker(platform)).exists() || !dir.join("include/fpdfview.h").exists() {
        let script = repo.join("from-dil/dil/pdfium/fetch_pdfium.cmake");
        let ok = cmakes().into_iter().any(|cmake| {
            std::process::Command::new(&cmake)
                .arg(format!("-DDIR={}", dir.display()))
                .arg(format!("-DPLATFORM={platform}"))
                .arg("-P")
                .arg(&script)
                .status()
                .is_ok_and(|s| s.success())
        });
        if !ok || !dir.join(marker(platform)).exists() {
            panic!("rdil-pdfium: PDFium for {platform} is not in {} and could not be fetched ({}); unpack it there by hand or set RDIL_PDFIUM_DIR", dir.display(), script.display());
        }
    }
    println!("cargo:rerun-if-changed={}", dir.join(marker(platform)).display());

    // target/<triple>/<profile>, from OUT_DIR = .../<profile>/build/<pkg>[-hash]/[hash/]out
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let profile_dir = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent).map(Path::to_path_buf).unwrap_or(out.clone());
    let lib = dir.join("lib");
    // (the Mac links the renamed copy in OUT_DIR, searched first)
    if !matches!(os.as_str(), "macos" | "ios") {
        println!("cargo:rustc-link-search=native={}", lib.display());
    }
    // Staged in OUT_DIR too, and searched there: cargo puts a search path inside the
    // target tree on the loader's path for `cargo run` and `cargo test`, wherever the
    // binary lands.
    println!("cargo:rustc-link-search=native={}", out.display());
    match os.as_str() {
        "windows" => {
            // the import library is pdfium.dll.lib
            println!("cargo:rustc-link-lib=dylib=pdfium.dll");
            let dll = dir.join("bin/pdfium.dll");
            ship(&out, &[("pdfium.dll".into(), dll.clone())]);
            copy_into(&dll, &out);
            copy_into(&dll, &profile_dir);
            copy_into(&dll, &profile_dir.join("deps"));
            copy_into(&dll, &profile_dir.join("examples"));
        }
        "android" => {
            println!("cargo:rustc-link-lib=dylib=pdfium");
            copy_into(&lib.join("libpdfium.so"), &profile_dir.join("rdil_shared_libs"));
        }
        "macos" | "ios" => {
            // The prebuilt library's id is "./libpdfium.dylib": an app linked to it looks for
            // it in the folder it was started from. Renamed @rpath/libpdfium.dylib in a copy
            // of our own (DIL's dil_pdfium.cmake does the same), which is what is linked and
            // shipped; the rpath is the program's own folder.
            let renamed = renamed_dylib(&lib.join("libpdfium.dylib"), &out);
            println!("cargo:rustc-link-lib=dylib=pdfium");
            ship(&out, &[("libpdfium.dylib".into(), renamed.clone())]);
            println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path");
            copy_into(&renamed, &profile_dir);
            copy_into(&renamed, &profile_dir.join("deps"));
        }
        _ => {
            println!("cargo:rustc-link-lib=dylib=pdfium");
            ship(&out, &[("libpdfium.so".into(), lib.join("libpdfium.so"))]);
            copy_into(&lib.join("libpdfium.so"), &out);
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
            copy_into(&lib.join("libpdfium.so"), &profile_dir);
            copy_into(&lib.join("libpdfium.so"), &profile_dir.join("deps"));
        }
    }
}
