# 5. The platform: screen, settings, files and links

**Modules:** `rdil-ui` (insets, keyboard, settings, the clipboard; simulated
on the desktop) and `rdil-ui` (links and shares other apps send yours).

A screen often needs to know about the device it runs on — how big it is, dark
mode or not — and to ask small things of it: remember a setting, copy some
text, open a web page. None of this needs Rust.

## The screen: size, rotation, dark mode

`Screen.*` reads the display. A binding that reads it updates by itself when
the phone rotates or the person switches to dark mode:

```dil
Adaptive : Rectangle {
    color: Screen.darkMode ? "#101014" : "#fafafa"

    Column {
        anchors.centerIn: parent
        spacing: 8
        Text {
            color: Screen.darkMode ? "white" : "black"
            text: "{Math.round(Screen.width)} × {Math.round(Screen.height)} dp, {Screen.orientation}"
        }
        Text {
            color: "gray"
            text: Screen.orientation == "landscape" ? "Wide layout" : "Tall layout"
        }
    }
}
```

| | |
| --- | --- |
| `Screen.width`, `Screen.height` | the room the app has, in dp |
| `Screen.orientation` | `"portrait"` or `"landscape"` |
| `Screen.darkMode` | the system's dark-mode setting |
| `Screen.fontScale` | the system's text-size setting (1 is normal) |
| `Screen.safeTop`, `safeBottom`, ... | what the status bar, navigation bar and camera cut-out cover |
| `Screen.keyboardHeight` | how much the on-screen keyboard covers; 0 when it is away |

Text sizes written with **`sp`** follow the person's text-size setting:
`font.pixelSize: 16sp`. Every control already does.

`Dil.platform.os` says which system the app runs on (`"android"`, `"windows"`,
`"linux"`, `"osx"`, `"ios"`), for the rare screen that should differ.

## Remembering things: persist

Write `persist` in front of a property and its value is saved, and comes back
the next time the app starts:

```dil
Settings : ColumnLayout {
    persist property bool   sounds: true
    persist property string nickname: ""
    persist property int    tab: 0

    Switch { text: "Sounds"; checked: sounds; onToggled: { sounds = checked } }
    TextField {
        text: nickname
        placeholderText: "Nickname"
        onTextChanged: { nickname = text }
    }
    Label { text: "Opened on tab {tab}" }
}
```

That is all: no file to open, no "save" button. It works for `bool`, `int`,
`real`, `string`, `color`, lists, structs and enums. The first run gets the
value written after `:`.

In the preview, `--settings <file>` keeps the values between runs, so
`.\tools\preview.ps1 --settings my.ini`.

## Short messages: Toast

```dil
Saver : Column {
    Button { text: "Save"; onClicked: { Toast.show("Saved") } }
    Button { text: "Sync"; onClicked: { Toast.show("Syncing in the background", Toast.Long) } }
}
```

A toast is the small grey message that appears near the bottom and goes away
by itself.

## The clipboard and web links

```dil
Sharing : Column {
    spacing: 8
    property string code: "DIL-2026"

    Text { text: "Your code: {code}" }
    Button { text: "Copy"; onClicked: { Clipboard.setText(code); Toast.show("Copied") } }
    Button { text: "Open the website"; onClicked: { Dil.openUrlExternally("https://example.com") } }
    Button { text: "Call us"; onClicked: { Dil.openUrlExternally("tel:+15551234567") } }
}
```

`Dil.openUrlExternally()` hands a link to whatever the system opens it with: a
browser, the phone dialler for `tel:`, the mail app for `mailto:`.

## The app going to the background

A component's root hears the app come and go:

```dil
Lifecycle : Column {
    property int returns: 0
    onActivated: { returns += 1 }      // back in front
    onSuspended: { console.log("in the background: save your work now") }
    Text { text: "Came back {returns} times" }
}
```

On a phone the system may end a backgrounded app without warning, so
`onSuspended` is the moment to save.

## Asking for a permission

Android asks the person before an app may use the camera, the microphone,
notifications and so on. The permission must also be listed in
`AndroidManifest.xml`:

```dil
Camera : Column {
    property bool allowed: Platform.hasPermission("android.permission.CAMERA")

    Text { text: allowed ? "Camera allowed" : "Camera not allowed" }
    Button {
        text: "Allow the camera"
        visible: !allowed
        onClicked: { Platform.requestPermission("android.permission.CAMERA") }
    }
}
```

`hasPermission` updates by itself when the person answers. In the preview it
is always true.

## Picking a file

```dil
Picker : Column {
    property string picked: ""

    FileDialog {
        id: dialog
        title: "Choose a picture"
        nameFilters: ["Pictures (*.png *.jpg)"]
        onAccepted: { picked = selectedFile }
    }
    Button { text: "Choose…"; onClicked: { dialog.open() } }
    Text { text: picked == "" ? "Nothing yet" : picked }
}
```

On Android this is the system's document picker, and `selectedFile` is a copy
of the file the app can read; on Windows it is the usual Open dialog. On
Android the app needs the `result_activity` feature and the
`dil.DilResultActivity` entry in its manifest — see
[Picking files](../REFERENCE.md#picking-files-filedialog-and-the-camera).

## Links and shares that open your app

An app can be opened by a link (`myapp://item/42`, or a web address you own),
and can appear in the share sheet of other apps. Say which in `build.rs` and `Cargo.toml`:

```rust
// build.rs
rdilc::build::app(&["main.dil"], &rdilc::build::Options {
    links: vec!["myapp:".to_string()],          // links that start with myapp: open this app
    modules: vec!["inbound".to_string()],       // the Inbound element
    ..Default::default()
});
```

```toml
# Cargo.toml: the two features, which carry the platforms' code
[features]
default = ["links", "share_in"]   # share_in: it accepts what other apps share
links = ["rdil/links"]
share_in = ["rdil/share_in"]
```

On Windows a link scheme is registered for the user when the app starts. On Android, rdil
does not yet write the manifest's intent filters for links and shares (DIL's `LINKS` and
`SHARE_IN` do): add them to `AndroidManifest.xml` by hand until it does.

and listen with an `Inbound` element (it draws nothing):

```dil
Links : Column {
    property string page: ""
    property list<string> received: []

    Inbound {
        onLinkOpened: { page = url }        // also the link that started the app
        onShared: { received = files }       // copies the app can read
    }
    Text { text: page == "" ? "Started from the launcher" : "Opened at {page}" }
    Text { text: "{received.length} files shared" }
}
```

To try it on a phone:
`adb shell am start -a android.intent.action.VIEW -d "myapp://item/42"`.
In the preview: `.\tools\preview.ps1 --link myapp://item/42`.

## Going further

- [Targets](../TARGETS.md) — every platform's manifests, permissions, files
  and sharing
- [The platform reference](../REFERENCE.md#the-platform-screen-application-clipboard-settings-back)

## Next

[6. Talking to Rust](06-talking-to-cpp.md) — when the screen needs your own code.
