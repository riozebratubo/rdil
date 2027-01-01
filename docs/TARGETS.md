# One app, four targets: Android, Windows, Linux and macOS

An rdil app is one directory -- a `Cargo.toml`, a `build.rs`, a `main.rs`, its `.dil`
files and one small manifest per target -- and the same sources build an Android APK, a
Windows `.exe`, a Linux folder and AppImage, and a Mac `.app`. (DIL also builds an
iPhone/iPad `.app`; rdil's iOS host is not built yet, and the iOS notes below are DIL's.) This guide is about the places where the targets are *not* the same:
what each manifest says, where files go, how a permission is asked for, how a
file is shared, what a notification turns into, what a window is on a desktop
and on a phone, and how each target is built and shipped.

It is written around one app that grows a section at a time: **Notes
Exporter**, which keeps a note, exports it to wherever the person chooses,
shares it, accepts text other apps share to it, posts a notification when an
export is done, keeps an API token sealed by the platform's keystore, and opens
`.note` files a file manager hands it. The finished app is
[`samples/targetsguide`](../samples/targetsguide) and builds as it stands:

```powershell
.\build.ps1 samples\targetsguide                     # out\targetsguide.apk
.\build.ps1 samples\targetsguide -Platform windows   # out\targetsguide-win64\notesexporter.exe
.\tools\preview.ps1 -App samples\targetsguide       # the desktop preview, a phone on your monitor
```

```sh
./build.sh --platform linux samples/targetsguide             # out/targetsguide-linux-x86_64/ + AppImage
./build.sh --platform macos samples/targetsguide             # on a Mac: Notes Exporter.app
```

| the note | what it runs on | the window and the platform |
|---|---|---|
| ![The note tab](images/targets/note.png) | ![The system tab](images/targets/system.png) | ![The settings tab](images/targets/settings.png) |

