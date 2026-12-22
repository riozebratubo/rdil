//! Tesseract 5 and Leptonica for rdil-ocr (DIL's dil/ocr/fetch_tesseract.cmake): the same
//! pinned releases. rdil fetches them itself, once, into third_party/tesseract (or
//! $RDIL_TESSERACT_DIR): fetch.cmake, with rdil's copy of DIL's script
//! (from-dil/dil/ocr/fetch_tesseract.cmake), downloads and checks the sources and the models.
//! Windows builds them here with the DLL CRT (/MD, what Rust links: DIL's own build is /MT,
//! for DIL's apps) into <dir>/win-x64-msvc-md, through Visual Studio's CMake and generator.
//!
//! Elsewhere (D92 stage 4): Linux and the Mac build the same sources natively with the
//! system's CMake into <dir>/<os>-<arch>-rdil; for Android fetch.cmake builds them with the
//! NDK, as DIL's apps do (<dir>/android-<abi>-Clang, c++_static). A build with an engine says
//! so to the crate as cfg `rdil_tesseract`; without, available() is false.

use std::path::{Path, PathBuf};
use std::process::Command;

const TESSERACT: &str = "5.5.3";
const LEPTONICA: &str = "1.85.0";
const KEY: &str = "win-x64-msvc-md";

fn cmakes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("CMAKE").map(PathBuf::from).into_iter().collect();
    v.push(PathBuf::from("cmake"));
    let vswhere = PathBuf::from(std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into())).join("Microsoft Visual Studio/Installer/vswhere.exe");
    if let Ok(o) = Command::new(vswhere).args(["-latest", "-products", "*", "-property", "installationPath"]).output() {
        let vs = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !vs.is_empty() {
            v.push(PathBuf::from(vs).join("Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe"));
        }
    }
    v
}

fn cmake() -> PathBuf {
    cmakes().into_iter().find(|c| Command::new(c).arg("--version").output().is_ok_and(|o| o.status.success())).unwrap_or_else(|| panic!("rdil-ocr: no CMake (set CMAKE, or install Visual Studio's)"))
}

fn run(log: &Path, cmd: &mut Command) {
    let out = cmd.output().unwrap_or_else(|e| panic!("rdil-ocr: {cmd:?}: {e}"));
    let mut text = out.stdout.clone();
    text.extend_from_slice(&out.stderr);
    let _ = std::fs::write(log, &text);
    if !out.status.success() {
        panic!("rdil-ocr: a step of the Tesseract build failed; its log: {}", log.display());
    }
}

fn find_lib(dir: &Path, start: &str) -> Option<String> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with(start) && n.ends_with(".lib")).map(|n| n.trim_end_matches(".lib").to_string())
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
/// rdil's copy of DIL's fetch (fetch.cmake, through from-dil/dil/ocr/fetch_tesseract.cmake):
/// the pinned sources and the models into `root`, and with `abi` both libraries built with the
/// NDK into <root>/android-<abi>-Clang. True when it ran to the end; its output is in
/// <root>/fetch[-<abi>].log.
fn fetch(root: &Path, abi: Option<&str>) -> bool {
    let Some(cm) = cmakes().into_iter().find(|c| Command::new(c).arg("--version").output().is_ok_and(|o| o.status.success())) else {
        println!("cargo:warning=rdil-ocr: no CMake to fetch Tesseract with (set CMAKE)");
        return false;
    };
    let _ = std::fs::create_dir_all(root);
    let mut c = Command::new(&cm);
    c.arg(format!("-DDIR={}", cmake_path(root)));
    if let Some(abi) = abi {
        let (ndk, api) = android_ndk_api();
        let Some(ndk) = ndk else {
            println!("cargo:warning=rdil-ocr: no Android NDK found to build Tesseract with (set RDIL_ANDROID_NDK)");
            return false;
        };
        c.args([format!("-DABI={abi}"), format!("-DNDK={}", cmake_path(&ndk)), format!("-DAPI={api}")]);
        if let Some(ninja) = ninja() {
            c.arg(format!("-DNINJA={}", cmake_path(&ninja)));
        }
    }
    c.arg("-P").arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fetch.cmake"));
    let log = root.join(abi.map_or("fetch.log".to_string(), |a| format!("fetch-{a}.log")));
    println!("cargo:warning=rdil-ocr: fetching Tesseract into {} (once; log: {})", root.display(), log.display());
    let Ok(out) = c.output() else { return false };
    let mut text = out.stdout.clone();
    text.extend_from_slice(&out.stderr);
    let _ = std::fs::write(&log, &text);
    if !out.status.success() {
        println!("cargo:warning=rdil-ocr: fetching Tesseract failed; its log: {}", log.display());
    }
    out.status.success()
}

