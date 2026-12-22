# Setting up the build environment for rdil

Separate guides for each kind of build machine and target. **Part 0** is common to all.
**Part 1** builds APKs and **Part 2** native Windows apps, both from a Windows machine.
**Part 3** covers Linux and **Part 4** macOS as build machines.

rdil needs less than DIL. There is no compiler to build first: rdilc is a Rust crate that
an app's build script runs. There is no Gradle, and a plain build needs no CMake or Ninja.
What every build needs is Rust (rustup, which installs the pinned nightly by itself) and,
per target, the platform's linker and packaging tools. Apps that use PDFium, OCR, video or
push also need CMake, which fetches those libraries (see "Things that download by
themselves").

Everything below was checked against the repository's scripts (`build.ps1`, `build.sh`,
`tools\android\build-android.ps1`, `tools/linux/build-linux.sh`,
`tools/macos/build-macos.sh`) and against the machine they are developed on. The versions
listed are known to work. Newer ones normally do too, because the scripts pick the newest
installed NDK, build-tools and platform.

## The quick way: the install-deps scripts

Three scripts at the repository's root do the parts below for you, for the machine they run
on. Each is safe to run again: what is already installed is left alone. `-DryRun` /
`--dry-run` prints what it would do and changes nothing.

| Script | Installs |
|---|---|
| `install-deps-windows.ps1` | Git; the MSVC build tools and a Windows 11 SDK (added to the Visual Studio `vswhere` finds, or the Build Tools); rustup, then the pinned toolchain (`rust-toolchain.toml`); a JDK 17 (and `JAVA_HOME`); the Android SDK's command-line tools, then `platform-tools`, `platforms;android-35`, `build-tools;35.0.0`, `cmake;3.22.1` and `ndk;27.0.12077973`, licences accepted; Python 3 and Pillow |
| `install-deps-linux.sh` | (Debian/Ubuntu, with apt) git, clang, lld, CMake and the AppImage tools; rustup and the pinned toolchain; a JDK 17 and the Android SDK as above |
| `install-deps-macos.sh` | Xcode's command-line tools; rustup and the pinned toolchain; (with Homebrew) a JDK 17 and the Android SDK as above; CMake and Pillow |

| Option | Windows | Linux | macOS | What it does |
|---|---|---|---|---|
| no Android | `-NoAndroid` | `--no-android` | `--no-android` | skips the JDK and the Android SDK |
| no extras | `-NoExtras` | | `--no-extras` | skips Python/Pillow (and CMake on the Mac) |
| test tools | | `--test` | | also the headless test session's tools (gnome-shell, Xwayland, x11-utils, dbus, python3-gi, Pillow) |
| video | `-Video` | `--video` | `--video` | also what FFmpeg is built with, for apps with the `video` feature (below) |
| dry run | `-DryRun` | `--dry-run` | `--dry-run` | prints the steps, changes nothing |

**CMake** is not needed by a plain build, but PDFium, Tesseract, FFmpeg and Firebase's
artifacts are fetched through it (`cmake -P`) the first time an app with `pdfium`, `ocr`,
`video` or `push` builds (see "Things that download by themselves"). On Windows the one
Visual Studio's C++ tools bring, or the Android SDK's `cmake;3.22.1`, is used; the Linux and
macOS scripts install the system's. The SDK's `cmake;3.22.1` also brings the `ninja` that
builds Tesseract for Android.

**`-Video` / `--video`.** An app with the `video` feature builds FFmpeg (with dav1d) from
source once, on its first build, which takes several minutes; later builds reuse it. That
build needs:

- Windows: MSYS2 at `C:\msys64` (or the folder `RDIL_MSYS2_DIR` names), with UCRT64's
  `gcc`, `meson`, `ninja`, `nasm` and `pkgconf`, and `make` and `diffutils`. The script
  installs MSYS2 with winget, updates it (`pacman -Syu`), then installs those with pacman.
- Linux: `make`, `meson`, `ninja-build`, `pkg-config`, `libva-dev`, `libdrm-dev` and
  `xz-utils`, and `nasm` on x86_64.
