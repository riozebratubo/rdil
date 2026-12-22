# Bluetooth in rdil

A guide to `rdil_bt`, rdil's Bluetooth module, built around one app that grows
section by section: **Pulse**, a heart-rate monitor. By the end it scans for
straps, connects, reads and writes characteristics, takes a stream of
notifications, remembers its strap between runs, reconnects by itself with a
back-off, can be *bound* to one strap so it never talks to another, and has a
Classic (RFCOMM) serial terminal on the side. Every piece of it is tested
against a fake peripheral, with no radio in the room.

The finished app is `samples/btguide`. Everything quoted below is from it, and
it builds:

```powershell
.\build.ps1 samples\btguide                      # the Android APK -> out\btguide.apk
.\build.ps1 samples\btguide -Install             # ...and onto the phone
.\build.ps1 samples\btguide -Platform windows    # a Windows build (WinRT BLE)
.\tools\preview.ps1 -App samples\btguide Pulse   # the desktop preview, on the desktop's radio
cargo test --manifest-path samples\btguide\tests\Cargo.toml --target-dir target   # the suites, against rdil_bt::fake
```

If you have never written a rdil app, read
[Creating an app](CREATING_AN_APP.md) first: this guide uses a
`global`, `native` functions and list properties (no row model), and explains them only
as far as Bluetooth needs. The API reference is
[`crates/rdil-bt/src/lib.rs`](../crates/rdil-bt/src/lib.rs) (short, and worth reading whole), and
[`REFERENCE.md` § Bluetooth](REFERENCE.md#bluetooth).

## Contents

1. [The map](#1-the-map)
2. [The project: one feature, and the manifests](#2-the-project-one-feature-and-the-manifests)
3. [The shape of a Bluetooth app](#3-the-shape-of-a-bluetooth-app)
4. [Step 1 — the adapter and the permissions](#4-step-1--the-adapter-and-the-permissions)
5. [Step 2 — scanning](#5-step-2--scanning)
6. [Step 3 — connecting](#6-step-3--connecting)
7. [Step 4 — what the device has](#7-step-4--what-the-device-has)
8. [Step 5 — receiving: notifications and reads](#8-step-5--receiving-notifications-and-reads)
9. [Step 6 — sending: writes](#9-step-6--sending-writes)
10. [Step 7 — errors, and reconnecting](#10-step-7--errors-and-reconnecting)
11. [Step 8 — remembering the device](#11-step-8--remembering-the-device)
12. [Step 9 — binding to one device](#12-step-9--binding-to-one-device)
13. [The shortcut: `rdil_bt::Link`](#13-the-shortcut-rdil_btlink)
14. [Classic Bluetooth: an RFCOMM serial port](#14-classic-bluetooth-an-rfcomm-serial-port)
15. [Testing without a radio: `rdil_bt::fake`](#15-testing-without-a-radio-rdil_btfake)
16. [The desktop preview](#16-the-desktop-preview)
17. [Platform notes](#17-platform-notes)
18. [Checklist and gotchas](#18-checklist-and-gotchas)
19. [API at a glance](#19-api-at-a-glance)
20. [Where the documentation and the code disagree, and gaps](#20-where-the-documentation-and-the-code-disagree-and-gaps)

---

## 1. The map

`rdil_bt` is Bluetooth for an app's **Rust**. There is no `.dil` element for it
(by design: a device link is state that outlives screens, and Rust is where
that lives); the screens see Bluetooth through properties the Rust publishes.

| piece | header | what it is |
| --- | --- | --- |
| adapter, permissions | `rdil_bt` (`lib.rs`) | `power()`, `on_power_changed()`, `request_power_on()`, `has_access()`, `request_access()`, `paired()` |
| `Scan` | `rdil_bt` (`lib.rs`) | a BLE scan: one `Advert` per advertisement heard |
| `Gatt` | `rdil_bt` (`lib.rs`) | a BLE connection: services, characteristics, read / write / subscribe, MTU, RSSI |
| `Discovery` | `rdil_bt` (`lib.rs`) | Classic inquiry: devices that are not paired yet |
| `Rfcomm` | `rdil_bt` (`lib.rs`) | a Classic serial stream (Serial Port Profile) |
| `Link` | `rdil_bt::link` | a ready-made "remembered device" loop over `Scan` + `Gatt` |
| `fake::Peripheral` | `rdil_bt::fake` | a scriptable BLE peripheral, a whole backend for tests |

Three rules hold for all of it, and the whole guide leans on them:

- **The frame thread.** Every call is made on the frame thread (where
  handlers and bindings run), and every callback runs there too, never inside
  the call that caused it. So a callback may set a screen's or a global's
  properties directly, exactly as an `onClicked` would.
- **Lifetimes are `shared_ptr`s.** `Scan::start()`, `Gatt::connect()`,
  `Rfcomm::connect()` return a `shared_ptr`, and it is the only thing keeping
  the scan or the link alive. Drop the last reference and it closes. After
  `close()` / `stop()`, *no callback of it runs again* — not even `on_closed`.
- **UUIDs are strings.** `"180d"`, `"0x180D"` and
  `"0000180d-0000-1000-8000-00805f9b34fb"` are the same service. What `rdil_bt`
  hands back is always the full lower-case form; `rdil_bt::uuid("2a37")`
  normalises one for comparing.

What runs where:

| | BLE scan + GATT | Classic (`paired`, `Discovery`, `Rfcomm`) | backend |
| --- | --- | --- | --- |
| Android | yes | yes | `android.rs` + `DilBluetooth.java` (its own dex) |
| Windows (`-Platform windows`) | yes | `paired()` lists paired **LE** devices; Discovery/RFCOMM "unsupported" | `win.rs` (raw WinRT) |
| Linux | yes (BlueZ over the system bus; its own worker thread) | `paired()` lists BlueZ's Paired devices; Discovery/RFCOMM "unsupported", as DIL's | `bluez.rs` (rdil-dbus) |
| macOS | yes (CoreBluetooth on a queue of its own; a peripheral by this Mac's identifier for it, never a MAC address; needs the `bluetooth` usage string) | Discovery/RFCOMM "unsupported", `paired()` empty, as DIL's | `apple.rs` + rdil-sys `macos/corebluetooth.rs` |
| the desktop preview | the desktop's own radio, as the desktop build ([§16](#16-the-desktop-preview)) | as the desktop | the desktop's |
| a test | yes, against `fake::Peripheral` | "unsupported" | `fake.rs` |

An app that names nothing of `rdil_bt` links none of it, its Java included.

## 2. The project: one feature, and the manifests

The app's own Rust and its one feature:

```rust
// samples/btguide/main.rs: the app's own modules
mod pulse_cxx; // src/hr_protocol.rs, pulse_link.rs, device_store.rs, serial_link.rs, pulse_bridge.rs
```

```toml
# samples/btguide/Cargo.toml
[features]
default = ["bluetooth"]
bluetooth = ["rdil/bluetooth"]
```

The `bluetooth` feature puts `rdil_bt`'s Java into the Android APK (and the radio's
backend into every build); without it the app has no Bluetooth. The right backend is
picked by the platform.

### Android: the permissions, by version

Copy the permission block of `samples/btguide/AndroidManifest.xml` (it is
`samples/btprobe`'s):

```xml
<uses-feature android:name="android.hardware.bluetooth"    android:required="false" />
<uses-feature android:name="android.hardware.bluetooth_le" android:required="false" />

<!-- Android 12 and later. -->
<uses-permission android:name="android.permission.BLUETOOTH_SCAN"
    android:usesPermissionFlags="neverForLocation" />
<uses-permission android:name="android.permission.BLUETOOTH_CONNECT" />

<!-- Android 11 and earlier. -->
<uses-permission android:name="android.permission.BLUETOOTH"       android:maxSdkVersion="30" />
<uses-permission android:name="android.permission.BLUETOOTH_ADMIN" android:maxSdkVersion="30" />
<uses-permission android:name="android.permission.ACCESS_FINE_LOCATION" android:maxSdkVersion="30" />
```

- From Android 12 (API 31) the runtime permissions are `BLUETOOTH_SCAN` and
  `BLUETOOTH_CONNECT`. `neverForLocation` promises you do not use the scan to
  locate the phone, which spares you the location permission; the price is
  that Android filters some beacon adverts out.
- Before 12, `BLUETOOTH` / `BLUETOOTH_ADMIN` are granted at install, and a
  scan needs `ACCESS_FINE_LOCATION` at run time **and location switched on**.
- `required="false"` keeps the store from hiding the app from a phone without
  Bluetooth; `power()` says `Unsupported` there.
- XML comments in the manifest must not contain `--` (`build.ps1` parses it).

### macOS and iOS: the usage string

```json
"usage": {
    "bluetooth": "Connects to your heart-rate strap."
}
```

in `MacManifest.json` / `IosManifest.json` becomes
`NSBluetoothAlwaysUsageDescription`. Without it the system kills an app that
touches CoreBluetooth; rdil's Apple backend refuses to create its central
instead, so `power()` says `Unsupported`, `has_access()` is false, and every
scan and connect fails with an error that names what to add. On iOS,
`"background_modes": ["bluetooth-central"]` is the one rdil knows for
Bluetooth — see [§17](#17-platform-notes) for what background means in rdil.

### Windows and Linux

Nothing to declare. Windows asks no permission of a desktop app; Linux talks
to `bluetoothd` on the system bus, which the distribution's policy governs.

## 3. The shape of a Bluetooth app

Before any code, the shape — because it is the part that decides whether the
app stays pleasant to work on:

```
 ┌───────────────────────────┐   reads properties, calls functions
 │ pulse.dil — the screens   │──────────────────────────────┐
 │ HeartPage, StrapsPage ... │                              ▼
 └───────────────────────────┘                ┌───────────
                                              │ global Ble  (pulse.dil)    │
                                              │ readonly properties        │
                                              │ native functions           │
                                              └──────┬───────────────▲─────┘
                                   Ble.scan() ->     │               │  Ble::set_bpm(cx, ...)
                                   bridge::scan()    ▼               │
                                              ┌────────────────────────────┐
                                              │ src/pulse_bridge.rs        │
                                              │ the only file that knows   │
                                              │ both sides                 │
                                              └──────┬───────────────▲─────┘
                                                     ▼               │ PulseEvents
                                              ┌────────────────────────────┐
                                              │ src/pulse_link.rs          │  <- tested against
                                              │ the state machine, plain   │     rdil_bt::fake
                                              │ Rust over rdil_bt          │
                                              └──────┬─────────────────────┘
                                                     ▼
                                              ┌────────────────────────────┐
                                              │ src/hr_protocol.rs         │  <- tested with bytes
                                              │ bytes <-> meaning           │
                                              └────────────────────────────┘
```

- **`hr_protocol`** knows the device's bytes and nothing else. Pure functions.
- **`PulseLink`** knows `rdil_bt` and the protocol, and not the screen. It
  reports through a struct of `std::function`s (`PulseEvents`). This is what
  the tests drive.
- **The bridge** wires `PulseLink`'s events to the `Ble` global's setters, and
  the global's functions to `PulseLink`'s methods. It is the only file that
  includes the generated header.
- **`global Ble`** is what the screens see: read-only properties and
  functions. A screen never holds a `Gatt`; it reads `Ble.bpm`.

Why a global and not a component's properties: the link outlives every
screen, every screen may want `Ble.phase`, and a global's property costs one
version comparison per frame per reader — a 4 Hz heart-rate notification
dirties exactly the bindings that read `Ble.bpm`. (A `global` your Rust feeds.)

One more structural rule: `pulse_link.rs` never names the `.dil`'s types. Only
`pulse_bridge.rs` uses `crate::pulse::Ble` and calls `Ble::set_...(cx, ..)`, so the link can
be compiled into a test with no screen at all.

## 4. Step 1 — the adapter and the permissions

### The global's first lines

```dil fragment
global Ble {
    readonly property string power:       ""
    readonly property bool   access:      false
    readonly property bool   locationOff: false

    function start() native { crate::pulse_cxx::pulse_bridge::start(cx); }
    function requestAccess() native { crate::pulse_cxx::pulse_bridge::request_access(cx); }
    function powerOn() native { crate::pulse_cxx::pulse_bridge::power_on(cx); }
}
```

`readonly` on a global is a singleton's read-only property: no handler may
assign it, and the Rust sets it with `Ble::set_power(cx, ...)`. The functions
are `native`: their body is Rust, pasted into the generated code, calling the
bridge.

### The bridge's first version

```rust
// pulse_bridge.rs, the first version
use crate::pulse::Ble;
use rdil_ui::Cx;

fn show_access(cx: &mut Cx) {
    Ble::set_access(cx, rdil_bt::has_access());
    Ble::set_location_off(cx, rdil_bt::scan_needs_location_on());
}

pub fn start(cx: &mut Cx) {
    Ble::set_power(cx, rdil_bt::power_name(rdil_bt::power()).to_string()); // "on", "off", "unsupported", ...
    show_access(cx);
    rdil_bt::on_power_changed(cx, Some(Box::new(|cx: &mut Cx, p| {
        Ble::set_power(cx, rdil_bt::power_name(p).to_string());
    })));
}

pub fn request_access(cx: &mut Cx) {
    rdil_bt::request_access(cx, Box::new(|cx: &mut Cx, _granted| show_access(cx)));
}

pub fn power_on(cx: &mut Cx) {
    if !rdil_bt::request_power_on(cx) {
        Ble::set_error(cx, "could not ask to turn Bluetooth on".to_string());
    }
}
```

- `power()` is `Unsupported`, `Off`, `TurningOn`, `On` or `TurningOff`;
  `power_name()` spells it.
- `on_power_changed()` has **one** listener: a second call replaces the
  first, an empty function stops listening. Keep it in one place (the bridge).
- `request_access()` asks for exactly what this Android version wants
  (`access_permissions()` lists it: SCAN + CONNECT from 12, FINE_LOCATION
  before) and calls back with whether *all* were granted.
- `request_power_on()` shows Android's "allow this app to turn on
  Bluetooth?" dialog; it needs access first on Android 12+. The answer
  arrives through `on_power_changed`. On a Mac it is always false — a Mac
  app cannot ask.
- `scan_needs_location_on()` is true only before Android 12, with location
  off — the one case where a scan silently finds nothing.

### The screen

```dil fragment
Pulse : Item {
    Component.onCompleted: { Ble.start() }
    onActivated: { Ble.appActivated() }      // back from Settings: re-check
    ...
}

Pane {
    width: fill
    visible: Ble.phase == Phase.Off || Ble.phase == Phase.NoAccess

    VerticalLayout {
        width: fill
        spacing: 8

        Label {
            width: fill
            wrapMode: Text.WordWrap
            text: Ble.phase == Phase.Off ? dTr("Bluetooth is %1.").arg(Ble.power) : dTr("Pulse needs permission to find and connect to your strap.")
        }
        Label {
            width: fill
            visible: Ble.locationOff
            color: Theme.error
            text: dTr("Location is off: before Android 12 a scan finds nothing without it.")
        }
        Button {
            visible: Ble.phase == Phase.Off && Ble.power == "off"
            text: dTr("Turn Bluetooth on")
            onClicked: { Ble.powerOn() }
        }
        Button {
            visible: Ble.phase == Phase.NoAccess
            text: dTr("Allow")
            onClicked: { Ble.requestAccess() }
        }
    }
}
```

(`Ble.phase` arrives in [step 3](#6-step-3--connecting); for now read it as
"what is stopping us".)

A word on the strings, since they recur: text the person reads goes through
`dTr()`, and a value inside it is a `%1` filled by `.arg()` —
`dTr("Bluetooth is %1.").arg(Ble.power)` — not a `{ }` hole. rdilc warns on
`dTr("Bluetooth is {Ble.power}.")`: the catalog would need the *formatted*
text, which no translator can provide. A count takes the plural form,
`dTr("%n found", "", Ble.found.length)`. A string that is all data
(`"{s.name}  ({s.rssi} dBm)"`) needs no `dTr` at all.

![Pulse at its first start, with no strap remembered](images/bluetooth/heart-no-strap.png)

`onActivated` matters: the person may leave for Settings, grant the
permission or switch Bluetooth on there, and come back. `app_activated()` in
the bridge re-reads `has_access()` and starts the link if it was waiting for
permission.

### Order: access before power

`PulseLink::start()` checks access *before* the adapter's state:

```rust
let p = rdil_bt::power();
if p == Power::Unsupported {
    self.set_phase(cx, Phase::Off);
} else if !rdil_bt::has_access() {
    self.set_phase(cx, Phase::NoAccess);
} else if p != Power::On {
    self.set_phase(cx, Phase::Off);
} else {
    // ...
}
```

On a Mac the adapter reads `Off` until the person has answered the
permission prompt — and `request_access()` is what shows that prompt — so
"turn Bluetooth on" first would be a dead end there. On Android either order
works.

### The `.dil` alternative for permissions

For a screen that only needs to *show* whether it may scan, there is a
builtin, no Rust involved:

```dil
property bool canScan: Platform.hasPermission("android.permission.BLUETOOTH_SCAN")

Button {
    text: dTr("Allow")
    visible: !canScan
    onClicked: { Platform.requestPermission("android.permission.BLUETOOTH_SCAN", "android.permission.BLUETOOTH_CONNECT") }
}
```

`hasPermission` is reactive: the binding recomputes when a request comes back
and whenever the app returns to the foreground. `requestPermission` has no
answer to wait for; the binding just changes. In the preview (no permission
model) every permission reads as granted. `samples/btprobe` shows both ways
side by side. Pulse uses `rdil_bt::request_access()` because it needs the
callback to start connecting, and because it already knows *which*
permissions this Android version wants.

## 5. Step 2 — scanning

### The first, naïve version

```rust
thread_local! {
    static SCAN: RefCell<Option<Rc<dyn rdil_bt::Scan>>> = const { RefCell::new(None) };
}

fn start_scan(cx: &mut Cx) {
    let o = rdil_bt::ScanOptions {
        services: vec!["180d".into()], // Heart Rate devices only
        duration_ms: 20000,
        ..Default::default()
    };
    let s = rdil_bt::start_scan(
        cx,
        o,
        Box::new(|_cx, a: &rdil_bt::Advert| {
            rdil_core::log::info("pulse", &format!("heard {} {} {} dBm", a.address, a.name, a.rssi));
        }),
        Box::new(|_cx, _why: &str| {
            // once: "" when duration_ms ran out, else why it stopped
        }),
    );
    SCAN.with_borrow_mut(|sc| *sc = Some(s));
}
```

Run it near a strap and you hear it once. **A device advertises many times a
second**, but by default a scan hands on the first advert from each address,
and then only one that says something new: a name, services, manufacturer
data, or connectability. That is `deviceDiscovered` rule. Signal strength
alone is not news. Repeats are dropped before they reach the frame thread, so
they cost the app no frames. An app that lists devices still keeps them by
address. To follow the signal, set `every_advert` (below) and the log floods.

What an `Advert` carries:

| field | |
| --- | --- |
| `address` | `"AA:BB:CC:DD:EE:FF"` — on a Mac, a per-host identifier ([§11](#11-step-8--remembering-the-device)) |
| `name` | from the advert, else the system's cache; **may be empty** |
| `rssi` | dBm, e.g. -45 near, -90 far |
| `connectable` | false for a beacon that only broadcasts |
| `services` | advertised service UUIDs, full form |
| `manufacturer_id`, `manufacturer_data` | the first manufacturer-specific block: company id (-1 if none) and its bytes |

What `ScanOptions` says:

- `services` — only devices advertising one of these. **Use it whenever you
  can.** It is cheaper, it is the only kind of scan Android allows while the
  screen is off, and it filters strangers out before your code sees them.
  (An empty list hears everything — fine for a "show me what is around"
  probe.)
- `mode` — `LowPower`, `Balanced` (the default, what a scan uses: the radio
  listens about a quarter of the time), `LowLatency` (listens all the time:
  finds a device sooner, costs the phone the most).
- `duration_ms` — stops by itself after this long (`on_stopped("")`); 0 runs
  until `stop()`. **Android throttles an app that starts more than five scans
  in thirty seconds**: the sixth quietly finds nothing. One 20-second scan
  beats four 5-second ones; never restart a scan on every keystroke.
- `every_advert` — `false` (the default): one advert per device, and again
  only with news, as above. `true`: every advert heard, with its signal
  strength of that moment. Each one is a frame of your app's: about 20 a
  second near a few phones and earbuds.

`on_stopped` comes exactly once, with `""` when time ran out, or the reason
(`"bluetooth is off"`, `"no permission"`, `"scanning too frequently"`, ...).

### The real version: deduplicate, and only say what moved

`PulseLink::scan()`:

```rust
pub fn scan(&self, cx: &mut Cx) {
    self.stop_scan(cx);
    self.found.borrow_mut().clear();
    self.error.borrow_mut().clear();

    let o = ScanOptions {
        // straps only; also what Android allows with the screen off
        services: vec![HEART_RATE_SERVICE.to_string()],
        // one long scan beats several short ones (the 5-in-30-s throttle)
        duration_ms: 20000,
        // the list shows each strap's signal as it moves
        every_advert: true,
        ..ScanOptions::default()
    };
    self.scan_for_saved.set(false);
    let (me, me2) = (self.me.clone(), self.me.clone());
    let s = rdil_bt::start_scan(
        cx,
        o,
        Box::new(move |cx: &mut Cx, a: &Advert| {
            let Some(l) = me.upgrade() else { return };
            // Bound to one strap: the others are not even shown.
            {
                let saved = l.saved.borrow();
                if saved.bound && !same_address(&a.address, &saved.address) {
                    return;
                }
            }
            let mut moved = None;
            for f in l.found.borrow_mut().iter_mut() {
                if same_address(&f.address, &a.address) {
                    // The same strap again, many times a second: only say so when
                    // something the list shows really moved.
                    let named = f.name.is_empty() && !a.name.is_empty();
                    if !named && (f.rssi - a.rssi).abs() < 4 {
                        moved = Some(false);
                        break;
                    }
                    if named {
                        f.name = a.name.clone();
                    }
                    f.rssi = a.rssi;
                    moved = Some(true);
                    break;
                }
            }
            match moved {
                Some(true) => l.changed(cx),
                Some(false) => {}
                None => {
                    let saved = same_address(&a.address, &l.saved.borrow().address);
                    l.found.borrow_mut().push(Found { address: a.address.clone(), name: a.name.clone(), rssi: a.rssi, saved });
                    l.changed(cx);
                }
            }
        }),
        Box::new(move |cx: &mut Cx, why: &str| {
            let Some(l) = me2.upgrade() else { return };
            l.scan.borrow_mut().take();
            if !why.is_empty() {
                l.set_error(format!("scan: {why}"));
            }
            l.changed(cx);
        }),
    );
    *self.scan.borrow_mut() = Some(s);
    self.changed(cx);
}

pub fn stop_scan(&self, cx: &mut Cx) {
    let Some(s) = self.scan.borrow_mut().take() else { return };
    s.stop(); // no callback of it runs again
    self.scan_for_saved.set(false);
    self.changed(cx);
}
```

Three habits in there worth keeping:

1. **Throttle at the source.** The list shows signal strength, so it asks for
   `every_advert`. RSSI jitters by a few dB all the time, and a list that
   re-lays itself on every advert costs frames for nothing. Only a new device,
   a newly learnt name or a real RSSI move is a change. An app that only needs
   to find devices leaves `every_advert` off, and rdil_bt does this for it.
2. **A name can arrive late.** The first advert of a device may carry no
   name, the scan response a moment later does.
3. **`scan_.reset()` inside `on_stopped`** — the scan is over; dropping the
   handle there is safe (no callback of it runs again), and `scanning()` can
   simply be `scan_ != nullptr`.

### Publishing the list to the screen

The global gets a struct and a list:

```dil fragment
struct Strap {
    address: string
    name:    string
    rssi:    int
    saved:   bool
}

global Ble {
    ...
    readonly property bool        scanning: false
    readonly property list<Strap> found:    []

    function scan() native { crate::pulse_cxx::pulse_bridge::scan(cx); }
    function stopScan() native { crate::pulse_cxx::pulse_bridge::stop_scan(cx); }
}
```

A `.dil` struct is a Rust struct in the generated header (`Strap`, with
`==`), and `list<Strap>` is `Vec<Strap>`. The bridge copies:

```rust
let rows: Vec<Strap> = l
    .found()
    .into_iter()
    .map(|f| Strap { name: if f.name.is_empty() { "(no name)".to_string() } else { f.name }, address: f.address, rssi: f.rssi, saved: f.saved })
    .collect();
Ble::set_found(cx, rows); // a list is one value: the setter compares it whole
```

A list property is one value to the dependency graph: setting it to an equal
vector changes nothing downstream, so publishing on every `on_changed` is
fine.

And the page:

```dil fragment
StrapsPage : VerticalLayout {
    padding: 16
    spacing: 8

    HorizontalLayout {
        width: fill
        height: content
        spacing: 8

        Button {
            text: Ble.scanning ? dTr("Stop") : dTr("Scan")
            highlighted: !Ble.scanning
            enabled: Ble.phase != Phase.Off && Ble.phase != Phase.NoAccess
            onClicked: { if (Ble.scanning) { Ble.stopScan() } else { Ble.scan() } }
        }
        Label {
            stretch: 1
            text: dTr("%n found", "", Ble.found.length)
            color: Theme.onSurfaceVariant
            fontSize: Theme.smallFontSize
        }
    }

    ScrollView {
        width: fill
        stretch: 1

        VerticalLayout {
            width: fill

            for s in Ble.found {
                ItemDelegate {
                    width: fill
                    text: s.saved ? "{s.name}  ({s.rssi} dBm)  ✓" : "{s.name}  ({s.rssi} dBm)"
                    onClicked: { Ble.connect(s.address) }
                }
            }
        }
    }
}
```

![The Straps page during a scan](images/bluetooth/straps-scanning.png)

For a list of a few dozen rows a `for` over a `list<Strap>` is the simplest
thing that works. For hundreds (a busy office has many BLE devices when you
scan without a filter), publish a row model (`rdil_ui::model::app_model`) instead and bind it
with `property model<Row> rows bind "..."` — `samples/btprobe` does exactly
that (`samples/btprobe/app.rs`).

## 6. Step 3 — connecting

### The phase

A connection has more states than "connected or not", and the screen wants
to show them. `.dil` enum, mirrored in Rust:

```dil fragment
enum Phase { Off, NoAccess, Idle, Connecting, Connected, Waiting }

global Ble {
    readonly property Phase  phase:         Phase.Idle
    readonly property string status:        ""      // the phase in words
    readonly property string deviceName:    ""
    readonly property string deviceAddress: ""
    readonly property string error:         ""
    function connect(address: string) native { crate::pulse_cxx::pulse_bridge::connect(cx, &address); }
    function disconnect() native { crate::pulse_cxx::pulse_bridge::disconnect(cx); }
    ...
}
```

```rust
// pulse_link.rs
pub enum Phase { Off, NoAccess, Idle, Connecting, Connected, Waiting }

// pulse_bridge.rs -- the .dil's Phase lists the same values in the same order
let phase = match l.phase() {
    Phase::Off => crate::pulse::Phase::Off,
    Phase::NoAccess => crate::pulse::Phase::NoAccess,
    Phase::Idle => crate::pulse::Phase::Idle,
    Phase::Connecting => crate::pulse::Phase::Connecting,
    Phase::Connected => crate::pulse::Phase::Connected,
    Phase::Waiting => crate::pulse::Phase::Waiting,
};
Ble::set_phase(cx, phase);
```

A `.dil` enum is an `enum class ... : int` in the generated header, so the
cast is exact as long as the two lists agree. (If you would rather not keep
two lists in step, declare the enum once in a header and use a
`native struct`/`native type` — or publish a string.)

### `Gatt::connect`

The first version:

```rust
fn open(&self, cx: &mut Cx, address: &str) {
    let o = GattOptions { connect_timeout_ms: 15000, ..GattOptions::default() };
    let (me, me2) = (self.me.clone(), self.me.clone());
    let ev = GattEvents {
        on_ready: Some(Box::new(move |cx: &mut Cx| {
            if let Some(l) = me.upgrade() {
                l.set_phase(cx, Phase::Connected);
            }
        })),
        on_notify: Some(Box::new(|cx: &mut Cx, svc: &str, chr: &str, value: &[u8]| { /* ... */ })),
        on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
            if let Some(l) = me2.upgrade() {
                l.gatt.borrow_mut().take();
                l.set_phase(cx, Phase::Idle);
            }
        })),
    };
    self.set_phase(cx, Phase::Connecting);
    *self.gatt.borrow_mut() = Some(rdil_bt::connect_gatt(cx, address, o, ev));
}
```

- `on_ready` means *connected and services discovered* — not just "the radio
  link is up". Everything about the device is known by then.
- `on_closed(why)` — `""` when the device disconnected cleanly, otherwise
  why: `"timed out"`, `"GATT status 62 (the connection failed to establish)"`,
  `"peripheral gone"`, ... It comes for a connect that never succeeded, too.
- `GattOptions`:

| option | default | |
| --- | --- | --- |
| `connect_timeout_ms` | 20000 | from `connect()` to `on_ready`, discovery included |
| `mtu` | 0 | ask for this MTU before `on_ready` (0 keeps 23: 20 bytes per write/notification); 247 is the usual ask |
| `op_timeout_ms` | 10000 | how long one read/write/subscribe may wait before `"timed out"` |
| `retries` | 2 | Android's status 133 on a connect is retried this many times |
| `auto_connect` | false | Android's autoConnect: wait for the device to come into range, however long |

Note there is **no scan before the connect**. `Gatt::connect()` takes a bare
address; Android, Windows and Linux open a link to an address they have never
scanned (Linux needs BlueZ's experimental `ConnectDevice` for one it has never
seen, else it fails with *unknown device ... (scan for it first)*), and a Mac
looks the identifier up and, if it does not know it, scans for it until the
connect timeout. This is what makes "connect to the remembered strap at
start-up" fast — [§11](#11-step-8--remembering-the-device).

Connecting **stops the scan** first (`PulseLink::connect()` calls
`stop_scan()`): on most radios a scan running beside a connection attempt
slows it down.

### The attempt counter: the most important pattern in this guide

Look at the real `open()`:

```rust
fn open(&self, cx: &mut Cx, address: &str, picked: bool) {
    self.close_gatt();
    let attempt = self.attempt.get() + 1;
    self.attempt.set(attempt);
    self.was_up.set(false);
    self.picked.set(picked);
    *self.address.borrow_mut() = address.to_string();
    *self.name.borrow_mut() = self.name_of(address);

    let o = GattOptions {
        connect_timeout_ms: 15000, // a strap out of range fails here, not never
        // mtu stays 0: a Heart Rate notification fits the default 20 bytes.
        ..GattOptions::default()
    };

    let (me, me2, me3) = (self.me.clone(), self.me.clone(), self.me.clone());
    let ev = GattEvents {
        on_ready: Some(Box::new(move |cx: &mut Cx| {
            if let Some(l) = me.upgrade() {
                l.on_ready(cx, attempt);
            }
        })),
        on_notify: Some(Box::new(move |cx: &mut Cx, _svc: &str, chr: &str, value: &[u8]| {
            let Some(l) = me2.upgrade() else { return };
            if attempt != l.attempt.get() {
                return;
            }
            // What rdil_bt hands back is the full lower-case UUID; uuid() makes the
            // short ones the same shape.
            if chr == rdil_bt::uuid(MEASUREMENT) {
                let hr = parse_heart_rate(value);
                if hr.ok {
                    if let Some(f) = &l.ev.on_heart_rate {
                        f(cx, &hr);
                    }
                }
            } else if chr == rdil_bt::uuid(BATTERY_LEVEL) && !value.is_empty() {
                if let Some(f) = &l.ev.on_battery {
                    f(cx, value[0] as i32);
                }
            }
        })),
        on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
            if let Some(l) = me3.upgrade() {
                l.on_closed(cx, attempt, why);
            }
        })),
    };

    self.set_phase(cx, Phase::Connecting);
    let g = rdil_bt::connect_gatt(cx, address, o, ev);
    *self.gatt.borrow_mut() = Some(g);
}

fn close_gatt(&self) {
    let Some(g) = self.gatt.borrow_mut().take() else { return };
    self.attempt.set(self.attempt.get() + 1); // whatever of the old one is still in flight is now stale
    g.close(); // and no callback of it runs again anyway
}
```

Every callback captures the attempt number it belongs to and does nothing if
a newer attempt has started. `close()` already guarantees that a closed
link's callbacks never run — but an *operation's* `done` you issued from
inside an old link's handler, a timer you scheduled for it, or a read whose
answer lands after you moved on, are yours to guard. The counter is the cheapest
bug-preventer there is. Every `Done` in `PulseLink` begins with `if (attempt != attempt_) return;`.

### Disconnecting

```rust
/// And stay disconnected.
pub fn disconnect(&self, cx: &mut Cx) {
    self.cancel_retry(cx);
    if self.scan_for_saved.get() {
        self.stop_scan(cx);
    }
    self.close_gatt();
    self.error.borrow_mut().clear();
    self.set_phase(cx, Phase::Idle);
}
```

Because `close()` runs no callback, *you* report the new state. And because
`disconnect()` is the person's choice, it cancels the retry timer — a link
that reconnects after the person said "disconnect" is a bug report waiting to
happen ([§10](#10-step-7--errors-and-reconnecting)).

## 7. Step 4 — what the device has

After `on_ready`, `services()` is the device's whole table:

```rust
for sv in g.services() {
    for c in &sv.characteristics {
        rdil_core::log::info("pulse", &format!("{} / {}  props 0x{:02x}", sv.uuid, c.uuid, c.properties));
    }
}
```

`Characteristic::properties` is the specification's bitmask: `kRead`,
`kWrite`, `kWriteNoResponse`, `kNotify`, `kIndicate`, ... and
`c.has(rdil_bt::kNotify)` tests one. (`samples/btprobe`'s GATT page lists
every characteristic like this and lets you read, write and subscribe each —
the tool to reach for when meeting a new gadget.)

Most code does not walk the table; it asks for what it needs:

```rust
if let Some(c) = g.find("180f", "2a19") { // Battery Level
    if c.has(rdil_bt::NOTIFY) { /* ... */ }
}
```

`find()` takes short or full UUIDs and returns null when the device does not
have it. That makes `on_ready` **the place to check the device is what you
think it is**:

```rust
fn on_ready(&self, cx: &mut Cx, attempt: i32) {
    if attempt != self.attempt.get() {
        return;
    }
    let Some(g) = self.gatt() else { return };

    // Is it what we want? A device that connects is not necessarily a strap.
    if g.find(HEART_RATE_SERVICE, MEASUREMENT).is_none() {
        self.close_gatt();
        self.set_error("that device is not a heart-rate monitor");
        if self.picked.get() {
            self.set_phase(cx, Phase::Idle);
        } else {
            self.schedule_retry(cx);
        }
        return;
    }
    // ...
```

The Heart Rate profile, as `src/hr_protocol.rs` names it:

```rust
// Short UUIDs: rdil_bt reads "180d" as the base UUID's 0000180d-0000-1000-8000-00805f9b34fb.
pub const HEART_RATE_SERVICE: &str = "180d";
/// notify: the beats
pub const MEASUREMENT: &str = "2a37";
/// read: chest, wrist, ...
pub const BODY_LOCATION: &str = "2a38";
/// write: 0x01 resets energy expended
pub const CONTROL_POINT: &str = "2a39";
pub const BATTERY_SERVICE: &str = "180f";
/// read (and often notify): 0..100
pub const BATTERY_LEVEL: &str = "2a19";
pub const DEVICE_INFO_SERVICE: &str = "180a";
/// read: UTF-8 text
pub const MANUFACTURER_NAME: &str = "2a29";
/// Generic Access, on every BLE device
pub const GAP_SERVICE: &str = "1800";
/// read: the device's own name
pub const GAP_DEVICE_NAME: &str = "2a00";
```

A custom gadget has 128-bit UUIDs of its own instead
(`"395f2e00-7c4f-4a48-94e7-dafcf25ef34a"`, say); the code is the same. An
HM-10-style serial module — what an app's roaster is — has one service
`ffe0` with one characteristic `ffe1` that is both written to and notified
from.

## 8. Step 5 — receiving: notifications and reads

### Subscribing

```rust
g.subscribe(
    cx,
    HEART_RATE_SERVICE,
    MEASUREMENT,
    true,
    self.done(move |l, cx, r| {
        if attempt != l.attempt.get() || r.ok {
            return;
        }
        // Connected but deaf is worse than disconnected: give it up and retry.
        l.set_error(format!("subscribe: {}", r.error));
        l.close_gatt();
        l.schedule_retry(cx);
    }),
);
```

`subscribe(svc, chr, on, done)` writes the characteristic's CCCD — notify, or
indicate when that is all it offers — and from then on every value the device
sends arrives in `GattEvents::on_notify`. `subscribe(..., false, ...)` stops
them.

Do not ignore a failed subscribe. A link that is up but receives nothing
looks, to the person, exactly like a broken strap. An app drops the
device on this very failure, for the same reason.

**Order matters for request/response protocols:** subscribe *before* you
send the first command whose reply comes as a notification. A device that
honours the CCCD will not notify a reply to a central that has not
subscribed yet. Because operations queue in order (below), issuing the
subscribe first in `on_ready` is enough.

### `on_notify`, and comparing UUIDs

```rust
on_notify: Some(Box::new(move |cx: &mut Cx, _svc: &str, chr: &str, value: &[u8]| {
    let Some(l) = me2.upgrade() else { return };
    if attempt != l.attempt.get() {
        return;
    }
    // What rdil_bt hands back is the full lower-case UUID; uuid() makes the
    // short ones the same shape.
    if chr == rdil_bt::uuid(MEASUREMENT) {
        let hr = parse_heart_rate(value);
        if hr.ok {
            if let Some(f) = &l.ev.on_heart_rate {
                f(cx, &hr);
            }
        }
    } else if chr == rdil_bt::uuid(BATTERY_LEVEL) && !value.is_empty() {
        if let Some(f) = &l.ev.on_battery {
            f(cx, value[0] as i32);
        }
    }
})),
```

`chr == "2a37"` would never match: what arrives is
`"00002a37-0000-1000-8000-00805f9b34fb"`. Normalise your constant with
`rdil_bt::uuid()`, once, and compare.

The value is a `std::string` of raw bytes — not text. Read bytes with
`(unsigned char)value[i]`.

### Parsing: keep it out of the link

`src/hr_protocol.rs` turns a Heart Rate Measurement into a struct:

```rust
/// Flags, then the value, then what the flags say follows:
///   bit 0      the heart rate is a uint16 (else a uint8)
///   bits 1-2   sensor contact: bit 2 "supported", bit 1 "detected"
///   bit 3      energy expended follows, uint16 kJ
///   bit 4      RR intervals follow, uint16 each in 1/1024 s, to the end
pub fn parse_heart_rate(b: &[u8]) -> HeartRate {
    let mut hr = HeartRate::default();
    if b.len() < 2 {
        return hr;
    }
    let flags = u8_at(b, 0);
    let mut i = 1;
    if flags & 0x01 != 0 {
        if b.len() < 3 {
            return hr;
        }
        hr.bpm = u16_at(b, i);
        i += 2;
    } else {
        hr.bpm = u8_at(b, i);
        i += 1;
    }
    hr.contact_supported = (flags & 0x04) != 0;
    hr.contact = (flags & 0x02) != 0;
    if flags & 0x08 != 0 {
        if i + 2 > b.len() {
            return hr;
        }
        hr.energy_kj = u16_at(b, i);
        i += 2;
    }
    if flags & 0x10 != 0 {
        while i + 2 <= b.len() {
            hr.rr_ms.push(u16_at(b, i) * 1000 / 1024);
            i += 2;
        }
    }
    hr.ok = true;
    hr
}
```

GATT values are little-endian. **Check every length** — a device that sends
a short packet must not crash your app. And because it is a pure function, it
gets tests of its own with hand-made bytes:

```rust
rdil_test!(HeartRateBytes, uint16_energy_and_rr, {
    // flags 0x19: uint16 value, energy present, RR present
    let hr = parse_heart_rate(&[0x19, 0x2c, 0x01, 0x10, 0x00, 0x00, 0x04, 0x00, 0x02]);
    verify!(hr.ok);
    compare!(hr.bpm, 300);
    compare!(hr.energy_kj, 16);
    compare!(hr.rr_ms.len(), 2);
    compare!(hr.rr_ms[0], 1000); // 1024/1024 s
    compare!(hr.rr_ms[1], 500);
});
```

(Mind the explicit length in `std::string("...", 9)`: these bytes contain
zeros.)

### Into the screen

The bridge turns the event into properties:

```rust
on_heart_rate: Some(Box::new(|cx: &mut Cx, hr| {
    Ble::set_bpm(cx, hr.bpm);
    Ble::set_contact(cx, !hr.contact_supported || hr.contact);
    if let Some(&rr) = hr.rr_ms.last() {
        Ble::set_rr_ms(cx, rr);
    }
    let beats = Ble::beats(cx);
    Ble::set_beats(cx, beats + 1);
})),
```

and the page reads them:

```dil fragment
Text {
    width: fill
    horizontalAlignment: Text.AlignHCenter
    pixelSize: 96
    color: Ble.phase == Phase.Connected ? Theme.labelColor : Theme.onSurfaceVariant
    text: Ble.phase == Phase.Connected && Ble.bpm > 0 ? "{Ble.bpm}" : "--"
}
Label {
    width: fill
    horizontalAlignment: Text.AlignHCenter
    visible: Ble.phase == Phase.Connected && !Ble.contact
    color: Theme.error
    text: dTr("No skin contact: wet the strap's electrodes")
}
```

That is the whole round trip: radio → `on_notify` → parser → event → global
setter → the bindings that read `Ble.bpm`, in the same frame. Nothing polls.

![Connected: the beats, the body location, the battery and the last RR interval](images/bluetooth/heart-connected.png)

### Reads

```rust
if g.find(HEART_RATE_SERVICE, BODY_LOCATION).is_some() {
    g.read(
        cx,
        HEART_RATE_SERVICE,
        BODY_LOCATION,
        self.done(move |l, cx, r| {
            if attempt == l.attempt.get() && r.ok && !r.value.is_empty() {
                if let Some(f) = &l.ev.on_location {
                    f(cx, body_location_name(r.value[0] as i32));
                }
            }
        }),
    );
}
```

`Result` is `ok`, `value` (a read's bytes), `number` (an MTU or an RSSI) and
`error`. Each `done` comes **exactly once**: with the answer, with
`"timed out"` (`op_timeout_ms`), or with `"disconnected"` if the link drops
first — except after `close()`, when nothing comes.

### The operation queue

`on_ready` in Pulse issues five operations back to back — subscribe, read
location, read battery, subscribe battery, read manufacturer — without
waiting for any of them. That is safe because **`rdil_bt` queues GATT
operations**: Android runs one at a time and *silently drops* anything
issued while one is outstanding, so `rdil_bt` holds each until the previous
one answered (or timed out). Operations asked before `on_ready` wait for it.
You never need your own queue for correctness; you only need one if you want
to *coalesce* (send the latest knob position, not every intermediate one —
`rdil_core::worker::Coalescer` does that; see the Rust back-ends chapter).

### When the advertised name is missing: GAP Device Name

Connect straight from a saved address with nothing remembered, or to a device
whose adverts carry no name, and you know only an address. Every BLE device
has Generic Access `1800` / Device Name `2a00`:

```rust
if self.name.borrow().is_empty() && g.find(GAP_SERVICE, GAP_DEVICE_NAME).is_some() {
    g.read(
        cx,
        GAP_SERVICE,
        GAP_DEVICE_NAME,
        self.done(move |l, cx, r| {
            if attempt != l.attempt.get() || !r.ok || r.value.is_empty() {
                return;
            }
            let name = String::from_utf8_lossy(&r.value).into_owned();
            *l.name.borrow_mut() = name.clone();
            let address = l.address.borrow().clone();
            l.remember(cx, &address, &name);
            l.changed(cx);
        }),
    );
}
```

(an app does the same, and heals its database row with the name.)

## 9. Step 6 — sending: writes

```rust
/// A write to the control point.
pub fn reset_energy(&self, cx: &mut Cx) {
    if self.phase.get() != Phase::Connected {
        return;
    }
    let Some(g) = self.gatt() else { return };
    if g.find(HEART_RATE_SERVICE, CONTROL_POINT).is_none() {
        self.set_error("this strap has no control point");
        self.changed(cx);
        return;
    }
    let attempt = self.attempt.get();
    g.write(
        cx,
        HEART_RATE_SERVICE,
        CONTROL_POINT,
        &[0x01],
        WriteType::WithResponse,
        self.done(move |l, cx, r| {
            if attempt != l.attempt.get() {
                return;
            }
            l.set_error(if r.ok { String::new() } else { format!("reset: {}", r.error) });
            l.changed(cx);
        }),
    );
}
```

- `WriteType::Default` writes with a response when the characteristic allows
  it; `WithResponse` insists; `NoResponse` is a "write command" — faster, no
  acknowledgement, and the right choice for a stream of small control
  updates (a knob, a slider).
- The value is bytes. `std::string("\x01", 1)` — always give the length when
  a byte may be zero.
- A write with a response that the device refuses comes back as
  `GATT status 3 (write not permitted)` and friends.

### How much fits: the MTU

With the default MTU of 23, one write or notification carries **20 bytes**.
For more, ask for a bigger MTU at connect time:

```rust
let o = GattOptions { mtu: 247, ..GattOptions::default() }; // asked for right after discovery, before on_ready
// ...
g.mtu(); // what was actually negotiated: the device may settle lower
```

`request_mtu(n, done)` asks again later (answer in `r.number`). Windows and
Apple negotiate the MTU themselves; there, both answer what was negotiated
and an app cannot change it.

Anything larger than `mtu() - 3` you split yourself. A sketch:

```rust
fn send_frame(cx: &mut Cx, g: &dyn rdil_bt::Gatt, frame: &[u8]) {
    let chunk = (g.mtu() - 3) as usize; // the ATT header
    for part in frame.chunks(chunk) {
        g.write(cx, SERVICE, RX, part, rdil_bt::WriteType::NoResponse, Box::new(|_, _| {}));
    }
}
```

The writes queue in order, so the chunks arrive in order. (Whether the
device can reassemble them is its protocol's business — many gadgets frame
with a length byte or a terminator.)

### Writing from another thread

`rdil_bt` is the frame thread's. A worker thread that produces data (an
upload, a sequencer) hands each write over with a poster, which runs tasks
in the order posted:

```rust
// The upload workers write from their own thread, and rdil_bt is the frame thread's: hand
// it over, in order (posts run in the order made).
fn write(poster: &rdil_core::post::Poster<rdil_ui::Cx>, s: Vec<u8>) {
    poster.post(move |cx: &mut Cx| {
        if let Some(g) = BT.with_borrow(|b| b.ready_gatt()) {
            g.write(cx, SERVICE, CHARACTERISTIC, &s, rdil_bt::WriteType::WithResponse, Box::new(|_, _r| { /* ... */ }));
        }
    });
}
```

(That one is an app's, verbatim.)

### The screen side

```dil fragment
Button {
    visible: Ble.phase == Phase.Connected
    text: dTr("Reset energy")
    onClicked: { Ble.resetEnergy() }
}
```

One function per *meaning*, not one per characteristic: the screen says
"reset energy", the link knows that is `0x01` to `2a39`.

## 10. Step 7 — errors, and reconnecting

### What errors look like

Everything that fails says why, as text:

| where | typical text |
| --- | --- |
| `Scan` `on_stopped` | `"bluetooth is off"`, `"no permission"`, `"scanning too frequently"`, `"unsupported"` |
| `Gatt` `on_closed` | `""` (clean disconnect), `"timed out"`, `"GATT status 8 (connection timed out)"`, `"GATT status 19 (the device disconnected)"`, `"GATT status 62 (the connection failed to establish)"`, `"GATT status 133 (the connection failed)"`, `"unknown device ..."`, `"peripheral gone"` |
| an operation's `Result::error` | `"timed out"`, `"disconnected"`, `"no such characteristic"`, `"GATT status 5 (insufficient authentication)"`, `"GATT status 15 (insufficient encryption)"`, `"GATT status 3 (write not permitted)"` |

Android's GATT status numbers are kept in the text so you can search for
them. Status **133** on a connect is Android's own unexplained failure;
`rdil_bt` retries it `retries` times (2) before `on_closed`.

Show the person a short form, log the whole thing. Pulse keeps one
`last_error()` and shows it under the status line.

### Two kinds of failure

The decision that matters is *who started this attempt*:

```rust
fn on_closed(&self, cx: &mut Cx, attempt: i32, why: &str) {
    if attempt != self.attempt.get() {
        return;
    }
    self.gatt.borrow_mut().take();
    if self.was_up.get() {
        self.set_error(if why.is_empty() { "the strap disconnected".to_string() } else { format!("lost: {why}") });
    } else {
        self.set_error(format!("could not connect: {}", if why.is_empty() { "no answer" } else { why }));
    }

    // The person picked a strap and it never came up: tell them, do not insist.
    if self.picked.get() && !self.was_up.get() {
        self.set_phase(cx, Phase::Idle);
        return;
    }
    self.schedule_retry(cx);
}
```

- The person tapped a strap in the list and it never connected → say so,
  go idle. They are looking at the screen; they will tap again or pick
  another.
- The remembered strap (at start-up, or a link that was up and dropped) →
  retry by itself, quietly, for as long as the app runs.

### Back-off

```rust
/// How long the next retry waits: 1, 2, 5, 10, then 30 seconds.
pub fn backoff_ms(failures: i32) -> i32 {
    const STEPS: [i32; 5] = [1000, 2000, 5000, 10000, 30000];
    STEPS[failures.clamp(0, STEPS.len() as i32 - 1) as usize]
}

fn schedule_retry(&self, cx: &mut Cx) {
    if !self.running.get() || self.phase.get() == Phase::Off {
        return;
    }
    if self.saved.borrow().empty() {
        self.set_phase(cx, Phase::Idle);
        return;
    }
    let wait = Self::backoff_ms(self.failures.get());
    self.failures.set(self.failures.get() + 1);
    self.cancel_retry(cx);
    let me = self.me.clone();
    let h = rdil_core::timer::after(cx, wait as f64, move |cx: &mut Cx| {
        if let Some(l) = me.upgrade() {
            l.retry_timer.set(None);
            l.retry(cx);
        }
    });
    self.retry_timer.set(Some(h));
    self.set_phase(cx, Phase::Waiting);
}
```

A strap that walked out of range comes back in a second; one that is in a
drawer is not worth hammering every second all evening. `failures_` goes back
to 0 on the first successful `on_ready`. `rdil_core::timer::after` returns a
`TimerHandle`; keep it so you can cancel it (`disconnect()`,
`stop()` and `retry_now()` all do).

### What to retry: connect, then scan

```rust
/// Two straight connects to the saved address, then a scan for it every third try --
/// and at once when the platform no longer knows the address at all.
fn retry(&self, cx: &mut Cx) {
    if !self.running.get() || self.saved.borrow().empty() {
        return;
    }
    if rdil_bt::power() != Power::On {
        self.set_phase(cx, Phase::Off);
        return;
    }
    if self.failures.get() % 3 == 0 || self.error.borrow().contains("unknown device") {
        self.scan_for_saved(cx);
    } else {
        let a = self.saved.borrow().address.clone();
        self.open(cx, &a, false);
    }
}
```

A direct connect is the fast path, but a scan that *hears* the device first
is more robust: some peripherals only accept connections while advertising,
and a Mac (or BlueZ without its experimental API) needs to have heard a
device before it can connect to it. `scan_for_saved()` is a filtered scan
that connects the moment the saved address appears:

```rust
/// The fallback when a direct connect keeps failing: listen for the saved strap
/// (filtered to Heart Rate, so it is cheap) and connect the moment it is heard. It is
/// also the only way back on a Mac that has forgotten the identifier.
fn scan_for_saved(&self, cx: &mut Cx) {
    self.stop_scan(cx);
    let o = ScanOptions { services: vec![HEART_RATE_SERVICE.to_string()], duration_ms: 15000, ..ScanOptions::default() };
    self.scan_for_saved.set(true);
    let (me, me2) = (self.me.clone(), self.me.clone());
    let s = rdil_bt::start_scan(
        cx,
        o,
        Box::new(move |cx: &mut Cx, a: &Advert| {
            let Some(l) = me.upgrade() else { return };
            if !same_address(&a.address, &l.saved.borrow().address) {
                return;
            }
            let address = a.address.clone(); // stop() below frees the advert's scan
            l.stop_scan(cx);
            l.open(cx, &address, false);
        }),
        Box::new(move |cx: &mut Cx, why: &str| {
            let Some(l) = me2.upgrade() else { return };
            l.scan.borrow_mut().take();
            l.scan_for_saved.set(false);
            if !why.is_empty() {
                l.set_error(format!("scan: {why}"));
            }
            l.schedule_retry(cx); // not heard this time either
        }),
    );
    *self.scan.borrow_mut() = Some(s);
    self.changed(cx);
}
```

Stopping a scan from inside its own `on_found` is fine (no callback of it
runs again) — but copy what you need out of the `Advert` first.

`rdil_bt::Link` makes the same trade by itself: `remembered_attempts` (3)
failed connects on the saved address, then one scan round
([§13](#13-the-shortcut-rdil_btlink)).

### The adapter, and the app coming back

Two outside events should cut a back-off short:

```rust
/// The adapter moved (rdil_bt::on_power_changed).
pub fn power_changed(&self, cx: &mut Cx, p: Power) {
    if !self.running.get() {
        return;
    }
    if p == Power::On && self.phase.get() == Phase::Off {
        self.start(cx); // the adapter is back: carry on where we were
    } else if p == Power::Off || p == Power::Unsupported {
        // Every link and scan ends by itself (on_closed / on_stopped with a reason);
        // closing them here first keeps those from scheduling retries.
        self.cancel_retry(cx);
        self.stop_scan(cx);
        self.close_gatt();
        self.set_phase(cx, Phase::Off);
    }
}
```

and, from the root's `onActivated` (the app came to the front), the bridge
calls `retry_now()`, which skips the remaining wait:

```rust
/// Skip the back-off (the app came to the front).
pub fn retry_now(&self, cx: &mut Cx) {
    if self.phase.get() != Phase::Waiting {
        return;
    }
    self.cancel_retry(cx);
    self.retry(cx);
}
```

The screen gets a button for the same thing:

```dil fragment
Button {
    visible: Ble.savedAddress != "" && (Ble.phase == Phase.Idle || Ble.phase == Phase.Waiting)
    text: Ble.phase == Phase.Waiting ? dTr("Retry now") : dTr("Connect")
    onClicked: { Ble.reconnect() }
}
```

### Android's `auto_connect`

`GattOptions::auto_connect = true` hands the waiting to Android: the connect
stays pending, however long, and completes when the device comes into range —
cheaper on the battery than a retry loop, slower to connect (Android scans
for it at a low duty cycle), and only for a device the phone has seen before.
Note that `connect_timeout_ms` still applies, so set it high if you use it.
Pulse keeps `auto_connect` off and does its own back-off, because it wants to
show *Waiting* with a retry button, and because the loop is the same on every
platform.

### In the background

All callbacks run on the frame thread, and **the frame thread does not run
while the Android activity has no window** (the app is in the background).
The link stays up at the OS level, and what arrives meanwhile is held and
delivered in order when the app comes back — but nothing of yours runs in
between, retries included. For a heart-rate *display* that is right. An app
that must record in the background needs work of its own outside the
activity (see `rdil_work` in the reference), and is beyond what `rdil_bt`
does today. If you do not need the stream while hidden, unsubscribe in
`onSuspended` and subscribe again in `onActivated`; that also keeps the held
queue from growing.

## 11. Step 8 — remembering the device

The person picks their strap once; from then on the app should connect to it
at start-up without being asked, without a scan if possible.

### What to store

```rust
/// The strap Pulse remembers between runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedDevice {
    /// a MAC address, or a Mac's per-host identifier
    pub address: String,
    pub name: String,
    /// "only this strap": others are not listed and cannot connect
    pub bound: bool,
}

impl SavedDevice {
    pub fn empty(&self) -> bool {
        self.address.is_empty()
    }
}
```

The **address** is what connects. The **name** is for the screen — and for a
display before the first connect of a run. Store it when you learn it, heal
it when you learn better (GAP Device Name, above).

### Where to store it: an interface, then `rdil_ui::settings`

```rust
pub trait DeviceStore {
    fn load(&mut self, cx: &mut Cx) -> SavedDevice;
    fn save(&mut self, cx: &mut Cx, d: &SavedDevice);
}
```

The link takes a `Box<dyn DeviceStore>`. The app's (`src/device_store.rs`) uses
`rdil_ui::settings`, the same file `persist property` writes:

```rust
const ADDRESS: &str = "pulse.device.address";
const NAME: &str = "pulse.device.name";
const BOUND: &str = "pulse.device.bound";

#[derive(Default)]
pub struct SettingsStore;

impl DeviceStore for SettingsStore {
    fn load(&mut self, cx: &mut Cx) -> SavedDevice {
        SavedDevice {
            address: rdil_ui::settings::get_string(cx, ADDRESS, ""),
            name: rdil_ui::settings::get_string(cx, NAME, ""),
            bound: rdil_ui::settings::get_bool(cx, BOUND, false),
        }
    }

    fn save(&mut self, cx: &mut Cx, d: &SavedDevice) {
        // Written through at once (temp file + rename), so a kill right after a connect
        // still remembers the strap.
        rdil_ui::settings::set_string(cx, ADDRESS, &d.address);
        rdil_ui::settings::set_string(cx, NAME, &d.name);
        rdil_ui::settings::set_bool(cx, BOUND, d.bound);
    }
}

pub fn settings_store() -> Box<dyn DeviceStore> {
    Box::new(SettingsStore)
}
```

and the tests use a `MemoryStore` ([§15](#15-testing-without-a-radio-rdil_btfake)).
Keys rdilc does not generate (`persist` keys are `<Component>.<property>`) are
left alone by everything else sharing the file.

Other homes, for other apps:

- **A `persist property`** on a component, if the screen owns the choice and
  the Rust only needs it when told (pass it into `Ble.start(address)`).
- **A table** when there is history: an app keeps every roaster it has
  connected to (`Database::getLastConnectedDevices()`), seeds its candidate
  queue with them at start-up, and updates the name row when GAP tells it.
  With `.qry` that is a few lines (see [the .qry guide](qry/README.md)).

### When to save

On the first **successful** `on_ready`, not on the tap:

```rust
        self.was_up.set(true);
        self.failures.set(0);
        self.error.borrow_mut().clear();
        let name = self.name.borrow().clone();
        self.remember(cx, &g.address(), &name);
        self.set_phase(cx, Phase::Connected);
```

A device the person tapped that turned out not to be a strap (`on_ready`
rejected it) is never remembered.

### Start-up: connect without a scan

```rust
/// Reads the remembered strap and connects to it, when there is one. Call once access
/// is granted and whenever the adapter comes back on.
pub fn start(&self, cx: &mut Cx) {
    self.running.set(true);
    let saved = self.store.borrow_mut().load(cx);
    *self.saved.borrow_mut() = saved;
    self.error.borrow_mut().clear();
    self.failures.set(0);
    // Access before power: on a Mac the adapter reads "off" until the person has
    // answered the permission prompt, which request_access() is what shows.
    let p = rdil_bt::power();
    if p == Power::Unsupported {
        self.set_phase(cx, Phase::Off);
    } else if !rdil_bt::has_access() {
        self.set_phase(cx, Phase::NoAccess);
    } else if p != Power::On {
        self.set_phase(cx, Phase::Off);
    } else if !self.saved.borrow().empty() {
        let a = self.saved.borrow().address.clone();
        self.open(cx, &a, false); // no scan first: a known address connects directly
    } else {
        self.set_phase(cx, Phase::Idle);
    }
}
```

The test that pins it down makes the strap *invisible to scans* and connects
anyway:

```rust
rdil_test_f!(Drain, saved_strap_connects_without_a_scan, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:02", "Acme HR 2");
    wire_strap(&strap);
    strap.set_advertising(false); // a scan would never hear it: only the address can reach it
    let store = MemoryStore::with_address(&strap.address());
    store.0.borrow_mut().saved.name = "Acme HR 2".into();
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store), ev);
    link.start(cx);
    verify!(link.phase() == Phase::Connecting);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
});
```

And in the preview, a second run with the same settings file comes up
connected without a tap:

![After a restart: the remembered strap, connected straight away](images/bluetooth/heart-after-restart.png)

### What an "address" is, per platform

| platform | `Advert::address` / `Gatt::address()` | survives |
| --- | --- | --- |
| Android | the MAC address, `"AA:BB:CC:DD:EE:FF"` | yes — unless the device uses a *random resolvable* address and is not bonded (many phones and some wearables rotate theirs every ~15 min) |
| Windows | the MAC address, upper case | yes |
| Linux | the MAC address | yes |
| macOS, iOS | an identifier UUID **this host** made up, `"6F1A...-..."` | on this host, until its Bluetooth caches reset; another Mac does not share it |

So: a saved address **is per host on Apple** — never sync it between
devices, and expect a saved MAC from another platform to fail with
`unknown device ...` on a Mac (which is why `retry()` falls back to a scan on
that error). Compare addresses case-insensitively (Pulse's `same_address()`).
A gadget that rotates its address cannot be remembered by address at all —
remember it by name prefix, service UUID or manufacturer data and find it by
scanning ([§12](#12-step-9--binding-to-one-device)).

### Forgetting

```rust
/// Drop the remembered strap.
pub fn forget(&self, cx: &mut Cx) {
    self.disconnect(cx);
    *self.saved.borrow_mut() = SavedDevice::default();
    self.store.borrow_mut().save(cx, &SavedDevice::default());
    for f in self.found.borrow_mut().iter_mut() {
        f.saved = false;
    }
    self.changed(cx);
}
```

```dil fragment
Pane {
    width: fill
    visible: Ble.savedAddress != ""

    VerticalLayout {
        width: fill
        spacing: 4

        Label { text: dTr("Remembered: %1").arg(Ble.savedName) }
        Label {
            width: fill
            wrapMode: Text.WrapAnywhere
            fontSize: Theme.smallFontSize
            color: Theme.onSurfaceVariant
            text: Ble.savedAddress
        }
        HorizontalLayout {
            width: fill
            height: content
            spacing: 8

            Switch {
                stretch: 1
                text: dTr("Only this strap")
                checked: Ble.bound
                onToggled: { Ble.setBound(checked) }
            }
            Button {
                text: dTr("Forget")
                onClicked: { Ble.forget() }
            }
        }
    }
}
```

![The remembered strap, with its switch and Forget](images/bluetooth/straps-remembered.png)

Note the `Switch`'s `checked: Ble.bound` with `onToggled` writing *through
the link*, not to a local property: the source of truth is the saved device,
and the switch follows it back. (A switch the Rust refuses — no saved strap —
snaps back by itself.)

## 12. Step 9 — binding to one device

"Remember the last strap" and "only ever this strap" are different promises.
The first is a convenience; the second is a rule — a kiosk paired with one
sensor, a controller that must never drive the neighbour's gadget, a clinic
tablet bound to one patient's monitor. Pulse's "Only this strap" switch is the
second.

### Binding by address

A bound `SavedDevice` changes three things:

1. **The list hides everyone else** (in the scan's `on_found`):

   ```rust
   // Bound to one strap: the others are not even shown.
   if saved.bound && !same_address(&a.address, &saved.address) {
       return;
   }
   ```

2. **Connecting to anyone else is refused**:

   ```rust
   pub fn connect(&self, cx: &mut Cx, address: &str) {
       let refusal = {
           let saved = self.saved.borrow();
           (saved.bound && !same_address(address, &saved.address))
               .then(|| format!("bound to {}: unbind it first", if saved.name.is_empty() { &saved.address } else { &saved.name }))
       };
       if let Some(e) = refusal {
           self.set_error(e);
           self.changed(cx);
           return;
       }
       // ...
   ```

3. **`on_ready` checks identity again** — the list and the button are UI; the
   rule belongs where the connection is made:

   ```rust
   if saved.bound && !same_address(&g.address(), &saved.address) {
       self.close_gatt();
       self.set_error("not the bound strap");
       self.set_phase(cx, Phase::Idle);
       return;
   }
   ```

Binding is to one strap: `remember()` clears `bound` whenever a *different*
address is saved, so unbinding and picking another starts unbound.

```dil fragment
Label {
    stretch: 1
    text: Ble.bound ? dTr("bound: other straps are hidden") : dTr("%n found", "", Ble.found.length)
}
```

![Bound: other straps are hidden from the list](images/bluetooth/straps-bound.png)

### Binding by something other than the address

When the address is not stable (rotating random addresses, a Mac's
per-host identifiers synced between machines, a fleet of identical gadgets
where "any of ours" is the rule), bind by what the device *says*:

```rust
// By advertised service: only our product's custom service.
let o = rdil_bt::ScanOptions { services: vec!["395f2e00-7c4f-4a48-94e7-dafcf25ef34a".into()], ..Default::default() };

// By name prefix, as an app and another app do ("an app", "a third app").
if !a.name.to_lowercase().starts_with(&prefix.to_lowercase()) { return; }

// By manufacturer data: company id + a serial number in the bytes.
if a.manufacturer_id != 0x0059 || !a.manufacturer_data.starts_with(&serial) { return; }
```

and **confirm after connecting**: read a serial-number characteristic
(Device Information `180a` / `2a25`, or your own) in `on_ready` and reject a
mismatch with `close()`. An advert can be imitated by anything; a value
behind an encrypted characteristic cannot (below).

`rdil_bt::Link` ([§13](#13-the-shortcut-rdil_btlink)) binds by name prefix and by
whatever its `on_ready` accepts.

### Pairing and bonding

`rdil_bt` has **no `pair()` call**. Bonding happens the way the platform does
it:

- **BLE, Android:** when you touch a characteristic that needs encryption,
  the operation fails with `GATT status 5 (insufficient authentication)` or
  `15 (insufficient encryption)` and Android starts pairing (its own dialog,
  with the PIN or passkey the device asks for). Retry the operation once the
  person has finished. A device can also be paired beforehand in the phone's
  Bluetooth settings.
- **Classic (RFCOMM), Android:** `RfcommOptions::secure = true` (the default)
  asks for an encrypted, authenticated link, which **pairs first** when the
  device is not paired yet — the system asks for the PIN (an HC-05's is 1234
  or 0000). `secure = false` is for a device that cannot pair.
- **Windows, Linux, Apple:** pair in the system's Bluetooth settings first;
  CoreBluetooth pairs by itself when an encrypted characteristic is touched.

`rdil_bt::paired()` lists the bonded devices (Android: Classic and LE;
Windows: paired LE devices; Linux: BlueZ's `Paired` devices; Apple: empty).
Two uses for it:

- **"Prefer a bonded device":** before scanning, look through `paired()` for
  one of your kind (by name prefix) and connect to it directly.
- **An RFCOMM device list**, since an HC-05 has to be paired to be talked to
  ([§14](#14-classic-bluetooth-an-rfcomm-serial-port)).

Bonding is also what makes a rotating-address device rememberable: once
bonded, Android resolves its random address to a stable identity.

## 13. The shortcut: `rdil_bt::Link`

Everything in steps 3, 7, 8 and part of 9 is a common shape — "find a device
of my kind, connect, keep it connected, let the person pick another" — and
`rdil_bt::Link` (`rdil_bt::link`) is that shape, ready-made. An app's
`BleLink` is built on it.

```rust
use rdil_bt::{Link, LinkConfig, LinkEvents};

let cfg = LinkConfig {
    name_prefix: "Acme HR".into(), // case-insensitive; "" takes any name
    services: vec!["180d".into()],  // scan only for Heart Rate advertisers (empty: everything)
    scan_duration_ms: 15000,
    retry_delay_ms: 5000,           // between failed attempts
    remembered_attempts: 3,         // failures on the saved address before one round scans instead
    ..LinkConfig::default()         // .gatt: the options handed to every connect
};

let ev = LinkEvents {
    on_ready: Some(Box::new(|cx, g| {
        if g.find("180d", "2a37").is_none() {
            return false; // not one of ours: Link moves on
        }
        g.subscribe(cx, "180d", "2a37", true, Box::new(|_, _| {}));
        true // keep it
    })),
    on_notify: Some(Box::new(|cx, _svc, chr, v| {
        if chr == rdil_bt::uuid("2a37") {
            show(cx, parse_heart_rate(v));
        }
    })),
    on_disconnected: Some(Box::new(|_cx, _why| { /* an accepted link dropped */ })),
    on_connect_failed: Some(Box::new(|_cx, _address, _why| { /* an attempt failed */ })),
    on_scanning_changed: Some(Box::new(|_cx| {})),
    on_discovered_changed: Some(Box::new(|_cx| {})), // selector mode's list moved
};

let link = Link::create(cfg, ev);
link.set_remembered(&saved_address); // "" = none yet; persistence is yours
link.start(cx);
```

The loop, at `start()` and after every disconnect or rejection:

- A remembered address connects directly — no scan needed.
- After `remembered_attempts` failures in a row on it (3 by default: the
  connect failed or timed out, or `on_ready` said no), one round **scans
  instead**: the device may have changed how it advertises, or the system may
  not know the address yet. That scan takes the remembered address whatever
  name it advertises (unless its last try connected and `on_ready` said no —
  then the address works, and the scan treats it like any other device), and
  any other name-prefix match too — so an app bound to
  one device says no to strangers in `on_ready`
  ([§12](#12-step-9--binding-to-one-device)). The round after it tries the
  address again. `remembered_attempts = 0` never scans while something is
  remembered.
- With nothing remembered, a name-prefix scan connects to the first match.
- Every scan the loop makes carries `cfg.services` as its filter. Give it the
  service your gadget advertises: Android refuses an **unfiltered** scan
  while the screen is off, and a filtered one also skips the kettle next
  door. (A device that advertises its name but not the service is then not
  found — check what yours puts in its advert.)
- `on_ready` decides whether to keep a connected candidate.
- A failed attempt fires `on_connect_failed(address, why)` and waits
  `retry_delay_ms`.
- A **lost** connection (`on_disconnected`) reconnects at once — on the next
  frame — and only a failure of that first attempt waits `retry_delay_ms`.

**Selector mode** is the device-picker screen:

```rust
link.open_selector(cx);       // drop any connection; continuous scan, no name filter; never auto-connects
// ... list link.discovered() (a Vec<rdil_bt::Device>, deduped, first-seen order)
link.connect_now(cx, &address); // the "Select" button: leaves selector mode and connects
saved = address.clone();        // remembering it is the caller's job
link.set_remembered(&address);
link.close_selector(cx);      // or this, to go back to the normal loop without picking
```

The selector's scan has no name filter, and no service filter either unless
you set `cfg.selector_uses_services = true` — a picker usually wants to show
everything nearby.

Use `Link` when its loop is the behaviour you want. Write your own (as Pulse
does) when you want what it does not do — and know these, read from
`crates/rdil-bt/src/link.rs` (each is pinned by a case in
`samples/btguide/tests/pulse_link_test.rs` or `crates/rdil-bt`'s own tests):

- Remembering is yours: `Link` never changes `remembered()`, even when the
  fallback scan connected it to a different device. Save the new address in
  `on_ready` if that is what you want, or reject the stranger there.
- Selector mode lists every device it hears (`discovered()`), and
  `connect_now()` does not remember anything — both pinned by
  `link_selector_lists_and_connects_now`.
- `on_ready` runs **before** `connected()` turns true and before
  `device_name()` / `device_address()` are set; read the `Gatt` you are given.
- `on_connect_failed` is for attempts that never got as far as `on_ready`. A
  candidate `on_ready` rejected is not reported (you said no yourself).
- The retry delay is one fixed `retry_delay_ms`, not a growing back-off like
  Pulse's ([§10](#10-step-7--errors-and-reconnecting)); only the first
  attempt after a lost connection skips it.
- `set_name_prefix()`, `set_services()` and `set_scan_duration_ms()` take
  effect on the **next** scan.

## 14. Classic Bluetooth: an RFCOMM serial port

BLE is for gadgets designed this decade; a lot of hardware still speaks
Classic Bluetooth's Serial Port Profile — the HC-05/HC-06 modules on hobby
boards, OBD-II dongles, label printers, older GPS receivers. `rdil_bt::Rfcomm`
is a byte stream to one, with **`rdil_net::tcp`'s event shape**, so protocol
code written for a TCP socket runs over it unchanged. **Android only**: on
every other platform it fails at once with `"unsupported"`.

### Finding it

```rust
// The paired devices: an HC-05 must be paired before you can talk to it.
let devices: Vec<rdil_bt::Device> = rdil_bt::paired();

// Or discover the ones that are not paired yet: the system's ~12 s inquiry.
let discovery = rdil_bt::start_discovery(
    cx,
    Box::new(|_cx, d: &rdil_bt::Device| { /* the same one may come twice */ }),
    Box::new(|_cx, why: &str| { /* once; "" when it finished */ }),
);
```

Discovery slows every Bluetooth link the phone has while it runs, and
`Rfcomm::connect()` cancels it — stop it yourself as soon as the person picks.

Pulse's Serial page lists `paired()`:

```rust
pub fn list_paired(cx: &mut Cx) {
    let rows: Vec<PairedDevice> = SerialLink::paired_devices()
        .into_iter()
        .map(|d| PairedDevice { name: if d.name.is_empty() { d.address.clone() } else { d.name }, address: d.address })
        .collect();
    Ble::set_paired(cx, rows);
}
```

### A line terminal: `SerialLink`

```rust
pub fn connect(&self, cx: &mut Cx, address: &str, secure: bool) {
    self.close(cx);
    // the Serial Port Profile's UUID by default; secure pairs first when it has to, an
    // adapter that cannot pair needs false
    let o = RfcommOptions { secure, ..RfcommOptions::default() };
    let (me, me2, me3) = (self.me.clone(), self.me.clone(), self.me.clone());
    // rdil_net::tcp's shape: the same protocol code runs over either
    let ev = StreamEvents {
        on_connected: Some(Box::new(move |cx: &mut Cx| {
            if let Some(s) = me.upgrade() {
                s.state(cx, "connected");
            }
        })),
        on_data: Some(Box::new(move |cx: &mut Cx, bytes: &[u8]| {
            let Some(s) = me2.upgrade() else { return };
            // A chunk is however much arrived, not a message: split it ourselves.
            s.pending.borrow_mut().extend_from_slice(bytes);
            loop {
                let line = {
                    let mut p = s.pending.borrow_mut();
                    let Some(nl) = p.iter().position(|&b| b == b'\n') else { break };
                    let mut line: Vec<u8> = p.drain(..=nl).collect();
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    String::from_utf8_lossy(&line).into_owned()
                };
                if let Some(f) = &s.ev.on_line {
                    f(cx, &line);
                }
            }
        })),
        on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
            let Some(s) = me3.upgrade() else { return };
            s.link.borrow_mut().take();
            s.state(cx, &if why.is_empty() { "closed by the device".to_string() } else { format!("closed: {why}") });
        })),
    };
    self.pending.borrow_mut().clear();
    let l = rdil_bt::connect_rfcomm(cx, address, o, ev);
    *self.link.borrow_mut() = Some(l);
    self.state(cx, "connecting");
}

/// Adds CR LF; false when not connected.
pub fn send_line(&self, text: &str) -> bool {
    self.link.borrow().as_ref().is_some_and(|l| l.send(format!("{text}\r\n").as_bytes()))
}
```

The one thing to internalise: **`on_data` is a chunk, not a message.** A
stream has no packet boundaries; "OK\r\n" may arrive as "O" and "K\r\n", or
glued to the next reply. Frame it yourself — by line, by length prefix, by
terminator.

- `RfcommOptions::uuid` defaults to `rdil_bt::SERIAL_PORT_UUID`
  (`00001101-...`); a device with a custom RFCOMM service gives its own.
- `send()` queues bytes in order and is false when not connected.
- `close()` runs no callback, so `SerialLink::close()` reports `"closed"`
  itself.

### The page

```dil fragment
SerialPage : VerticalLayout {
    property bool secure: true

    padding: 16
    spacing: 8

    HorizontalLayout {
        width: fill
        height: content
        spacing: 8

        Button {
            text: dTr("Paired devices")
            onClicked: { Ble.listPaired() }
        }
        CheckBox {
            text: dTr("secure")
            checked: secure
            onToggled: { secure = checked }
        }
        Label {
            stretch: 1
            text: Ble.serialState
        }
    }

    for d in Ble.paired {
        ItemDelegate {
            width: fill
            text: d.name
            onClicked: { Ble.serialConnect(d.address, secure) }
        }
    }

    HorizontalLayout {
        width: fill
        height: content
        spacing: 8

        TextField {
            id: line
            stretch: 1
            placeholderText: dTr("AT")
        }
        Button {
            text: dTr("Send")
            enabled: Ble.serialState == "connected"
            onClicked: { Ble.serialSend(line.text); line.text = "" }
        }
    }

    ScrollView {
        width: fill
        stretch: 1

        Text {
            width: fill
            wrapMode: Text.WrapAnywhere
            text: Ble.serialLog
        }
    }
}
```

## 15. Testing without a radio: `rdil_bt::fake`

`rdil_bt::fake` is a **whole `rdil_bt` backend** over in-process, scriptable peripherals.
A test turns it on with `rdil_bt::fake::use_fake(cx)` *instead of* the platform's, and the
code under test —
`PulseLink`, `rdil_bt::Link`, anything written against `rdil_bt` — runs
unchanged. This is why the link was kept free of screen types in
[§3](#3-the-shape-of-a-bluetooth-app).

### The project

`samples/btguide/tests/Cargo.toml`:

```toml
# samples/btguide/tests/Cargo.toml (abridged): the link and the protocol, over rdil_bt's fake
[dependencies]
rdil-ui = "1"
rdil-core = "1"
rdil-bt = "1"
rdil-test = "1"

[[test]]
name = "pulse_link_test"
path = "pulse_link_test.rs"
harness = false
```

```rust
// tests/lib.rs: the app's files, compiled again
#[path = "../src/hr_protocol.rs"]
pub mod hr_protocol;
#[path = "../src/pulse_link.rs"]
pub mod pulse_link;
```

Run it with `.\tests\dil-test.ps1 -Suites samples\btguide\tests` (or the
cmake / ctest lines at the file's top).

### A fake strap

```rust
/// A heart-rate strap as the fake sees it: Heart Rate with a measurement to subscribe to,
/// a body location and a control point; Battery; Device Information.
fn wire_strap(p: &Peripheral) {
    p.add_characteristic(HEART_RATE_SERVICE, MEASUREMENT, rdil_bt::NOTIFY, b"");
    p.add_characteristic(HEART_RATE_SERVICE, BODY_LOCATION, rdil_bt::READ, &[0x01]); // chest
    p.add_characteristic(HEART_RATE_SERVICE, CONTROL_POINT, rdil_bt::WRITE, b"");
    p.add_characteristic(BATTERY_SERVICE, BATTERY_LEVEL, rdil_bt::READ | rdil_bt::NOTIFY, &[0x55]); // 85 %
    p.add_characteristic(DEVICE_INFO_SERVICE, MANUFACTURER_NAME, rdil_bt::READ, b"Acme");
    let name = p.with(|st| st.name.clone());
    p.add_characteristic(GAP_SERVICE, GAP_DEVICE_NAME, rdil_bt::READ, name.as_bytes());
}
```

A `Peripheral` advertises and accepts connections for as long as it exists;
its destructor withdraws it (a connected `Gatt` closes with
`"peripheral gone"`). Several can exist at once. The knobs:

| | |
| --- | --- |
| `notify(svc, chr, bytes)` | as if the device sent it (only to a subscribed central, like a real CCCD) |
| `set_value(svc, chr, bytes)` | what a read returns from now on |
| `write_log()` / `clear_write_log()` | every write received: service, characteristic, value, with or without response |
| `is_subscribed(svc, chr)` | |
| `disconnect_now(why)` | out of range: `on_closed(why)` |
| `advertising = false` | scans never report it (a direct connect still works) |
| `connectable = false` | every connect fails |
| `fail_next_connect = true` | the next connect fails, once |
| `advertised_services = { "180f" }` | what its advert carries — what a scan's `services` filter matches, and `Advert::services`. Empty (the default): every service it declared |
| `connect_delay_ms`, `rssi`, `mtu` | |

### The radio: power and permission

The adapter itself is scripted too — free functions in `rdil_bt::fake`:

| | |
| --- | --- |
| `set_power(Power::Off)` | the person switched Bluetooth off: running scans end with `on_stopped("bluetooth is off")`, live connections close with `"bluetooth is off"`, new ones fail on the next frame with the same words, and `on_power_changed` hears it |
| `set_power(Power::On)` | back on (heard by `on_power_changed` too) |
| `set_power_on_answer(false)` | `request_power_on()` while off is the person tapping *Deny*; `true` (the default) is *Allow*: `TurningOn`, then `On` |
| `set_access(false)` | permission refused: `has_access()` false, scans and connects fail with `"no permission"` |
| `set_access_answer(true)` | what the permission dialog answers when `request_access()` asks; `true` grants from then on |
| `reset_radio()` | everything back to on and allowed — call it in a fixture's `cleanup()` |

The error strings are the ones the real backends use, so the code that turns
them into words on the screen is tested too. Pulse's adapter step
([§4](#4-step-1--the-adapter-and-the-permissions)) as a case:

```rust
rdil_test_f!(Drain, refused_permission_until_the_dialog_grants_it, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:0B", "Acme HR 1B");
    wire_strap(&strap);
    fake::set_access(false);
    fake::set_access_answer(true);
    verify!(!rdil_bt::has_access());

    let why = Rc::new(RefCell::new("-".to_string()));
    let w = why.clone();
    let opts = ScanOptions { duration_ms: 100, ..ScanOptions::default() };
    let _scan = rdil_bt::start_scan(cx, opts, Box::new(|_: &mut Cx, _: &Advert| {}), Box::new(move |_: &mut Cx, s: &str| *w.borrow_mut() = s.to_string()));
    verify!(pump_until(cx, 300, || *why.borrow() != "-"));
    compare!(*why.borrow(), "no permission");

    let granted = Rc::new(Cell::new(-1));
    let g = granted.clone();
    rdil_bt::request_access(cx, Box::new(move |_, ok| g.set(if ok { 1 } else { 0 })));
    verify!(pump_until(cx, 300, || granted.get() != -1));
    compare!(granted.get(), 1);
    verify!(rdil_bt::has_access());
});
```

and a link riding out Bluetooth switched off and on again:

```rust
    fake::set_power(Power::Off);
    verify!(pump_until(cx, 500, || !lost.borrow().is_empty()));
    compare!(*lost.borrow(), "bluetooth is off");

    fake::set_power(Power::On);
    verify!(pump_until(cx, 2000, || link.connected()));
```

Only one `on_power_changed` listener exists, and the one a case set still
holds references to that case's locals: clear it (`on_power_changed({})`)
before `reset_radio()` in `cleanup()`, or the "back on" announcement runs a
dead lambda.

### Driving time

Every callback goes through the context's timers and posts, so a case runs
the frame thread's queue itself:

```rust
fn pump_until(cx: &mut Cx, timeout_ms: u64, mut pred: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < until {
        rdil_core::post::run_posted(cx);
        rdil_core::timer::run_due_timers(cx);
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred()
}
```

### Cases

The whole story of steps 2–9, as tests:

```rust
rdil_test_f!(Drain, scan_pick_connect_remember, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:01", "Acme HR 1");
    wire_strap(&strap);
    let store = MemoryStore::default();
    let (seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);

    link.scan(cx);
    verify!(link.scanning());
    verify!(pump_until(cx, 1000, || link.found().len() == 1));
    compare!(link.found()[0].name, "Acme HR 1");

    link.connect(cx, &link.found()[0].address);
    verify!(!link.scanning()); // connecting stops the scan
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    verify!(pump_until(cx, 1000, || seen.battery.get() == 85 && *seen.location.borrow() == "chest" && *seen.maker.borrow() == "Acme"));
    verify!(strap.is_subscribed(HEART_RATE_SERVICE, MEASUREMENT));

    // Remembered, with its name, unbound.
    compare!(store.saved().address, "C0:FF:EE:00:00:01");
    compare!(store.saved().name, "Acme HR 1");
    verify!(!store.saved().bound);

    strap.notify(HEART_RATE_SERVICE, MEASUREMENT, &encode_heart_rate(71, true, &[]));
    verify!(pump_until(cx, 1000, || seen.bpm.get() == 71));
    strap.notify(BATTERY_SERVICE, BATTERY_LEVEL, &[0x50]);
    verify!(pump_until(cx, 1000, || seen.battery.get() == 80));
});

rdil_test_f!(Drain, reconnects_after_a_loss, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:03", "Acme HR 3");
    wire_strap(&strap);
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::with_address(&strap.address())), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));

    strap.disconnect_now("out of range");
    verify!(pump_until(cx, 500, || link.phase() == Phase::Waiting));
    compare!(link.last_error(), "lost: out of range");
    // The first back-off step is a second.
    verify!(pump_until(cx, 3000, || link.phase() == Phase::Connected));
    compare!(link.last_error(), "");
    verify!(strap.is_subscribed(HEART_RATE_SERVICE, MEASUREMENT)); // subscribed again: a new link starts clean
});

rdil_test_f!(Drain, reset_energy_writes_the_control_point, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:0B", "Acme HR B");
    wire_strap(&strap);
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::with_address(&strap.address())), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    strap.clear_write_log();
    link.reset_energy(cx);
    verify!(pump_until(cx, 1000, || !strap.write_log().is_empty()));
    let log = strap.write_log();
    compare!(log[0].characteristic, rdil_bt::uuid(CONTROL_POINT));
    compare!(log[0].value, vec![0x01u8]);
    verify!(log[0].with_response);
});
```

and, in the file: nothing saved is idle; a strap that only the address can
reach; one that appears after a few failures; a device that is not a strap;
a picked strap that fails (no retry); the person disconnecting (stays
disconnected); binding (hides, refuses, unbinding allows); forgetting; the
back-off steps; refused permission; and seven `rdil_bt::Link` cases — the
prefix scan, the remembered address's scan fallback (and
`remembered_attempts = 0`), the immediate reconnect, the service filter,
Bluetooth switched off and on, and the selector. 24 cases, about ten seconds.
`crates/rdil-bt`'s own tests has 15 more on `Link` and the fake's radio alone.

Two habits:

- **A fixture that drains and resets.** A `Peripheral` that goes out of
  scope at a case's end posts an `on_closed`; run it in `cleanup()` so it
  does not land in the next case, and put the radio back for it:

  ```rust
  struct Drain {
      cx: Cx,
  }
  
  impl Default for Drain {
      fn default() -> Drain {
          let mut cx = Cx::new();
          fake::use_fake(&mut cx);
          Drain { cx }
      }
  }
  
  impl Fixture for Drain {
      fn cleanup(&mut self) {
          fake::reset_radio();
          pump_for(&mut self.cx, 50);
      }
  }
  ```

- **Declare the peripheral before the link**, so the link (and its
  callbacks) die first.

What the fake does **not** model, so test these on hardware: manufacturer
data and service data in adverts; Android's location switch
(`scan_needs_location_on()` is always false); failures in the middle of an
operation and `"timed out"`; the MTU dance beyond a number; Classic
(`Discovery` and `Rfcomm` say `"unsupported"`); and a scan sees only
peripherals that existed when it started.

## 16. The desktop preview

The preview runs on the desktop's own radio, through the same backend as the desktop build
(WinRT on Windows; none yet on Linux and macOS, where `power()` says `Unsupported`, every
scan and connect fails on the next frame with `"unsupported"`, and a screen that uses
Bluetooth still **runs**: Pulse shows "Bluetooth is unsupported.").

For a strap on any desktop, an app can turn `rdil_bt::fake` on at start (DIL's Pulse does
it in its preview harness): one fake strap that beats once a second:

```rust
// A fake strap for the preview or a demo build: rdil_bt::fake instead of the radio, and a
// gentle 62..78 bpm wave (the sample does not ship this; the preview uses the desktop's
// radio). Call once at start, before the link starts.
pub fn fake_strap(cx: &mut Cx) {
    use crate::pulse_cxx::hr_protocol::*;
    rdil_bt::fake::use_fake(cx);
    let peer = rdil_bt::fake::Peripheral::new("C0:FF:EE:00:00:01", "Fake HR (preview)");
    peer.add_characteristic(HEART_RATE_SERVICE, MEASUREMENT, rdil_bt::NOTIFY, b"");
    peer.add_characteristic(HEART_RATE_SERVICE, BODY_LOCATION, rdil_bt::READ, &[0x01]);
    peer.add_characteristic(HEART_RATE_SERVICE, CONTROL_POINT, rdil_bt::WRITE, b"");
    peer.add_characteristic(BATTERY_SERVICE, BATTERY_LEVEL, rdil_bt::READ | rdil_bt::NOTIFY, &[0x4e]);
    peer.add_characteristic(DEVICE_INFO_SERVICE, MANUFACTURER_NAME, rdil_bt::READ, b"Acme");
    let mut t = 0;
    rdil_core::timer::every(cx, 1000.0, move |_cx| {
        t += 1;
        let bpm = 70 + if t % 16 < 8 { t % 8 } else { 8 - t % 8 } - 4;
        peer.notify(HEART_RATE_SERVICE, MEASUREMENT, &encode_heart_rate(bpm, true, &[60000 / bpm])); // only a subscribed central hears it
    });
}
```

`fake.rs` defines the same functions as the runtime DLL's stub
(`Scan::start`, `Gatt::connect`, `power()`, ...); the definitions in the
harness win for the code compiled with it — which is all of Pulse's Rust —
so the app runs its real code against the fake strap: scan on the Straps
page, tap the strap, and the Heart page fills in. Every screenshot in this
guide was taken that way, by DIL's `tools/docs-guides/bluetooth/shots.ps1`:

```powershell
.\tools\preview.ps1 -App samples\btguide Pulse --settings shots\d.settings `
    --set tab=1 --tap '155,519' --wait 1500 --tap '367,669' --wait 2000 --tap '199,349' `
    --shot-delay 9 --shot heart-connected.bmp
```

- `Pulse` names the component to show: the preview shows the *first*
  component of the file by default, and in `pulse.dil` the root comes last,
  because a component can only hold components declared before it.
- `--settings <file>` keeps `rdil_ui::settings` (and so the remembered strap)
  in a file of its own; start the next run with the same file and Pulse
  connects at once, as on the phone after a restart.
- `--tap x,y` is in device pixels; `--shot-delay` (seconds) rather than
  `--frames`, because the taps and the fake's timers run on the clock.

The fake starts on and allowed. To lay out the "Bluetooth is off" and "Allow" screens with
it, call
`rdil_bt::fake::set_power(rdil_bt::Power::Off)` or
`rdil_bt::fake::set_access(false)` (for instance from a `rdil_core::timer::after` a few
seconds in, so you see the change arrive). For the real thing, build the
Windows target (`.\build.ps1 samples\btguide -Platform windows`), which links
the real WinRT backend — switch Bluetooth off in Windows Settings and watch
the Heart page follow — or use the phone.

## 17. Platform notes

### Android

- Backend: `DilBluetooth.java` over JNI, loaded from memory (the app keeps
  `android:hasCode="false"`). Needs the `bluetooth` feature.
- Permissions as in [§2](#2-the-project-one-feature-and-the-manifests);
  before 12, location on as well (`scan_needs_location_on()`).
- An unfiltered scan is refused while the screen is off; five scans in 30 s
  is the limit.
- One GATT operation at a time, extras silently dropped — `rdil_bt` queues.
  Status 133 is retried (`retries`).
- `auto_connect` works here only.
- Pairing is triggered by touching an encrypted characteristic, or by a
  `secure` RFCOMM connect.
- RFCOMM (SPP) and Classic discovery: Android only.
- In the background (no window) nothing of the app runs; callbacks are held
  until it returns.
- Verified on a phone (Android 14, with `samples/btprobe`): permissions both
  ways, power-on prompt, scan, GATT connect, MTU, read, notify, RSSI, paired
  list, discovery, the RFCOMM failure path. Not yet verified on hardware: a
  successful RFCOMM link, a GATT write, the Android < 12 location path.
  Pulse itself builds for Android and Windows and runs in the preview and
  the tests against the fake; it has not been run against a real strap yet.

### Windows

- `.\build.ps1 -Platform windows` → `rdil_bt`'s `win.rs`, raw WinRT
  (`BluetoothLEAdvertisementWatcher`, `BluetoothLEDevice`). Each connection
  has a worker thread; callbacks still come on the frame thread.
- No permissions (`has_access()` is true, `access_permissions()` empty).
- `request_power_on()` uses the Radio API; `on_power_changed` polls every two
  seconds (a plain process has no radio event).
- `paired()` lists paired **LE** devices; Classic discovery and RFCOMM are
  `"unsupported"`.
- The MTU is Windows' to negotiate: `request_mtu()` answers what it is.
- `read_rssi()` fails: *the signal strength of a connection is not available
  on Windows*. Use the scan's RSSI.
- Addresses are MACs, upper case.

### Linux and macOS

- Not in rdil yet. DIL has BlueZ (over its own D-Bus client) and CoreBluetooth backends;
  rdil's Linux and macOS builds link `none.rs`, so `power()` is `Unsupported`, every scan
  and connect fails with `"unsupported"`, and an app that uses Bluetooth still runs.
  Porting them is owed.

### The preview and tests

The preview: the desktop's radio ([§16](#16-the-desktop-preview)). Tests:
the fake ([§15](#15-testing-without-a-radio-rdil_btfake)).

## 18. Checklist and gotchas

Before shipping a Bluetooth feature:

- [ ] the `bluetooth` feature; the manifest's permission block; the Apple
      usage string.
- [ ] Access asked before anything else; the "Allow" and "Turn on" paths both
      reachable from the screen; `onActivated` re-checks.
- [ ] Scans filtered by service wherever possible, long rather than many.
- [ ] Every callback guarded by an attempt counter.
- [ ] `on_ready` verifies the device (service present; identity if bound).
- [ ] A failed subscribe drops the link.
- [ ] Person-started failures reported; remembered-device failures retried
      with a back-off; the person's "disconnect" sticks.
- [ ] The remembered device saved on success, not on tap; name healed from
      GAP; addresses compared case-insensitively; Apple identifiers never
      shared between hosts.
- [ ] Byte parsing in pure functions, with length checks, under tests.
- [ ] The link tested against `rdil_bt::fake`.

Gotchas, collected:

- `chr == "2a37"` never matches; compare with `rdil_bt::uuid("2a37")`.
- `std::string("\x01\x00\x02")` is one byte long; give the length.
- `on_power_changed` has one listener.
- `close()` / `stop()` run no callback — report the state yourself.
- A `Done` you issued may arrive after you moved on — guard it.
- Six scans in thirty seconds and the sixth finds nothing, silently.
- The first advert of a device may have no name.
- 20 bytes per write/notification until you raise the MTU.
- `on_data` is a chunk, not a message.
- Nothing runs while the Android app has no window.

## 19. API at a glance

```rust
// rdil_bt

// adapter & permissions
power() -> Power;  power_name(Power) -> &str;  on_power_changed(cx, Some(Box<fn(cx, Power)>));
request_power_on(cx) -> bool;
access_permissions() -> Vec<String>;  has_access() -> bool;  request_access(cx, Box<fn(cx, bool)>);
scan_needs_location_on() -> bool;
uuid(&str) -> String;                       // "180d" -> full lower-case form
paired() -> Vec<Device>;                    // Device{address, name, kind, rssi}

// BLE scan
ScanOptions{ services, mode, duration_ms, every_advert, .. };
let scan = start_scan(cx, opts, Box<fn(cx, &Advert)>, Box<fn(cx, why: &str)>);
scan.running();  scan.stop();
// Advert{address, name, rssi, connectable, services, manufacturer_id, manufacturer_data}

// GATT
GattOptions{ auto_connect, connect_timeout_ms, mtu, op_timeout_ms, retries };
GattEvents{ on_ready, on_notify(cx, svc, chr, value), on_closed(cx, why) };
let g = connect_gatt(cx, address, opts, events);       // Rc<dyn Gatt>
g.state();  g.address();  g.services();  g.mtu();  g.find(svc, chr);
g.read(cx, svc, chr, done);  g.write(cx, svc, chr, bytes, WriteType, done);
g.subscribe(cx, svc, chr, on, done);  g.request_mtu(cx, n, done);  g.read_rssi(cx, done);  g.close();
// Outcome{ok, value, number, error};  Characteristic{uuid, properties, has(NOTIFY)}

// Classic
let d = start_discovery(cx, Box<fn(cx, &Device)>, Box<fn(cx, why)>);
RfcommOptions{ uuid, secure: true, connect_timeout_ms };
StreamEvents{ on_connected, on_data(cx, bytes), on_closed(cx, why) };
let r = connect_rfcomm(cx, address, opts, events);  r.send(bytes);  r.state();  r.close();

// rdil_bt::Link (§13)
LinkConfig{ name_prefix, scan_duration_ms, retry_delay_ms, remembered_attempts, services,
            selector_uses_services, gatt };
LinkEvents{ on_ready(cx, gatt) -> bool, on_disconnected(cx, why), on_connect_failed(cx, address, why), on_notify,
            on_scanning_changed, on_discovered_changed };
let link = Link::create(cfg, ev);  link.start(cx);  link.stop();
link.set_remembered(a);  link.set_name_prefix(p);  link.set_services(v);  link.set_scan_duration_ms(ms);
link.open_selector(cx);  link.close_selector(cx);  link.connect_now(cx, a);  link.discovered();
link.connected();  link.scanning();  link.device_name();  link.device_address();  link.gatt();

// rdil_bt::fake (§15)
fake::use_fake(cx);  let p = fake::Peripheral::new(address, name);  // add_characteristic, notify, set_value,
                                    // disconnect_now, set_advertising, set_connectable, set_fail_next_connect ...
fake::set_power(Power);  fake::set_power_on_answer(bool);  fake::set_access(bool);
fake::set_access_answer(bool);  fake::reset_radio();
```

## 20. Where the documentation and the code disagree, and gaps

Found while writing this guide. The first six were fixed on 2026-10-19; the
guide above describes the fixed code.

1. ~~**`Link` and a failing remembered address.**~~ *Fixed.* The header said
   a remembered address falls back to a name-prefix scan when it fails; the
   code retried it forever. Now after `remembered_attempts` failures (3) one
   round scans ([§13](#13-the-shortcut-rdil_btlink)); `0` keeps the old
   address-only loop. Pinned by `link_remembered_address_falls_back_to_a_scan`.
2. ~~**`Link` reconnecting "immediately".**~~ *Fixed.* A lost connection now
   reconnects on the next frame; only a failure of that attempt waits
   `retry_delay_ms`. Pinned by `link_reconnects_at_once_after_a_loss`.
3. ~~**"Android only".**~~ *Fixed in the docs.* `REFERENCE.md` now lists the BLE backends
   for Windows (WinRT), Linux (BlueZ) and macOS/iOS (CoreBluetooth); only
   the *preview* is a stub.
4. ~~**`Link` has no service filter.**~~ *Fixed.* `LinkConfig::services`
   (and `set_services()`) filter every scan the loop makes;
   `selector_uses_services` extends it to the selector.
5. ~~**The fake's scan filter, power and permission.**~~ *Fixed.* The fake
   honours `ScanOptions::services` (against `advertised_services`, or every
   declared service), fills `Advert::services`, and `fake::set_power()` /
   `set_access()` script the adapter switching off and a refused permission
   ([§15](#15-testing-without-a-radio-rdil_btfake)).
6. ~~**`Link` says nothing about a failed attempt.**~~ *Fixed.*
   `LinkEvents::on_connect_failed(address, why)`.
7. **No pairing call.** There is no `pair()` / `bond()`; bonding happens
   implicitly (an encrypted characteristic, a `secure` RFCOMM connect) or in
   the system's settings.
8. **No background Bluetooth.** Callbacks run on the frame thread, which
   does not run while an Android app has no window; nothing in `rdil_bt`
   keeps a link serviced in the background.
