# Fetch — `dil::net` from a screen

Six pages, one per thing the network module does, and nearly all of it over HTTPS.
It is the worked example for DIL's network module, and it is small on purpose:
the network code is the `native` functions in `fetch.dil` and the templates in
`fetch_app.h`, and there is nothing else.

```
CMakeLists.txt        imports DIL and calls dil_android_app()
AndroidManifest.xml   the package, the label, INTERNET and ACCESS_NETWORK_STATE
main.cpp              the Application, the frame counter, and where files go
fetch.dil             the screen, and the whole of the network code
fetch_app.h           what the screen's native blocks reach for
fetch_json.cpp        the JSON page's rows, the one file that names ui::Slide
fetch.preview.cpp     the same, for the desktop preview
```

| page | what it is for |
|---|---|
| **Simple** | a GET, a POST, a deliberately slow GET and a pair of redirects |
| **Download** | ten megabytes to a file, with a bar that moves and a Cancel that works |
| **Upload** | a multipart body — two fields and a file — with its own bar |
| **Session** | cookies that survive a restart, a request that retries, a certificate pin |
| **JSON** | a real API's answer parsed and shown, and a document built here and posted |
| **More** | the HTTP cache, a list streamed a row at a time, a `WebSocket { }` echo, and a request through a proxy that asks |

## Build and run

```powershell
.\build.ps1 samples\fetch              # -> out\fetch.apk, package com.example.dil.fetch
.\build.ps1 samples\fetch -Install     # ...and start it on the attached phone
.\tools\preview.ps1 -App samples\fetch      # the same screen on the desktop
```

The preview fetches for real: `dil::net` has a WinHTTP backend on the desktop, so
tapping **GET** there asks `httpbin.org` and shows the same answer the phone
shows. Everything but the platform's own User-Agent is the same on both.

## What it demonstrates

**A handler is an ordinary handler.** `dil::net::get()` returns at once; the
lambda runs on the frame thread at the top of the frame the response landed in,
so it writes the screen's properties exactly as an `onClicked` does. There is no
queue of the app's own and nothing to post back to a UI thread. The same is true
of a progress callback, which is why the two bars are written the way they are.

**An idle app stays idle.** DIL draws on demand. Tap **Slow GET**, which takes
three seconds to answer, and watch `frames` in the toolbar: it stands still for
those three seconds and then goes up by exactly one. A worker calls
`dil::wake_host()` when the response is ready, and that one frame is what takes
it.

**Redirects are DIL's, not the platform's.** **Redirect** asks for
`/redirect/2`, which answers with two 302s, the second of them relative.
`dil::net` follows them itself — so `http` to `https` is followed, a POST
answered with 303 continues as a GET, `max_redirects` means something, and the
URL under the status line is where the answer really came from.

**Ten megabytes never sit in memory.** The Download page sets
`Request::download_to`, so the bytes go to the file as they arrive. The bar
follows `Progress::fraction()`, which is the received count over
`Content-Length`; a server that gives no length leaves it at -1, and the bar
goes indeterminate rather than lying. **Cancel** breaks the connection under the
worker, the request finishes once with `Error::Cancelled` through its handler,
and the half a file it had written is removed.

**An upload is a body that is pulled, not held.** The Upload page makes a file
and sends it as one part of a `Multipart` body alongside two fields. The file is
read off disk while the request is being sent, and the length is still exact, so
the server gets a Content-Length and the bar gets a total.

**A session is the jar, the retries and the pin.** `cookies::enable(true)` puts
the jar in the settings store — the same file a `persist property` uses — so
**Set** then killing the app then **Send** still sends the cookie.
**Retry a 503** asks for a status the server uses to say "not now", with two
extra tries and a growing wait; `Response::attempts` is what the line underneath
reads. **Learn pin** asks the server for its own public-key pin
(`Tls::report_peer_pin`), and then **Right pin** insists on it and succeeds while
**Wrong pin** fails with `tls` before a byte of the answer is read.

**The network is something the screen is told about.** The word next to
`frames` in the toolbar is `dil::net::status()` — "wifi", "cellular, metered",
or "offline" in red. It is not polled by the screen and it is not a `bind`:
`app::watch_network()` hands `dil::net::watch_status()` a handler that writes
two properties, and DIL wakes exactly one frame when the answer changes. Switch
the phone's wifi off with the app sitting there drawing nothing and watch the
word change. In the preview, the panel's **network** buttons say it changed
without anything being unplugged.

**JSON is a value, in and out.** The JSON page's **Fetch JSON** asks
`httpbin.org/json`, which answers with a little slideshow, and
`Response::json()` parses it. Three typed fields go straight onto the screen —
`doc["slideshow"]["title"].to_string()` and its like — and the array of slides
goes through twenty lines of `fetch_json.cpp` into a `dil::VecModel<Slide>`,
which the page repeats. Those twenty lines are the honest measure of what the
declarative layer over `dil::net` will one day do for a screen.

Reading cannot fail: one of httpbin's slides has an `items` array and the other
does not, and the one that does not reads as nothing rather than as a case to
check for. A body that is not JSON at all comes back as a null value and a line
and a column, which the page shows in red.