- macOS: `meson`, `ninja` and `pkg-config` (and CMake), and `nasm` on Intel.

What the scripts do not do: signing certificates and keystores, a phone's developer mode, and
dil2rdil's extra needs (`dil2rdil\fetch-libclang.ps1` and a DIL checkout). Open a new terminal
afterwards, so `PATH` and `JAVA_HOME` are current, then check with `.\build.ps1 -Platform
windows samples\demo` (Windows) or `tools/linux/bootstrap.sh` / `tools/macos/bootstrap.sh`.
The parts below do the same by hand and say why each piece is needed.

---------------------------------------------------------------------------

## 0. Common to all: Rust, PowerShell and the repository

1. **PowerShell** (Windows). Windows PowerShell 5.1 ships with Windows and is enough. It
   refuses to run unsigned scripts by default, so once, in a normal (not admin)
   PowerShell window:

   ```powershell
   Set-ExecutionPolicy -Scope CurrentUser -ExecutionPolicy RemoteSigned
   ```

2. **Git** (only to get the sources; skip if you copy the folder):

   ```powershell
   winget install --id Git.Git -e
   ```

3. **Get the repository** somewhere with a short path. The target folders get deep:
   `..\dil` is fine, `C:\Users\<you>\Documents\...\...` is asking for
   trouble.

   ```powershell
   git clone <your repository url> ..\dil
   cd .
   ```