/// A ninja for the Android build: $NINJA, else beside the Android SDK's newest cmake (None:
/// fetch.cmake looks beside its cmake and on PATH).
fn ninja() -> Option<PathBuf> {
    if let Some(n) = std::env::var_os("NINJA") {
        return Some(PathBuf::from(n));
    }
    let exe = if cfg!(windows) { "ninja.exe" } else { "ninja" };
    let sdk = std::env::var_os("ANDROID_SDK_ROOT").or_else(|| std::env::var_os("ANDROID_HOME")).map(PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Android/Sdk")))?;
    let mut v: Vec<PathBuf> = std::fs::read_dir(sdk.join("cmake")).ok()?.flatten().map(|e| e.path().join("bin").join(exe)).filter(|p| p.is_file()).collect();
    v.sort();
    v.pop()
}

/// The two source releases unpacked in <root>/src.
fn have_sources(root: &Path) -> bool {
    root.join(format!("src/tesseract-{TESSERACT}/CMakeLists.txt")).exists() && root.join(format!("src/leptonica-{LEPTONICA}/CMakeLists.txt")).exists()
}

/// At least one model in <root>/tessdata.
fn have_models(root: &Path) -> bool {
    std::fs::read_dir(root.join("tessdata")).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| x == "traineddata"))
}

/// The models (tessdata/<model>), to go beside the program.
fn ship_models(root: &Path) {
    let td = root.join("tessdata");
    if td.is_dir() {
        // where the build's models are, for a program run from its build (data_dir()'s last
        // try, as DIL's DIL_OCR_FETCHED_TESSDATA)
        println!("cargo:rustc-env=RDIL_OCR_TESSDATA={}", td.display());
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let mut models: Vec<(String, PathBuf)> = std::fs::read_dir(&td).map(|rd| rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "traineddata")).map(|e| (format!("tessdata/{}", e.file_name().to_string_lossy()), e.path())).collect()).unwrap_or_default();
    models.sort();
    ship(&out, &models);
}

/// The two static libraries in `lib` (libtesseract*.a, libleptonica*.a), linked.
fn link_unix(lib: &Path) -> bool {
    let find = |start: &str| std::fs::read_dir(lib).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with(start) && n.ends_with(".a")).map(|n| n.trim_start_matches("lib").trim_end_matches(".a").to_string());
    let (Some(tess), Some(lept)) = (find("libtesseract"), find("libleptonica")) else { return false };
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static={tess}");
    println!("cargo:rustc-link-lib=static={lept}");
    true
}

