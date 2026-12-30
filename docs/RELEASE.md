# Releasing a rdil app

This guide covers what happens after the app works. You turn it into something other people
install, and then keep it updatable for years. It covers versions, release builds, signing, the
Android App Bundle and the Play Store, the size budget, and packaging for Windows, Linux, macOS
and iOS. It also covers shipping translations, reading crashes from release builds, and updating
an app without losing what its users saved.

It is about **building and shipping**. What an app does *on* each platform while it runs
(permissions, file pickers, sharing, notifications, safe areas, the back button) is in
[`TARGETS.md`](TARGETS.md). How to set up a machine that builds at all is in
[`BUILD_ENVIRONMENT.md`](BUILD_ENVIRONMENT.md). The reference for every option named here is
[`REFERENCE.md`](REFERENCE.md), mainly "Build integration", "Versions and the generated API",
"Translations" and the per-platform "Building on and for ..." sections.

Everything below follows one small project, **shipdemo**, from `samples/blank` to a signed
release. It lives in DIL's `tools/docs-guides/release/shipdemo/` (DIL's repository),
and DIL's `tools/docs-guides/release/verify.ps1` builds it
exactly as this guide says. That gives a release APK and App Bundle signed with a throwaway
upload key, and a Windows exe. The script then checks what came out. The output quoted in this
guide is from that script.

---

## Contents