**Post JSON** goes the other way. A `dil::json::Value` is built in C++ —
`body["from"] = "DIL"`, a nested array, and a nineteen-digit integer — dumped
into the request, echoed back by the server, parsed again here and
pretty-printed onto the screen. The big integer comes back exactly as it went
out, because `dil::json` keeps an `int64` apart from a `double`.

**The status is a value, not only a callback.** `inFlight` is
`bind "dil::net::in_flight()"` and `cookies` is
`bind "(int)dil::net::cookies::count()"`, both read once per frame drawn.
Nothing about a request is knowable only through its handler — `Handle::status()`,
`Handle::progress()` and `Handle::response()` are all readable at any moment,
which is what the declarative layer over `dil::net` needs in order to wrap it.

**The cache answers without asking.** The More page's **Fetch twice** turns on
`dil::net::cache` (in the app's own directory) and asks `httpbin.org/cache/60`
twice. The server says the answer is fresh for a minute, so the second one comes
out of the cache -- `Response::from_cache` -- in a few milliseconds rather than
a round trip; the line says which was which and how long each took. **Clear
cache** empties it.

**A list that is never whole.** **Stream a list** asks jsonplaceholder's
`/photos`, five thousand objects in one array, through
`json::stream_elements()`: each row is handed over the moment its bytes are in
and then dropped, so the body is never in memory at once; the count and a title
move as it streams.

**A WebSocket is an element.** `WebSocket { id: echo; url: app.wsUrl }` sits in
`fetch.dil` with no native code at all. **Connect** sets `active`,
echo.websocket.org greets it, **Say hello** is `echo.sendTextMessage(...)`, and
what comes back is `onTextMessageReceived`. On the phone it is DIL's own
framing over a `java.net.Socket`; in the preview, WinHTTP's WebSocket.

**A proxy that asks.** Type a proxy's `host:port`, a user (`DOMAIN\user` for
NTLM) and a password, and **GET through it** sends the Simple page's GET that
way, answering the proxy's 407 with Basic, Digest, NTLM or Negotiate --
whichever it asks for. `python tests/net-http/proxy_server.py --origin 18180 --proxy
ntlm:18183` on a computer on the same wifi will do (it accepts `DOM\alice` /
`s3cret`); on Android the request goes over DIL's own HTTP/1.1 client, since
`HttpURLConnection` would answer a proxy with Basic only.

## Where it fetches from

`httpbin.org` for everything but the download, because it echoes what it was
sent, which makes a POST and a multipart body worth looking at, and because
`/delay/3`, `/redirect/2`, `/status/503` and `/cookies/set` are each exactly one
of the things above. The download is Cloudflare's speed-test endpoint, which
answers with as many bytes as it is asked for and a Content-Length to match.

The More page adds `httpbin.org/cache/60` (fresh for a minute), jsonplaceholder's
`/photos` (five thousand rows) and `wss://echo.websocket.org`.

They are properties on the root element, so any of them can be pointed somewhere
else without touching a line of C++.

## Reading the network log

```powershell
adb shell setprop debug.dil.net 1
adb logcat -s dilnet
```

Every request logs the method and URL going out, any redirect it followed, any
retry it waited for, and the status, the size and the time coming back.

## Where the rest is

The paths below are DIL's, in DIL's repository: rdil's `crates/rdil-net` and
`crates/rdil-json` follow them.

- The reference: Networking in DIL's dil/README.md,
  which ends with "the ground for a declarative layer" -- what a wrapper over
  `dil::net` may rely on
- The API: `dil/net/dil_net.h`
- The core — redirects, retries, cancellation, streaming, progress, the pool:
  `dil/net/dil_net.cpp`
- The Client, the body builders and the cookie jar: `dil/net/dil_net_client.cpp`,
  `dil_net_body.cpp`, `dil_net_cookies.cpp`
- The Android backend, `java.net.HttpURLConnection` over plain JNI:
  `dil/net/dil_net_android.cpp`
- The desktop backend, WinHTTP: `dil/net/dil_net_win32.cpp`
- Reachability: `dil/net/dil_net_status.cpp`, with ConnectivityManager under
  `dil_net_status_android.cpp` and the Network List Manager under
  `dil_net_status_win32.cpp`
- JSON — the value, the parser, the printer: `dil/json/dil_json.h`, and
  `Response::json()` in `dil/json/dil_json_net.cpp`
- The host suite, which has a fake server so all of the above is testable with no
  network: DIL's `tests/net-core/net-unit-test.ps1`
- The JSON suite, which links no network at all: `tests/net-core/json-unit-test.ps1`
- The suite that does use the network, over WinHTTP, case for case with what the
  phone does: DIL's `tests/net-core/net-win32-test.ps1`
- The HTTP cache, cookie jars and the public suffix list, proxy authentication,
  WebSocket (`dil/net/dil_net_ws.h`, and the element in
  `dil/controls/common/web_socket.dil`) and streamed JSON
  (`dil/json/dil_json_stream.h`), with their suites in `tests/net-http/`
- The plans this was built to: the plan and
  the plan