/// Linux and the Mac: the sources built natively, once, into <root>/<key>.
fn build_unix(root: &Path, key: &str, os: &str, arch: &str) -> Option<PathBuf> {
    let prefix = root.join(key);
    let stamp = prefix.join("rdil-built.txt");
    let want = format!("tesseract {TESSERACT} leptonica {LEPTONICA}");
    if std::fs::read_to_string(&stamp).map(|s| s.trim().to_string()).ok().as_deref() == Some(want.as_str()) {
        return Some(prefix);
    }
    let tess_src = root.join(format!("src/tesseract-{TESSERACT}"));
    let lept_src = root.join(format!("src/leptonica-{LEPTONICA}"));
    if !have_sources(root) {
        fetch(root, None);
    }
    if !have_sources(root) {
        println!("cargo:warning=rdil-ocr: no Tesseract {TESSERACT} / Leptonica {LEPTONICA} sources in {} (fetch.cmake downloads them): no OCR engine", root.display());
        return None;
    }
    let build = root.join("build").join(key);
    let _ = std::fs::remove_dir_all(&prefix);
    std::fs::create_dir_all(&build).ok()?;
    let p = prefix.to_string_lossy().into_owned();
    let mut common = vec![format!("-DCMAKE_INSTALL_PREFIX={p}"), "-DCMAKE_BUILD_TYPE=Release".into(), "-DBUILD_SHARED_LIBS=OFF".into(), "-DSW_BUILD=OFF".into(), "-DCMAKE_POLICY_VERSION_MINIMUM=3.5".into(), "-DCMAKE_POSITION_INDEPENDENT_CODE=ON".into()];
    if os == "macos" {
        common.push(format!("-DCMAKE_OSX_ARCHITECTURES={}", if arch == "aarch64" { "arm64" } else { arch }));
        common.push("-DCMAKE_OSX_DEPLOYMENT_TARGET=11.0".into());
    }
    let lb = build.join("leptonica");
    run(&build.join("leptonica-configure.log"), Command::new("cmake").args(["-S", &lept_src.to_string_lossy(), "-B", &lb.to_string_lossy()]).args(&common).args(["-DBUILD_PROG=OFF", "-DENABLE_ZLIB=OFF", "-DENABLE_PNG=OFF", "-DENABLE_GIF=OFF", "-DENABLE_JPEG=OFF", "-DENABLE_TIFF=OFF", "-DENABLE_WEBP=OFF", "-DENABLE_OPENJPEG=OFF"]));
    run(&build.join("leptonica-build.log"), Command::new("cmake").args(["--build", &lb.to_string_lossy(), "--target", "install", "--parallel"]));
    let tb = build.join("tesseract");
    run(&build.join("tesseract-configure.log"), Command::new("cmake").args(["-S", &tess_src.to_string_lossy(), "-B", &tb.to_string_lossy()]).args(&common).args([&format!("-DLeptonica_DIR={p}/lib/cmake/leptonica"), "-DBUILD_TRAINING_TOOLS=OFF", "-DBUILD_TESTS=OFF", "-DDISABLE_TIFF=ON", "-DDISABLE_ARCHIVE=ON", "-DDISABLE_CURL=ON", "-DGRAPHICS_DISABLED=ON", "-DDISABLED_LEGACY_ENGINE=ON", "-DOPENMP_BUILD=OFF", "-DENABLE_NATIVE=OFF", "-DENABLE_CCACHE=OFF", "-DINSTALL_CONFIGS=OFF", "-DUSE_SYSTEM_ICU=OFF"]));
    run(&build.join("tesseract-build.log"), Command::new("cmake").args(["--build", &tb.to_string_lossy(), "--target", "install", "--parallel"]));
    std::fs::write(&stamp, format!("{want}\n")).ok()?;
    Some(prefix)
}