1. [The shape of a release](#1-the-shape-of-a-release)
2. [Versions](#2-versions)
3. [Release builds and debug builds](#3-release-builds-and-debug-builds)
4. [Android: signing](#4-android-signing)
5. [Android: APK or App Bundle](#5-android-apk-or-app-bundle)
6. [Android: the manifest you ship](#6-android-the-manifest-you-ship)
7. [Android: target SDK, 64-bit, 16 KB pages, code shrinking](#7-android-target-sdk-64-bit-16-kb-pages-code-shrinking)
8. [The size budget](#8-the-size-budget)
9. [Windows](#9-windows)
10. [Linux](#10-linux)
11. [macOS](#11-macos)
12. [iOS and iPadOS](#12-ios-and-ipados)
13. [Shipping translations](#13-shipping-translations)
14. [Crashes and diagnostics in a release](#14-crashes-and-diagnostics-in-a-release)
15. [Updating without losing data](#15-updating-without-losing-data)
16. [A beta beside the release: variants](#16-a-beta-beside-the-release-variants)
17. [Checklists](#17-checklists)
18. [What is not there, and what this guide did not verify](#18-what-is-not-there-and-what-this-guide-did-not-verify)

---

## 1. The shape of a release

An rdil app is one directory with a `Cargo.toml`, a `build.rs` that calls `rdilc::build::app()`,
its `.dil` files, its Rust and one manifest per platform it ships on. The same directory builds every target. The
script and the manifest change; the app does not.

| target | command (from the repo root) | needs | comes out as |
| --- | --- | --- | --- |
| Android | `.\build.ps1 -Project <dir>` / `./build.sh --project <dir>` | `AndroidManifest.xml` | `out\<app>.apk` |
| Android for Play | `... -Aab` / `--aab` | the same + `BUNDLETOOL_JAR`, a JDK | `out\<app>.aab`, `out\<app>-native-debug-symbols.zip` |
| Windows | `.\build.ps1 -Project <dir> -Platform windows` | `WindowsManifest.json` | `out\<app>-win64\<id>.exe` (`out\<app>-win64.zip` with `-Zip`) |
| Linux | `./build.sh --platform linux --project <dir>` | `LinuxManifest.json` (optional: defaults) | `out/<app>-linux-<arch>/`, `out/<Name>-<arch>.AppImage` |
| macOS | `./build.sh --platform macos --project <dir>` (on a Mac) | `MacManifest.json` | `out/<app>-macos/<App>.app`, `out/<app>-macos.zip` |

`-Sample <name>` is shorthand for `-Project samples\<name>`. A project does not have to live in
this repository: `-Project D:\work\my-app` builds against the rdil installed under the
rdil-install home that its `Manifest.json` names (or this working tree with `-LocalRdil`); see
[BUILD_ENVIRONMENT.md](BUILD_ENVIRONMENT.md).

Cargo keeps the builds apart (a target folder per platform and profile), and each variant's
output has a name of its own. `-OutDir` moves the output somewhere other than `out\`.

> **One build at a time.** Two builds of apps sharing a target folder wait on cargo's lock; in
> CI, build apps one after another. If a build stops on a locked `.exe`, wait half a minute and
> run it again.

---

## 2. Versions

### 2.1 One place for the version

rdil reads the app's version from **`[package.metadata.rdil]`** (or a `Manifest.json`), not
from the platform manifests. The simplest form is one line in `Cargo.toml`:

```toml
# Cargo.toml
[package]
name = "shipdemo"
version = "1.2.3"
edition = "2024"
publish = false

[package.metadata.rdil]
version_name = "1.2.3"        # the version every platform's package shows; the code follows it
```

That is all it takes. The build derives:

- **versionName** `1.2.3`, the human-readable one;
- **versionCode** `major*10000 + minor*100 + patch` = `10203`. This is the one stores compare,
  and it must only ever go up.

An app with a **`Manifest.json`** (its central manifest, read by every platform before its
own) may keep the version there instead:

```json
{ "version": "1.2.3", "platforms": ["android", "windows", "linux"], "name": "Ship Demo" }
```

The code is derived the same way; add `"version_code": 10204` when it must be something else
(a minor or patch of 100 or more, or a store that already has a higher code). The build hands
the pair to the app's code as `env!("RDIL_APP_VERSION")` / `env!("RDIL_APP_VERSION_CODE")`.
See "Manifest.json" in the reference.

On each platform the pair lands here:

| platform | where the version goes |
| --- | --- |
| Android | `aapt2 link --version-name/--version-code`, which **overrides** anything in `AndroidManifest.xml` |
| Windows | the exe's version resource (`FILEVERSION 1,2,3,0`, `ProductVersion "1.2.3"`) and the application manifest's `assemblyIdentity` |
| macOS / iOS | `CFBundleShortVersionString` / `CFBundleVersion` in `Info.plist` |
| Linux | the build's version, which the host reads |

The `verify.ps1` run confirms the Android and Windows rows:

```
version     1.2.3 (10203)
...
package: name='com.example.dil.shipdemo' versionCode='10203' versionName='1.2.3' ...
--- version resource: Ship demo 1.2.3 / file 1.2.3.0 / Example
```

So **leave `android:versionName` and `android:versionCode` out of `AndroidManifest.xml`**. They
would be overridden anyway, and a stale value there only misleads whoever reads the file. With
`-Install`, `build.ps1` also reads `dumpsys package` back from the phone and fails if the
installed version is not the one it built.

### 2.2 When the derived code is not enough

The build refuses a version that is not two or three dotted integers with minor and patch
under 100. `1.2.100` and `1.2.3-beta` both stop the build, with a message that says to pass the
code yourself:

```toml
[package.metadata.rdil]
version_name = "2.0.0-beta.3"
version_code = 20000003
```

You also need an explicit code when:

- **the app was published before it was a rdil app.** Its next code must be larger than the
  last one the store has seen, whatever scheme that was;
- **you ship ABIs as separate APKs** outside Play. That is not something `build.ps1` does: one
  APK carries every lane it built (section 5);
- **you want room for hot-fixes beyond 99 patches**, e.g. `major*1000000 + minor*1000 + patch`.

Pick a scheme before the first public release. A versionCode can never go down, so a scheme
that runs out cannot be fixed later.

### 2.3 Showing the version in the app

An "About" line should read the same version, never a second copy typed by hand:

```rust
// nothing to generate: rdilc::build::app hands the version to the app's code
const VERSION: &str = env!("RDIL_APP_VERSION");
const VERSION_CODE: &str = env!("RDIL_APP_VERSION_CODE");
```

Hand it to the UI through a `global`. A global's properties are static, so Rust sets them before
`run()` builds the screen:

```dil
// shipdemo.dil
global AppInfo
{
    property string version: ""
    property int    versionCode: 0
}

Shipdemo : Item {
    // ...
    Label {
        text: "v{AppInfo.version} ({AppInfo.versionCode})"
    }
}
```

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| {
            shipdemo::AppInfo::set_version(cx, env!("RDIL_APP_VERSION").to_string());
            shipdemo::AppInfo::set_version_code(cx, env!("RDIL_APP_VERSION_CODE").parse().unwrap_or(0));
        });
        app.run::<shipdemo::Shipdemo>()
    })
}
```

![shipdemo's release build on Windows, showing v1.2.3 (10203)](images/release/shipdemo-win.png)

### 2.4 rdil's own version

rdil has a version too: the crates' version (`rdilc --version`, and the rdil-install home's
version folders). It is not your app's version. It matters in two places:

- **Bug reports.** Put it beside the app's version in an "About" screen or a support log line.
  "1.2.3 on rdil 1.0.0" is something you can reproduce.
- **Upgrading rdil under an app.** Within a major version, a `.dil` that compiles keeps compiling,
  and the generated Rust API (`set_p()`, `fn_<name>()`, the `global` functions) keeps its names.
  Any name ending in `_` or starting with `dil_` may change. If your Rust reaches for those, an
  upgrade can break it. See "Versions and the generated API" in the reference.

### 2.5 The bump, as a habit

1. Change `version_name` in `Cargo.toml` (or `"version"` in `Manifest.json`), and nothing
   else.
2. Build the release for every target you ship (section 17 has the lists).
3. Tag the commit (`git tag v1.2.3`) **and archive the build's symbol files with it**
   (section 14). Without them you cannot read a crash from that release later.

---

## 3. Release builds and debug builds

Every command in section 1 builds a **release** by default. There is no separate "release
switch". You opt *out* with `-Debug` (`--debug`).

| | release (the default) | `-Debug` / `--debug` |
| --- | --- | --- |
| optimisation | `opt-level = "z"`, full LTO, one codegen unit, `--gc-sections`, `--icf=all` | `opt-level` 0, no LTO, no folding |
| panics | abort, no messages (`panic_messages` keeps them) | messages and backtraces |
| debug info in what ships | none (stripped) | full; Android keeps unstripped copies aside, Windows writes a PDB |
| Android | not debuggable, `--build-id=sha1` | `android:debuggable="true"`, `--build-id=sha1`, wait-for-debugger hook |
| rdilc | normal | `--debug-lines`, `.dilmap` files; the live inspector compiled in |
| output | `out\<app>.apk` | `out\<app>-debug.apk` |

Two rules follow:

- **Never ship a `-debug` artifact.** A debuggable APK lets anyone with `adb` run code as your
  app (`run-as`), and Play rejects it anyway. The name gives it away. Ship only files without
  `-debug` in them.
- **Test the release build before you publish it.** `-Oz` and LTO are not the code you stepped
  through in the debugger. A bug that depends on uninitialised memory or on the order of static
  initialisers can appear only here. Install the very APK you will upload, and use it for a
  while.

The release flags are rdil's, chosen for size ([SIZES.md](SIZES.md) explains each one). An app
adds its own through its `Cargo.toml` (dependencies, features) and `build.rs`. Changing the size
flags themselves is changing rdil.

---

## 4. Android: signing

Every APK is signed, and Android refuses an update signed with a different key from the one
already installed. **The key is the app's identity**, more so than its package name.

### 4.1 The debug key, and why you must not ship with it

With no configuration, `build.ps1` signs with `keys\debug.keystore` (password `android`, alias
`androiddebugkey`). When it is missing the build stops and says how to make it with `keytool` (or
makes it, with `RDIL_MAKE_DEBUG_KEY=1`). That key is fine
for your own phone and for testers who install by hand. It is wrong for anything public:

- anyone can make an APK with the same well-known password, and a different copy of
  `debug.keystore` on another machine is a *different* key. So an update built on your laptop
  will not install over one built in CI;
- Play rejects APKs and bundles signed with a debug certificate.

### 4.2 Making a release key

Make the key once, with the `keytool` that comes with any JDK (Android Studio's `jbr\bin` has
one):

```powershell
keytool -genkeypair -v `
    -keystore D:\secure\myapp-upload.jks `
    -alias upload `
    -keyalg RSA -keysize 4096 -validity 10000 `
    -dname "CN=Your Name, O=Your Company, C=BR"
```

It asks for two passwords, one for the store and one for the key. Then:

- **back the file and both passwords up**, offline and in two places. A side-loaded app whose
  key is lost can never be updated again; users must uninstall it and lose its data;
- **keep it out of the repository.** `keys\` holds only the debug key, and a release key must
  never be committed;
- for Play, this is your **upload key** (4.4). Play re-signs what it serves with an app-signing
  key it holds, so losing an upload key can be recovered through Play support. Losing the key of
  a side-loaded app cannot.

### 4.3 Building with it

`build.ps1` and `build.sh` read four environment variables:

| variable | meaning |
| --- | --- |
| `RDIL_KEYSTORE` | the keystore file (`.jks` or `.keystore`) |
| `RDIL_KEY_ALIAS` | the key's alias inside it |
| `RDIL_STORE_PASS` | the store password |
| `RDIL_KEY_PASS` | the key password (defaults to `RDIL_STORE_PASS`) |

```powershell
$env:RDIL_KEYSTORE   = 'D:\secure\myapp-upload.jks'
$env:RDIL_KEY_ALIAS  = 'upload'
$env:RDIL_STORE_PASS = Read-Host 'store password'          # not typed into a script
$env:RDIL_KEY_PASS   = Read-Host 'key password'
.\build.ps1 -Project D:\work\myapp -Aab
Remove-Item Env:RDIL_KEYSTORE, Env:RDIL_KEY_ALIAS, Env:RDIL_STORE_PASS, Env:RDIL_KEY_PASS
```

The same key signs the APK (with `apksigner`) and the bundle (with `jarsigner`). shipdemo's
`verify.ps1` makes a throwaway key, `test-upload.keystore` with the password `testpass`, and
builds with it. `apksigner verify` then shows what a release APK carries:

```
Verified using v1 scheme (JAR signing): false
Verified using v2 scheme (APK Signature Scheme v2): true
Verified using v3 scheme (APK Signature Scheme v3): false
Number of signers: 1
```

**APK Signature Scheme v2 only.** v1 (JAR) signing is off: with `minSdk 24`, every device
verifies v2, and v1 would only add `META-INF` entries. v3 is off too. v3 is what allows
**key rotation** (moving a side-loaded app to a new key with a proof-of-rotation lineage), and
`build.ps1` cannot produce it. If you may ever need to rotate a side-loaded app's key, plan for
re-signing with `apksigner sign --next-signer ... --lineage ...` by hand after the build. Apps
on Play do not need this: Play manages the app-signing key.

In CI, put the keystore and passwords in the CI's secret store, write the file at the start of
the job, set the four variables, and delete the file at the end. Never echo the variables.
`build.ps1` itself keeps the passwords off every command line: it hands them to `apksigner`
(`--ks-pass env:...`) and `jarsigner` (`-storepass:env ...`) through its own environment, so a
CI log that prints commands, or a process listing, shows only the variable names.

### 4.4 Play App Signing

On Play, the key you sign with is an **upload key**. At first upload Play asks you to let it
generate (or import) the **app-signing key**, which actually signs what reaches devices. Then:

- the **SHA-256 fingerprint users' devices see** is the app-signing key's. Copy it from Play
  Console > Setup > App integrity, not from your keystore, wherever a service needs it. In a rdil
  app that is mainly **`assetlinks.json` for verified App Links** (`LINKS` with `https://`; the
  build writes a template into `gen/links/`, see "Links, shares and drops" in the reference).
  Also list the upload key's fingerprint there if testers install your own signed APKs;
- `rdil_secret` (the Keystore-backed secrets) is per install and per device. It does not depend
  on the signing key, so nothing changes there.

---

## 5. Android: APK or App Bundle

### 5.1 The two outputs

| | APK (`out\<app>.apk`) | App Bundle (`out\<app>.aab`) |
| --- | --- | --- |
| who installs it | `adb install`, a file manager, F-Droid-style stores, your website | **Play** (required for new apps), which turns it into per-device APKs |
| ABIs | every lane built (arm64-v8a, plus armeabi-v7a with `-Armv7`) in one file | the same lanes; Play serves each device only its own |
| how | every build | `-Aab` / `--aab`; needs `BUNDLETOOL_JAR` and a JDK |

An `-Aab` build writes both files from the same compile, plus a third:
`out\<app>-native-debug-symbols.zip`. shipdemo's:

```
libmain.so (unstripped)      11,377,704 bytes
libmain.so (stripped)           610,480 bytes
APK                             398,985 bytes
AAB                             386,270 bytes
native debug symbols          3,116,520 bytes
```

### 5.2 Getting bundletool

bundletool is not kept in the repository. Download `bundletool-all-<version>.jar` (about 32 MB)
from <https://github.com/google/bundletool/releases> and point `BUNDLETOOL_JAR` at it:

```powershell
$env:BUNDLETOOL_JAR = 'D:\tools\bundletool-all-1.18.3.jar'
.\build.ps1 -Project D:\work\myapp -Aab
```

Without it, `-Aab` stops with a message naming the download. The JDK is the one the build
already found for `javac` (`JAVA_HOME`, or Android Studio's `jbr`). `java` and `jarsigner` come
from the same folder.

### 5.3 What the bundle is

The bundle is the APK's content laid out as bundletool's base module. The manifest and
resource table are linked again in protobuf form (`aapt2 link --proto-format`). The rest is
`dex/`, `lib/<abi>/` and `assets/`. `tools/android/BundleConfig.json` keeps what the APK does:

```json
{
  "optimizations": {
    "uncompressNativeLibraries": { "enabled": false },
    "splitsConfig": { "splitDimension": [ { "value": "ABI" },
                                          { "value": "SCREEN_DENSITY", "negate": true },
                                          { "value": "LANGUAGE", "negate": true } ] }
  },
  "compression": { "uncompressedGlob": [ "assets/**.ttf", "assets/**.otf", "assets/**.ttc" ] }
}
```

- native libraries stay **compressed**, as in the APK (`extractNativeLibs="true"`). rdil chose
  the smallest download over page-aligned uncompressed libraries;
- fonts stay **stored**, because rdil maps a bundled font straight out of the APK
  (the host's asset mapping) and only an uncompressed entry allows that;
- the split is **by ABI only**. rdil's translations are compiled into `libmain.so`, not Android
  string resources, so a language split would have nothing to split. Density splits would only
  move the launcher icons.

Play Feature Delivery (dynamic feature modules), asset packs and in-app updates are **not
built**. A rdil bundle is a single base module.

### 5.4 Trying the bundle before Play does

`bundletool validate` checks the structure. `verify.ps1` runs it:

```powershell
java -jar $env:BUNDLETOOL_JAR validate --bundle=out\myapp.aab
```

To install the bundle the way Play would serve it, build a set of APKs from it and install the
universal one:

```powershell
java -jar $env:BUNDLETOOL_JAR build-apks --bundle=out\myapp.aab --output=out\myapp.apks `
     --mode=universal --ks=keys\debug.keystore --ks-pass=pass:android --ks-key-alias=androiddebugkey
# out\myapp.apks is a zip; universal.apk inside it installs with adb
```

Use `--connected-device` instead of `--mode=universal` (and `install-apks`) to get exactly the
split APKs a given phone would receive.

### 5.5 32-bit phones: `-Armv7`

The default build is arm64-v8a only, which Play accepts on its own. Old 32-bit phones (and
32-bit-only Android Go devices) need an armeabi-v7a lane:

```powershell
.\build.ps1 -Project D:\work\myapp -Aab -Armv7
```

This compiles the project a second time with the NDK, into `build\armeabi-v7a-<app>\`. That
`libmain.so` goes into both the APK and the bundle, and its unstripped copy into the symbols
zip. The APK grows by roughly the size of one more compressed `libmain.so`. In the bundle, Play
serves each phone one lane.

`-Abi x86_64` builds a single x86_64 lane for an emulator. There is no x86_64 lane *beside*
arm64 in one APK or bundle; that was a deliberate choice when the bundle was built.

An app that always ships both lanes says so once, in an `AndroidManifest.json` beside its
`AndroidManifest.xml`, and then every build of it carries them without the switch:

```json
{ "abis": ["arm64-v8a", "armeabi-v7a"] }
```

`-Abi` on the command line replaces that list for one build.

---

## 6. Android: the manifest you ship

The manifest is yours, and rdil never rewrites it. `build.ps1` reads the package and the label
from it, and *adds* to a copy what the app's features need (below). A release is a good moment
to read it line by line.

### 6.1 The package name is forever

`package="com.example.dil.shipdemo"` is the app's id on the device and in every store. It cannot
change after the first public release. A new package is a new app, and its users start from
nothing. `com.example.*` is rejected by Play: pick a reverse-DNS name you control.

### 6.2 The launcher icon

Android takes the icon from `res/`, compiled with `aapt2`. A project with a `res\` folder has it
compiled and linked automatically. Point the manifest at it:

```xml
<application
    android:label="Ship demo"
    android:icon="@mipmap/ic_launcher"
    ...>
```

shipdemo uses `samples/calculator`'s icon set (made by DIL's `tools/calculator/make-icon.py`), which is
the shape Android expects since 8.0:

```
res/
  mipmap-anydpi-v26/ic_launcher.xml        <adaptive-icon> with a background and a foreground
  mipmap-mdpi/ic_launcher.webp             48 px, for Android 7 and older
  mipmap-mdpi/ic_launcher_adaptive_back.webp
  mipmap-mdpi/ic_launcher_adaptive_fore.webp
  mipmap-hdpi/...   mipmap-xhdpi/...   mipmap-xxhdpi/...   mipmap-xxxhdpi/...
```

```xml
<!-- res/mipmap-anydpi-v26/ic_launcher.xml -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
  <background android:drawable="@mipmap/ic_launcher_adaptive_back"/>
  <foreground android:drawable="@mipmap/ic_launcher_adaptive_fore"/>
</adaptive-icon>
```

`aapt2 dump badging out\shipdemo.apk` prints the icon Android will use
(`application-icon-640:'res/mipmap-anydpi-v26/ic_launcher.xml'`). A manifest with no
`android:icon` gets the system's generic one. Play also wants a 512×512 PNG for the store
listing, which you upload separately.

The **desktop manifests reuse `res/mipmap-xxxhdpi/ic_launcher.png`** when they name no icon
(Linux, macOS, iOS), so a PNG there serves every platform. shipdemo's icons are `.webp`, so its
`WindowsManifest.json` names `icon-256.png` explicitly.

### 6.3 Permissions: only what you use

The template (`samples/blank`) declares `INTERNET` and `ACCESS_NETWORK_STATE`, because
`rdil_net` needs them. **Delete both if the app makes no request.** Play's review, and users,
look at every permission.

Many permissions are **added for you**. Each feature that needs Android components
(`notifications`, `background_work`, `downloads`, `push`, `alarms`, `file_provider`, `links`,
`share_in`, `bluetooth`, ...) lists the services, receivers, providers and permissions it needs.
`build.ps1` merges them into a copy, `build\<abi>-<app>\gen\AndroidManifest.merged.xml`
(it prints `manifest merged with N fragment(s)`). **Read that file before a release**: it is the
manifest Play will see. What each flag adds, and the runtime prompts that go with it, is in
[`TARGETS.md`](TARGETS.md) and in the reference's "Notifications and background work" and
"Bluetooth" sections.

Some merged permissions trigger **Play policy declarations** in Play Console:
`SCHEDULE_EXACT_ALARM` / `USE_EXACT_ALARM` (`ALARMS`), the full-screen intent and foreground-service
types (`ALARMS`, `BACKGROUND_WORK`), and any location permission. Expect to fill in a form for each.
For Bluetooth, check what the merged manifest says about location (`neverForLocation`) before you
answer the Data safety form.

### 6.4 The rest of `<application>`

| attribute | template value | think about it because |
| --- | --- | --- |
| `android:hasCode` | `false` | a rdil app ships no Java unless a flag asks for some. The build warns if a flag added a `classes.dex` and the manifest still says `false`; the merge sets it to `true` |
| `android:extractNativeLibs` | `true` | keeps `libmain.so` compressed in the APK (smaller download); leave it |
| `android:allowBackup` | `false` | Android's auto-backup would copy the app's internal files, including rdil's settings store, to the user's Google account. `false` is the safe default. Turn it on only after deciding what *should* be restored on a new phone (a backup of a database pinned to device-specific secrets restores into a broken state) |
| `android:exported` on the activity | `true` | required for the launcher activity since Android 12 |
| `android:configChanges` | a long list | without `locale` and `layoutDirection`, a language change restarts the activity. With them, rdil follows the new language live (section 13). Without `uiMode`, dark mode switching restarts it |
| `android:theme` | `@android:style/Theme.NoTitleBar.Fullscreen` | rdil draws everything. The theme only matters for the instant before the first frame |

### 6.5 What the features change at build time

A short map, so nothing in the APK is a surprise:

| flag | adds to the APK |
| --- | --- |
| `SQL`, `QUERIES` | SQLite inside `libmain.so` (~490 KB), unless `SQLITE system` |
| `PDFIUM` | `libpdfium.so` beside `libmain.so` (several MB) |
| `AUDIO` (and its codecs) | the mixer and the decoders and encoders named |
| `notifications`, `background_work`, `downloads`, `push`, `alarms`, `file_provider`, `result_activity` | a small `classes.dex` and the manifest entries above; `push` also Firebase's AARs |
| `ASSETS <dir>`, `FONTS`, literal `source:` pictures | files under `assets/` |
| `ICONS <dir>` | SVG paths compiled into `libmain.so` |

---

## 7. Android: target SDK, 64-bit, 16 KB pages, code shrinking

### 7.1 targetSdk: newest installed, unless you pin it

By default `build.ps1` sets `targetSdkVersion` to the **highest numbered platform installed**
under `$ANDROID_SDK_ROOT\platforms\` (named previews like `android-Baklava` are skipped). Pin it
instead, in the project or on the command line (the command line wins):

```toml
[package.metadata.rdil]
target_sdk = 35
```

```powershell
.\build.ps1 -Project D:\work\myapp -TargetSdk 35
```

The build prints what it used, and says so when it is a pin:

```
targetSdk   35   (pinned; newest installed android-36)   jar ...\platforms\android-35\android.jar
```

aapt2 links against the pinned platform's `android.jar` when it is installed, and against the
newest one otherwise (a newer jar knows every attribute an older level does). A pin above the
newest installed platform, or below `minSdk`, stops the build with the `sdkmanager` line to run.

- **To meet Play's target-API requirement**, which rises every year, raise the pin (or, without
  one, install the platform with the SDK Manager). Check the requirement in Play Console before
  each release.
- **To keep a release reproducible**, pin it: without a pin, a new `android-37` on one machine
  changes that machine's APK. Check with
  `aapt2 dump badging out\<app>.apk | findstr targetSdkVersion`.
- Raising targetSdk changes platform behaviour (edge-to-edge, foreground-service rules,
  notification permission, ...). rdil handles what it knows about. Test a release on the newest
  Android after any SDK update.

`minSdk` is 24 (Android 7.0) unless you pass `-MinSdk <n>` (`--min-sdk`). Raising it is safe.
Lowering it below 24 is untested: the APK is signed v2-only, which Android 7.0 is the first to accept
without v1, and rdil's own minimum is 24 throughout.

### 7.2 64-bit

Play requires a 64-bit lane in every app with native code. The default lane is arm64-v8a, so
every rdil build already satisfies it. `-Armv7` adds 32-bit *beside* it, never instead.

### 7.3 16 KB memory pages

Android 15 and later devices may use 16 KB pages, and Play requires apps with native code to
support them. rdil links `libmain.so` with `-z max-page-size=16384`, and `libmain.so` is stored
compressed (extracted at install), so alignment inside the APK does not matter. Nothing to do. A
**`SHARED_LIBS`** prebuilt you add yourself must be built 16 KB-aligned too. Check with
`llvm-readelf -l lib.so` (the `LOAD` segments' `Align` must be `0x4000` or more).

### 7.4 Code shrinking: there is no R8 step, and nothing needs one

A Gradle app runs R8/ProGuard to shrink and obfuscate its Java and Kotlin. A rdil app has almost
no Java:

- the **input-method bridge** and similar helpers are compiled with `javac`/`d8` at build time
  and **embedded inside `libmain.so`**, then loaded from memory at start. They are not in a
  `classes.dex`;
- classes the system must instantiate from the manifest (a `FileProvider`, a `JobService`, a
  receiver) go into a small `classes.dex`, built by `d8 --release`. They are rdil's own few
  classes, with nothing to strip and nothing worth hiding;
- with `PUSH`, Firebase's library code is dexed as it comes in its AARs, also without R8.

So there is no `mapping.txt` to upload. What Play needs from you instead is the **native debug
symbols** zip (section 14). The code is already shrunk by the compiler and the linker: `opt-level = "z"`, LTO,
`--gc-sections`, `--icf=all`, hidden visibility and a version script that exports only
`ANativeActivity_onCreate`.

---

## 8. The size budget

rdil is built to be small, so a release is a good moment to check that it still is.
`docs/SIZES.md` has the table for every in-tree app on every platform. For orientation:

| app | APK | what is in it |
| --- | --- | --- |
| `blank` | 256 KB | a window, a label, a button |
| shipdemo | 399 KB | blank + adaptive launcher icons (~90 KB of `.webp`) + two catalogs |
| `notes` | 356 KB | a list, editing, persistence |
| `qry` / `sql` | ~600 KB | + SQLite (~490 KB of it) |
| `an app` | 930 KB | a full Material an app with settings and SQL |
| `an app` | 2.9 MB | BLE hardware, SQL, REST, custom graphs |
| `an app` | 5.0 MB | + PDFium |

### 8.1 Where the bytes went

```powershell
.\tools\size-report.ps1 -Sample demo                         # the last Android build of samples\demo
.\tools\size-report.ps1 -So <libmain.so> -Apk out\myapp.apk -Top 40
```

It reads the **unstripped** `libmain.so` from the build directory (which keeps one for exactly
this) and prints the ELF sections, a table of bytes per rdil feature (runtime file, generated
screen, renderer, host, Rust's std), the largest symbols, and the APK's entries.

### 8.2 Watching it between releases

Keep each release's unstripped `libmain.so` (you are archiving it anyway, section 14), and
compare:

```powershell
.\tools\size-report.ps1 -So <libmain.so> `
                        -Baseline D:\releases\myapp\1.2.2\arm64-v8a\libmain.so
```

The feature table then shows before, after and the difference. A jump of tens of KB is
usually one new feature or one new control family on a screen.

### 8.3 The big levers

- **`SQL` / `QUERIES`**: ~490 KB for the bundled SQLite. `SQLITE system` uses the phone's own
  through JNI (Android 9+ only) and costs almost nothing. See `docs/qry/11-sqlite-and-android.md`.
- **`PDFIUM`**: several MB. Ship it only in the app that reads PDFs.
- **Fonts**: a packed font is stored uncompressed, so it costs its full size. Pack only the
  weights you use. Phones already have Roboto.
- **Pictures**: a literal `source:` picture is embedded *and* packed. Prefer SVG icons (`ICONS`)
  for anything that is a glyph.
- **Launcher icons**: `.webp` mipmaps are a fraction of `.png` ones.
- **Windows**: `.\tools\size-report.ps1 -Windows` lists the exes' sizes beside the APKs.

---

## 9. Windows

### 9.1 The build

```powershell
.\build.ps1 -Project D:\work\myapp -Platform windows          # rustc and lld-link
.\build.ps1 -Project D:\work\myapp -Platform windows -Run     # ...and start it
```

It needs Rust's toolchain and Visual Studio's linker and Windows SDK
([BUILD_ENVIRONMENT.md](BUILD_ENVIRONMENT.md)). The result:

```
out\<app>-win64\<id>.exe        one executable: the C runtime linked in statically,
                                the assets inside it (RCDATA "DILASSETS"), the icon,
                                the version resource and the application manifest
out\<app>-win64\pdfium.dll      only for an app with the pdfium feature
out\<app>-win64.zip             the folder, zipped (only with -Zip)
```

An empty app's exe is about 870 KB ([SIZES.md](../SIZES.md)). Nothing needs installing beside it: no
Visual C++ redistributable (the `hybrid_crt` feature links the C runtime in), no .NET, no DLLs of rdil's own. It runs on Windows 10 and 11 (x64), on
Direct3D 11, with WARP when there is no GPU.

### 9.2 `WindowsManifest.json`

```json
{
  "name": "Ship demo",
  "id": "shipdemo",
  "publisher": "Example",
  "description": "The release checklist of docs/RELEASE.md",
  "icon": "icon-256.png",
  "single_instance": true,
  "min_size": [320, 400],
  "default_size": [480, 720]
}
```

| key | used for | release note |
| --- | --- | --- |
| `name` | the title bar; the version resource's `ProductName` | |
| `id` | the exe's file name **and the data folder `%LOCALAPPDATA%\<id>`** | treat it like the Android package: changing it orphans every user's settings and databases |
| `publisher`, `description` | `CompanyName`, `FileDescription` | shown in Properties > Details and by SmartScreen; Task Manager shows `FileDescription` as the app's name, so make `description` the display name |
| `icon` | a `.png` (rdilc makes the `.ico` with `--png-to-ico`) or an `.ico` | 256×256 is the largest size Windows shows |
| `single_instance` | a second launch hands its command line to the first window | |
| `min_size`, `default_size` | `[w, h]` in dp | |
| `file_associations` | `[{"extension": ".epub", "name": "EPUB book", "mime": "..."}]`, registered under `HKCU` on first run | `<id>.exe --unregister` removes them |

An unknown key is a build error, so a typo is caught.

The **application manifest** embedded in the exe is generated, not yours to edit. It declares
PerMonitorV2 DPI awareness, Common Controls v6, UTF-8 as the active code page, long paths,
Windows 10+, and `asInvoker` (no elevation, ever).

### 9.3 Signing the exe

An unsigned exe downloaded from the web gets SmartScreen's "Windows protected your PC" until it
builds up reputation. A code-signing certificate (OV or EV) shortens or removes that.
`build.ps1` can sign:

```powershell
.\build.ps1 -Platform windows -Project D:\work\myapp `
    -SignCert D:\secure\codesign.pfx -SignPassword (Read-Host 'pfx password')
```

It runs `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256` on the exe
before zipping it. The timestamp keeps the signature valid after the certificate expires.
signtool takes the `.pfx` password on its command line (`/p`); in CI, run the build with
command echo off. An EV certificate on a hardware token or a cloud HSM (Azure Trusted Signing
and the like) is not a `.pfx`. Sign the exe in `out\<app>-win64\` yourself with the vendor's
tool, *then* zip it again.

### 9.4 Installers

rdil builds a **portable app**: a folder or a zip that runs where it is unpacked. No installer is
built. That is often enough for a utility. When users expect Start-menu entries and an
uninstaller, wrap the folder with any installer tool:

- **Inno Setup** or **WiX**: copy `<id>.exe` (and `pdfium.dll`) to `{localappdata}\Programs\<id>`
  or `{pf}\<id>`, and add a Start-menu shortcut. In the uninstaller, run `<id>.exe --unregister`
  **before** deleting the files, so the file associations and URL schemes the app registered
  under `HKCU` go with it. Decide whether to delete `%LOCALAPPDATA%\<id>` (the user's data). Most
  apps leave it, or ask.
- **winget**: point a manifest at the signed zip or installer.
- **MSIX / the Microsoft Store**: not supported. rdil registers associations itself in `HKCU`,
  which a packaged app may not do, and its camera path is the unpackaged one. Expect work there.

Sign the installer too, not only the exe.

### 9.5 What the app writes where

`%LOCALAPPDATA%\<id>\files` and `\cache` (`rdil_ui::screen::platform::files_dir()` / `cache_dir()`); the
settings store; with `--log`, `logs\` under it; and in `HKCU`, the associations and URL schemes.
The window remembers its size and place. An uninstaller, and a support person, need this list.

---

## 10. Linux

### 10.1 The build

On a Linux machine (or WSL) with clang, lld, cmake, ninja and `squashfs-tools`
(`tools/linux/bootstrap.sh` says what is missing):

```bash
./build.sh --platform linux --project ~/work/myapp                 # this machine's arch
./build.sh --platform linux --arch aarch64 --project ~/work/myapp  # cross, for ARM64
./build.sh --platform linux --no-appimage --project ~/work/myapp   # stop at the folder
```

The first build makes a **Debian 11 sysroot** (`tools/linux/make-sysroot.py`, no root needed) and
links against it. The result needs only glibc 2.31 and runs on any glibc distribution from 2020
on. `tools/linux/check-glibc.sh` fails the build if a newer symbol slips in. Wayland, X11, EGL,
fontconfig, D-Bus and the rest are opened at run time, and a missing one turns its feature off
with a log line rather than stopping the app. It does **not** run on musl distributions (Alpine)
without a glibc compatibility layer.

```
out/<app>-linux-<arch>/
    <id>                the binary (stripped; the build dir keeps the symbolised one)
    dil.assets          the assets, memory-mapped whole
    libpdfium.so        only with PDFIUM (rpath $ORIGIN)
    <id>.desktop        the desktop entry
    <id>.png, icons/hicolor/<n>x<n>/apps/<id>.png
out/<Name>-<arch>.AppImage
```

### 10.2 The AppImage

`tools/linux/make-appimage.sh` wraps the folder as a type-2 AppImage. It uses a static runtime,
pinned by SHA-256 in `tools/linux/appimage-runtime.sha256` and downloaded once into
`~/.cache/dil/appimage/`. That runtime needs no `libfuse2` on the user's machine, and
`--appimage-extract-and-run` works with no FUSE at all. One file, `chmod +x`, double-click: that
is the distribution format rdil supports out of the box.

The AppImage is not signed. If you publish it, publish a SHA-256 (or a detached GPG signature)
beside it.

### 10.3 `LinuxManifest.json`

```json
{
  "name": "Ship demo",
  "id": "com.example.ShipDemo",
  "description": "The release checklist of docs/RELEASE.md",
  "categories": "Utility;",
  "min_size": [320, 400],
  "default_size": [480, 720]
}
```

| key | used for |
| --- | --- |
| `id` | **reverse-DNS**: the Wayland `app_id`, the `.desktop` file name, the D-Bus name, `$XDG_DATA_HOME/<id>`. As permanent as the Android package |
| `name`, `description`, `comment`, `keywords` | the window title, `.desktop` `Name`, `Comment`, `Keywords` |
| `icon` | a PNG of at least 16 px; else `res/mipmap-xxxhdpi/ic_launcher.png`; else rdil's |
| `categories` | `.desktop` `Categories` (default `Utility;`) |
| `mime_types`, `file_associations` | `MimeType=` |
| `single_instance` | a second launch hands its files to the first over D-Bus |
| `min_size`, `default_size` | `[w, h]` in dp |

Without a `LinuxManifest.json` the build uses defaults (`org.dil.<dir>`) and says so.
DIL's `tools/linux/make-manifests.py` writes one from the `WindowsManifest.json`. Do that before a
first release, because the default id is not one you want to keep forever.

### 10.4 Other formats

There is no `.deb`, `.rpm`, Flatpak or Snap. The folder is the input for any of them:

- **a `.deb`/`.rpm`**: put the folder under `/opt/<id>/`, the `.desktop` file in
  `/usr/share/applications/` (with `Exec=/opt/<id>/<id>`), and the icons under
  `/usr/share/icons/hicolor/`. `nfpm` or `fpm` turn that into a package;
- **Flatpak**: the binary only needs the runtime's glibc, and the D-Bus portals rdil already
  uses (FileChooser, OpenURI, Settings, Secret) are the ones Flatpak expects. Not tried;
- **a plain user install**: copy the folder to `~/.local/opt/<id>/`, and the `.desktop` file
  (fix its `Exec=`) to `~/.local/share/applications/`.

---

## 11. macOS

> Built and documented in the reference ("Building on and for macOS"). **This guide's
> verification ran on Windows only.** The commands below are read from
> `tools/macos/build-macos.sh` and were not run for this guide. Developer ID signing and
> notarization need an Apple Developer account, which the repository's own runs may not have
> exercised.

### 11.1 The build

On a Mac with Xcode (or its command-line tools) and Rust's toolchain:

```bash
./build.sh --platform macos --project ~/work/myapp                     # universal, ad hoc signed
./build.sh --platform macos --mac-arch arm64 --project ~/work/myapp    # one slice, faster
./build.sh --platform macos --no-zip --run --project ~/work/myapp      # stop at the .app and start it
```

The result is `out/<app>-macos/<App>.app`: one universal executable (arm64 + x86_64, macOS 12+),
`Contents/Resources/dil.assets`, `AppIcon.icns` (made by the build from the manifest's
PNG; give it 1024 px), and `Contents/Frameworks/libpdfium.dylib` for `PDFIUM`. Next to it is
`out/<app>-macos.zip`, packed with `ditto` so the signature survives.

### 11.2 `MacManifest.json`

The keys that matter for a release:

| key | release note |
| --- | --- |
| `bundle_id` (default: `id`) | `CFBundleIdentifier`, the data folder `~/Library/Application Support/<bundle id>`, the Keychain service. Permanent |
| `icon` | 1024×1024 PNG |
| `category` | `LSApplicationCategoryType`, e.g. `public.app-category.productivity` |
| `copyright` | `NSHumanReadableCopyright` |
| `usage` | `{ "camera": "...", "microphone": "...", "bluetooth": "..." }`: the sentence each permission prompt shows. **Also decides the hardened runtime's entitlements**: a signed build gets exactly the entitlements its usages need |
| `allow_http` | turns off App Transport Security's https-only rule. Avoid it if you can |
| `file_associations` | `CFBundleDocumentTypes`, with `uti` and `role` |

DIL's `tools/linux/make-manifests.py --mac` writes a starting point from the `LinuxManifest.json` and
`AndroidManifest.xml`.

### 11.3 Signing and notarization

| how you build | what users see |
| --- | --- |
| default: **ad hoc** signature | runs on your Mac. Downloaded elsewhere, Gatekeeper quarantines it: right-click > Open the first time, or `xattr -d com.apple.quarantine <App>.app` |
| `--sign "Developer ID Application: You (TEAMID)"` | signed with the hardened runtime and the manifest's entitlements; still warned about until notarized |
| `--sign ... --notarize <profile>` | **opens with no warning**: submitted to Apple's notary service, and the ticket stapled into the `.app` |

```bash
# once: store the notary credentials in the keychain under a profile name
xcrun notarytool store-credentials myprofile --apple-id you@example.com --team-id TEAMID

./build.sh --platform macos --sign "Developer ID Application: You (TEAMID)" \
           --notarize myprofile --project ~/work/myapp
```

The script signs the libraries beside the program first, then the bundle; verifies with
`codesign --verify --deep --strict`; submits a zip with `notarytool submit --wait`; staples; and
then zips, so the zip you publish carries the stapled ticket. (`--notarize` is new on
2026-12-29, written without a Mac: not run yet.)

`--dmg` also makes `out/<app>-macos.dmg` (`tools/macos/make-dmg.sh`): the `.app` beside a link
to `/Applications`, compressed. With `--sign` the image is signed, and with `--notarize` it is
submitted and stapled too, after the `.app` inside it. It is made with `hdiutil` alone, so it
has no window background and no icon layout.

### 11.4 The Mac App Store

> Written on 2026-12-29 from Apple's documentation, on a machine with no Mac. **Not run yet**:
> treat the first build as a test of the script.

```bash
./build.sh --platform macos --store \
           --sign "Apple Distribution: You (TEAMID)" \
           --installer-sign "3rd Party Mac Developer Installer: You (TEAMID)" \
           --profile ~/secure/MyApp_MacAppStore.provisionprofile \
           --no-encryption --project ~/work/myapp
# -> out/myapp-macos-store.pkg
```

`--store` replaces the Developer ID path (it refuses `--notarize` and `--dmg`: the store
notarizes for itself). After the build, `tools/macos/store-macos.sh` does what Xcode's archive
and export would:

| step | what |
| --- | --- |
| Info.plist | adds the `DT*` keys that name the SDK and Xcode that built it, and `CFBundleSupportedPlatforms`; checks the version, category, minimum system and icon are there |
| entitlements | the build's own, where it has any (push), plus `com.apple.security.app-sandbox`, the sandbox switches, and the profile's application and team identifiers |
| profile | embedded as `Contents/embedded.provisionprofile` |
| signature | every library and helper inside, then the bundle, with the distribution identity |
| package | `productbuild --component <App>.app /Applications`, signed with the installer identity |

You need, from the Apple Developer account: an **Apple Distribution** certificate, a **Mac
Installer Distribution** certificate (it shows in the keychain as "3rd Party Mac Developer
Installer"), an App ID for the `bundle_id`, and a **Mac App Store** provisioning profile for it.
`security find-identity -v` lists the identities by the names `--sign` takes.

**The sandbox is the part that changes your app.** A store app runs in the App Sandbox:

- `files_dir()` and `cache_dir()` land in `~/Library/Containers/<bundle id>/`. A user moving
  from your Developer ID build to the store build starts with empty data.
- It reads and writes outside its container only what the person picked in a file dialog or
  dropped on it. A path kept from an earlier run does not open again (that needs a
  security-scoped bookmark, which rdil does not keep).
- `--sandbox` lists what else it may do, as the end of each `com.apple.security.` name:
  the default is `network.client,files.user-selected.read-write`. Add `network.server` for an
  app that listens, `files.downloads.read-write` for the Downloads folder, `print`,
  `device.camera`, `device.microphone`, `device.bluetooth` for the devices it uses; say
  `--sandbox none` for an app that does none of it. App Review asks about switches an app does
  not need.
- An app that starts other programs, installs a login item or sends Apple Events to other apps
  cannot do so from the sandbox as it does outside it. None of rdil's modules has been tried
  in the sandbox: run the signed `.app` from `out/` and use every feature before you upload.

`--no-encryption` writes `ITSAppUsesNonExemptEncryption` = false, which is right for an app
whose only encryption is the system's (HTTPS, the Keychain); without it App Store Connect asks
at every upload. An app doing its own encryption says `--encryption` and answers the export
questions.

`--validate --api-key <ID> --api-issuer <UUID>` has App Store Connect check the package, and
`--upload` sends it (`xcrun altool`); the key's `AuthKey_<ID>.p8` goes in
`~/.appstoreconnect/private_keys/`. Nothing is uploaded without `--upload`. Or drag the `.pkg`
into Apple's Transporter app. The build then appears under TestFlight.

---

## 12. iOS and iPadOS

> Read from DIL's `tools/ios/build-ios.sh` and the reference. **Not verified by this guide.**

```bash
# iOS: DIL's build.sh --platform ios; rdil's iOS host is not built yet.
```

What exists is **development distribution**: an `.app` and an `.ipa` (`Payload/<App>.app`,
zipped) signed with an Apple Development identity and a *development* provisioning profile. That
covers your devices and the ones registered in the profile. A free Personal Team's profiles
expire after seven days.

What does **not** exist: App Store and TestFlight builds (a distribution identity, an App Store
profile, export compliance, upload through Transporter or `altool`), Ad Hoc distribution
profiles as a tested path, push, and multiple scenes. The pieces a store build needs are mostly
in place: the privacy manifest `PrivacyInfo.xcprivacy` is generated, usage strings are enforced
(the build **fails** when the Android manifest uses the camera, microphone or Bluetooth and
`IosManifest.json` has no `usage` sentence for it, because iOS would end the app on first use),
and icons are made with `sips`. Re-signing the device `.app` with a distribution identity and
profile and uploading it is the missing step, and it is untested.

---

## 13. Shipping translations

rdil's own i18n compiles each language's `.po` file into the app. A language costs its strings
and nothing else, and needs no runtime file. The reference's "Translations" section covers the
API. This section is the release workflow.

### 13.1 Extract, translate, compile

```powershell
# 1. Every literal dTr()/dTranslate() in the screens, as a gettext template: DIL's
#    extractor (rdilc has none yet) reads the same .dil files
..\build\dilc\bin\dilc.exe --extract-strings i18n\shipdemo.pot shipdemo.dil
```

```po
#: tools/docs-guides/release/shipdemo/shipdemo.dil:22
msgid "Ship demo"
msgstr ""

#: tools/docs-guides/release/shipdemo/shipdemo.dil:33
msgid "Hello from DIL"
msgstr ""
```

2. Copy it to `fr.po`, `pt_BR.po`, ... and translate with any `.po` editor (Poedit, Lokalize,
   Weblate, a translator's own tool). Set the `Plural-Forms` header.
3. Name them in `translations` in `[package.metadata.rdil]`, with the `translations` feature, which is exactly what shipdemo's `Cargo.toml`
   does:

```toml
# Cargo.toml
[features]
default = ["translations"]
translations = ["rdil/translations"]

[package.metadata.rdil]
translations = ["i18n/fr.po", "i18n/pt_BR.po"]
```

Each `.po` becomes a Rust catalog module in the build's output (`rdilc --compile-catalog`), compiled into
the app on every platform; the preview does not get them and shows the source text. The stem
**is the language tag**: `fr.po` is
`fr`, `pt_BR.po` is `pt-BR` (an underscore reads as a hyphen). Each catalog registers itself when
the program starts. Nothing in `main.rs` names it.

### 13.2 What the user gets

With a catalog built in, the app **follows the system language without any code**: Android's
locale list, Windows' preferred UI languages, Apple's preferred languages, `$LANGUAGE`/`$LANG`
on Linux. It picks the best match (`de-CH` → `de`, `pt-PT` → `pt-BR`), and the source language
counts as shipped. On Android, live switching needs `locale` (and `layoutDirection` for
right-to-left) in the activity's `configChanges`. shipdemo's manifest has both. Without them,
Android restarts the activity and the language is picked up then.

### 13.3 Before a release

- **Re-extract and merge.** `msgmerge -U fr.po shipdemo.pot` (gettext) brings each `.po` up to
  date with new and changed strings. An entry left untranslated falls back to the source text,
  so a missing translation is never an empty label, but it is English in a French app.
- **Interpolated and handler strings are not extracted.** `--extract-strings` lists literal
  `dTr("...")` in bindings and property values. A `dTr` inside a handler or function works at
  run time but is not listed, and neither is one whose text interpolates a value
  (`dTr("Tapped {app.taps} times")`). Add those entries to the `.po` by hand, or restructure
  (`dTr("%n tap(s)", "", app.taps)` for counts).
- **Check right-to-left** if you ship Arabic, Hebrew, Persian or Urdu: the screens mirror. Look
  at every one.
- **Text shaping**: Arabic joining, Indic scripts and emoji sequences need the `text_shaping`
  feature (and `text_bidi`). See "Complex text" in the reference.
- **Store listings** are translated separately, in Play Console and the other stores.

Apps that carry their own translation tables (the converted apps' `translations_*.cpp`) use
`rdil_text::dyntr` instead. Nothing is compiled from `.po` there. The tables are Rust sources like any
other.

---

## 14. Crashes and diagnostics in a release

A release build is stripped and optimised. When it crashes on a user's phone, what you have is
a stack of addresses. Turning them back into function names needs files from **the exact build
that shipped**. Collect them at build time, or they are gone.

### 14.1 What to archive with every release

| target | keep | why |
| --- | --- | --- |
| Android | `build\<abi>-<app>\libmain.so` (unstripped) for every lane; `out\<app>-native-debug-symbols.zip` | symbolising tombstones and Play's crash reports |
| Windows | the exe you shipped, and a PDB if you built one (14.4) | the crash log's `module + offset` lines |
| macOS / iOS | the build directory's unstripped executable (before `strip -x`) | `atos` |
| Linux | `build/linux-<arch>-<app>/<id>` (unstripped) | `llvm-symbolizer` / `addr2line` |
| all | the commit hash, `rdilc --version`, and the toolchain versions | rebuilding is **not** a substitute: a different compiler or SDK produces different addresses |

### 14.2 Logging

`rdil_core::log` (`info`, `warning`, `error`, `debug`) is rdil's log. It writes to logcat on Android (under the
tag you give) and to stderr on the desktop. It stays on in release builds, so keep it useful and
quiet:

```rust
rdil_core::log::info("myapp", &format!("sync done: {count} notes"));
rdil_core::log::warning("myapp", &format!("profile {name} has no curve"));
rdil_core::log::error("myapp", &format!("database open failed: {why}"));
```

- never log secrets, tokens, or personal data. Logcat is readable over USB, and a user's bug
  report includes it;
- rdil's own warnings go to the same log. A release that prints warnings on every frame is
  telling you something;
- `rdil_core::log::set_hook()` lets an app keep the last N lines in memory and attach them to a
  "Report a problem" e-mail. rdil installs no hook in a release, so a line costs only its print.

Where the log ends up on each platform:

| platform | where | how to get it |
| --- | --- | --- |
| Android | logcat | `adb logcat -s myapp:* DIL:*`; a user can attach a bug report |
| Windows | nowhere by default (a GUI exe has no console) | start with `--log`: `%LOCALAPPDATA%\<id>\logs\`. `--console` attaches one |
| Linux | stderr | `--log`: `$XDG_STATE_HOME/<id>/logs` |
| macOS / iOS | the unified log, subsystem = the bundle id | Console.app, `log stream --predicate 'subsystem == "<bundle id>"'`; `--log` adds `~/Library/Logs/<bundle id>` |

### 14.3 Android: tombstones, ndk-stack, and Play

A native crash on Android writes a **tombstone** and prints it to logcat (`*** *** ***` and a
`backtrace:` of `pc` offsets in `libmain.so`). To symbolise one you have, use the unstripped
library from the build directory:

```powershell
adb logcat -d > crash.txt
& "$env:ANDROID_SDK_ROOT\ndk\<version>\ndk-stack.cmd" -sym build\arm64-v8a-myapp -dump crash.txt
```

`ndk-stack` finds `libmain.so` in that folder and prints file:line for each frame. The release
build is compiled with debug info, which the strip step removes only from the copy in the APK.

**Play Console** collects crashes from users (Android vitals). To see function names there,
upload `out\<app>-native-debug-symbols.zip` with each release (App bundle explorer > the
version > Downloads > Native debug symbols). It holds each lane's unstripped `libmain.so` as
`<abi>/libmain.so`, which is the layout Play wants.

Play and most symbolication tools match an uploaded symbol file to a crash *by build id*.
Release and debug builds alike link with `-Wl,--build-id=sha1`, so `llvm-readelf -n` on either
`libmain.so` shows a `.note.gnu.build-id` (sha1 of the output: the same sources link to the same
id), and the stripped copy in the APK carries the same note as the unstripped one in the symbols
zip. (Before 2026-10-19 release builds said `--build-id=none`; a symbols zip from such a build
cannot be matched, so symbolise those crashes by hand with `ndk-stack`.)

Release builds also omit frame pointers and unwind tables (`-fomit-frame-pointer`,
`-fno-unwind-tables`), so a backtrace from deep inside rdil can stop early. When a crash cannot
be explained from its tombstone, reproduce it with a `-Debug` build.

### 14.4 Windows

A release exe aborts on a panic. With the `panic_messages` feature the message (and where it
was raised) goes **to the log** first; the log only goes to a file when the app was started with
`--log`, so ask users who can reproduce a crash to run `<id>.exe --log` once. DIL's release exe
also writes the faulting address and the stack of a crash; rdil's Windows host has no such
filter yet.

To turn an address into a function you need a PDB from *that* link. Release builds write none:
```powershell
# A release exe carries no symbols (strip, debug = false); a -Debug build keeps its PDB beside
# the exe in out\<app>-win64-debug\. DIL's DIL_WINDOWS_SYMBOLS (a PDB for the release exe) has
# no rdil twin yet.
.\build.ps1 -Project D:\work\myapp -Platform windows -Debug
```

(This guide did not build with that option.) With the PDB beside the exe, WinDbg or Visual
Studio resolves the offsets: `ln shipdemo+0x1a2b3`.

### 14.5 macOS, iOS, Linux

- **macOS / iOS**: macOS's crash reporter writes `.ips` files (Console.app > Crash Reports).
  Symbolise with `atos -arch arm64 -o <unstripped executable> -l <load address> <addresses>`.
  For crashes to be symbolicated by Apple's tools automatically you would also need a dSYM,
  which the scripts do not produce.
- **Linux**: core dumps (`coredumpctl`), then `llvm-symbolizer --obj=<unstripped binary>
  <offsets>`, or `gdb <unstripped binary> core`.

---

## 15. Updating without losing data

Users judge an update by one thing: is everything still there? On every platform, an update
replaces the program and keeps the data folder. What the new version makes of the old data is
up to you.

### 15.1 What survives an update, and what does not

| | update (same id, same key) | uninstall |
| --- | --- | --- |
| Android | `files_dir()`, `cache_dir()`, the settings store, databases, `rdil_secret` entries | all of it erased (unless `allowBackup` restored some) |
| Windows | `%LOCALAPPDATA%\<id>\...` | the exe goes; the data folder stays unless the uninstaller deletes it |
| Linux | `$XDG_DATA_HOME/<id>`, `$XDG_CACHE_HOME/<id>` | stays |
| macOS / iOS | `~/Library/Application Support/<bundle id>` (iOS: the sandbox), the Keychain | macOS: stays; iOS: erased |

So the app's **id** (package, Windows `id`, Linux `id`, `bundle_id`) and, on Android and Apple,
its **signing identity** are what tie old data to the new program. Never change them in an
update.

### 15.2 `persist property`: the key is the name

A `persist property` is saved under `"<Component>.<property>"` (and `[<key>]` for one copy in a
repeated block). **Renaming the component or the property is a new key**: the next version
starts from the default, and the old value sits unread in the settings file.

```dil fragment
// 1.2: saved as "Settings.fontSize"
Settings : Page {
    persist property int fontSize: 16
}

// 1.3: renamed. Saved as "Settings.textSize". Every user's choice is lost...
Settings : Page {
    persist property int textSize: 16
}
```

...unless the new version carries the value across once, before `run()` builds the screen. That
is when persisted values are read. `rdil_ui::settings` is the store underneath:

```rust
// 1.3: "Settings.fontSize" became "Settings.textSize".
fn migrate_settings(cx: &mut rdil_ui::Cx) {
    use rdil_ui::settings::{get_int, set_int};
    const MISSING: i32 = -1;
    let old = get_int(cx, "Settings.fontSize", MISSING);
    if old != MISSING && get_int(cx, "Settings.textSize", MISSING) == MISSING {
        set_int(cx, "Settings.textSize", old);
    }
}

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(migrate_settings);     // the store is open: the host opened it before
        app.run::<main_screen::Main>()
    })
}
```

The same applies to:

- a property's **type**. The store is text, so treat any type change as a rename: migrate the
  value yourself, or accept the default. An enum is stored by its value's *name*, so reordering an
  enum is safe and renaming a value is not. A list or struct is stored as JSON text, so renaming a
  struct's field is a change of format too;
- the **`persist(key: ...)`** expression of a repeated block. Change what identifies a row and
  every row's state is lost;
- **`Navigator { persist: true }`**: the saved back stack names routes and arguments. A route
  renamed or removed in the new `.nav` makes that line unparseable, and it is skipped. An
  argument that no longer names anything (a deleted book) is the page's to handle, as an app's
  book page closes itself.

### 15.3 Settings you keep yourself

An app that writes its own keys with `rdil_ui::settings::set_*` should keep a **schema version
key** and migrate forward from it, once, at start:

```rust
fn migrate_settings(cx: &mut rdil_ui::Cx) {
    use rdil_ui::settings::{get_bool, get_int, set_int, set_string};
    let mut v = get_int(cx, "app.settingsVersion", 0);
    if v < 1 {
        // 1.0 -> 1.1: "units" was a bool (metric), now a string
        let metric = get_bool(cx, "units", true);
        set_string(cx, "unitSystem", if metric { "metric" } else { "imperial" });
        v = 1;
    }
    if v < 2 {
        // 1.1 -> 1.3: the persisted property was renamed (see above)
        // ...
        v = 2;
    }
    set_int(cx, "app.settingsVersion", v);
}
```

Each step runs once, in order, and never changes once released. A user who skips five releases
still walks the whole chain. Keys are never deleted (there is no `remove`), so an old key simply
stays unread.

### 15.4 SQL databases: migrations in the `.qry`

A database is where most user data lives, and `.qry` files make its evolution a build-time,
checked thing. In short (the full story is [`docs/qry/03-database-and-schema.md`](qry/03-database-and-schema.md)):

```qry
Database {
    id: notes
    Migration { version: 1; sql: "CREATE TABLE notes(id INTEGER PRIMARY KEY, text TEXT NOT NULL)" }
    Migration { version: 2; sql: "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0" }
    // 1.3 adds this one. Versions 1 and 2 are never edited again.
    Migration { version: 3; sql: "CREATE INDEX notes_pinned ON notes(pinned)" }
}
```

```rust
let outcome = crate::qry::notes::migrate(&mut db);   // runs only the migrations this file has not had
```

The release rules:

- **A released migration is frozen.** Users' files already ran it. Fix a mistake with a new
  migration, never by editing an old one.
- rdilc runs every migration at build time and checks every query against the result, so a
  migration that does not run, or a query that names a column the schema no longer has, is a
  **build** error, not a crash on a user's phone.
- each migration runs in a transaction with the version bump. A migration that fails, or adds a
  foreign-key violation, is rolled back, and `migrate()` returns `Failure::Migration`. **Handle
  that outcome in the UI** ("Could not update your data. Please report this."). Do not carry on
  with a half-known schema.
- **A file an older (non-rdil) version of the app made**, with its own version table and columns
  added without a version, is what `versions: table "..." column "..."`, `ensure column` and
  `Baseline { ... }` are for. rdilc proves that a fresh install and an upgraded old file end with
  the same schema. An app's and another app's `.qry` hold their original apps' whole histories this
  way. See "A file an older app made" in the reference.

### 15.5 Testing an upgrade

Every release should be installed **over the previous one**, not only fresh:

1. install the previous release's APK (the archived one, signed with the same key) and use it:
   make notes, change settings, leave a page open;
2. `adb install -r out\<app>.apk` the new one, and open it: everything must be there;
3. also try the oldest version still in use, for the long migration chain.

On the desktop, the preview can test the settings side without a phone.
`.\tools\preview.ps1 -App <app folder> --settings D:\tmp\old-user.settings` runs against a settings
file you keep, for example one copied from a real install of the previous version. For SQL,
keep a database file from each released version (with real-ish data) and run the new
`migrate()` on a copy in a test (`rdil-test`, see the testing guide).

---

## 16. A beta beside the release: variants

A **variant** is a second package built from the same project. It installs beside the release,
with its own data. Use one for a beta channel, a staging build that talks to a test server, or a
free and a paid edition.

```powershell
.\build.ps1 -Project D:\work\myapp -Variant beta
# -> out\myapp-beta.apk, package com.example.myapp.beta, label "My App (beta)"
```

With no `AndroidManifest.beta.xml` of its own, the variant builds from `AndroidManifest.xml`
with the package suffixed `.beta` and the label suffixed ` (beta)`. The desktop manifests fall
back the same way (`WindowsManifest.beta.json`, `LinuxManifest.beta.json`, ...): the Windows id
gets `-beta`, the Linux, macOS and iOS ids `.beta`, and every name ` (beta)`. Give it its own manifest, and a `res.beta\` for a differently coloured icon, when it
should differ in more than the name.

The project's `build.rs` sees the variant through `rdilc::build::variant()`, and its code through `env!("RDIL_APP_VARIANT")`:

```toml
# Cargo.toml: the variants -Variant may name; the plain build is not one
[package.metadata.rdil]
variants = ["beta"]
```

```rust
// main.rs: the variant's choices are the app's code
const STAGING: bool = matches!(env!("RDIL_APP_VARIANT").as_bytes(), b"beta");
```

A variant is a **different app** to the stores, with its own package, data, versionCode
sequence and Play listing. For a Play beta of the *same* app, use Play's testing tracks with the
normal build instead.

---

## 17. Checklists

### Every release, every target

- [ ] `version_name` (or `Manifest.json`'s `version`) bumped; versionCode greater than the last one shipped
- [ ] the app's id, package and signing identity unchanged
- [ ] release build (no `-Debug`), built from a clean, committed, tagged tree
- [ ] new `.po` strings extracted, merged and translated; catalogs build
- [ ] `persist property` renames, settings keys and `.qry` migrations checked (section 15)
- [ ] installed **over the previous release** and the data checked
- [ ] symbols archived: unstripped libraries, symbols zip, PDB, commit hash, `rdilc --version`
- [ ] size compared with the previous release (`size-report.ps1 -Baseline`)

### Android / Play

- [ ] a real upload key via `RDIL_KEYSTORE` (not `keys\debug.keystore`), backed up
- [ ] `-Aab` built; `bundletool validate` clean
- [ ] `aapt2 dump badging`: package, versionCode/Name, `targetSdkVersion` meets Play's current
      requirement, the icon, `native-code: 'arm64-v8a'` (and `armeabi-v7a` if `-Armv7`)
- [ ] `gen\AndroidManifest.merged.xml` read: no permission you cannot explain; policy
      declarations filled in Play Console (exact alarms, foreground services, notifications,
      Bluetooth)
- [ ] `allowBackup` decided; `configChanges` includes `locale|layoutDirection|uiMode`
- [ ] `assetlinks.json` holds the **Play app-signing** key's SHA-256 (for `LINKS https://`)
- [ ] `out\<app>-native-debug-symbols.zip` uploaded (and the unstripped `.so` archived)
- [ ] store listing: 512 px icon, feature graphic, screenshots, Data safety form, privacy
      policy URL

### Android, side-loaded (website, F-Droid-style)

- [ ] signed with the one release key the previous APK used
- [ ] SHA-256 of the APK published beside it

### Windows

- [ ] `WindowsManifest.json`: `id` unchanged, `publisher`, `description`, a 256 px icon
- [ ] built with `build.ps1 -Platform windows -SignCert ...` (or signed afterwards) and
      re-zipped
- [ ] Properties > Details shows the right version and publisher
- [ ] started once on a clean machine (or VM) without Visual Studio installed
- [ ] installer (if any) signed; its uninstaller runs `<id>.exe --unregister`

### Linux

- [ ] `LinuxManifest.json` exists with a reverse-DNS `id` (not the `org.dil.<dir>` default)
- [ ] AppImage built for each arch you ship; `check-glibc.sh` passed (the build runs it)
- [ ] started on the oldest distribution you support
- [ ] SHA-256 published beside the AppImage

### macOS

- [ ] `MacManifest.json`: `bundle_id` unchanged, 1024 px icon, `usage` sentences for every
      device the app uses, `allow_http` only if needed
- [ ] `--sign "Developer ID Application: ..." --notarize <profile>`; the zip is the re-zipped,
      stapled one
- [ ] opened on a second Mac after downloading it, with no Gatekeeper warning

### macOS, the Mac App Store

- [ ] `--store` with the Apple Distribution identity, the installer identity and the Mac App
      Store profile; `--sandbox` lists only what the app does
- [ ] the signed `.app` in `out/<app>-macos/` started and every feature used: file dialogs,
      drops, networking, anything that starts a program or talks to another app
- [ ] data from the Developer ID build is not expected to be there (the container is new)
- [ ] `--validate` passes before `--upload`

### iOS (development distribution only)

- [ ] `IosManifest.json` `usage` sentences present (the build enforces camera, microphone and
      Bluetooth)
- [ ] the profile includes the testers' devices and has not expired

---

## 18. What is not there, and what this guide did not verify

**Not in rdil's build today**

- App Store / TestFlight builds for iOS (rdil has no iOS host).
- MSIX or any Windows installer.
- A disk image with a background picture and an icon layout (`--dmg` makes a plain one).
- `.deb`, `.rpm`, Flatpak, Snap.
- Play Feature Delivery, asset packs, in-app updates; a language or density split.
- APK Signature Scheme v3 (key rotation for side-loaded apps).

**What this guide's verification covered.** DIL's guide was verified by DIL's
`tools/docs-guides/release/verify.ps1` on 2026-10-19 (a release APK and App Bundle signed with a
throwaway key, the target SDK pin, the build id, translations, a signed Windows exe). For rdil,
these were run while writing this copy: the Android and Windows builds of the samples, the
manifest merge (`aapt2 dump xmltree`), the version handed to the app's code
(`RDIL_APP_VERSION`), and every Rust snippet above compiled.

**Read from the scripts, not run here**: `-Armv7`, signing a Windows exe with a real
certificate, Linux, AppImage, macOS signing, notarization, the disk image and the Mac App Store
package (`--notarize`, `--dmg` and `--store` were written without a Mac), Play
Console upload (so whether Play actually symbolises a crash with the build id is not observed),
and installing on a device.