*The three tabs in the desktop preview (a moto g86's screen at half size). The
System tab says "Windows 11 Pro ... A desktop" because the preview answers
`Dil.platform` with the PC it runs on -- see [section 4](#4-knowing-where-you-are).*

Every snippet below is a piece of that sample, or a variation of one that is
called out as such. The reference for each feature is
[`REFERENCE.md`](REFERENCE.md); this guide links to its sections rather
than repeating every option.

**Contents**

1. [The five targets at a glance](#1-the-five-targets-at-a-glance)
2. [The smallest app, everywhere](#2-the-smallest-app-everywhere)
3. [The manifests](#3-the-manifests)
4. [Knowing where you are: `Dil.platform`, `Screen`, `Application`](#4-knowing-where-you-are)
5. [The lifecycle and Back](#5-the-lifecycle-and-back)
6. [Where things are kept](#6-where-things-are-kept)
7. [Saving and opening files](#7-saving-and-opening-files)
8. [Files the system hands you: "Open with" and file types](#8-files-the-system-hands-you)
9. [Sharing out](#9-sharing-out)
10. [Receiving: links, share sheets and drops](#10-receiving-links-share-sheets-and-drops)
11. [The clipboard and opening links](#11-the-clipboard-and-opening-links)
12. [Permissions](#12-permissions)
13. [Notifications and background work](#13-notifications-and-background-work)
14. [The window on a phone: bars, cutouts, keyboard, rotation](#14-the-window-on-a-phone)
15. [The window on a desktop: sizes, full screen, windows, menus, keys](#15-the-window-on-a-desktop)
16. [Secrets: `rdil_secret`](#16-secrets-rdil_secret)
17. [Building and shipping each target](#17-building-and-shipping-each-target)
18. [Per-target gotchas, and what is not verified yet](#18-per-target-gotchas-and-what-is-not-verified-yet)
19. [Where to go next](#19-where-to-go-next)

---

## 1. The five targets at a glance

| | Android | Windows | Linux | macOS | iOS / iPadOS |
|---|---|---|---|---|---|
| host | `NativeActivity` (`crates/rdil-host-android`) | a Win32 window (`rdil-host-windows`) | Wayland, else X11 (`rdil-host-linux`) | an `NSWindow` (`rdil-host-macos`) | DIL's only: one `UIWindowScene` |
| renderer | OpenGL ES 3 | Direct3D 11 (WARP without a GPU), or GL | GL 3.3 core or GLES 3, or Vulkan | Metal, GL 4.1 fallback | (DIL's: Metal, GLES 3 fallback) |
| built on | Windows, Linux or a Mac | Windows | Linux (Debian 11 sysroot) | a Mac (Xcode) | a Mac (Xcode) |
| build command | `build.ps1` / `build.sh` | `build.ps1 -Platform windows` | `build.sh --platform linux` | `build.sh --platform macos` | (DIL's `build.sh --platform ios`) |
| manifest | `AndroidManifest.xml` | `WindowsManifest.json` | `LinuxManifest.json` | `MacManifest.json` | `IosManifest.json` |
| comes out as | `.apk` (`-Aab`: `.aab`) | one `.exe` + `.zip` | a folder + `.AppImage` | universal `.app` + `.zip` | `.app` (device: `.ipa`) |
| data folder | the app's internal storage | `%LOCALAPPDATA%\<id>` | `$XDG_DATA_HOME/<id>` | `~/Library/Application Support/<bundle id>` | the sandbox's `Library/Application Support` |
| permissions | runtime dialogs | none (all granted) | none (all granted) | camera, mic, Bluetooth prompt | camera, mic, photos, Bluetooth, notifications prompt |
| status | builds, run on phones | builds, tested | builds and runs; some services owed a real-desktop pass | built on a Mac; parts owed a pass | rdil: not built |

The **desktop preview** (`tools\preview.ps1`) is a sixth place an app runs: a
Windows program that draws a phone's screen at the phone's density, with hot
reload, an inspector and screenshots. It runs the same generated Rust, and the app's own
modules, as the device, but it is not a target you ship -- it answers platform calls the way a
desktop does (permissions granted, the Windows file dialogs) and a few the way
nothing does (notifications become toasts, background work is never
scheduled). Where it differs, the sections below say so.

Two rules hold on every target, and the rest of the guide leans on them:

- **What a `.dil` reads from the platform is reactive.** `Screen.width`,
  `Screen.darkMode`, `Application.state`, `Clipboard.text`,
  `Notification.permitted`, `Platform.hasPermission(...)` -- a binding that reads
  one is recomputed when the host says it changed, and only then.
- **What Rust asks of the platform is `rdil_ui::screen::platform`** (and `rdil_ui::pick`,
  `rdil_notify`, ...), never a host crate. The
  same call compiles everywhere; each target has a backend behind it, and a
  target with nothing to offer answers false or empty rather than failing to
  build.

---

## 2. The smallest app, everywhere

Start with a screen that holds one note. Three files are enough for Android
and the preview:

```toml
# samples/targetsguide/Cargo.toml, first version
[package]
name = "targetsguide"
version = "1.0.0"
edition = "2024"
publish = false

[workspace]

[[bin]]
name = "targetsguide"
path = "main.rs"

[[example]]
name = "main"
path = "android.rs"
crate-type = ["cdylib"]
required-features = ["android"]

[features]
android = []

[dependencies]
rdil = "1"
rdil-ui = "1"

[build-dependencies]
rdilc = "1"
```

```rust
// build.rs
fn main() {
    rdilc::build::app(&["targetsguide.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

```rust
// main.rs -- the same on every target
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<targetsguide::NotesExporter>())
}
```

```dil
// targetsguide.dil, first version
NotesExporter : Item {
    id: app
    property string body: ""

    ApplicationWindow {
        anchors.fill: parent
        header: ToolBar {
            Label { stretch: 1; text: dTr("Notes Exporter"); fontSize: Theme.titleFontSize }
        }
        TextArea {
            width: fill
            height: fill
            text: app.body
            placeholderText: dTr("Write something")
            onTextChanged: { app.body = text }
        }
    }
}
```

One `Cargo.toml` and `build.rs` serve every target: `build.ps1` / `build.sh` build the
crate as a shared library for `NativeActivity` on Android (the `android.rs` example), an
`.exe` on Windows, an ELF executable on Linux, a Mach-O inside a bundle on the Mac.
`main()` is the entry point on all of them -- the Android host calls it from
`ANativeActivity_onCreate`, and `dil_start` brings each platform up and calls the closure.

What each target adds to that directory is a manifest -- the next section.
`templates/app` has one of each to copy.

---

## 3. The manifests

Every target has its own small file beside `Cargo.toml`. The rule they
share: **the manifest is the app's, and the build never writes to it.** What
rdil itself needs in a manifest (a FileProvider, a notification receiver, a share
filter, a permission) is merged into a *copy* at build time, from the features the app
turns on.

### 3.1 Android: `AndroidManifest.xml`

```xml
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="org.dil.targetsguide">

    <uses-feature android:glEsVersion="0x00030000" android:required="true" />
    <uses-permission android:name="android.permission.VIBRATE" />

    <application
        android:label="Notes Exporter"
        android:hasCode="true"
        android:extractNativeLibs="true"
        android:allowBackup="false">

        <activity
            android:name="android.app.NativeActivity"
            android:exported="true"
            android:theme="@android:style/Theme.NoTitleBar"
            android:screenOrientation="unspecified"
            android:configChanges="orientation|keyboardHidden|screenSize|screenLayout|smallestScreenSize|density|uiMode|fontScale|locale|layoutDirection">

            <meta-data android:name="android.app.lib_name" android:value="main" />

            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
```

What matters in it:

| entry | why |
|---|---|
| `package` | the application id: what `build.ps1` installs and starts |
| `android:label` | the launcher's name |
| `android.app.lib_name` = `main` | **must stay `main`**: that is the library the build makes (`libmain.so`), and rdil's services load it by that name too |
| `android:hasCode` | `false` for a plain app (no `classes.dex`; rdil's input-method bridge is carried inside `libmain.so`). The build turns it on by itself in the merged copy when a flag brings Java; set it `true` yourself when your manifest names a rdil class (below), so the file you read says what ships |
| `configChanges` | list rotation, dark mode, font scale, density, locale: they then reach the screen **without the activity restarting** (rdil re-reads the configuration and lays out again). Leave one out and Android recreates the activity for it |
| `screenOrientation` | `unspecified` follows the phone; `portrait` or `landscape` locks it (see [section 14](#14-the-window-on-a-phone)) |
| `theme` | `Theme.NoTitleBar` (or `.Fullscreen`): rdil draws everything, the system draws no title |
| `uses-permission` | the permissions the app may ask for at all. A runtime permission that is not listed here can never be granted |
| `versionName` / `versionCode` | leave them out: `version_name` / `version_code` in `[package.metadata.rdil]` (or a `Manifest.json`'s `"version"`) go to `aapt2`, which overrides the manifest |

**What the features merge in.** The finished app says:

```toml
# Cargo.toml
[features]
default = ["file_provider", "links", "notifications", "result_activity", "share", "share_in"]
file_provider = ["rdil/file_provider"]       # dil.DilFileProvider: files handed out as content://
result_activity = ["rdil/result_activity"]   # dil.DilResultActivity: pickers, the camera
notifications = ["rdil/notifications"]       # rdil_notify's receivers and POST_NOTIFICATIONS
links = ["rdil/links"]                       # a custom URL scheme opens the app
share = ["rdil/share"]
share_in = ["rdil/share_in"]                 # the app is a share-sheet target for text
```

```rust
// build.rs
rdilc::build::app(&["targetsguide.dil"], &rdilc::build::Options {
    links: vec!["notesx:".to_string()],
    modules: vec!["inbound".to_string()],
    ..Default::default()
});
```

and `build.ps1` writes `build\arm64-v8a-targetsguide\gen\AndroidManifest.merged.xml`,
which is what `aapt2` links. For this app the merge added:

```xml
<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
<uses-permission android:name="android.permission.RECEIVE_BOOT_COMPLETED" />
<uses-permission android:name="android.permission.SCHEDULE_EXACT_ALARM" />
...
<activity android:name="dil.DilNotifyTap" ... />                 <!-- notifications -->
<receiver android:name="dil.DilNotifyReceiver" ...> ... </receiver>
<provider android:name="dil.DilFileProvider"                      <!-- file_provider -->
          android:authorities="org.dil.targetsguide.dilfileprovider" ... />
<activity android:name="dil.DilInbound" android:exported="true" ...>   <!-- links, share_in -->
  <intent-filter> <action android:name="android.intent.action.VIEW" /> ... <data android:scheme="notesx" /> </intent-filter>
  <intent-filter> <action android:name="android.intent.action.SEND" /> ... <data android:mimeType="text/plain" /> </intent-filter>
</activity>
```

The flags and what they bring:

| flag | merged into the manifest | the app still declares |
|---|---|---|
| `file_provider` (also turned on by `Clipboard.setImage`/`setFiles`) | `dil.DilFileProvider` | nothing (an app that declares it keeps its own entry) |
| `result_activity` | -- | **`dil.DilResultActivity`**, exactly as in [section 7](#7-saving-and-opening-files) |
| `notifications` | tap trampoline, boot receiver, `POST_NOTIFICATIONS`, exact-alarm permission | nothing |
| `background_work`, `downloads` | `DilWorkService` (JobScheduler), the DownloadManager receiver | `INTERNET` if the work uses the network |
| the `push` feature, `push_config = "google-services.json"` in `[package.metadata.rdil]` | Firebase's services and permissions | nothing |
| `alarms` | the alarm receiver, foreground service, permissions | names `dil.DilActivity` instead of `android.app.NativeActivity`, `launchMode="singleTask"` |
| `AUDIO record` | `RECORD_AUDIO` | nothing |
| `links`, `share_in` | `dil.DilInbound` and its filters | nothing |
| `bluetooth` | -- (the Java is built) | the Bluetooth permissions, by Android version (see `samples/btprobe/AndroidManifest.xml`) |

> **Gotcha.** `result_activity` is the odd one out: its activity is *not*
> merged, and an app that forgets the `<activity android:name="dil.DilResultActivity" .../>`
> entry builds fine and then finds every picker answering "cancelled". Copy the
> entry from `samples/pickprobe/AndroidManifest.xml`.

**Variants.** A project that builds two packages from one directory names a
manifest per variant (`AndroidManifest.free.xml`) and builds with
`build.ps1 -Variant free`; the desktop manifests follow the same rule
(`WindowsManifest.free.json`). A variant with no manifest of its own builds from
`AndroidManifest.xml` with its package suffixed `.free`.

### 3.2 Windows: `WindowsManifest.json`

```json
{
  "name": "Notes Exporter",
  "id": "notesexporter",
  "publisher": "",
  "description": "Notes Exporter",
  "single_instance": true,
  "min_size": [360, 480],
  "default_size": [480, 760],
  "file_associations": [
    { "extension": ".note", "name": "Exported note", "mime": "text/x-note" }
  ]
}
```

| key | meaning |
|---|---|
| `name` | the title bar and the version resource's product name (**required**) |
| `id` | the exe's name and the data folder `%LOCALAPPDATA%\<id>`: a letter, then letters, digits, `.`, `_`, `-` (**required**) |
| `publisher`, `description` | the version resource (`CompanyName`, `FileDescription`); Task Manager and the taskbar show `FileDescription` as the app's name, so set `description` to the display name (it defaults to `name`) |
| `icon` | a PNG, turned into the `.ico` by rdilc |
| `single_instance` | a second launch hands its command line (a file, a link) to the first window and exits |
| `elevated` | `true`: the exe asks for administrator as it starts (UAC, `requireAdministrator`); for an installer-like tool |
| `min_size`, `default_size` | `[w, h]` in dp. The window remembers where and how big it was left |
| `file_associations` | registered under `HKCU` on first run; `notesexporter.exe --unregister` removes them |

An unknown key is an error that names it, so a typo cannot pass silently.

### 3.3 Linux: `LinuxManifest.json`

```json
{
  "name": "Notes Exporter",
  "id": "org.dil.NotesExporter",
  "description": "The example app of docs/TARGETS.md",
  "categories": "Utility;TextEditor;",
  "mime_types": ["text/x-note"],
  "single_instance": true,
  "min_size": [360, 480],
  "default_size": [480, 760]
}
```

`id` is reverse-DNS: it is the Wayland `app_id`, the `.desktop` file's name,
the D-Bus name and the data folder. `categories` goes to the `.desktop` file
(`Utility;` by default), `mime_types`/`file_associations` to its `MimeType=`,
and `icon` is a PNG (the hicolor sizes are made from it; without one,
`res/mipmap-xxxhdpi/ic_launcher.png`, else rdil's).

### 3.4 macOS: `MacManifest.json`

```json
{
  "name": "Notes Exporter",
  "id": "org.dil.notesexporter",
  "bundle_id": "org.dil.notesexporter",
  "description": "The example app of docs/TARGETS.md",
  "category": "public.app-category.productivity",
  "copyright": "© Notes Exporter",
  "min_size": [360, 480],
  "default_size": [480, 760],
  "file_associations": [
    { "extension": ".note", "name": "Exported note", "mime": "text/x-note", "role": "Editor" }
  ]
}
```

Beyond the shared keys: `bundle_id` is `CFBundleIdentifier`, the data folder,
the Keychain service and the unified log's subsystem; `usage` holds the
sentences the permission prompts show (`{ "camera": "...", "microphone": "...",
"bluetooth": "..." }`) -- **without one, using that device is refused with a log
line** (macOS would otherwise end the app); `titlebar: "transparent"` puts the
content under a see-through title bar; `allow_http` allows plain `http://`
(App Transport Security). `build.sh --platform macos` refuses to build without
this file.

### 3.5 iOS and iPadOS: `IosManifest.json`

```json
{
  "name": "Notes Exporter",
  "id": "org.dil.notesexporter",
  "bundle_id": "org.dil.notesexporter",
  "description": "The example app of docs/TARGETS.md",
  "category": "public.app-category.productivity",
  "copyright": "© Notes Exporter",
  "devices": "both",
  "orientations": { "iphone": "portrait", "ipad": "all" },
  "status_bar": "default",
  "files_visible": true,
  "file_associations": [
    { "extension": ".note", "name": "Exported note", "mime": "text/x-note", "role": "Editor" }
  ]
}
```

| key | meaning |
|---|---|
| `devices` | `"iphone"`, `"ipad"` or `"both"` |
| `orientations` | per device: `"all"`, `"portrait"`, `"landscape"` or a list of `portrait`, `portrait_upside_down`, `landscape_left`, `landscape_right` |
| `status_bar` | `"default"` follows the app's own light or dark; `"light"`, `"dark"`, `"hidden"` |
| `usage` | `camera`, `microphone`, `photos`, `bluetooth`, `local_network`. **The build fails** when the Android manifest uses the camera, the microphone or Bluetooth and the sentence is missing, because iOS ends such an app on first use |
| `files_visible` | `Documents` (`external_dir()`) shows in the Files app, and documents open in place |
| `background_modes` | `audio`, `bluetooth-central`, `fetch`, `processing` |
| `file_associations` | as the Mac's; iOS matches by type identifier, so an entry with no `uti` gets one made (`<bundle id>.note`) |
| `allow_http` | plain `http://` anywhere (local networking is always allowed) |

---

## 4. Knowing where you are

Most of an app should not care which target it is on. When it must -- a
different layout on a phone, a "Show in Finder" that only means something on a
Mac -- three namespaces answer, all readable from any binding.

### 4.1 `Dil.platform`: the system

Add a "System" tab to the exporter:

```dil
VerticalLayout {
    width: fill
    height: content
    padding: 12
    spacing: 4

    Label { text: dTr("%1 (%2, %3)").arg(Dil.platform.name).arg(Dil.platform.os).arg(Dil.platform.arch) }
    Label { text: Dil.platform.isMobile ? dTr("A phone or a tablet") : dTr("A desktop") }
    Label {
        visible: Dil.platform.os == "android"
        text: dTr("API level %1, %2 %3").arg(Dil.platform.apiLevel)
                  .arg(Dil.platform.deviceManufacturer).arg(Dil.platform.deviceModel)
    }
}
```

| `Dil.platform.` | Android | Windows | Linux | macOS | iOS |
|---|---|---|---|---|---|
| `os` | `"android"` | `"windows"` | `"linux"` | `"osx"` | `"ios"` (iPadOS too) |
| `name` | `"Android 14"` | `"Windows 11 Pro"` | `"Ubuntu 24.04.1 LTS"` | `"macOS 15.1"` | `"iPadOS 18.1"` |
| `version` | `"14"` | `"10.0.26300"` | `"24.04"` | `"15.1"` | `"18.1"` |
| `productType` | `"android"` | `"windows"` | the distribution's ID | `"macos"` | `"ios"` |
| `apiLevel` | `SDK_INT` | 0 | 0 | 0 | 0 |
| `isMobile` / `isDesktop` | mobile | desktop | desktop | desktop | mobile |
| `dragThreshold` | 8 | 8 | 8 | 8 | 8 |
| `arch`, `deviceModel`, `deviceManufacturer`, `hostName` | yes | yes | yes | yes | yes |
| `machineId` | empty | MachineGuid | `/etc/machine-id` | hardware UUID | empty |

`dragThreshold` is how far, in dp, a point may travel before it is a drag
and no longer a tap: what the runtime's own flicking and the controls measure
by, for an item of yours that takes a drag itself.

None of it changes while the app runs, so reading it costs nothing after the
first frame. Rust reads `rdil_ui::screen::platform::system_info(cx)`, `os_name(cx)`,
`is_mobile()` and `is_desktop()`.

> **Preview.** By default the preview answers `Dil.platform` with the PC it
> runs on -- `"windows"`, `isDesktop` -- even though it draws a phone's screen,
> so a branch on `isMobile` takes the desktop side there.
> `tools\preview.ps1 --os ios` (or an iPhone device preset) makes
> the preview answer as that system -- its `os`, `name`, `productType`,
> `isMobile` -- so an `if (Dil.platform.os == "ios")` branch can be looked at on
> Windows. Nothing else about the system is faked.

**Prefer a capability over a name.** `Dil.platform.isMobile` is the right test
for "phone layout or desktop layout"; `Screen.width` is the right test for "is
there room for two columns" (an iPad and a desktop window can be either); and
the platform calls answer for themselves -- `share_text()` returns false where
there is no share UI -- so asking "does it work" is better than asking "which
OS".

### 4.2 `Screen`: the display and the room the app has

```dil
Label {
    text: dTr("Screen %1 x %2 dp, %3, ratio %4").arg(Math.round(Screen.width))
              .arg(Math.round(Screen.height)).arg(Screen.orientation).arg(Screen.devicePixelRatio)
}
Label {
    text: dTr("Safe area %1 %2 %3 %4").arg(Math.round(Screen.safeLeft)).arg(Math.round(Screen.safeTop))
              .arg(Math.round(Screen.safeRight)).arg(Math.round(Screen.safeBottom))
}
Label {
    text: dTr("Keyboard %1 dp, font scale %2").arg(Math.round(Screen.keyboardHeight)).arg(Screen.fontScale)
}
```

Every length is in **dp**, the unit a bare number in a `.dil` is written in.
What "the screen" is differs:

| | Android | Windows / Linux / macOS | iOS |
|---|---|---|---|
| `Screen.width`, `height` | the display | **the window** (it follows a resize) | the scene (rotation, Split View, Stage Manager resize it) |
| 1 dp is | Android's dp (density / 160) | 1/96 inch at 100 % scaling, per monitor | 1 point |
| `devicePixelRatio` | the density (2.75 at 440 dpi) | the monitor's scale (1.25 at 125 %) | the backing scale (2 or 3) |
| `safeTop` ... | the bars and the cutout | 0 | the notch, the home indicator |
| `keyboardHeight` | the soft keyboard | 0 | the soft keyboard |
| `darkMode`, `fontScale` | the system's, followed live | the system's, followed live | the system's (Dynamic Type) |
| `reduceMotion` | "Remove animations", read every few seconds | "Animation effects" off (Windows), reduce motion (macOS), `enable-animations` off (GNOME) | not read |
| `accent` | 0 | the person's accent colour | 0 |

`Screen.name`, `manufacturer`, `model`, `virtualX`, `desktopAvailableWidth` and
the rest describe the monitor the reading item's window is on, and
`Application.screens` lists every screen -- see [section 15](#15-the-window-on-a-desktop).

### 4.3 A layout that adapts

The exporter keeps its buttons in a `Flow`, which wraps on a narrow phone and
stays one row on a desktop, with no test at all. When a real switch is wanted,
bind it to the room, not the OS:

```dil fragment
// a variation: two panes side by side when there is room for them
property bool wide: Screen.width >= 720

GridLayout {
    width: fill
    height: fill
    columns: app.wide ? 2 : 1
    NoteEditor { Layout.fillWidth: true; Layout.fillHeight: true }
    ExportHistory { Layout.fillWidth: true; Layout.fillHeight: true; visible: app.wide || app.page == 1 }
}
```

---

**`Dil.application.keyboardNavigation`** says whether the keyboard is what is
in use: true from a key going down, and from anything taking the focus that no
pointer gave it (a handler's `forceActiveFocus()`), false from a click or a
tap. The controls' `visualFocus` is their focus and this, so a control that
was clicked holds the focus without its ring, and the ring comes back with the
next key. A control of your own that draws a focus mark asks the same:
`visible: control.activeFocus && Dil.application.keyboardNavigation`.

## 5. The lifecycle and Back

### 5.1 `Application.state`

`Application.state` is `"active"`, `"inactive"` (visible without focus: the
notification shade, a dialog over the app), `"suspended"` (not visible -- on a
phone the process may now be killed without another word) or `"hidden"`.
Two handlers on a component's root hear the transitions:

```dil
NotesExporter : Item {
    id: app
    persist property string body: ""
    property string status: ""

    onActivated: { app.status = dTr("Welcome back.") }   // came to the front
    onSuspended: { app.status = dTr("Back again.") }     // stopped being visible
}
```

They count transitions rather than sampling the state, so a suspension and the
return that ended it both run, in that order, even with no frame between them.
On Android the host builds one frame the moment the activity stops (no surface
is needed), so `onSuspended` runs **before** the process can be killed -- the
place to save anything that is not already `persist`.

| | `active` / `onActivated` | `suspended` / `onSuspended` |
|---|---|---|
| Android | resumed with focus | stopped (home, another app, screen off) |
| Windows, Linux, macOS | the window is in front | minimised |
| iOS | the scene is active | `didEnterBackground`; rdil touches no GPU there (iOS kills an app that does) and flushes the settings |

### 5.2 Back

Back is one chain on every target; the first that takes it ends it:

1. a popup, a menu, a combo box's list, an open drawer;
2. a row swiped aside;
3. a `StackView` with a page to go back to;
4. the screen's own `onBackPressed`, which returns whether it took it (a page
   component the screen shows is asked first);
5. the app -- which on Android leaves.

The exporter's tabs use it: Back on the System or Settings tab returns to the
note, and only Back on the note leaves.

```dil fragment
onBackPressed: {
    if (app.page != 0) {
        app.page = 0
        return true
    }
    return false
}
```

What "Back" is on each target:

| Android | Windows | Linux | macOS | iOS | preview |
|---|---|---|---|---|---|
| the system Back (button or gesture) | the mouse's Back button | `Alt+Left`, mouse button 8, a three-finger swipe right | `Esc`, `⌘[`, a two-finger swipe right, mouse button 4 | the swipe from the leading edge; `Esc` / `⌘[` on a keyboard | `Escape` |

> **Desktop.** At the end of the chain a desktop app does *not* close: `Escape`
> never closes the window. Closing is the window's close button (and `⌘Q`/`⌘W`
> on the Mac).

---

## 6. Where things are kept

### 6.1 The app's own folders

```rust
use rdil_ui::screen::platform;

let files = platform::files_dir(cx).to_string();      // keep: databases, exports, settings
let cache = platform::cache_dir(cx).to_string();      // rebuildable; the system may clear it
```

(DIL's `external_dir()`, the folder other programs may see, has no rdil twin yet.)

| | `files_dir()` | `cache_dir()` | `external_dir()` |
|---|---|---|---|
| Android | `/data/user/0/<package>/files` (private) | `getCacheDir()` | `getExternalFilesDir(null)` |
| Windows | `%LOCALAPPDATA%\<id>\files` | `%LOCALAPPDATA%\<id>\cache` | = `files_dir()` |
| Linux | `$XDG_DATA_HOME/<id>` | `$XDG_CACHE_HOME/<id>` | = `files_dir()` |
| macOS | `~/Library/Application Support/<bundle id>` | `~/Library/Caches/<bundle id>` | = `files_dir()` |
| iOS | `Library/Application Support` (backed up, not visible) | `Library/Caches` | `Documents` (visible in Files with `files_visible`) |

All three are absolute, use the platform's separator, and exist by the time
they are returned. `app_id()` is the package, the Windows `id`, the bundle id.

There is no file class: the app's Rust uses `<cstdio>`, `<fstream>` and
`<filesystem>` on these paths. The exporter's writer:

```rust
// exporter.rs
pub fn write_export(cx: &mut Cx, name: &str, text: &str) -> String {
    let dir = format!("{}/exports", platform::files_dir(cx));
    let _ = std::fs::create_dir_all(&dir);
    let path = format!("{dir}/{name}");
    if write_all(&path, text.as_bytes()) { path } else { String::new() }
}
```

and the `.dil` reaches it through a native function:

```dil fragment
NotesExporter : Item {
    function writeExport(name: string, text: string) -> string native {
        return crate::exporter::write_export(self.cx(), &name, &text);
    }
}
```

This is the pattern for every platform call this guide makes from Rust: a small
module of the app's own, one `native` function per call, and the screen calling
the function from a handler. A native function with no `reads(...)` list may
have side effects, so only handlers may call it -- which is what you want for
"write a file".

> **The preview builds the app's Rust too.** `tools\preview.ps1 -App` takes the `mod`
> lines of the app's `main.rs` (here `mod exporter;`) into the preview, so the native
> functions call the same `exporter.rs` on the desktop. An app whose Rust talks to hardware
> the desktop does not have keeps that behind `#[cfg(...)]`, or a stand-in.

### 6.2 `persist`: settings without code

The note itself does not need any of that. One word keeps it:

```dil
persist property string body: ""
persist property string fileName: "note.note"
persist property bool   keepAwake: false
```

A `persist` property is read back when the component is built and written
whenever it moves, under `"NotesExporter.body"`, in one `key=value` file in the
app's internal storage -- **the same file and the same code on every target**
(`rdil_ui::settings`), so there is no registry-versus-plist
difference to think about. It takes bools, numbers, strings, colours, and
(as JSON) lists, structs and enums.

> **Preview.** The preview keeps settings only with `--settings <file>`, so a
> screenshot always starts from the defaults.

### 6.3 Well-known folders

`StandardPaths.standardLocations(StandardPaths.DownloadLocation)` (the
spelling, numbered) answers the person's Downloads, Pictures, Documents...
on the desktops -- Windows from the Known Folders (which OneDrive moves), Linux
from `user-dirs.dirs`. On a phone, writing into a shared folder is not how it is
done: **ask the person where**, with a save dialog (next section), or share the
file.

---

## 7. Saving and opening files

### 7.1 Export: `FileDialog` in save mode

On a phone an app cannot write into the person's Documents or Downloads; it
asks the system's document creator for a place, and the system writes there.
rdil's `FileDialog` in `SaveFile` mode does exactly that, everywhere:
**you give it a file you already wrote, and it copies it to where the person
chose.**

```dil fragment
FileDialog {
    id: saveDialog
    title: dTr("Export the note")
    fileMode: FileDialog.SaveFile
    nameFilters: ["Notes (*.note)", "Text files (*.txt)"]
    defaultSuffix: "note"   // a bare "groceries" is saved as groceries.note (or .txt)
    onAccepted: { app.status = dTr("Exported to %1").arg(saveDialog.selectedFile) }
    onRejected: { app.status = dTr("Export cancelled.") }
}

Button {
    text: dTr("Export")
    onClicked: {
        saveDialog.sourceFile = app.writeExport(app.fileName, app.body)   // our own copy first
        saveDialog.selectedFile = app.fileName                               // the suggested name
        saveDialog.open()
    }
}
```

> **Note.** Some save dialogs hand you a URL to write to. rdil's
> takes `sourceFile` and does the copy itself, because on Android the chosen
> place is a `content://` document, not a path -- and the copy runs on a worker,
> so a large file does not hold a frame. Without `sourceFile` it works as
> on the desktop (Windows, Linux): `selectedFile` is the place, for the app to
> write; Android then says `rejected`, with `errorString` saying why.

### 7.2 Import: `FileDialog` in open mode

```dil fragment
FileDialog {
    id: openDialog
    title: dTr("Open a note")
    nameFilters: ["Notes (*.note *.txt)", "All files (*)"]
    onAccepted: {
        app.body = app.readText(openDialog.selectedFile)
        app.status = dTr("Opened %1").arg(openDialog.selectedFile)
    }
}

ToolButton { text: dTr("Open"); onClicked: { openDialog.open() } }
```

`selectedFile` is always **a local path you can `fopen`**: on Android the
document the person picked (a `content://` URI from Drive, Downloads, a USB
stick) has already been copied into the cache. You never see a URI.

What each target shows:

| | open | save | folder (`pick_folder`) |
|---|---|---|---|
| Android | `ACTION_OPEN_DOCUMENT` (the system picker) | `ACTION_CREATE_DOCUMENT` | `ACTION_OPEN_DOCUMENT_TREE`, the tree copied locally |
| Windows | the common Open dialog | the common Save dialog | the Open dialog in folder mode |
| Linux | the FileChooser portal | the FileChooser portal | the portal's directory chooser |
| macOS | `NSOpenPanel`, as a sheet | `NSSavePanel`, as a sheet | -- (no hook yet) |
| iOS | `UIDocumentPickerViewController`, copied into the sandbox | exports a copy | -- (no hook yet) |
| preview | the Windows dialogs | the Windows dialogs | the Windows dialog |

> **Android needs the activity.** Android answers a picker with an *activity
> result*, which a `NativeActivity` cannot receive. `result_activity` builds rdil's
> small `dil.DilResultActivity`, and **the manifest must declare it**:
>
> ```xml
> <activity android:name="dil.DilResultActivity"
>           android:exported="false"
>           android:theme="@android:style/Theme.Translucent.NoTitleBar"
>           android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|keyboard|uiMode|density|fontScale|locale|layoutDirection" />
> ```
>
> It is a real class in the APK so Android can recreate it: if the system kills
> the app while the picker is up, the answer is dropped and the app starts
> afresh instead of crashing.

### 7.3 The same from Rust

`FileDialog` is a wrapper over `rdil_ui::pick`, which Rust can call
directly -- useful when the decision to pick lives in Rust (a restore that only
makes sense after a check):

```rust
let q = rdil_ui::pick::OpenRequest {
    title: "Restore a backup".into(),
    mime_types: vec!["application/zip".into()],          // Android's filter
    filters: vec![rdil_ui::pick::FileFilter { label: "Zip files".into(), patterns: vec!["*.zip".into()] }], // the desktop dialogs' list
    dest_path: format!("{}/restore.zip", platform::cache_dir(cx)), // copied here
    ..Default::default()
};
if !rdil_ui::pick::open_file(cx, &q, |cx, r| {
    if r.ok {
        restore_from(cx, &r.path);                         // r.name: what the person saw
    } else if !r.error.is_empty() {
        report(cx, &r.error);                              // empty error: a plain cancel
    }
}) {
    report(cx, "no file picker here");
}
```

Every one of these returns **false at once** when the host has none
(`can_open_file()`, `can_save_file()`, `can_pick_folder()`, `can_capture_photo()`
say so beforehand), and otherwise answers **exactly once, on the frame thread,
never inside the call**. `save_file()` takes a `SaveRequest` with
`source_path`, `suggested_name`, `mime_type` and `confirm_overwrite`.

### 7.4 A photo

`rdil_ui::pick::capture_photo(cx, "photos/latest.jpg", done)` opens the camera and
writes the picture under `files_dir()`:

| Android | Windows | macOS | iOS | Linux |
|---|---|---|---|---|
| the camera app, through the FileProvider (needs `file_provider` and `result_activity`) | a one-shot Media Foundation capture | an AVFoundation one-shot (needs `usage.camera`) | `UIImagePickerController`; the photo picker where there is no camera | -- |

An Android app that does **not** declare `android.permission.CAMERA` may hand the
capture to the camera app without asking for anything; one that declares it
must ask for it first. `samples/pickprobe` is the device check for all of this.

---

## 8. Files the system hands you

The exporter's `.note` files should open in it from a file manager: a
double-click on Windows, "Open with" on Linux, Finder on the Mac, Files on
iOS. Two pieces:

**1. Say which files**, in each desktop manifest (`file_associations` on
Windows, the Mac and iOS; `mime_types` on Linux -- [section 3](#3-the-manifests)).

**2. Listen**, with `rdil_ui::screen::platform::set_open_file_hook()`. The hook is a plain
function, so the exporter keeps a closure behind it:

```rust
// exporter.rs
// What a file the system asks the app to open goes to: the screen's closure, which reaches
// the screen through the context it is given.
thread_local! {
    static OPEN: std::cell::RefCell<Option<Box<dyn FnMut(&mut Cx, &str)>>> = std::cell::RefCell::new(None);
}

fn open_hook(cx: &mut Cx, path: &str) {
    // (taken out while it runs: it may set another)
    let Some(mut f) = OPEN.with_borrow_mut(Option::take) else { return };
    f(cx, path);
    OPEN.with_borrow_mut(|g| {
        if g.is_none() {
            *g = Some(f);
        }
    });
}

// The platform's hook takes a plain function, so the closure waits here behind it.
pub fn on_open_file(cx: &mut Cx, f: Box<dyn FnMut(&mut Cx, &str)>) {
    OPEN.with_borrow_mut(|g| *g = Some(f));
    platform::set_open_file_hook(cx, Some(open_hook));
}
```

and the screen installs it once it exists:

```dil fragment
function listenForFiles() native {
    // (the screen, reached again when a file comes: me())
    let me = self.me();
    crate::exporter::on_open_file(self.cx(), Box::new(move |cx: &mut rdil_ui::Cx, path: &str| {
        let path = path.to_string();
        me.with(cx, move |s| {
            s.set_body(crate::exporter::read_text(&path));
            s.set_status(format!("Opened {path}"));
        });
    }));
}

Component.onCompleted: { app.listenForFiles() }
```

A file that arrives **before** a hook is set -- the one the app was launched
with -- is kept, and handed over the moment the hook is installed; that is why
it is installed from `Component.onCompleted` rather than in `dil_main()`, where
there is no screen yet to give it to. The hook runs on the frame thread. Inside
a native body, `self` is the component, `self.set_body(...)` writes a property
and recomputes what depends on it.

| | what calls the hook |
|---|---|
| Windows | a double-click, "Open with", `notesexporter.exe C:\path\x.note`; with `single_instance` a second launch forwards the file to the running window and exits |
| Linux | the `.desktop` file's `Exec=... %U`; with `single_instance` the second launch forwards over D-Bus |
| macOS | Finder's double-click, dropping on the Dock icon -- into the running app |
| iOS | a file shared or opened from Files (copied into the sandbox first) |
| Android | an `ACTION_VIEW` intent for the app -- usually what [section 10](#10-receiving-links-share-sheets-and-drops)'s `share_in` and `links` are used for instead |

> **Try it on Windows** after one run (which registers the type):
> `start C:\temp\hello.note`, or `.\out\targetsguide-win64\notesexporter.exe C:\temp\hello.note`.
> `samples/openprobe` is the probe for this.

---

## 9. Sharing out

The system's share UI -- Android's chooser, the share sheet -- has no `.dil`
builtin; it is three Rust calls, which the exporter wraps:

```rust
// exporter.rs
pub fn share_export(cx: &mut Cx, name: &str, text: &str) -> bool {
    if write_export(cx, name, text).is_empty() {
        return false;
    }
    // relative to files_dir(): the FileProvider hands it out as content://
    platform::share_file(cx, &format!("exports/{name}"), "text/plain", "Share the note")
}

pub fn share_text(cx: &mut Cx, text: &str) -> bool {
    platform::share_text(cx, text, "")
}
```

```dil fragment
function shareExport(name: string, text: string) -> bool native {
    return crate::exporter::share_export(self.cx(), &name, &text);
}
function shareText(text: string) -> bool native {
    return crate::exporter::share_text(self.cx(), &text);
}

Button {
    text: dTr("Share file")
    onClicked: {
        if (!app.shareExport(app.fileName, app.body)) {
            app.status = dTr("Nothing here can share a file.")
        }
    }
}
Button {
    text: dTr("Share text")
    onClicked: {
        if (!app.shareText(app.body)) {
            app.status = dTr("Nothing here can share text.")
        }
    }
}
```

The three calls:

```rust
// rdil_ui::screen::platform
pub fn share_file(cx: &mut Cx, path_under_files_dir: &str, mime: &str, title: &str) -> bool;
pub fn share_text(cx: &mut Cx, text: &str, title: &str) -> bool;
pub fn share_files(cx: &mut Cx, paths_under_files_dir: &[String], mime: &str, text: &str, title: &str) -> bool;
```

Paths are **relative to `files_dir()`**, never absolute and never with `..`:
that is the only folder the FileProvider serves, and the rule is the same on the
desktops so code does not differ. Each returns false when nothing was shown --
check it, as the exporter does, and offer the save dialog instead.

| | `share_file` | `share_text` | `share_files` (several, with text) |
|---|---|---|---|
| Android | the chooser, through `file_provider` | `ACTION_SEND` text/plain | `ACTION_SEND_MULTIPLE` |
| Windows | the share UI (`DataTransferManager`), or the file selected in Explorer | the share UI | the share UI |
| Linux | a Save dialog (the portal), then the file shown in the file manager | **false** | one file and no text, as `share_file`; else **false** |
| macOS | `NSSharingServicePicker` beside the window | the picker | the picker |
| iOS | `UIActivityViewController` (a popover on an iPad) | the sheet | the sheet |

---

## 10. Receiving: links, share sheets and drops

### 10.1 Saying what the app takes

The other direction is declared once, in the build:

```toml
# Cargo.toml: the links and share_in features, and in build.rs:
#   links: vec!["notesx:".to_string()]   -- notesx://... opens the app; an https://host/path is a verified link
#   modules: vec!["inbound".to_string()] -- the Inbound element
[features]
default = ["links", "share_in"]
links = ["rdil/links"]
share_in = ["rdil/share_in"]   # the app is in the share sheet (text/plain, image/*, */*)
```

| | `links: vec!["myapp:".into()]` | `links: vec!["https://host/path".into()]` | `share_in: vec!["text/plain".into()]` |
|---|---|---|---|
| Android | `VIEW` filters on `dil.DilInbound` | the same with `autoVerify` (App Links) | `SEND` / `SEND_MULTIPLE` filters; files copied into the cache first |
| iOS | `CFBundleURLTypes` | associated domains (Universal Links) | a share extension, `PlugIns/Share.appex` |
| macOS | `CFBundleURLTypes` | -- | -- |
| Windows | the scheme under `HKCU\Software\Classes`, on first run | -- | -- (needs an MSIX package) |
| Linux | `x-scheme-handler/myapp` in the `.desktop` file | -- | -- |

Without either word the app links none of it and `Inbound` is unknown to
rdilc.

### 10.2 Listening: `Inbound`

```dil fragment
Inbound {
    id: inbound
    onShared: {
        if (text != "") {
            app.body = app.body == "" ? text : app.body + "\n\n" + text
        }
        for (let i = 0; i < files.length; i++) {
            if (mimeTypes[i] == "text/plain") {
                app.body = app.body + "\n\n" + app.readText(files[i])
            }
        }
        app.status = dTr("Received a share.")
        app.page = 0
    }
    onLinkOpened: {
        // notesx://append/<text>
        if (url.startsWith("notesx://append/")) {
            app.body = app.body + "\n" + url.slice(16, url.length)
            app.status = dTr("Appended from a link.")
        }
    }
}
```

`Inbound` draws nothing. `onShared` gets `text`, `files` (readable local
copies) and `mimeTypes`, in matching order; `onLinkOpened` gets `url`. It also
has `launchUrl` (the link that started the app, `""` from the launcher),
`lastUrl`, `linkCount`, `lastText`, `lastSubject`, `lastFiles` and `shareCount`.
The link that started the app waits for the screen and arrives as the first
`onLinkOpened`. A link given to a second launch goes to the running app on
Windows and Linux even without `single_instance`.

For an app with pages, a link usually opens one: with a `.nav` file, the handler
is `Nav.open(url)` (see `samples/links` and the navigation section of the
reference).

**Trying it:**

```text
adb shell am start -a android.intent.action.VIEW -d "notesx://append/hello"
adb shell am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "shared text"
start notesx://append/hello          # Windows, after one run
open notesx://append/hello           # macOS
xdg-open notesx://append/hello       # Linux
.\tools\preview.ps1 -App samples\targetsguide --link notesx://append/hello --share-text "shared text"
```

> **Verified links** (`https://...`) are inert until the host serves the files
> the build writes templates of in `gen/links/`:
> `/.well-known/assetlinks.json` (fill in the signing certificate's SHA-256) and
> `/.well-known/apple-app-site-association` (the team id).

> **iOS** files from the share extension travel through the app group
> `group.<bundle id>`; a device build signs the extension with its own profile
> (`--share-profile`). A free Personal Team cannot have an app group: text and
> links still arrive, files do not.

### 10.3 Drag and drop

On the desktops (and from another app on an Android tablet in split screen),
files and text can be dropped on a `DropArea`:

```dil fragment
// a variation: drop a file on the editor to append it
Rectangle {
    width: fill
    height: 120
    radius: 12
    color: drop.containsDrag ? Theme.primaryContainer : Theme.surfaceVariant
    DropArea {
        id: drop
        anchors.fill: parent
        onDroppedFiles: {
            for p in paths {
                app.body = app.body + "\n" + app.readText(p)
            }
        }
        onDroppedText: { app.body = app.body + "\n" + text }
    }
}
```

`samples/links` has a drop area, the share target and the links together.

---

## 11. The clipboard and opening links

```dil fragment
Button {
    text: dTr("Copy")
    onClicked: {
        Clipboard.setText(app.body)
        Platform.vibrate(20)              // a tick on a phone; nothing on a desktop
        app.status = dTr("Copied.")
    }
}
Button {
    text: dTr("Paste")
    onClicked: { app.body = app.body + Clipboard.text }
}
```

`Clipboard.text` is a reactive read and `Clipboard.setText(s)` a call from a
handler. Beyond text: `hasImage`, `image` (an `image://clipboard/<n>` name an
`Image` shows), `saveImage(path)`, `setImage(path)`, `files`, `setFiles(paths)`,
`html`, `setHtml(html, plain)`, `formats`, `hasFormat(mime)`, `data(mime)` and
`setData(mime, data)`.

> **Android 12+** shows a toast every time an app *reads* the clipboard. rdil
> reads it only when something reads `Clipboard.text` after the app became
> active -- so read it **on demand** (in the Paste handler, as above), never in a
> binding that is always on screen.

| | text | picture | files | other MIME types |
|---|---|---|---|---|
| Android | ClipboardManager | `content://`, copied to the cache; written through the FileProvider | the same | ClipData HTML; others as a file |
| Windows | the Win32 clipboard | `PNG` + `CF_DIBV5` | `CF_HDROP` | `HTML Format`; others registered under their MIME name |
| Linux | Wayland `wl_data_device` / X11 selections | `image/png` | `text/uri-list` + GNOME's | the selection's own targets |
| macOS, iOS | `NSPasteboard`, `UIPasteboard` | yes | yes | as the type's UTI |

**Opening a link** is `Dil.openUrlExternally(url)` from a handler -- a browser for
`https:`, the dialer for `tel:`, mail for `mailto:` -- true when something took
it:

```dil
Button { text: dTr("Open the DIL site"); onClicked: { Dil.openUrlExternally("https://example.com/dil") } }
```

Android sends an `ACTION_VIEW` intent; Windows and the preview the shell; Linux
the OpenURI portal, else `xdg-open`; the Mac `NSWorkspace`; iOS
`UIApplication openURL`.

---

## 12. Permissions

### 12.1 The model

There is one spelling for a permission everywhere: **Android's full name**,
`"android.permission.CAMERA"`. Each target maps it to what it has:

| | what happens on a request |
|---|---|
| Android | the system's runtime dialog, for permissions the manifest lists |
| Windows, Linux | nothing to ask: granted at once (the person's switches live in the OS settings) |
| macOS | camera, microphone and Bluetooth prompt through macOS (with `usage` sentences); everything else is granted |
| iOS | camera, microphone, photos, Bluetooth and notifications prompt; everything else is granted |
| preview | always granted |

### 12.2 From a screen

```dil fragment
property string mic: "android.permission.RECORD_AUDIO"

Label {
    text: Platform.hasPermission(app.mic) ? dTr("Microphone: allowed") : dTr("Microphone: not allowed")
}
Button {
    text: dTr("Allow the microphone")
    visible: !Platform.hasPermission(app.mic)
    onClicked: { Platform.requestPermission(app.mic) }
}
```

(a variation; the exporter asks for notifications, below). `Platform.hasPermission`
is a read, so it may sit in a binding: it recomputes when a request comes back
**and whenever the app returns to the front** -- the person may have changed it
in Settings meanwhile. `Platform.requestPermission(name, ...)` takes up to eight
names and may only be called from a handler; its answer *is*
`hasPermission()` changing. This is the declarative way: the screen shows what
is true, and the button disappears by itself when it is granted.

### 12.3 From Rust, with an answer

```rust
// Android (rdil::host is rdil_host_android there)
rdil::host::permissions::request_permissions(
    cx,
    &["android.permission.BLUETOOTH_SCAN".into(), "android.permission.BLUETOOTH_CONNECT".into()],
    |cx, all_granted| {
        if all_granted { start_scan(cx) } else { show_why_we_need_it(cx) }
    },
);
```

`done` runs on the frame thread with whether **every** permission was granted;
on a platform with no permission model it runs before the call returns.

### 12.4 What each feature needs

| feature | Android manifest | the request | Apple |
|---|---|---|---|
| internet | `INTERNET` (normal: no dialog) | -- | `allow_http` for plain `http://` |
| vibrate | `VIBRATE` (normal) | -- | -- |
| notifications | merged by the `notifications` feature | `Notification.requestPermission()` (Android 13+) | iOS prompts |
| microphone | merged by `AUDIO record` | `RECORD_AUDIO` | `usage.microphone` |
| camera | `CAMERA` only if you capture yourself | `CAMERA` | `usage.camera` |
| Bluetooth | `BLUETOOTH_SCAN` (`neverForLocation`), `BLUETOOTH_CONNECT`; before Android 12 `bluetooth`, `BLUETOOTH_ADMIN`, `ACCESS_FINE_LOCATION` with `maxSdkVersion="30"` | `rdil_bt::request_access()` asks for the right set by version | `usage.bluetooth` |
| files | none: the pickers need no storage permission | -- | -- |
| exact alarms | merged by `notifications`/`alarms` | `rdil_notify::can_schedule_exact(cx)`, `open_exact_alarm_settings(cx)` | -- |

> **No storage permission.** A rdil app never needs `READ_EXTERNAL_STORAGE` or
> `MANAGE_EXTERNAL_STORAGE`: its own folders are its own, and everything else
> goes through the pickers and the share sheet, which grant access to one
> document at a time. Play reviews those permissions strictly; not asking is
> the easy path.

---

## 13. Notifications and background work

### 13.1 Notifications from a screen

The exporter posts one when an export lands:

```dil fragment
FileDialog {
    id: saveDialog
    ...
    onAccepted: {
        app.status = dTr("Exported to %1").arg(saveDialog.selectedFile)
        Notification.show(dTr("Note exported"), app.fileName, "open:note")
    }
}
```

and its Settings tab shows the permission and asks for it:

```dil
Label {
    text: Notification.permitted ? dTr("Notifications: allowed") : dTr("Notifications: not allowed")
}
Button {
    text: dTr("Allow notifications")
    visible: !Notification.permitted
    onClicked: { Notification.requestPermission() }
}
```

The calls: `Notification.show(title, body, payload)`,
`schedule(title, body, date)`, `scheduleIn(title, body, delayMs)`, `cancel(id)`,
`cancelAll()`; the reads: `permitted`, `lastTap` (the payload of the last tap)
and `tapCount`. A moment is a `date` (`Date.now().addDays(1)`,
`Date.ymd(2026, 9, 2, 9, 30)`), never a number of milliseconds, which an
`int`'s 32 bits do not hold.

### 13.2 From Rust: channels, progress, taps

```rust
use rdil_notify::{Channel, Importance, Notification, Tap};

rdil_notify::create_channel(cx, &Channel { id: "exports".into(), name: "Exports".into(), description: "When an export is done".into(), importance: Importance::Default });

let n = Notification {
    channel: "exports".into(),
    title: "Exporting".into(),
    body: "note.note".into(),
    ongoing: true,
    progress: 40,                          // the same id again moves the bar
    progress_max: 100,
    ..Default::default()
};
let id = rdil_notify::show(cx, &n);

fn on_tap(cx: &mut rdil_ui::Cx, t: &Tap) { router::open(cx, &t.payload) }
rdil_notify::set_tap_hook(cx, Some(on_tap));
```

The tap of a notification that launched the app is kept until a hook is set.

### 13.3 Background work

```rust
fn backup(_cx: &mut rdil_ui::Cx, _t: &mut rdil_work::Task) -> rdil_work::Result {
    // no screen here: files, rdil_net (a blocking send is fine), rdil_sql, rdil_notify
    if copy_exports_to_server() { rdil_work::Result::Success } else { rdil_work::Result::Retry }
}

rdil_work::register_task("backup", backup); // at start-up, before anything runs
```

```dil
Button { text: dTr("Back up hourly"); onClicked: { Work.schedulePeriodic("backup", "", 3600000) } }
```

and the `background_work` feature. A task runs when the system says so, with
the app open, in the background, or long gone (then in a process with no
screen).

### 13.4 What each target does

| | notifications | scheduled notifications | background work | downloads | push |
|---|---|---|---|---|---|
| Android | NotificationManager, channels | AlarmManager; exact when allowed; survive reboots | JobScheduler (≥ 15 min period, ~10 min a run) | `download()` in a job; `systemDownload()` = DownloadManager | FCM (`PUSH`) |
| Windows | WinRT toasts (AppUserModelID `DIL.<id>`) | ScheduledToastNotification (a repeat queues 32) | Task Scheduler under `\DIL\<id>\` | in a task; BITS | -- |
| macOS, iOS | `UNUserNotificationCenter` | yes | -- | -- | -- |
| Linux | -- (not implemented) | -- | -- | -- | -- |
| preview | shown as a toast | logged | never scheduled; `rdil_work::run()` runs one in-process | -- | -- |

On a target with nothing, the calls do nothing and say so in the log; a screen
that uses `Notification.show` still builds and runs everywhere. An app that must
tell the person something on Linux uses a `Toast.show(...)` in-app instead.

> **Android icon.** The status-bar icon is `res/drawable-*/ic_notification.png`
> when the app ships one -- white on transparent -- else the launcher icon, which
> comes out as a plain square.

The full story, alarms included (`rdil_alarm`, the `alarms` feature), is the reference's
[Notifications and background work](REFERENCE.md#notifications-and-background-work);
`samples/notifywork` is the probe.

---

## 14. The window on a phone

### 14.1 The safe area

An Android window is edge to edge: the system bars and the camera cutout sit
over it. By default rdil lays the screen out **inside** the safe area, so nothing
is hidden and the bars' band is filled with `Theme.window`. `Screen.safeTop`,
`safeBottom`, `safeLeft` and `safeRight` say how much the bars cover, in dp.

**Edge to edge** is the model: the window's colour reaches every edge, a
`ToolBar` that is the `header` pads itself by `Screen.safeTop` (a footer by
`safeBottom`), and the content between is inset by what is left. A bar written
inside that content -- a `Page`'s own `header` or `footer` under a window with
none, a `TabBar` or a `NavigationBar` there -- adds no inset of its own: the
window has already kept it clear (it used to add the status bar's height a
second time). So the bar whose colour should reach under the status bar is the
window's `header`, not a page's. The exporter
has a switch for it:

```dil fragment
property bool edgeToEdge: false

ApplicationWindow {
    anchors.fill: parent
    edgeToEdge: app.edgeToEdge
    ...
}

Switch {
    text: dTr("Edge to edge")
    checked: app.edgeToEdge
    onToggled: { app.edgeToEdge = checked }
}
```

The status- and navigation-bar **icons** follow `Theme.window`: dark icons over
a light window, light over a dark one (as on iOS), so a light theme no longer
gets white-on-white icons.

### 14.2 Full screen, and the navigation bar alone

```dil fragment
property bool fullScreen: false

ApplicationWindow {
    visibility: app.fullScreen ? Window.FullScreen : Window.Windowed
}
```

| written | Android | desktops | iOS |
|---|---|---|---|
| `visibility: Window.FullScreen`, `Platform.setFullScreen(b)` | immersive sticky: both bars hidden, a swipe shows them for a moment | the window full screen (as F11) | the status bar and home indicator hidden |
| `hideNavigationBar: true`, `Platform.setHideNavigationBar(b)` | the navigation bar only; the status bar stays | -- | -- |
| `topGapColor: c`, `Platform.setTopGapColor(c)` | the band above the safe area (the cutout's, or the status bar's) in that colour, icons black or white to contrast | -- | -- |
| `Platform.setKeepAwake(b)` | the display does not dim | the display does not sleep (Linux: the Inhibit portal; Mac: an IOPMAssertion) | `idleTimerDisabled` |

`Screen.fullScreen` reads whether the window is full screen now, however it got
there (F11 included), so a menu item can show the right tick.

The exporter's keep-awake switch also persists, so it has to be applied again
on start -- a variation the sample leaves out for brevity:

```dil fragment
persist property bool keepAwake: false
Component.onCompleted: { Platform.setKeepAwake(app.keepAwake) }

Switch {
    text: dTr("Keep the screen on")
    checked: app.keepAwake
    onToggled: {
        app.keepAwake = checked
        Platform.setKeepAwake(checked)
    }
}
```

### 14.3 The soft keyboard

Nothing to do. While an editor has focus, the host measures the keyboard and
**shrinks the frame the screen lays out in**: the page, a footer and every popup
lay out again above it, and a focused field inside a `ScrollView`, `ListView` or
`Flickable` asks it to scroll into view. `Screen.keyboardHeight` and
`Screen.visibleHeight` are there for a screen that wants the numbers.

The keyboard's kind comes from the field: `inputMethodHints: Dil.ImhDigitsOnly`,
`Dil.ImhEmailCharactersOnly`, `Dil.ImhNoPredictiveText`..., and
`echoMode: TextInput.Password`. On iOS the same hints pick the keyboard type, the
Return key and AutoFill. A field takes focus from a *tap*, so a finger scrolling
past it does not raise the keyboard.

> **Android needs a JDK at build time** for rdil's input-method bridge (a small
> Java class carried inside `libmain.so`). Without one the app still builds, and
> editors only hear raw key events -- no composing, no suggestions. `build.ps1`
> finds `JAVA_HOME` or Android Studio's JBR and prints `ime bridge javac ...`
> when it has one.

### 14.4 Rotation

Rotation reaches the screen as a size change: `Screen.orientation` becomes
`"landscape"`, `Screen.width` and `height` swap, and the next frame lays out
again -- without the activity restarting, because the manifest lists
`orientation|screenSize` in `configChanges`. To lock it:

| Android | iOS |
|---|---|
| `android:screenOrientation="portrait"` on the activity | `"orientations": { "iphone": "portrait" }` |

There is no run-time orientation lock call.

### 14.5 Text size, dark mode, density

`Screen.fontScale` is the system's font-size setting and `sp` the unit that
follows it (`font.pixelSize: 16sp`); every control's text is written in `sp`
already. `Screen.darkMode` is the system's dark mode; the exporter follows it
once, at start:

```dil
Component.onCompleted: { Theme.dark = Screen.darkMode }
```

(`Theme.dark: Screen.darkMode` as a binding would follow it live.) The
display-size setting changes the density, which rdil follows without a restart.

### 14.6 Haptics

`Platform.vibrate(ms)` is a 1-80 ms pulse -- feedback for a touch, clamped so it
is never mistaken for a ring. Android needs `VIBRATE` in the manifest (and does
nothing without it); iOS maps it to an impact weight; desktops do nothing.
`rdil_ui::screen::platform::vibrate_pattern(cx, ..)` is the long, repeating one alarms use.

---

## 15. The window on a desktop

### 15.1 Size, place, DPI

The first window opens at the manifest's `default_size` (dp), never smaller than
`min_size`, and **remembers** where and how big it was left. `Screen.width` and
`height` are the window's, and follow a resize. Each window is per-monitor DPI
aware: dragging it to a 150 % monitor changes `Screen.devicePixelRatio`, and
everything is redrawn sharp in the same dp.

> **Size limits.** `ApplicationWindow { minimumWidth: 600; minimumHeight: 500;
> maximumWidth: 900 }` limits how small or large the user may drag the window
> on a desktop, in dp, on top of the manifest's `min_size` (the larger minimum
> wins); changing one while the app runs puts the window inside the new limits.
> On a phone they stop nothing -- the screen *is* the window. Windows is built
> and checked; the Linux host (X11 normal hints, Wayland/libdecor min and max
> size) and the macOS host (`contentMinSize`/`contentMaxSize`) are written but
> **not yet compiled or run** (2026-10-19).

### 15.2 Full screen

F11 toggles it on Windows and Linux; F11 and `⌃⌘F` on the Mac (which also has
the green button). `visibility: Window.FullScreen` and `Platform.setFullScreen()`
do it from the app, and `Screen.fullScreen` follows all of them.

### 15.3 More windows

A `Window` written in a `.dil` is a real window on Windows, Linux (X11) and the
Mac, owned by the app's (it stays above it, minimises and closes with it):

```dil fragment
// a variation: a print preview in a window of its own
Window {
    id: previewWindow
    width: 420; height: 600
    title: dTr("Preview")
    flags: Dil.Tool                         // Dil.Window, Dil.Dialog, Dil.FramelessWindowHint ...
    onClosing: (close) => { app.status = dTr("Preview closed.") }
    ScrollView {
        anchors.fill: parent
        Label { width: parent.width; text: app.body; wrapMode: Text.Wrap; padding: 16 }
    }
}
ToolButton { text: dTr("Preview"); onClicked: { previewWindow.show() } }
```

On a phone (and on iOS) the same `Window` is drawn over the whole screen,
modal, and Back closes it -- so the code above is fine on every target. Popups
(`Menu`, a `ComboBox` list, `ToolTip`, `Dialog`) are borderless windows of their
own on the desktops, so a menu near the edge can hang past the window as a
native one does. `Application.screens` lists the monitors and a `Window`'s
`screen:` puts it on one. `samples/multiwin` shows all of it.

### 15.4 The Mac's menu bar, and its keys

Every Mac app gets the application, Edit and Window menus. A `MenuBar` the app
declares is **not** drawn in the window on the Mac -- its items become menus in
the screen's menu bar, between Edit and Window:

```dil fragment
// a variation: the exporter's own menu
ApplicationWindow {
    header: MenuBar {
        MenuBarItem {
            text: dTr("File")
            onClicked: { fileMenu.open() }
            Menu {
                id: fileMenu
                MenuItem { text: dTr("Open..."); onTriggered: { openDialog.open() } }
                MenuItem { text: dTr("Export..."); onTriggered: { app.export() } }
            }
        }
    }
}
```

On Windows and Linux the same bar is drawn in the window; on a phone, put
actions in the ToolBar instead (`Dil.platform.isDesktop` can choose).

**`Ctrl` is `⌘`** on the Mac, the rule: a `Shortcut { sequence: "Ctrl+S" }` is
⌘S there, and the physical Control key reads as `Meta`. Text fields take the
Mac's editing keys (⌘←, ⌥←, ⌘⌫ ...) by themselves.

### 15.5 One instance, and the command line

With `single_instance`, a second launch hands its arguments -- a file, a link --
to the running window and exits (Windows: its own message; Linux:
`org.freedesktop.Application` over D-Bus). Windows' host also takes, for
testing and support: `--log` (a log file under the data folder's `logs\`),
`--console`, `--renderer gl|d3d11`, `--warp`, `--shot <bmp>`, and
`--unregister` (removes the file types, URL schemes, toasts and tasks it
registered). Linux: `DIL_BACKEND=wayland|x11`, `--log` into
`$XDG_STATE_HOME/<id>/logs`. Mac: `--log`, `--renderer gl`; the log otherwise
goes to the unified log (Console.app, subsystem = the bundle id).

### 15.6 Starting programs

A desktop app can run another program with the `Process` element or
`rdil_process` -- opt-in, the `process` feature; on Android and iOS the word
changes nothing (they cannot start programs). See the reference's
"Starting programs".

---

## 16. Secrets: `rdil_secret`

The exporter's API token must not sit in a file anyone with the disk can read.
`rdil_secret` seals it with a key **the platform keeps**:

```rust
// exporter.rs
const TOKEN_KEY: &str = "notesexporter.token";

pub fn save_token(cx: &mut Cx, token: &str) -> bool {
    let path = token_path(cx);
    if token.is_empty() {
        // gone, or never there
        return std::fs::remove_file(&path).is_ok() || !std::path::Path::new(&path).exists();
    }
    let Some(sealed) = rdil_secret::seal(TOKEN_KEY, token.as_bytes()) else { return false };
    write_all(&path, &sealed)
}

pub fn load_token(cx: &mut Cx) -> String {
    let sealed = std::fs::read(token_path(cx)).unwrap_or_default();
    // A blob that no longer opens (Android: the app's data was cleared, or the keystore
    // reset) is "ask again", never corruption.
    if sealed.is_empty() {
        return String::new();
    }
    rdil_secret::open(TOKEN_KEY, &sealed).and_then(|p| String::from_utf8(p).ok()).unwrap_or_default()
}
```

```dil fragment
function secretsAvailable() -> bool reads() native { return crate::exporter::secrets_available(); }
function saveToken(t: string) -> bool native { return crate::exporter::save_token(self.cx(), &t); }
function loadToken() -> string native { return crate::exporter::load_token(self.cx()); }

Component.onCompleted: { app.token = app.loadToken() }

TextField {
    id: tokenField
    width: fill
    echoMode: TextInput.Password
    placeholderText: dTr("API token")
    text: app.token
}
Button {
    text: dTr("Save token")
    onClicked: {
        app.token = tokenField.text
        app.status = app.saveToken(app.token) ? dTr("Token sealed.") : dTr("Could not seal it.")
    }
}
```

`secretsAvailable()` says `reads()`: it reads nothing but its (no) parameters,
so a binding (`text: app.secretsAvailable() ? ...`) may call it.

| | the key | survives |
|---|---|---|
| Android | AES-256-GCM under a key made inside AndroidKeyStore (hardware-backed where there is hardware); API 23+ | not an uninstall, "clear data" or a keystore reset |
| Windows | DPAPI, bound to the signed-in user (`key_name` as entropy) | the user's profile |
| Linux | the Secret Service (the desktop's keyring), over D-Bus | the keyring |
| macOS | the Keychain: a generic password under the bundle id; the "blob" is only its name | the Keychain |
| iOS | the Keychain, `AfterFirstUnlockThisDeviceOnly` | this device only |
| elsewhere | `available()` is false | -- |

Every call is a keystore round trip (on Android a few JNI calls): seal once
when the value changes, not on every use. Any thread. And treat a failed
`open()` as "ask again": that is what it means after a phone restore.

---

## 17. Building and shipping each target

`docs/BUILD_ENVIRONMENT.md` sets up a machine from nothing; this is the
day-to-day.

### 17.1 Android

```powershell
.\build.ps1 samples\targetsguide                     # out\targetsguide.apk (arm64-v8a)
.\build.ps1 samples\targetsguide -Install            # + adb install (-Serial <id> for one device)
.\build.ps1 -Project D:\work\my-app -Install         # an app outside this repository
.\build.ps1 samples\targetsguide -Debug -Install     # a debug build: out\targetsguide-debug.apk
.\build.ps1 samples\targetsguide -Aab                # + out\targetsguide.aab
.\build.ps1 samples\targetsguide -Aab -Armv7         # + a 32-bit lane for old phones
```

No Gradle: cargo builds `libmain.so`, then `aapt2`, `zipalign` and
`apksigner`. Each app builds in `build\<abi>-<app>\` and comes out as
`out\<app>.apk`, so several install side by side.

| | |
|---|---|
| version | `version_name = "1.4.2"` in `[package.metadata.rdil]` → `1.4.2` / `10402` (or `version_code` given), or `"version"` in a `Manifest.json` beside `Cargo.toml`; `-Install` checks the installed one matches |
| signing | `keys\debug.keystore` unless `RDIL_KEYSTORE`, `RDIL_KEY_ALIAS`, `RDIL_STORE_PASS`, `RDIL_KEY_PASS` name your release (or Play upload) key -- for the APK and the bundle |
| Play | `-Aab` needs `BUNDLETOOL_JAR` and a JDK; upload `<app>-native-debug-symbols.zip` for symbolised crashes |
| size | an empty app is ~230-270 KB; this one, with the controls, notifications and links, is ~460 KB |
| minSdk | 24 (Android 7.0) by default (`-MinSdk`) |

On Linux and the Mac, `./build.sh samples/targetsguide` builds the same APK
(`--install`, `--aab`, `--armv7`).

### 17.2 Windows

```powershell
.\build.ps1 -Platform windows samples\targetsguide          # out\targetsguide-win64\notesexporter.exe + .zip
.\build.ps1 -Platform windows samples\targetsguide -Run     # and start it
```

One executable, the C runtime linked statically, no DLLs of its own, the
assets inside it as a resource. Ship the `.zip`; there is no installer and no
MSIX (which is why there is no share *target* on Windows). The first run
registers file types, URL schemes and the toast identity per user; `--unregister`
takes them out.

### 17.3 Linux

```sh
tools/linux/bootstrap.sh                                # what is missing, and the apt line
./build.sh --platform linux samples/targetsguide                # out/targetsguide-linux-x86_64/ and the AppImage
./build.sh --platform linux --arch aarch64 samples/targetsguide # cross-built for 64-bit ARM
./build.sh --platform linux --no-appimage samples/targetsguide  # stop at the folder
```

One executable linked only against `libc`, `libm`, `libdl`, `libpthread` and
`librt`, against a Debian 11 sysroot -- so it runs on any distribution with
glibc 2.31 or later (2020 on). Wayland, X11, EGL, fontconfig and D-Bus are
opened at run time: **a missing library turns its feature off with one log line
and never stops the app**. The AppImage needs no `libfuse2`.

### 17.4 macOS

```sh
./build.sh --platform macos samples/targetsguide                       # universal .app + .zip, signed ad hoc
./build.sh --platform macos --mac-arch arm64 --run samples/targetsguide
./build.sh --platform macos --sign "Developer ID Application: You (TEAMID)" --notarize myprofile --dmg samples/targetsguide
```

macOS 12 or later. An unsigned download is quarantined by Gatekeeper
(right-click > Open the first time); `--sign` with a Developer ID turns on the
hardened runtime with only the entitlements the `usage` keys need,
`--notarize` submits and staples, and `--dmg` also makes a disk image. `--store`
makes the Mac App Store's package instead, signed inside the App Sandbox:
[Release](RELEASE.md), section 11.4.

### 17.5 iOS and iPadOS

```sh
# iOS and iPadOS: DIL builds them (./build.sh --platform ios ... in the DIL tree); rdil's
# iOS host is not built yet.
```

iOS 16 or later, iPhone and iPad in one app; a device build needs a signing
identity and a development profile (a free Personal Team's last seven days).
App Store and TestFlight packaging are not built.

### 17.6 Every target from one place

`build-all-windows.ps1` and `build-all-android.ps1`, `tools/linux/build-all.sh` and
`tools/macos/build-all.sh` build every app with the matching manifest; `tests\rdil-test.ps1`
and `tests/rdil-test.sh` run the suites.

---

## 18. Per-target gotchas, and what is not verified yet

**Android**

- `android.app.lib_name` must be `main`, and `result_activity` needs its
  activity in *your* manifest ([section 3](#31-android-androidmanifestxml)).
- Leave a change out of `configChanges` and Android recreates the activity for
  it -- the screen is rebuilt and non-`persist` state is lost.
- Reading the clipboard shows a toast on Android 12+: read on demand.
- The process can be killed whenever the app is not visible: save in
  `onSuspended` (or make it `persist`).
- Without a JDK at build time there is no input-method bridge (no composing
  text). Watch for the `ime bridge` line.
- A scan for Bluetooth devices before Android 12 also needs location switched on
  (`rdil_bt::scan_needs_location_on()`).
- A `NativeActivity` never hears `onNewIntent`: notification taps, links and
  shares come in through rdil's trampolines, which is why their activities are in
  the merged manifest.

**Windows**

- No share target (it needs MSIX): files reach the app by "Open with" and the
  command line; `share_file()` without the share UI selects the file in Explorer.
- No push (WNS). No Bluetooth Classic (RFCOMM): BLE only.
- Escape does not close the window; mouse Back is `Key_Back`.

**Linux**

- No notifications, no background work, no `share_text`.
- `share_file` is a Save dialog then "show in the file manager".
- `Window` elements as real windows are X11's; check your compositor on Wayland.
- Owed: a pass on real desktops for the portals, the Secret Service, the
  clipboard's picture and file formats and Bluetooth (BlueZ); several were
  compile-checked and run under emulation rather than on a desktop.

**macOS**

- `MacManifest.json` is required to build. A device used without its `usage`
  sentence is refused with a log line.
- `pick_folder()` has no hook yet. No background work, no push.
- A private CA must be a real CA certificate (`basicConstraints CA:TRUE`); a bare
  self-signed leaf is refused as an anchor.
- Owed: the Metal renderer on a Mac with a Metal device, and the arm64 slice run on
  Apple Silicon. Everything else was re-run on the macOS VM on 2026-12-15 (D91).

**iOS**

- `run()` never returns; `quit()` does nothing.
- No `Window`s as windows, no menu bar, no hot reload, no push, no background
  work, Bluetooth in the foreground only.
- `usage` sentences are a build error when missing for a device the Android
  manifest uses.
- Owed: device passes for share extensions with files (needs an app group) and
  VoiceOver for sliders and editors.

**The preview**

- It builds the `.dil` files and the app's own Rust modules (the `mod` lines of its
  `main.rs`), so native functions call the app's code ([section 6](#61-the-apps-own-folders)).
- `Dil.platform` is the PC's unless `--os` says otherwise.
- Every permission reads as granted: `Platform.hasPermission()` is true, and so
  is `Notification.permitted` (a `requestPermission()` answers yes), as on a
  phone where the person allowed everything; `Notification.show()` becomes a
  toast; background work is never scheduled. To see the "not allowed" branch of
  a screen, look at it on a device, or bind it to a property you can `--set`.
- `--link`, `--share-text`, `--share-file` feed `Inbound` without a phone.
- Settings are not kept unless `--settings <file>`.

---

## 19. Where to go next

- The reference, [`REFERENCE.md`](REFERENCE.md): "The platform: Screen,
  Application, Clipboard, Settings, Back", "Picking files, FileDialog and the
  camera", "Building for Windows" / "Linux" / "macOS" / "iOS", "Notifications and
  background work", "Links, shares and drops", "Safe area", "Build integration".
- [`docs/BUILD_ENVIRONMENT.md`](BUILD_ENVIRONMENT.md): a machine from nothing.
- The probes: `samples/pickprobe` (pickers, camera, share), `samples/links`
  (links, shares, drops, the rich clipboard), `samples/notifywork`
  (notifications, work, downloads, push), `samples/openprobe` ("Open with",
  single instance), `samples/multiwin` (windows and popups), `tools/macos/menuprobe`
  (the Mac's menu bar).
- And this guide's app, [`samples/targetsguide`](../samples/targetsguide).