fn row_shim(include: &Path, android: bool) {
    let mut b = cc::Build::new();
    b.cpp(true).file("c/row.cpp").include(include).flag_if_supported("-std=c++17").warnings(false);
    if android {
        // as DIL's Tesseract for Android was built
        b.cpp_link_stdlib(Some("c++_static"));
        println!("cargo:rustc-link-lib=c++abi");
    }
    b.compile("rdil_ocr_row");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=c/row.cpp");
    println!("cargo:rerun-if-env-changed=RDIL_TESSERACT_DIR");
    println!("cargo::rustc-check-cfg=cfg(rdil_tesseract)");
    let root = std::env::var_os("RDIL_TESSERACT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party/tesseract"));
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match os.as_str() {
        "windows" => {}
        "android" => {
            let abi = match arch.as_str() {
                "aarch64" => "arm64-v8a",
                "arm" => "armeabi-v7a",
                "x86_64" => "x86_64",
                _ => return,
            };
            let prefix = root.join(format!("android-{abi}-Clang"));
            println!("cargo:rerun-if-changed={}", prefix.join("dil-built.txt").display());
            if !prefix.join("dil-built.txt").is_file() || !have_models(&root) {
                fetch(&root, Some(abi));
            }
            if !prefix.join("dil-built.txt").is_file() || !link_unix(&prefix.join("lib")) {
                println!("cargo:warning=rdil-ocr: no Tesseract for Android {abi} in {} (fetch.cmake builds it with the NDK): no OCR engine", prefix.display());
                return;
            }
            println!("cargo:rustc-link-lib=static=dil_cpufeatures");
            row_shim(&prefix.join("include"), true);
            println!("cargo:rustc-cfg=rdil_tesseract");
            return;
        }
        "linux" | "macos" => {
            // built on its own kind of machine only (a check from another one has no engine)
            if std::env::var("HOST").ok() != std::env::var("TARGET").ok() {
                println!("cargo:warning=rdil-ocr: Tesseract is built on the target's own machine: no OCR engine in this cross build");
                return;
            }
            let key = format!("{os}-{arch}-rdil");
            let Some(prefix) = build_unix(&root, &key, &os, &arch) else { return };
            if !have_models(&root) {
                fetch(&root, None);
            }
            if !link_unix(&prefix.join("lib")) && !link_unix(&prefix.join("lib64")) {
                println!("cargo:warning=rdil-ocr: the Tesseract build in {} has no libraries: no OCR engine", prefix.display());
                return;
            }
            row_shim(&prefix.join("include"), false);
            ship_models(&root);
            println!("cargo:rustc-cfg=rdil_tesseract");
            return;
        }
        _ => return,
    }
    let prefix = root.join(KEY);
    let stamp = prefix.join("rdil-built.txt");
    let want = format!("tesseract {TESSERACT} leptonica {LEPTONICA} /MD");
    if std::fs::read_to_string(&stamp).map(|s| s.trim().to_string()).ok().as_deref() != Some(want.as_str()) {
        let tess_src = root.join(format!("src/tesseract-{TESSERACT}"));
        let lept_src = root.join(format!("src/leptonica-{LEPTONICA}"));
        if !have_sources(&root) {
            fetch(&root, None);
        }
        if !have_sources(&root) {
            panic!("rdil-ocr: no Tesseract {TESSERACT} / Leptonica {LEPTONICA} sources in {}, and fetch.cmake could not download them (its log is there); unpack them there by hand, or set RDIL_TESSERACT_DIR", root.display());
        }
        let build = root.join("build").join(KEY);
        let _ = std::fs::remove_dir_all(&prefix);
        std::fs::create_dir_all(&build).expect("the build folder");
        let cm = cmake();
        let p = prefix.to_string_lossy().replace('\\', "/");
        let common = |c: &mut Command| {
            c.args([&format!("-DCMAKE_INSTALL_PREFIX={p}"), "-DBUILD_SHARED_LIBS=OFF", "-DSW_BUILD=OFF", "-DCMAKE_POLICY_DEFAULT_CMP0091=NEW", "-DCMAKE_POLICY_VERSION_MINIMUM=3.5", "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreadedDLL", "-A", "x64"]);
        };
        let lb = build.join("leptonica");
        let mut c = Command::new(&cm);
        c.args(["-S", &lept_src.to_string_lossy(), "-B", &lb.to_string_lossy()]);
        common(&mut c);
        c.args(["-DBUILD_PROG=OFF", "-DENABLE_ZLIB=OFF", "-DENABLE_PNG=OFF", "-DENABLE_GIF=OFF", "-DENABLE_JPEG=OFF", "-DENABLE_TIFF=OFF", "-DENABLE_WEBP=OFF", "-DENABLE_OPENJPEG=OFF"]);
        run(&build.join("leptonica-configure.log"), &mut c);
        run(&build.join("leptonica-build.log"), Command::new(&cm).args(["--build", &lb.to_string_lossy(), "--config", "Release", "--target", "install"]));
        let tb = build.join("tesseract");
        let mut c = Command::new(&cm);
        c.args(["-S", &tess_src.to_string_lossy(), "-B", &tb.to_string_lossy()]);
        common(&mut c);
        c.args([&format!("-DLeptonica_DIR={p}/lib/cmake/leptonica"), "-DWIN32_MT_BUILD=OFF", "-DBUILD_TRAINING_TOOLS=OFF", "-DBUILD_TESTS=OFF", "-DDISABLE_TIFF=ON", "-DDISABLE_ARCHIVE=ON", "-DDISABLE_CURL=ON", "-DGRAPHICS_DISABLED=ON", "-DDISABLED_LEGACY_ENGINE=ON", "-DOPENMP_BUILD=OFF", "-DENABLE_NATIVE=OFF", "-DENABLE_CCACHE=OFF", "-DINSTALL_CONFIGS=OFF", "-DUSE_SYSTEM_ICU=OFF"]);
        run(&build.join("tesseract-configure.log"), &mut c);
        run(&build.join("tesseract-build.log"), Command::new(&cm).args(["--build", &tb.to_string_lossy(), "--config", "Release", "--target", "install"]));
        std::fs::write(&stamp, format!("{want}\n")).expect("the stamp");
    }
    let lib = prefix.join("lib");
    let tess = find_lib(&lib, "tesseract").expect("tesseract*.lib");
    let lept = find_lib(&lib, "leptonica").expect("leptonica*.lib");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static={tess}");
    println!("cargo:rustc-link-lib=static={lept}");
    let mut b = cc::Build::new();
    b.cpp(true).file("c/row.cpp").include(prefix.join("include")).flag_if_supported("/std:c++17").flag_if_supported("/EHsc").warnings(false);
    b.compile("rdil_ocr_row");
    // the models beside the exe (DIL's dil_ocr_beside: tessdata/<model>)
    if !have_models(&root) {
        fetch(&root, None);
    }
    ship_models(&root);
    println!("cargo:rustc-cfg=rdil_tesseract");
}
