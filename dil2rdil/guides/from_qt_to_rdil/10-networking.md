# 10. Networking

Qt gives you `QNetworkAccessManager` + `QNetworkRequest` + `QNetworkReply` +
`QJsonDocument` (and `XMLHttpRequest`/`fetch`-style in QML). rdil gives you three
layers, each optional:

| layer | what | you write |
| --- | --- | --- |
| `rdil_net` | HTTP client, Rust | closures in Rust |
| `rdil_json` | JSON value/parser/printer, Rust | Rust |
| `.req` + `Request` element | *declared* requests, compiled to typed Rust | a `.req` file, then a `.dil` element or generated Rust types |

On the phone `rdil_net` is `java.net.URL` / `HttpURLConnection` over plain JNI —
**no Java, no `classes.dex`**, `hasCode="false"` stays true. On Windows it is WinHTTP, on
Linux libcurl, on the Mac `NSURLSession`, with the same API (down to pinning and a
private CA).

Manifest: `INTERNET`; add `ACCESS_NETWORK_STATE` only if you ask what the
network *is*.

## The four rules

1. **Async by default.** Every call returns at once (a small worker pool does the
   I/O).
2. **One thread rule.** Every callback — handler, progress, streamed chunk,
   network change — runs on the **frame thread**, in order, at the top of the next
   frame. Writing a screen property from one is as ordinary as from `onClicked`.
3. **Nothing throws.** A failure is a value: `Response::error` (an enum) and
   `Response::message`.
4. **Pay for what you use.** Split across translation units; an app that names
   none of it links none of it (no worker pool, no JNI net glue, no cookie jar).

## A request

```rust
rdil_net::get(cx, "https://example.com/status", |_cx, r| {
    if r.ok() {
        println!("{}, {} bytes", r.status, r.size());
    } else {
        println!("{}", r.summary());
    }
});
```

| Qt | rdil |
| --- | --- |
| `manager->get(QNetworkRequest(url))`, `finished` signal | `rdil_net::get(cx, url, \|cx, r\| {...})` |
| `post`, `put`, `deleteResource`, `head`, `sendCustomRequest("PATCH")` | `post(url, body, content_type, done)`, `put`, `patch`, `del`, `head`, `send(request, done)` |
| `QNetworkRequest::setHeader/RawHeader` | `Request::header(name, value)` |
| `QHttpMultiPart`, `QUrlQuery` | `Request::form()`, multipart, `param()`, `rdil_net::Url` |
| `reply->downloadProgress` | `on_progress`; `download(url, path, done, progress)` |
| `QAuthenticator` | `basic()`, `bearer()`, Digest per origin (`.req`: `auth digest`) |
| `QSslConfiguration` | `Request::tls` (pinning, private CA, cleartext opt-in), `pin()` |
| `reply->abort()` | a handle's `cancel()` |
| `QNetworkInformation` | `rdil_net::status::status()`, `watch_status()` |
| `QNetworkCookieJar` | `rdil_net::cookies::enable()`; `Request::use_cookies` |

Writing a request out:

```rust
let r = rdil_net::Request::new(rdil_net::Method::Post, "https://example.com/notes")
    .header("Accept", "application/json")
    .content(note, "application/json")
    .param("draft", "1")
    .timeout(5000, 20000)
    .retries(2);
rdil_net::send(cx, r, |_cx, done| println!("{}", done.summary()));
```

Behaviour that differs from Qt:

- **A 404 is not an error.** `failed()` means there was *no answer*
  (`Error::BadUrl, Offline, Resolve, Connect, Timeout, Tls, Io, TooManyRedirects,
  Cancelled, Unsupported, Internal`); `ok()` is false for a bad status.
- **Redirects are followed by rdil**, not the platform: http→https is followed, a
  POST answered 301/302/303 continues as a GET with no body, `max_redirects`
  means the same everywhere, `Response::url` is the final URL. A 307/308 keeps
  the method and sends the body again — except a streamed one (`Multipart`, a
  `BodySource`), which cannot be read twice: then the 307/308 is the answer.
- **A header value with a line break (or a URL with a control character) is
  refused** with `Error::Unsupported` / `Error::BadUrl` before anything is sent,
  on every platform.
- **A `Multipart` file that is missing or changed size** fails the request with
  `Error::Io`, instead of uploading the part empty.
- The default timeouts are 15 s connect / 30 s read, and the **read timeout is the
  longest gap between two pieces of the answer**, not a transfer deadline. `.req`
  adds `timeout first-byte ... stall ...` watchdogs.
- **Do not call the synchronous `send(request)` on the frame thread** — it stops
  the app until the server answers. It's for code already on your own thread.
- **Cleartext http is refused by Android** unless the request opts in
  (`tls cleartext on` in a `.req`) — do this for a local server only.
