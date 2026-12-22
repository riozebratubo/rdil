//! FFmpeg for rdil-video, with dav1d inside, in third_party/ffmpeg/<platform> ($RDIL_FFMPEG_DIR
//! names another such folder). A platform not there yet is built once, by rdil's copy of DIL's
//! fetch_ffmpeg.cmake and build_ffmpeg.sh (from-dil/dil/video; on Windows through MSYS2, as
//! DIL's VIDEO apps). With the headers there, c/ffshim.cpp is compiled against them (cfg
//! `rdil_ffmpeg`) and the libraries' folder is noted (RDIL_FFMPEG_BIN), the loader's last try
//! after the program's own folder; without (the build failed: its log says why), available()
//! says why.

use std::path::{Path, PathBuf};
use std::process::Command;

fn platform() -> Option<&'static str> {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match (os.as_str(), arch.as_str()) {
        // DIL's fetch_ffmpeg.cmake names a Unix one by `uname -m`
        ("windows", "x86_64") => Some("win-x64"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        ("macos", "x86_64") => Some("macos-x86_64"),
        ("macos", "aarch64") => Some("macos-arm64"),
        // Android's by ABI (D92 stage 4)
        ("android", "aarch64") => Some("android-arm64-v8a"),
        ("android", "arm") => Some("android-armeabi-v7a"),
        ("android", "x86_64") => Some("android-x86_64"),
        _ => None,
    }
}

