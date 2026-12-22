# 1. Your first app

**Modules:** `rdil` (the crate every app depends on, with each host), `rdilc::build` (the
build), `preview` (the desktop preview).

By the end of this page you will have your own app, running on your computer
and on a phone, and you will have changed it.

## What rdil is, in one paragraph

You describe what the screen looks like in `.dil` files: "a button here, a
label there, the label says how many times the button was pressed". A program
called **rdilc** (the rdil compiler) turns each `.dil` file into Rust when you
build. That Rust is compiled with the rest of your app into an Android APK, a
Windows `.exe`, or a program for Linux or macOS. Nothing is interpreted
on the phone: what runs there is plain compiled code.

## What you need

- The repository checked out, and its tools installed as
  [Build environment](../BUILD_ENVIRONMENT.md) describes (Rust, the Android SDK and
  NDK, and the Visual Studio build tools for Windows programs and the preview).
- A PowerShell window open at the repository's `rust` folder. Every command on
  this page is typed there.
- A phone is **not** needed until step 5.

## Step 1 — Copy the template

rdil ships an empty app, `templates/app`. Copy it, and give the copy a name:

```powershell
Copy-Item templates\app samples\hello -Recurse
```

Inside `samples\hello` you now have:

| file | what it is |
| --- | --- |
| `blank.dil` | the screen: what the app shows |
| `main.rs` | the Rust entry point; a few lines that start the screen |
| `android.rs` | the same entry point as Android loads it (leave it as it is) |
| `Cargo.toml` | the project: the app's name and which parts of rdil it uses |
| `build.rs` | the build recipe: which `.dil` files make up the app |
| `AndroidManifest.xml` | the Android package name, the app's label, its permissions |
| `WindowsManifest.json`, `LinuxManifest.json`, `MacManifest.json`, `IosManifest.json` | the same for the other systems |

## Step 2 — Rename it

1. Rename `blank.dil` to `hello.dil`.
2. Open `hello.dil`. The line `Blank : Item {` says "a component called
   `Blank`, built on an `Item`". Change `Blank` to `Hello`. The rule: the
   component's name is the file's name with a capital letter.
3. Open `main.rs` and change the two names:

   ```rust
   include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));      // the .dil files, compiled
   include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs")); // the platform's host

   fn main() -> std::process::ExitCode {
       dil_start(|app| app.run::<hello::Hello>()) // "run the screen called Hello, in hello.dil"
   }
   ```

4. Open `build.rs` and change `blank.dil` to `hello.dil`. Open `Cargo.toml` and change
   both `name = "blank"` lines to `name = "hello"`.
5. Open `AndroidManifest.xml`: change `package="..."` to something of your own,
   such as `com.example.hello`, and `android:label` to `Hello`. Leave
   `android.app.lib_name` as `main`.

## Step 3 — See it on your computer

```powershell
.\tools\preview.ps1 -App samples\hello
```

The first time takes a few minutes (it builds the preview). A window opens,
shaped like a phone, showing a title bar, "Hello from rdil" and a button. Click
the button: the count goes up.

The **preview** is a desktop program that runs your screens with the same
code the phone runs, so you can work without a phone. Close it when you are
done.

## Step 4 — Change something

Replace everything in `hello.dil` with this:

```dil
Hello : Item {
    id: app

    property int taps: 0

    ApplicationWindow {
        anchors.fill: parent

        header: ToolBar {
            Label { stretch: 1; text: "My first app" }
        }

        Column {
            anchors.centerIn: parent
            spacing: 16

            Label {
                text: "You pressed the button {app.taps} times"
            }

            Button {
                text: "Press me"
                highlighted: true
                onClicked: { app.taps += 1 }
            }

            Button {
                text: "Start again"
                enabled: app.taps > 0
                onClicked: { app.taps = 0 }
            }
        }
    }
}
```

Run the preview again. Some things to notice — each is explained properly in
the [next guide](02-the-language.md):

- `property int taps: 0` is a value the screen remembers, starting at 0.
- `"... {app.taps} times"` puts the value inside the text. When `taps`
  changes, the text changes by itself. You never "update the label".
- `onClicked: { ... }` is what happens when the button is pressed.
- `enabled: app.taps > 0` is also kept up to date by itself: the second button
  greys out whenever the count is 0.

If you make a mistake — say `app.tapz` — the build stops with the file, the
line and what is wrong. rdil finds these mistakes before the app runs.

## Step 5 — Put it on a phone

Plug in an Android phone with **USB debugging** switched on (Settings → About
phone → tap "Build number" seven times, then Settings → Developer options →
USB debugging). Then:

```powershell
.\build.ps1 samples\hello -Install
```

This builds `out\hello.apk`, installs it and starts it. Without `-Install` it
only builds the APK.

## Step 6 — A Windows program (optional)

```powershell
.\build.ps1 samples\hello -Platform windows -Run
```

The same app, as a Windows `.exe` in `out\hello-win64\`. Linux and macOS
builds are described in [Targets](../TARGETS.md).

## Where your app can live

An app does not have to sit inside `samples\`. Any folder works:

```powershell
.\build.ps1 -Project C:\work\hello -Install
```

The only link between your app and rdil is the version its crates name in
`Cargo.toml` (`rdil = "1"`). The build picks the rdil installed for that version (or
this working tree, with `-LocalRdil`); [Versions](../../RDIL_VERSIONS.md) has the rules.

## Switching features on

Most of rdil is free: an app that does not use a feature does not pay for it.
Some features are big enough that you switch them on by name, as Cargo features in
`Cargo.toml`:

```toml
[features]
default = ["sql", "audio", "notifications"]
android = []
sql = ["rdil/sql"]                     # a database
audio = ["rdil/audio"]                 # sound
notifications = ["rdil/notifications"] # system notifications
```

Each guide in this series says which feature it needs, if any.

## Common mistakes

| what you see | why |
| --- | --- |
| `unresolved module hello` | `build.rs` still lists `blank.dil`, or the file is not called `hello.dil` |
| `cannot find type Hello in module hello` | the component's name in the `.dil` is not the one `main.rs` runs |
| the app installs but shows the old screen | the phone is running the old copy: run with `-Install` again, it replaces it |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | another app with the same package name is on the phone: uninstall it, or change `package` |

## Next

[2. The rdil language](02-the-language.md) explains properties, bindings and
handlers — the three ideas everything else is built on.