- The **HTTP cache** is off until `rdil_net::cache::enable()` -- then it is
  `QNetworkDiskCache` with HTTP's rules, and `Request::cache_mode` is
  `CacheLoadControlAttribute` (`PreferCache`, `CacheOnly`, `NetworkOnly`,
  `NoStore`). There's no HTTP/2 control (that's the platform's).
- A **proxy that asks** (407) is answered with `proxy_user`/`proxy_password`,
  `set_proxy_credentials()`, or `http://user:pass@host:port` -- Basic, Digest,
  NTLM, Negotiate. `on_proxy_auth_required()` is
  `proxyAuthenticationRequired`, told after the fact rather than asked before.
- The response body is a `Vec<u8>` unless streamed (`on_chunk`,
  `download_to`); a JSON document is therefore held twice while parsed -- unless
  it is streamed too (`json::stream_elements()`, below).
- A server whose certificate does not match a pin is sent **nothing**, headers
  included (inside the handshake on Android, straight after it on Windows); a
  custom CA **replaces** the system store for that request.
- Idle apps draw no frames while a request is in flight and exactly one when it
  lands.

Reaching it from a `.dil` (no element needed):

```dil
Now : VerticalLayout {
    id: page
    property string url: "https://example.com/now"
    property bool   busy: false
    property string outcome: ""
    property int    inFlight: 0 bind "rdil_net::in_flight()"

    function fetch() native {
        self.set_busy(true);
        let url = self.url().to_string();
        let me = self.me();
        rdil_net::get(self.cx(), &url, move |cx, r| {
            let said = r.summary();
            me.with(cx, move |s| {
                s.set_busy(false);
                s.set_outcome(said);
            });
        });
    }
    Button { text: "Now"; enabled: !page.busy; onClicked: { page.fetch() } }
}
```

Capturing `&self` is safe: a rdil screen lives for the process. `set_<name>()`
dirties what depends on it, so the binding on `busy` and the text reading
`outcome` recompute in the frame the handler ran in. Apps of any size put those
bodies in a header (`function fetch() native { app::fetch(self); }`), as
`samples/fetch` does.

## JSON

`rdil_json` replaces `QJsonDocument` / `QJsonObject` / `QJsonArray` /
`QJsonValue` with **one** value type:

```rust
let doc = match r.json() {                 // or rdil_json::parse(text) / parse_with(bytes, options)
    Ok(v) => v,
    Err(e) => return s.set_outcome(e.summary()), // "3:17: expected ',' or '}'"
};
s.set_title(doc["slideshow"]["title"].to_str("").to_string());
s.set_count(doc["slideshow"]["slides"].size() as i32);
for slide in doc["slideshow"]["slides"].elements() {
    println!("{}", slide["title"].to_str(""));
}
```

- A `Value` is null, bool, int64, double, string, array or object; it owns what's
  under it and copies/moves normally. An object keeps parse order.
- **Reading never fails and never creates.** A missing name or wrong kind reads as
  the default you pass: `doc["a"]["b"].to_int(-1)`. (The *const* `operator[]`; the
  non-const one builds. Hold a parsed document as `const Value`.)
- **Numbers keep their kind**: an integer literal that fits int64 stays int64
  (a 19-digit id round-trips), otherwise double. `to_int()`/`to_double()` convert
  either way. (Qt stores every number as double.)
- Building: `rdil_json::object()`, `body.set("user", rdil_json::object()).set("name", "Ada".into())`,
  `push`, `dump()`, `dump_indented(n)`.
- **Strict** RFC 8259 parse with line/column errors; UTF-8 validated;
  `Options { comments, trailing_commas, max_depth = 128 }`.
- No streaming/callback parse, no JSON pointer, no schema, no arbitrary
  precision.
- `Response::json()` re-parses each call and keeps nothing; keep the value if you
  need it twice. Turning an array into typed rows for a view is a loop into a
  row model (chapter 6).

## `.req`: requests as a declarative file

A `.req` says what a request takes, where it goes and what comes back;
`rdilc` compiles it into typed Rust types. It's the third of rdil's declarative
front ends (`.dil`, `.req`, `.qry`) and shares the lexer and conventions.

```
// online.req
Service {
    id: service
    param   raw string "Base"                    // a whole address, put in as given
    base    "{Base}/api/v1/"
    header  string "Accept": "application/json"
    timeout connect 20000 read 20000
    retry   0
    cookies off
    tls     cleartext on
}

ServiceJson {
    id: servicejson
    use request Service                          // take another block's settings
    verb    post
    param   raw string "Body"
    body    raw "{Body}" type "application/json"
}

LogIn {
    id: login
    use request ServiceJson
    url  "auth/login"
    verb post
    result string
}
```

`result` forms include `string`, `bytearray`, a file, and `json object {...}`
mapped into your own Rust type:

```
GetInfo {
    id: info
    use request Common
    url "get"
    result json object {
        type native "crate::app::Info"
        member string "url"
        member string "agent" path "/headers/User-Agent": "unknown"
    }
}
```

