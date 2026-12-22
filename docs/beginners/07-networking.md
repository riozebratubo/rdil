# 7. Networking: rdil_net

**Module:** `rdil-net` — an HTTP client (GET, POST, downloads, uploads), plus
WebSocket, TCP and UDP. **Switch it on:** add `rdil-net = "1"` to the app's
`[dependencies]`; an app that never uses it carries none of it.

This page fetches a web page from a screen, then shows the same thing done
properly in Rust.

## Before you start

On Android the app must be allowed to use the network. In
`AndroidManifest.xml`, inside `<manifest>`:

```xml
<uses-permission android:name="android.permission.INTERNET" />
```

The desktop preview needs nothing.

## Three rules worth knowing first

1. **Nothing waits.** A request returns at once; your code is called later,
   when the answer arrives. The screen never freezes while a server is slow.
2. **Answers arrive on the frame thread.** The function you give is called on
   the same thread as your handlers, so it may change the screen directly.
3. **Nothing throws.** A failure is a value you check: no answer at all, or an
   answer such as 404.

## Your first request

A screen reaches `rdil_net` through a `native` function (see
[Talking to Rust](06-talking-to-cpp.md)):

```dil
Fetcher : ColumnLayout {
    id: page

    property string url: "https://example.com/"
    property bool   busy: false
    property string status: ""
    property string body: ""

    function fetch() native {
        self.set_busy(true);
        let (me, url) = (self.me(), self.url().to_string());
        rdil_net::get(self.cx(), &url, move |cx, r| {
            let (status, body) = (r.summary(), r.text()); // "200 OK", or why it failed
            me.with(cx, move |s| {
                s.set_busy(false);
                s.set_status(status);
                s.set_body(body);
            });
        });
    }

    Button {
        text: page.busy ? "Fetching…" : "Fetch"
        enabled: !page.busy
        onClicked: { page.fetch() }
    }
    Label { text: page.status }
    Label { Layout.fillWidth: true; wrapMode: Text.WordWrap; text: page.body }
}
```

What happens when the button is pressed:

1. `fetch()` sets `busy`, so the button greys out and says "Fetching…".
2. `rdil_net::get()` starts the request and returns immediately.
3. When the answer comes, the `move |cx, r| { ... }` part — a **closure**, a
   function written in place — runs on the frame thread, and fills in the
   status and the body.

`let me = self.me();` keeps a handle to the screen for the closure to use later.
`me.with(cx, ...)` reaches the screen through it, at the start of the next frame; if the
screen has gone by then, nothing happens.

## Checking what came back

```rust
fn arrived(s: &mut PageNative<'_>, r: &rdil_net::Response) {
    if r.failed() {                     // no answer at all: offline, timeout, bad address
        s.set_outcome(format!("No answer: {}", r.message));
        return;
    }
    if !r.ok() {                        // the server answered, with an error status
        s.set_outcome(r.summary());     // "404 Not Found"
        return;
    }
    s.set_payload(r.text());            // the body, as text
}
```

(`PageNative` is the native view rdilc writes for a component called `Page`: what `self` is
in its native bodies, and what `me.with` hands you.)

`failed()` means the server never answered; `ok()` means it answered with a
success status (200–299). A 404 is an answer, so it is not `failed()` but it is
not `ok()` either.

## Sending data: POST

```rust
fn send_note(s: &mut PageNative<'_>, text: &str) {
    let r = rdil_net::Request::new(rdil_net::Method::Post, "https://example.com/notes")
        .header("Accept", "application/json")
        .content(format!("{{\"text\":\"{text}\"}}"), "application/json")
        .timeout(5000, 20000)           // 5 s to connect, 20 s between pieces of the answer
        .retries(2);                    // try again twice if the network hiccups

    let me = s.me();
    rdil_net::send(s.cx(), r, move |cx, done| {
        let said = done.summary();
        me.with(cx, move |s| s.set_outcome(said));
    });
}
```

Build JSON with `rdil_json` rather than by gluing strings, as here — see
[JSON](08-json.md).

## Downloading a file, with a progress bar

```rust
fn get_big_file(s: &mut PageNative<'_>, to_path: &str) {
    let (me, me2) = (s.me(), s.me());
    let progress: rdil_net::ProgressHandler = std::sync::Arc::new(std::sync::Mutex::new(move |cx: &mut rdil_ui::Cx, p: &rdil_net::Progress| {
        let f = p.fraction();           // 0..1, or -1 when the size is not known
        me2.with(cx, move |s| s.set_progress(f as f64));
    }));
    rdil_net::download(s.cx(), "https://example.com/big.zip", to_path,
        move |cx, r| {
            let said = if r.ok() { "saved".to_string() } else { r.summary() };
            me.with(cx, move |s| s.set_outcome(said));
        },
        Some(progress));
}
```

## Showing a spinner while anything is loading

`rdil_net::in_flight()` is how many requests are still running. Bind to it:

```dil
Busy : Item {
    property int loading: 0 bind "rdil_net::in_flight()"
    BusyIndicator { anchors.centerIn: parent; running: loading > 0 }
}
```

## Cancelling

Every call returns a `Handle`. Keep it if you may want to stop the request:

```rust
thread_local! {
    static SEARCH: std::cell::RefCell<rdil_net::Handle> = std::cell::RefCell::default();
}

fn type_ahead(s: &mut PageNative<'_>, q: &str) {
    SEARCH.with_borrow(|h| h.cancel()); // the previous search is no longer wanted
    let me = s.me();
    let url = format!("https://example.com/search?q={}", rdil_net::percent_encode(q));
    let h = rdil_net::get(s.cx(), &url, move |cx, r| {
        let text = r.text();
        me.with(cx, move |s| s.set_payload(text));
    });
    SEARCH.with_borrow_mut(|old| *old = h);
}
```

A cancelled request's handler still runs, once, with `error == Cancelled`.

## Common mistakes

- **Every request fails on the phone but works in the preview.** The
  `INTERNET` permission is missing from the manifest.
- **`http://` addresses fail with `Unsupported`.** rdil refuses unencrypted
  traffic unless the request's `tls.allow_cleartext` says otherwise (and on
  Android the manifest must allow it too). Use `https://`.
- **Calling `rdil_net::send_blocking(request)` from a handler.** That is the
  *waiting* form: it freezes the app until the server answers. It is meant for
  background tasks, which have a thread of their own.

## Going further

- `samples/fetch` — five pages covering the whole module
- [Declared requests](09-declared-requests.md) — describe your API in a file,
  and call it with no Rust
- [Networking reference](../REFERENCE.md#networking) — cookies, TLS pinning,
  the HTTP cache, WebSocket, TCP, UDP

## Next

[8. JSON](08-json.md)