/// The Android build's NDK and API level: $RDIL_ANDROID_NDK, else the NDK whose clang cargo
/// compiles C with (CC_<target>: <ndk>/toolchains/llvm/prebuilt/<host>/bin/clang), else
/// $ANDROID_NDK_HOME / $ANDROID_NDK_ROOT, else the SDK's newest; $RDIL_ANDROID_API, else the
/// level in CFLAGS_<target>'s --target=<triple><level>, else 24.
fn android_ndk_api() -> (Option<PathBuf>, String) {
    let target = std::env::var("TARGET").unwrap_or_default().replace('-', "_");
    let ndk = std::env::var_os("RDIL_ANDROID_NDK")
        .map(PathBuf::from)
        .or_else(|| {
            let cc = PathBuf::from(std::env::var_os(format!("CC_{target}"))?);
            cc.ancestors().find(|a| a.join("build/cmake/android.toolchain.cmake").is_file()).map(Path::to_path_buf)
        })
        .or_else(|| std::env::var_os("ANDROID_NDK_HOME").or_else(|| std::env::var_os("ANDROID_NDK_ROOT")).map(PathBuf::from))
        .or_else(|| {
            let sdk = std::env::var_os("ANDROID_SDK_ROOT").or_else(|| std::env::var_os("ANDROID_HOME")).map(PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Android/Sdk")))?;
            let mut v: Vec<PathBuf> = std::fs::read_dir(sdk.join("ndk")).ok()?.flatten().map(|e| e.path()).collect();
            v.sort();
            v.pop()
        });
    let api = std::env::var("RDIL_ANDROID_API").ok().or_else(|| {
        let flags = std::env::var(format!("CFLAGS_{target}")).ok()?;
        let t = flags.split_whitespace().find_map(|f| f.strip_prefix("--target="))?.to_string();
        let digits: String = t.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
        (!digits.is_empty()).then_some(digits)
    });
    (ndk, api.unwrap_or_else(|| "24".into()))
}

/// A path as CMake takes it: whole, with forward slashes.
fn cmake_path(p: &Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('\\', "/")
}
/// rdil's copy of DIL's FFmpeg build (from-dil/dil/video/fetch_ffmpeg.cmake and
/// build_ffmpeg.sh, `cmake -P`): the two pinned source releases, checked, and FFmpeg (dav1d
/// inside) built into <root>/<platform>. Windows needs MSYS2 (RDIL_MSYS2_DIR, C:/msys64 by
/// default) with UCRT64's gcc, meson, ninja, nasm, pkgconf, make and diffutils; Linux and the
/// Mac what fetch_ffmpeg.cmake's header lists. True when it ran to the end; its output is in
/// <root>/fetch-<platform>.log (and the build's own in <root>/<platform>.log).
fn fetch(root: &Path, plat: &str) -> bool {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = manifest.join("../../from-dil/dil/video/fetch_ffmpeg.cmake");
    let mut cmakes: Vec<PathBuf> = std::env::var_os("CMAKE").map(PathBuf::from).into_iter().collect();
    cmakes.push(PathBuf::from("cmake"));
    if let Ok(o) = Command::new(PathBuf::from(std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into())).join("Microsoft Visual Studio/Installer/vswhere.exe")).args(["-latest", "-products", "*", "-property", "installationPath"]).output() {
        let vs = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !vs.is_empty() {
            cmakes.push(PathBuf::from(vs).join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe"));
        }
    }
    let Some(cm) = cmakes.into_iter().find(|c| Command::new(c).arg("--version").output().is_ok_and(|o| o.status.success())) else {
        println!("cargo:warning=rdil-video: no CMake to fetch FFmpeg with (set CMAKE)");
        return false;
    };
    let _ = std::fs::create_dir_all(root);
    let mut c = Command::new(&cm);
    c.arg(format!("-DDIL_FFMPEG_DIR={}", cmake_path(root)));
    if let Some(msys) = std::env::var_os("RDIL_MSYS2_DIR") {
        c.arg(format!("-DDIL_MSYS2_DIR={}", cmake_path(Path::new(&msys))));
    }
    if let Some(abi) = plat.strip_prefix("android-") {
        let (ndk, api) = android_ndk_api();
        let Some(ndk) = ndk else {
            println!("cargo:warning=rdil-video: no Android NDK found to build FFmpeg with (set RDIL_ANDROID_NDK)");
            return false;
        };
        c.args(["-DANDROID=1".to_string(), format!("-DANDROID_ABI={abi}"), format!("-DCMAKE_ANDROID_NDK={}", cmake_path(&ndk)), format!("-DANDROID_PLATFORM_LEVEL={api}")]);
    }
    c.arg("-P").arg(&script);
    let log = root.join(format!("fetch-{plat}.log"));
    println!("cargo:warning=rdil-video: building FFmpeg for {plat} into {} (once; several minutes; log: {})", root.display(), log.display());
    let Ok(out) = c.output() else { return false };
    let mut text = out.stdout.clone();
    text.extend_from_slice(&out.stderr);
    let _ = std::fs::write(&log, &text);
    if !out.status.success() {
        println!("cargo:warning=rdil-video: building FFmpeg failed; its log: {}", log.display());
    }
    out.status.success()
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

fn main() {
    println!("cargo::rustc-check-cfg=cfg(rdil_ffmpeg)");
    println!("cargo:rerun-if-changed=c/ffshim.cpp");
    println!("cargo:rerun-if-env-changed=RDIL_FFMPEG_DIR");
    println!("cargo:rerun-if-changed=../../from-dil/dil/video/build_ffmpeg.sh");
    let Some(plat) = platform() else { return };
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let named = std::env::var_os("RDIL_FFMPEG_DIR").map(PathBuf::from);
    let dir = named.clone().unwrap_or_else(|| manifest.join("../../third_party/ffmpeg").join(plat));
    let include = dir.join("include");
    println!("cargo:rerun-if-changed={}", include.join("libavcodec/version_major.h").display());
    // rdil's own folder is filled once (a native build, or Android's with the NDK); a folder
    // named by RDIL_FFMPEG_DIR is taken as it is
    let native = std::env::var("HOST").ok() == std::env::var("TARGET").ok();
    if !include.join("libavcodec/avcodec.h").is_file() && named.is_none() && (native || plat.starts_with("android-")) {
        fetch(&manifest.join("../../third_party/ffmpeg"), plat);
    }
    if !include.join("libavcodec/avcodec.h").is_file() {
        println!("cargo:warning=rdil-video: no FFmpeg at {} (from-dil/dil/video/fetch_ffmpeg.cmake builds it): Video plays nothing", dir.display());
        return;
    }
    let mut b = cc::Build::new();
    b.cpp(true).file("c/ffshim.cpp").include(&include).flag_if_supported("/std:c++17").flag_if_supported("-std=c++17").flag_if_supported("/EHsc").warnings(false);
    b.compile("rdil_ffshim");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "linux" {
        println!("cargo:rustc-link-lib=dl");
    }
    println!("cargo:rustc-cfg=rdil_ffmpeg");
    let bin = dir.join(if plat.starts_with("win") { "bin" } else { "lib" });
    let bin = std::fs::canonicalize(&bin).unwrap_or(bin);
    let s = bin.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    println!("cargo:rustc-env=RDIL_FFMPEG_BIN={s}");
    // FFmpeg's libraries beside the program (DIL's dil_video_beside: <prefix>/ship/*)
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let mut libs: Vec<(String, PathBuf)> = std::fs::read_dir(dir.join("ship")).map(|rd| rd.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect()).unwrap_or_default();
    libs.sort();
    if os == "android" {
        // into the APK's lib/<abi>/ (tools/android/build-android.ps1 takes those libmain.so
        // names: the shim's dlopen() strings), from rdil_shared_libs/ in the profile folder
        let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent).map(Path::to_path_buf).unwrap_or(out.clone());
        let shared = profile.join("rdil_shared_libs");
        let _ = std::fs::create_dir_all(&shared);
        for (name, file) in &libs {
            let to = shared.join(name);
            if std::fs::metadata(&to).map(|m| m.len()).ok() != std::fs::metadata(file).map(|m| m.len()).ok() {
                let _ = std::fs::copy(file, &to);
            }
        }
        return;
    }
    ship(&out, &libs);
}