4. **rustup** (<https://rustup.rs>; on Windows `winget install --id Rustlang.Rustup -e`).
   Nothing else: `rust-toolchain.toml` pins the nightly rdil is built with
   (`nightly-2026-12-01`), its components (`rust-src`, which release builds rebuild the
   standard library from, `clippy`, `rustfmt`, `miri`) and every target (Windows, Android
   arm64/armv7, Linux x86_64/aarch64, macOS, iOS). The first `cargo` command run in the
   repository installs them.

   ```powershell
   cd .
   rustup show            # installs the pinned toolchain and its targets the first time
   ```

5. *(Optional, recommended on Windows)* enable long paths, admin PowerShell, then reboot:

   ```powershell
   Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem LongPathsEnabled 1
   ```

All commands below are run from the repository's root in PowerShell (Windows) or a shell (Linux, macOS).

---------------------------------------------------------------------------

# Part 1 - Android (APK) builds

`build.ps1` does **not** use Gradle or Android Studio. It runs cargo with the NDK's clang
as the linker and the standard library rebuilt small, then `aapt2`, `zipalign` and
`apksigner` by hand. So what you need is a plain Android SDK folder with four components,
and a JDK. Visual Studio is not needed for an APK.

## 1.1 Install a JDK (17 or newer)

Needed by:

- `sdkmanager` (it is a Java program),
- `javac` + `d8`, which build the input-method, FileProvider and Bluetooth dex bridges
  rdil puts in the APK (without a JDK the app still builds, but text fields fall back to
  raw key events, and `file_provider` and Bluetooth apps fail),
- `keytool`, only to make `keys\debug.keystore` when it is missing (it is not in the
  repository: see "Signing" below).

```powershell
winget install --id EclipseAdoptium.Temurin.17.JDK -e
```

Then set `JAVA_HOME` (persistently) and reopen the terminal:

```powershell
[Environment]::SetEnvironmentVariable('JAVA_HOME', 'C:\Program Files\Eclipse Adoptium\jdk-17.0.13.11-hotspot', 'User')
```

(Use the real folder name under `C:\Program Files\Eclipse Adoptium\`.) The build script
also finds JDKs in the usual `Program Files` locations and Android Studio's bundled `jbr`.

Check:

```powershell
& "$env:JAVA_HOME\bin\javac" -version
```

## 1.2 Install the Android SDK

The build script looks for the SDK in this order: `ANDROID_SDK_ROOT`, `ANDROID_HOME`,
then `%LOCALAPPDATA%\Android\Sdk`. Use that last default unless you have a reason not to.

### Option A - command-line tools only (smallest, no IDE)

1. Download "Command line tools only" for Windows from
   <https://developer.android.com/studio#command-line-tools-only>.
2. The zip contains a `cmdline-tools` folder. Unpack so the layout is exactly:

   ```
   %LOCALAPPDATA%\Android\Sdk\cmdline-tools\latest\bin\sdkmanager.bat
   ```

   (the folder named `latest` is required; move the zip's contents into
   `...\cmdline-tools\latest\`).
3. Accept licences and install the components:

   ```powershell
   $sdk = "$env:LOCALAPPDATA\Android\Sdk"
   $sm  = "$sdk\cmdline-tools\latest\bin\sdkmanager.bat"
   & $sm --sdk_root=$sdk --licenses
   & $sm --sdk_root=$sdk "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;27.0.12077973"
   ```

### Option B - Android Studio

Install it (`winget install --id Google.AndroidStudio -e`), run it once so it downloads
the SDK to `%LOCALAPPDATA%\Android\Sdk`, then in *Settings > Languages & Frameworks >
Android SDK > SDK Tools* tick **Android SDK Build-Tools**, **NDK (Side by side)** and
**Android SDK Platform-Tools**, and in *SDK Platforms* one platform (Android 15 / API 35 or
newer). Studio is otherwise never used.

### What each component is for

| Component (sdkmanager id) | Why the build needs it |
|---|---|
| `platform-tools` | `adb.exe`: install to the phone, logcat, screenshots (only for `-Install` and testing) |
| `platforms;android-35` (or newer) | `android.jar` for `aapt2` and the dex bridges; its number becomes `targetSdk` unless the app's `target_sdk` says otherwise |
| `build-tools;35.0.0` (or newer) | `aapt2`, `zipalign`, `apksigner`, `d8` |
| `cmake;3.22.1` | only for apps with OCR or push: its `cmake` fetches Firebase's artifacts, and its `ninja` builds Tesseract with the NDK |
| `ndk;27.0.12077973` | clang, which links the app's `libmain.so` and compiles the C libraries rdil vendors (`third_party`), and `llvm-strip`; the newest NDK folder found is used |

`build.ps1` picks the highest version it finds of each, so leaving old ones installed is
harmless. It stops with a message naming what is missing.

### Environment variables (optional)

Only if the SDK is not at the default location:

```powershell
[Environment]::SetEnvironmentVariable('ANDROID_SDK_ROOT', 'D:\Android\Sdk', 'User')
```

## 1.3 Prepare a phone (or emulator)

1. Phone: *Settings > About phone*, tap **Build number** seven times, then *Developer
   options > USB debugging* on. Plug in over USB, accept the RSA prompt on the phone.
2. Some vendors add a second switch: on Xiaomi/MIUI also enable **Install via USB** (and
   sometimes **USB debugging (Security settings)**), otherwise `adb install` is refused.
3. Check:

   ```powershell
   & "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" devices
   ```

   The phone should show as `device`. With several devices attached, pass
   `-Serial <serial>` to `build.ps1`.

An emulator works too (`sdkmanager "emulator" "system-images;android-35;google_apis;x86_64"`
and create an AVD), then build with `-Abi x86_64`. A real arm64 phone is the tested target.

## 1.4 First build (you run this)

```powershell
.\build.ps1 samples\demo -Install
```

Expected: a banner listing the SDK, NDK and build-tools versions, cargo compiling rdil and
the app (the first run is slow: the standard library is rebuilt for size), then
`-> out\demo.apk`, and the app starting on the phone. `-Abi armeabi-v7a` / `x86_64` select
other ABIs, `-Armv7` adds an armeabi-v7a lane to the same APK, `-Clean` builds the app's own
crate again.

Signing uses `keys\debug.keystore` (password `android`, alias `androiddebugkey`), which is
not in the repository. If it is missing, the build stops before compiling and says what to put
there, with the `keytool` command that makes one (`RDIL_MAKE_DEBUG_KEY=1` lets the build make it):
an app signed with a new key cannot update one installed with the old.

### Android checklist

- [ ] PowerShell can run scripts (execution policy)
- [ ] rustup installed; `rustup show` in the repository lists `nightly-2026-12-01`
- [ ] JDK 17+ installed, `JAVA_HOME` set, `javac` works
- [ ] SDK at `%LOCALAPPDATA%\Android\Sdk` (or `ANDROID_SDK_ROOT` set)
- [ ] `platform-tools`, one `platforms;android-NN`, `build-tools;NN`, `ndk;27.x`
- [ ] SDK licences accepted (`sdkmanager --licenses`)
- [ ] Phone with USB debugging, visible in `adb devices`

---------------------------------------------------------------------------

# Part 2 - Windows (native x64 exe) builds

`build.ps1 -Platform windows` runs cargo for `x86_64-pc-windows-msvc`. The app's build
script writes the manifest, the version resource and the link arguments, and the result
is a folder with the exe (and a zip with `-Zip`). The renderer is Direct3D 11 (with the
WARP software rasteriser when there is no GPU), or OpenGL with `-Gl`.

What it needs from Microsoft is the MSVC linker and the Windows SDK. rustc finds them by
itself; nothing has to be on `PATH`.

## 2.1 Install the Visual Studio Build Tools

Any edition of Visual Studio works, and so do the smaller **Build Tools for Visual
Studio**:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e
```

In the installer choose the **Desktop development with C++** workload, and make sure
these are ticked:

| Component | Why |
|---|---|
| MSVC (latest) build tools for x64/x86 | `link.exe`, which rustc links with; `cl.exe`, which compiles the vendored C libraries (SQLite, opus, ...) when an app uses them |
| Windows 11 SDK (10.0.26100 or 10.0.22621) | the system libraries, `fxc.exe` (an app's own ShaderEffect is compiled with it at build time) and `signtool.exe` |

That is all: no clang, CMake or Ninja. When Visual Studio has its Clang tools ("C++ Clang
tools for Windows"), release builds compile the C libraries rdil vendors with them, which makes
the exe a little smaller; `RDIL_CLANG_CL=off` keeps to MSVC.

## 2.2 Verify what the build will look for

```powershell
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$vs
Test-Path "$vs\VC\Auxiliary\Build\vcvars64.bat"
Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\fxc.exe"
```

The `Test-Path` must print `True` and `fxc.exe` must be listed. rdilc looks for `fxc` in
the newest Windows Kits folder (`RDIL_FXC` names another one). An app with no ShaderEffect
of its own never needs it.

## 2.3 A Windows app needs a `WindowsManifest.json`

Not an environment step, but the first thing that fails for a new project: the Windows
build refuses a project without `WindowsManifest.json` beside its `Cargo.toml` (the
Windows counterpart of `AndroidManifest.xml`; see `samples\demo\WindowsManifest.json`).

## 2.4 First build (you run this)

```powershell
.\build.ps1 -Platform windows samples\demo
```

Expected: cargo's progress, then `-> out\demo-win64` with the exe named after the app's id
(plus `pdfium.dll` for apps that read PDFs, and `out\demo-win64.zip` with `-Zip`). A failed
build prints cargo's errors. `-Debug` builds `out\demo-win64-debug\` with the PDB and the
`.dilmap` files the debugger reads.

The exe is unsigned by default; `-SignCert x.pfx -SignPassword ...` signs it and its DLLs
with `signtool` (an unsigned exe triggers SmartScreen on other machines: "More info > Run
anyway").

### Windows checklist

- [ ] PowerShell can run scripts
- [ ] rustup installed; `rustup show` in the repository lists the pinned nightly
- [ ] Visual Studio or its Build Tools with *Desktop development with C++*
- [ ] Components: MSVC x64, Windows SDK 10.0.22621 or .26100
- [ ] The checks in 2.2 pass

---------------------------------------------------------------------------

## Things that download by themselves

Nothing to install by hand, but some first builds need the internet, and a firewall or
proxy that blocks it will make them fail:

- **The standard library's own dependencies**, the first time a release build rebuilds
  std (`-Zbuild-std`): cargo fetches them from crates.io. They are part of std, not run-time
  crates of rdil's.
- **PDFium** binaries (bblanchon/pdfium-binaries, pinned tag + SHA-256), only for apps with
  the `pdfium` feature, into `third_party\pdfium\`.
- **Tesseract** and **Leptonica** sources and the models (pinned + SHA-256), only for apps
  with the `ocr` feature, built once into `third_party\tesseract\`.
- **FFmpeg** and **dav1d** sources (pinned + SHA-256), only for apps with the `video`
  feature, built once (several minutes) into `third_party\ffmpeg\`. On Windows that build
  runs in MSYS2: see the extras below.
- **Firebase Messaging**'s artifacts, only for Android apps with the `push` feature, into
  `third_party\fcm\`.

Each of these is fetched through CMake (`cmake -P`, rdil's copies of DIL's fetch scripts):
on Windows the one Visual Studio's C++ tools bring, or the Android SDK's `cmake;3.22.1`; on
Linux and the Mac the system's (`install-deps-*.sh` installs it). `RDIL_PDFIUM_DIR`,
`RDIL_TESSERACT_DIR`, `RDIL_FFMPEG_DIR` and `RDIL_FCM_DIR` name a folder to use instead.
- **A Linux sysroot** (Part 3), made by the first Linux build for an architecture.

They are cached; after the first fetch the builds work offline. The C libraries rdil uses
(SQLite, opus, shine, ...) are not downloaded: they are copied in
`third_party\`, and only apps whose features use them compile them.

## Optional extras (not needed for a plain build)

- **Python 3** (`winget install --id Python.Python.3.12 -e`): only for helper scripts
  under `tools\` and `tests\` (the sample checks, the bitmap diffs). `build.ps1` does not
  use it.
- **bundletool**, for `-Aab` (the App Bundle Play takes): download
  `bundletool-all-<version>.jar` from <https://github.com/google/bundletool/releases> and set
  `BUNDLETOOL_JAR` to its path. It runs on the JDK of 1.1. To sign for release instead of
  with `keys\debug.keystore`, set `RDIL_KEYSTORE`, `RDIL_KEY_ALIAS`, `RDIL_STORE_PASS` and
  `RDIL_KEY_PASS`.
- **libclang 21**, only for dil2rdil (converting a DIL app): `dil2rdil\fetch-libclang.ps1`.
  dil2rdil also runs DIL's compiler, so it needs DIL's build environment as well.
- **The preview and the test suites** (`tools\preview.ps1`, `tests\rdil-test.ps1`,
  `tools\windows\windows-suite.ps1`) need the same setup as Part 2 and, for device tests,
  `adb` from Part 1.
- **Zed editor integration** is described in `zed\`.
- **MSYS2**, only for apps with the `video` feature (FFmpeg is built in it once): MSYS2 at
  `C:\msys64` (or `RDIL_MSYS2_DIR`), with UCRT64's `gcc`, `meson`, `ninja`, `nasm`,
  `pkgconf`, and `make` and `diffutils`. `install-deps-windows.ps1 -Video` installs them; on
  Linux and the Mac, `install-deps-linux.sh --video` / `install-deps-macos.sh --video`
  install that platform's list.

## Troubleshooting quick table

| Message | Cause / fix |
|---|---|
| `error: toolchain 'nightly-2026-12-01' is not installed` | run `rustup show` in the repository |
| `Android SDK not found` | the SDK is not at `%LOCALAPPDATA%\Android\Sdk`; set `ANDROID_SDK_ROOT` |
| a missing `aapt2.exe`, `zipalign.exe`, NDK clang or `llvm-strip.exe` | install `build-tools` and `ndk` |
| `ime bridge  off: no JDK found (set JAVA_HOME)` | no `javac` found; install the JDK (1.1) |
| `linker 'link.exe' not found` | install the MSVC build tools (2.1) |
| `rdilc: ... no Direct3D 11 shader` or `fxc` not found | install a Windows SDK (10.0.22621 or .26100), or set `RDIL_FXC` |
| `... has no WindowsManifest.json` | add one (2.3) |
| `adb install` refused on Xiaomi | enable *Install via USB* (1.3) |
| `running scripts is disabled on this system` | set the execution policy (0) |

---

# Part 3 - Linux (a Linux machine as the build machine: AppImages, and APKs)

`./build.sh --platform linux` builds an x86_64 or aarch64 app against a Debian sysroot, so
the result runs on old and new distributions alike, and packs it as an AppImage.
`tools/linux/bootstrap.sh` says what is missing, with the apt line that gets it
(`--android` adds the Android part).

1. rustup (Part 0), then in the repository: `rustup show`.
2. `clang` and `lld` (`sudo apt install clang lld`). The first build for an architecture
   makes its sysroot under `~/.cache/rdil/` (a download from deb.debian.org).

```
./build.sh --platform linux samples/blank           # out/blank-linux-x86_64/, out/Blank-x86_64.AppImage
./build.sh --platform linux --run samples/blank
./build.sh --platform linux --arch aarch64 samples/blank
```

For APKs from Linux: a JDK 17, the Android SDK with the components of 1.2
(`$ANDROID_HOME`, else `~/Android/Sdk`), then `./build.sh samples/demo` and `./deploy.sh samples/demo`.

### Linux checklist

- [ ] `tools/linux/bootstrap.sh` reports nothing missing
- [ ] `./build.sh --platform linux samples/blank` ends with the AppImage
- [ ] `tests/rdil-test.sh` runs

---

# Part 4 - macOS (a Mac as the build machine: `.app` builds, and APKs)

A Mac builds rdil's Mac apps natively (universal: Apple Silicon and Intel in one file), and
is also a development host for Android. `tools/macos/bootstrap.sh` checks all of the below
and prints the missing lines.

## 4.1 The Mac target

1. Xcode from the App Store, or only its command-line tools: `xcode-select --install`.
   Open Xcode once, or run `sudo xcodebuild -license accept`, so the licence is accepted.
2. rustup (Part 0), then in the repository: `rustup show`.
3. That is all an app build needs. Optional, for the development checks only:
   - `xcodebuild -downloadComponent MetalToolchain`: `xcrun metal`, which
     `tools/macos/msl-cases.sh` validates rdilc's MSL with. Apps never need it.
   - `pip3 install --user pillow`: a few suites draw their test images with it.

```
./build.sh --platform macos samples/blank        # out/blank-macos/Blank.app, out/blank-macos.zip
open out/blank-macos/Blank.app
```

Signing for distribution: an Apple Developer ID Application certificate in the login
keychain, then `--sign "Developer ID Application: ..."`. Without one, builds are signed ad
hoc, which runs on the machine that built them and, after right-click > Open, on others.

## 4.2 Android from a Mac

1. A JDK 17: `brew install openjdk@17`. `build.sh` finds it there; for `sdkmanager` by hand,
   `export JAVA_HOME="$(brew --prefix)/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home"`.
2. The SDK: `brew install --cask android-commandlinetools`, then
   `sdkmanager --sdk_root=$HOME/Library/Android/sdk "platforms;android-35" "build-tools;35.0.0" "ndk;27.3.13750724" "platform-tools"`
   and accept the licences it shows (`sdkmanager --licenses`). `build.sh` looks in
   `$ANDROID_HOME`, then `~/Library/Android/sdk`.
3. `./build.sh samples/demo` -> `out/demo.apk`; `./deploy.sh samples/demo` installs it over `adb`.

### macOS checklist

- [ ] `tools/macos/bootstrap.sh` reports nothing missing (or only the Android part, if you build no APKs)
- [ ] `./build.sh --platform macos samples/blank` ends with `-> out/blank-macos.zip`, and `lipo -archs` on its executable says `x86_64 arm64`
- [ ] `tests/rdil-test.sh` runs

---

# iOS and iPadOS

The toolchain carries the iOS targets, but rdil's iOS host is not built yet (DIL's iOS
port has no rdil counterpart so far). Use DIL for iPhone and iPad apps until it is.
