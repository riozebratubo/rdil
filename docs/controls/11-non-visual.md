# 11. Elements that draw nothing

A few things in `controls/` are not drawn at all. Like a `Timer`, they sit
in the tree, owned by the component that writes them -- they start when it is
built and stop, close or are killed when it goes -- and every one of their
handlers runs on the frame thread, so a handler can write the screen's state
directly. Each is a native Rust class underneath, declared to rdil in a short
`.dil`; the module it belongs to is opt-in, so an app that never writes one
links none of it.

| element | for | opt in with |
|---|---|---|
| `Process` | starting a program and talking to it (desktop) | the `process` feature |
| `WebSocket` | a WebSocket connection | the networking module, as any request |
| `Inbound` | links that open the app, and what is shared to it | the `links` and `share_in` features, `links` and the `inbound` module in `build.rs` |
| `Audio`, `MediaPlayer`, `SoundEffect`, `AudioRecorder` | playing and recording sound | the `audio` feature and the `audio` module |
| `Navigator` | serving a route table | `routes` in `build.rs` -- [chapter 8](08-navigation.md#navigator-and-routes) |

The pattern is the same for all of them: **write properties to configure it,
call functions to make it act, handle signals to hear back, bind to read-only
properties to show its state.**

## Process

A program started and talked to -- a process object. Desktop only (Android
and iOS cannot start programs); the `process` feature builds it.

```dil
Devices : VerticalLayout {
    property string listing: ""
    property string status: ""
    spacing: 8

    Process {
        id: adb
        onStandardOutputReceived: { listing += data }
        onFinished: { status = exitCode == 0 ? "done" : "adb failed ({exitCode})" }
        onErrorOccurred: { status = message }
    }

    Button {
        text: adb.running ? "Running..." : "List devices"
        enabled: !adb.running
        onClicked: { listing = ""; adb.startWith("adb", ["devices", "-l"]) }
    }
    Label { text: status; color: Theme.onSurfaceVariant }
    TextArea { readOnly: true; text: listing; height: 200; font.family: "monospace" }
}
```

The output comes as text, in chunks as the pipe hands them over -- a line may
be split between two -- and `finished(exitCode)` after the last chunk.

| | |
|---|---|
| written | `program`, `workingDirectory`, `mergeStandardError` |
| read | `arguments`, `running`, `processId`, `exitCode`, `errorString` |
| called | `start()`, `startWith(program, arguments)`, `setArguments(list)`, `setEnv(name, value)`, `write(text)`, `closeWriteChannel()`, `kill()` |
| handled | `started`, `standardOutputReceived(data)`, `standardErrorReceived(data)`, `finished(exitCode)`, `errorOccurred(message)` |

The program is killed with the component that holds it (and, by default, with
the app, crash included). The Rust side is `rdil::process`: see *Starting
programs* in the reference.

## WebSocket

A WebSocket connection, as follows, over `rdil_net::ws`.

```dil
Echo : VerticalLayout {
    property string heard: ""
    property string draft: ""
    width: fill
    spacing: 8

    WebSocket {
        id: live
        url: "wss://echo.websocket.org"
        active: true
        onTextMessageReceived: { heard = message }
    }

    Label { text: "Connection: {live.statusText}"; color: Theme.onSurfaceVariant }
    HorizontalLayout {
        spacing: 8
        TextField { stretch: 1; text: draft; onTextEdited: { draft = text } }
        Button {
            text: "Send"
            enabled: live.status == 1 && draft != ""
            onClicked: { live.sendTextMessage(draft); draft = "" }
        }
    }
    Label { text: heard }
}
```

`active: true` opens it, `false` closes it, and a new `url` while active
reconnects. `status` reads as numbers -- 0 connecting, 1 open,
2 closing, 3 closed, 4 error -- and `statusText` as the word. A binary message
is base64 (rdil has no byte type). Plain `ws://` is refused unless
`cleartext: true`, as a request's plain `http` is.

| | |
|---|---|
| written | `url`, `active`, `requestedProtocols` (`"a, b"`), `origin`, `cleartext`, `pingInterval`, `proxy` |
| read | `status`, `statusText`, `errorString`, `protocol`, `closeCode`, `closeReason`, `bufferedAmount`, `handshakeStatus` |
| called | `open()`, `close()`, `closeWith(code, reason)`, `sendTextMessage(text)`, `sendBinaryMessage(base64)`, `setHeader(name, value)` |
| handled | `opened(protocol)`, `textMessageReceived(message)`, `binaryMessageReceived(message)`, `closed(code, reason)`, `errorOccurred(message)`, `statusChanged(status)` |

It is closed (1001, going away) when the component that writes it goes. The
reference's *WebSocket* section has the Rust client and the platform details.

## Inbound

Links that open the app, and what is shared to it from other apps. What the app
answers to is declared once, in its build:

```rust
// build.rs: the links the app answers to, and the Inbound element
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    links: vec!["myapp:".to_string(), "https://example.com/app".to_string()],
    modules: vec!["inbound".to_string()],
    ..Default::default()
});
```

```toml
# Cargo.toml
[features]
default = ["links", "share_in"]
links = ["rdil/links"]
share_in = ["rdil/share_in"]
```

(On Android rdil does not yet write the manifest's intent filters for these; add them to
`AndroidManifest.xml` by hand until it does.)

```dil fragment
Notes : ApplicationWindow {
    property string lastShared: ""
    property int images: 0

    Inbound {
        id: inbound
        onLinkOpened: { if !Nav.open(url) { Nav.settings() } }
        onShared: { lastShared = text; images += files.length }
    }
}
```

`linkOpened(url)` is said for every link -- **including the one that started
the app** -- and `shared(text, files, mimeTypes)` for every share; the files
are readable copies the app may keep. A Navigator turns a link into its route
with one line, as above.

| | |
|---|---|
| read | `launchUrl`, `lastUrl`, `linkCount`, `lastText`, `lastSubject`, `lastFiles`, `shareCount` |
| handled | `linkOpened(url)`, `shared(text, files, mimeTypes)` |

The platform part -- intent filters, associated domains, the Windows
registration -- is generated from the two words; see *Links, shares and drops*
in the reference and `samples/links`.

## Audio

Four elements, built with the `audio` feature and module (`audio_mp3`, `audio_ogg`, `audio_flac` add those
decoders, `AUDIO record` the microphone):

| element | for |
|---|---|
| `Audio` | playing a sound file or asset: music, a voice note |
| `MediaPlayer` | the same player under the longer names and numbers, for ported code |
| `SoundEffect` | short sounds decoded once and played with low latency; presses in quick succession overlap |
| `AudioRecorder` | the microphone into a WAV file, with a level meter |

```dil dilc=--module,audio
Player : VerticalLayout {
    Audio {
        id: music
        source: "music/theme.ogg"
        loops: Audio.Infinite
        volume: 0.8
    }
    SoundEffect { id: click; source: "sounds/click.wav" }

    Button {
        text: music.playing ? "Pause" : "Play"
        onClicked: { click.play(); music.toggle() }
    }
    Slider {
        width: fill
        from: 0
        to: music.duration
        value: music.position
        onMoved: { music.seek(value) }
    }
}
```

`position` and `duration` are milliseconds, which is why the Slider can bind to
them directly. Each element's full interface, audio focus on Android,
recording with permissions, formats and the Rust side are in the
**[Audio guide](../AUDIO.md)**; the reference's *Audio* section is the
specification.

## Navigator

The element that serves a `.nav` route table: `Navigator { routes: Nav; stack:
stack }`, written beside the StackView it manages. It draws nothing and takes
no room. Its properties -- `routes`, `stack`, `persist`, `reload` -- and the
`placeOf()` function it may hold are described in
[chapter 8](08-navigation.md#navigator-and-routes).

Next: [Making your own controls](12-your-own-controls.md).
