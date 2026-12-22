# 14. Bluetooth: rdil::bt

**Module:** `rdil-bt` — Bluetooth Low Energy (scan, connect, read, write,
notifications) and classic serial links. **Switch it on:** the `bluetooth`
feature; the code reaches it as `rdil::bt`.

Heart-rate straps, thermometers, toys, scales: most small gadgets speak
**Bluetooth Low Energy** (BLE). A gadget advertises itself; your app **scans**
to find it, **connects**, and then reads and writes small values called
**characteristics**, grouped into **services**. Each has a UUID; the standard
ones have short numbers, like `180d` for "heart rate".

## Before you start

```toml
# Cargo.toml
[features]
default = ["bluetooth"]
bluetooth = ["rdil/bluetooth"]
```

The permissions go in `AndroidManifest.xml`, and differ by Android version;
copy them from `samples/btprobe/AndroidManifest.xml`. On Windows, Linux and
macOS, BLE works without any of that. The desktop preview has no Bluetooth: it
answers "unsupported", so a screen still runs there.

## Step 1 — Ask, then scan

```rust
thread_local! {
    /// keeping it keeps the scan running
    static SCAN: std::cell::RefCell<Option<std::rc::Rc<dyn rdil::bt::Scan>>> = const { std::cell::RefCell::new(None) };
}

fn start_scanning(s: &mut PageNative<'_>) {
    let me = s.me();
    rdil::bt::request_access(s.cx(), Box::new(move |cx, granted| {
        if !granted {
            me.with(cx, |s| s.set_outcome("Bluetooth permission refused".to_string()));
            return;
        }
        let so = rdil::bt::ScanOptions { services: vec!["180d".to_string()], ..Default::default() }; // only heart-rate devices
        let scan = rdil::bt::start_scan(cx, so,
            Box::new(|_cx, a| {                            // once per device heard
                println!("{} {} {} dBm", a.address, a.name, a.rssi);
            }),
            Box::new(move |cx, why| {                      // the scan ended
                let said = if why.is_empty() { "scan done".to_string() } else { why.to_string() };
                me.with(cx, move |s| s.set_outcome(said));
            }));
        SCAN.with_borrow_mut(|k| *k = Some(scan));
    }));
}
```

**Keep what `start` returns.** The scan (and later the connection) lives
exactly as long as you hold that pointer. Setting `g_scan = nullptr` stops it.

## Step 2 — Connect and listen

```rust
use rdil::bt::{Gatt, GattEvents, GattOptions};

thread_local! {
    static STRAP: std::cell::RefCell<Option<std::rc::Rc<dyn Gatt>>> = const { std::cell::RefCell::new(None) };
}

fn connect_to(s: &mut PageNative<'_>, address: &str) {
    let (me, me2, me3) = (s.me(), s.me(), s.me());
    let ev = GattEvents {
        on_ready: Some(Box::new(move |cx| {                // connected, services known
            let Some(strap) = STRAP.with_borrow(|g| g.clone()) else { return };
            strap.subscribe(cx, "180d", "2a37", true, Box::new(move |cx, r| {
                if !r.ok {
                    let said = format!("subscribe failed: {}", r.error);
                    me.with(cx, move |s| s.set_outcome(said));
                }
            }));
        })),
        on_notify: Some(Box::new(move |cx, _service, _chr, value| {
            if value.len() >= 2 {
                let bpm = value[1] as i32;                 // heart rate, beats per minute
                me2.with(cx, move |s| s.set_count(bpm));
            }
        })),
        on_closed: Some(Box::new(move |cx, why| {
            let said = if why.is_empty() { "disconnected".to_string() } else { why.to_string() };
            me3.with(cx, move |s| s.set_outcome(said));
        })),
    };
    let g = rdil::bt::connect_gatt(s.cx(), address, GattOptions::default(), ev);
    STRAP.with_borrow_mut(|k| *k = Some(g));
}
```

- `subscribe(cx, service, characteristic, true, done)` asks the gadget to send
  every new value; each arrives in `on_notify`.
- `read(cx, service, characteristic, done)` asks once; `write(...)` sends bytes.
- Values are raw bytes, `&[u8]`. What they mean is the gadget's
  specification (for heart rate: byte 1 is the beats per minute).
- Every callback is handed the context first, and reaches the screen through `me()`
  ([Talking to Rust](06-talking-to-cpp.md)).

## Rules that save hours

- **Every callback runs on the frame thread**, never inside the call that
  started it, so you may change the screen from any of them.
- **Each operation answers exactly once**: with the value, `timed out`, or
  `disconnected`. You never wait forever.
- Operations **queue** by themselves. Android can only do one at a time and
  silently drops the rest; rdil lines them up for you.
- Bluetooth has to be **on**: `rdil::bt::request_power_on(cx)` shows the system's
  "turn on Bluetooth?" prompt.

## Serial gadgets (Android)

Older modules like the HC-05 speak "classic" Bluetooth serial:
`rdil::bt::connect_rfcomm(cx, address, RfcommOptions::default(), events)`, then
`link.send(b"AT\r\n")`,
and what comes back arrives in `on_data`. Android only.

## Testing without a gadget

`rdil::bt::fake` is a pretend Bluetooth stack for tests: you describe a
device and its characteristics, and your code scans and connects to it as if
it were real.

## Going further

- [Bluetooth guide](../BLUETOOTH.md) — the complete walkthrough: remembering a
  device, binding it to a screen, serial, the fake backend
- `samples/btprobe` — scan, connect, read, write and subscribe from a screen
- [Bluetooth reference](../REFERENCE.md#bluetooth)

## Next

[15. Audio](15-audio.md)