Things `.req` gives you: `param get|post <type> "name" [: default]` (no default
= required), interpolated headers (`"{id}-{now}"`), Digest auth
(`auth digest "{User}" "{Password}"`), watchdog timeouts, `raw` params,
`use request` inheritance, generated `curl` / `.http` output for debugging
(`--dump-req`).

`{Name}` in a `base` or `url` is percent-encoded, so a value cannot add a path
segment of its own; only an interpolation-only string can be `raw`.

### From Rust

The generated types are typed request objects
(`crate::req::GetInfo::new().set_...(..).send(cx, |cx, r| .., None)`) with a `GetInfoResult`
holding the mapped value; the last argument takes a progress handler. A string-keyed
`rdil_net::req::make_request()` exists too.

### The `Request` element — no native block at all

```dil fragment
Reqapp : Item {
    id: app
    property string declaredLine: ""
    property bool busy: false

    Request {
        id: declared
        request: "info"                     // compiled in, not looked up at run time
        onFinished: { app.declaredLine = "declared: {result.agent} at {result.host}"; app.busy = false }
        onFailed:   { app.declaredLine = "declared: {failure} ({status})"; app.busy = false }
    }
    function fetchDeclared() { app.busy = true; declared.send() }
}
```

Build: `requests: vec!["online.req".into()]` in `build.rs`'s `Options`.

Rules from the implementation:

- `request:` is resolved when the `.dil` is compiled (rdilc is given the `.req`
  files with `--requests`).
- A field's rdil name is its **setter's** name (`"X-Who"` is `X_Who:`; `as key`
  renames). **A field can't be read back**; what a Request reports is its polled
  properties (`status`, `failure` as the enum `ReqFailure`, `message`, `progress`,
  ...).
- `result.<member>` reads mapped members of scalar types plus `text`, `length`,
  `path`, `filename`, `count`; nested objects, `list<T>` members and untyped json
  documents are Rust's.
- Explicit `send()`; **cancelled on destroy**, and superseded/gone requests are
  guarded by a generation counter, so a Request in a `ListView` delegate is safe.
- A property initialised with `qsTr(...)` is *derived* and has no setter — a
  handler can't assign it (use a plain property for text a handler writes).
- Bare `status`, `failure`, `message` inside a Request's handler are the
  element's, shadowing a component property of the same name.
- The whole `.req` layer costs nothing in an app with none (checked by `nm`).

## Network status

```rust
let me = self.me();
rdil_net::status::watch_status(self.cx(), move |cx, n| {
    let (said, online) = (n.summary(), n.online); // "wifi", "cellular, metered", "offline"
    me.with(cx, move |s| {
        s.set_net_status(said);
        s.set_online(online);
    });
});
```

Informational only: a request is never refused because this said offline. On
Android it's a **two-second poll while the app is on screen** (the platform
offers nothing an app without a dex class may hear); off-screen it parks and
re-reads on return. Needs `ACCESS_NETWORK_STATE`, otherwise `Unknown`/`online`.
`simulate_status()` is what the preview's network buttons and tests use.

## Sockets

`rdil_net::udp::Socket` and a TCP stream (`rdil_net::tcp`) exist for LAN protocols
(Calibre discovery, an app). Bluetooth streams share the TCP event shape
(chapter 11).

`QWebSocket` is `rdil_net::ws::Socket` in Rust and `WebSocket { }` in a `.dil`
(QtWebSockets' `url`, `active`, `status`, `sendTextMessage()`,
`onTextMessageReceived`; a binary message is base64). The Rust handle's
`on_open`/`on_message`/`on_close`/`on_error` are `connected`/`textMessageReceived`
/`disconnected`/`errorOccurred`, on the frame thread. No `permessage-deflate`,
and there is no server.

## Porting checklist

- Every `connect(reply, &finished, ...)` becomes a closure; no object lifetime to
  manage on the reply. The closure owns what it captures (`move`), and reaches the screen
  through `self.me()`.
- Replace each `QNetworkReply::error()` switch with `Response::error` +
  `status`.
- Qt's `QNetworkDiskCache` becomes `cache::enable()` once at start-up; a
  request's `CacheLoadControlAttribute` becomes `cache_mode`.
- If you were building `QJsonObject`s for bodies, do it with `rdil_json::Value`
  (or keep the body as one `raw` `.req` field).
- Cookies: `rdil_net::cookies::enable(cx, persist)` for the process's jar;
  `cookies::Jar::make()` is a `QNetworkCookieJar` of your own, named per
  request or per `Client` in `cookie_jar`. The public suffix list is built in.
- A `QJsonDocument` too big to hold, or an array read as it arrives, is
  `json::ElementStream` / `json::stream_elements()`; `QJsonDocument::fromJson`
  on a whole body is still `Response::json()`.
