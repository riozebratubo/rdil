"""R9: the Direct3D 11 device made on a thread from the app's start (DIL's
dil_d3d11.cpp start_device / device_pending / start_note / make_waiting): one-off patch to
crates/rdil-render/src/gpu/d3d11.rs, kept as the record of what changed."""
import pathlib

P = pathlib.Path(__file__).resolve().parents[2] / "crates/rdil-render/src/gpu/d3d11.rs"
s = P.read_text(encoding="utf-8")


def sub(old, new):
    global s
    assert old in s, old[:80]
    s = s.replace(old, new, 1)


sub("""struct Texture {
    tex: Option<Texture2d>,
    srv: Option<ShaderResourceView>,
    fmt: Option<Format>,
    w: i32,
    h: i32,
}""", """struct Texture {
    tex: Option<Texture2d>,
    srv: Option<ShaderResourceView>,
    fmt: Option<Format>,
    w: i32,
    h: i32,
    /// asked for while the device was made on its thread (start_device): its pixels kept
    /// here, the texture made from them once the device is there
    waiting: Option<Vec<u8>>,
}""")

sub("""// ---- device ----
""", """// ---- the device made on a thread (DIL's start_device) ----

/// The device made on a thread from the app's start, while the window, the fonts and the
/// first frame are: making it took 55-65 ms of a ~120 ms launch (DIL, an app 2026-11-22).
/// Whatever asks for the backend before that thread is done waits for it (non-lazy), or
/// the frame is not drawn until it is (lazy: an app with no OpenGL fallback).
struct Early {
    started: bool,
    lazy: bool,
    force_warp: bool,
    thread: Option<std::thread::JoinHandle<()>>,
    result: Option<Result<(d3d::Handover, bool), d3d::Hresult>>,
    made_ms: f64,
    waited_ms: f64,
}

static EARLY: std::sync::Mutex<Early> = std::sync::Mutex::new(Early { started: false, lazy: false, force_warp: false, thread: None, result: None, made_ms: 0.0, waited_ms: 0.0 });
/// Set by the thread once the device is made, before it wakes the host: from then on
/// device_pending() answers false although the thread has not ended yet.
static EARLY_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn early() -> std::sync::MutexGuard<'static, Early> {
    EARLY.lock().unwrap_or_else(|p| p.into_inner())
}

/// D3D11CreateDevice as make_device() calls it, on whatever thread: hardware (11.1, then
/// 11.0 down), WARP when that fails or is asked for. (made, warp)
fn create_any(force_warp: bool) -> Result<(d3d::MadeDevice, bool), d3d::Hresult> {
    const LEVELS: [u32; 4] = [d3d::D3D_FEATURE_LEVEL_11_1, d3d::D3D_FEATURE_LEVEL_11_0, d3d::D3D_FEATURE_LEVEL_10_1, d3d::D3D_FEATURE_LEVEL_10_0];
    let flags = d3d::D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut made = Err(d3d::E_FAIL);
    if !force_warp {
        made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS);
        if matches!(made, Err(d3d::E_INVALIDARG)) {
            // no 11.1 runtime: try without it
            made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS[1..]);
        }
    }
    if made.is_ok() {
        return made.map(|m| (m, false));
    }
    // RDP, a VM, the basic display adapter: the software rasteriser, so the app always runs
    Device::create(d3d::D3D_DRIVER_TYPE_WARP, flags, &LEVELS[1..]).map(|m| (m, true))
}

/// Starts making the device on a thread. `lazy`: the main window's swap chain is made at
/// its first frame, which is not drawn until the device is there (an app with Direct3D 11
/// alone); otherwise create_main() waits for the thread. `ready` is called by that thread
/// as it ends (the host's wake).
pub fn start_device(force_warp: bool, lazy: bool, ready: fn()) {
    let already = BE.with(|b| b.borrow().dev.is_some());
    let mut e = early();
    if e.started || already {
        return;
    }
    e.started = true;
    e.lazy = lazy;
    e.force_warp = force_warp;
    EARLY_DONE.store(false, std::sync::atomic::Ordering::Release);
    let t0 = std::time::Instant::now();
    let spawned = std::thread::Builder::new().name("rdil-d3d11-device".into()).spawn(move || {
        let made = create_any(force_warp).map(|(m, warp)| (d3d::Handover::new(m), warp));
        {
            let mut e = early();
            e.result = Some(made);
            e.made_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        EARLY_DONE.store(true, std::sync::atomic::Ordering::Release);
        ready();
    });
    match spawned {
        Ok(h) => e.thread = Some(h),
        Err(_) => e.started = false, // made where it is asked for, then
    }
}

/// The device is still being made on its thread.
pub fn device_pending() -> bool {
    let e = early();
    e.started && e.thread.is_some() && !EARLY_DONE.load(std::sync::atomic::Ordering::Acquire)
}

/// What the thread did, for the start trace ("" when none ran).
pub fn start_note() -> String {
    let e = early();
    if !e.started {
        return String::new();
    }
    format!("device made on a thread in {:.1} ms; the window's thread waited {:.1} ms for it", e.made_ms, e.waited_ms)
}

/// The thread's device into the backend, waiting for it to end. False when no thread
/// ran (or what it made is taken already).
fn take_early(b: &mut Backend) -> Option<DeviceInfo> {
    let (thread, t0) = {
        let mut e = early();
        if !e.started {
            return None;
        }
        (e.thread.take(), std::time::Instant::now())
    };
    let thread = thread?;
    let _ = thread.join();
    let mut e = early();
    e.waited_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let result = e.result.take()?;
    drop(e);
    let (made, warp) = match result {
        Ok((h, warp)) => (h.take(), warp),
        Err(hr) => {
            complain("D3D11CreateDevice", hr);
            return None;
        }
    };
    Some(install_device(b, made, warp))
}

fn install_device(b: &mut Backend, made: d3d::MadeDevice, warp: bool) -> DeviceInfo {
    b.warp = warp;
    b.factory = made.device.factory().ok();
    let mut info = DeviceInfo { text: String::new(), warp };
    if b.factory.is_some()
        && let Some(name) = made.device.adapter_name()
    {
        info.text = format!("Direct3D 11 ({name}{})", if warp { ", WARP" } else { "" });
    }
    if info.text.is_empty() {
        info.text = format!("Direct3D 11{}", if warp { " (WARP)" } else { "" });
    }
    b.dev = Some(made.device);
    b.ctx = Some(made.context);
    info
}

/// The textures asked for while the device was made: made now, from their pixels.
fn make_waiting(b: &mut Backend) {
    let Some(dev) = b.dev.clone() else { return };
    for t in &mut b.textures {
        let Some(px) = t.waiting.take() else { continue };
        let Some(fmt) = t.fmt else { continue };
        let d = Texture2dDesc::new(t.w as u32, t.h as u32, dxgi_format(fmt), d3d::D3D11_BIND_SHADER_RESOURCE);
        match dev.create_texture2d(&d, Some((&px, t.w as u32 * fmt.bytes() as u32))).and_then(|tex| Ok((dev.create_shader_resource_view(&tex)?, tex))) {
            Ok((srv, tex)) => {
                t.tex = Some(tex);
                t.srv = Some(srv);
            }
            Err(hr) => complain("CreateTexture2D", hr),
        }
    }
}

/// The thread's device taken, the backend made ready and what waited made, when the
/// thread is done: what a lazy main window's first begin() does.
fn ready_early(b: &mut Backend) -> bool {
    if b.dev.is_some() {
        return true;
    }
    if !EARLY_DONE.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let Some(info) = take_early(b) else { return false };
    WINDOWS.with(|ws| ws.borrow_mut().info = info);
    if !init_be(b) {
        return false;
    }
    make_waiting(b);
    true
}

// ---- device ----
""")

sub("""fn make_device(b: &mut Backend, force_warp: bool) -> Option<DeviceInfo> {
    const LEVELS""", """fn make_device(b: &mut Backend, force_warp: bool) -> Option<DeviceInfo> {
    // made on a thread already (start_device): that one, when it was made the same way
    let same = {
        let e = early();
        e.started && e.force_warp == force_warp && (e.thread.is_some() || e.result.is_some())
    };
    if same && let Some(info) = take_early(b) {
        return b.factory.is_some().then_some(info);
    }
    const LEVELS""")

# a texture asked for while the device is pending: its pixels kept
sub("""    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !ready_be(b) {
            return 0;
        }
        let Some(dev) = b.dev.clone() else { return 0 };
        let d = Texture2dDesc::new(w as u32, h as u32, dxgi_format(fmt), d3d::D3D11_BIND_SHADER_RESOURCE);""", """    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if b.dev.is_none() && device_pending() {
            let px = pixels.map_or_else(|| vec![0u8; w as usize * h as usize * fmt.bytes()], <[u8]>::to_vec);
            return keep_texture(b, Texture { tex: None, srv: None, fmt: Some(fmt), w, h, waiting: Some(px) });
        }
        if !ready_be(b) {
            return 0;
        }
        let Some(dev) = b.dev.clone() else { return 0 };
        let d = Texture2dDesc::new(w as u32, h as u32, dxgi_format(fmt), d3d::D3D11_BIND_SHADER_RESOURCE);""")
s = s.replace("Ok((srv, tex)) => keep_texture(b, Texture { tex: Some(tex), srv: Some(srv), fmt: Some(fmt), w, h }),", "Ok((srv, tex)) => keep_texture(b, Texture { tex: Some(tex), srv: Some(srv), fmt: Some(fmt), w, h, waiting: None }),")

sub("""    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !ready_be(b) || tex == 0 || tex as usize > b.textures.len() || w <= 0 || h <= 0 {
            return;
        }
        let t = &b.textures[tex as usize - 1];""", """    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        // one waiting for the device: its kept pixels are written
        if tex != 0 && tex as usize <= b.textures.len() && w > 0 && h > 0 {
            let t = &mut b.textures[tex as usize - 1];
            if let Some(px) = t.waiting.as_mut()
                && Some(fmt) == t.fmt
                && x >= 0
                && y >= 0
                && x + w <= t.w
                && y + h <= t.h
            {
                let bpp = fmt.bytes();
                for row in 0..h as usize {
                    let from = row * w as usize * bpp;
                    let to = ((y as usize + row) * t.w as usize + x as usize) * bpp;
                    px[to..to + w as usize * bpp].copy_from_slice(&pixels[from..from + w as usize * bpp]);
                }
                return;
            }
        }
        if !ready_be(b) || tex == 0 || tex as usize > b.textures.len() || w <= 0 || h <= 0 {
            return;
        }
        let t = &b.textures[tex as usize - 1];""")

# create_main: lazy while pending
sub("""pub fn create_main(hwnd: Hwnd, w: i32, h: i32, force_warp: bool, vsync: bool) -> Option<(WindowId, DeviceInfo)> {
    let mut t = new_target(hwnd, w, h, vsync, false);""", """pub fn create_main(hwnd: Hwnd, w: i32, h: i32, force_warp: bool, vsync: bool) -> Option<(WindowId, DeviceInfo)> {
    let mut t = new_target(hwnd, w, h, vsync, false);
    // the device still being made on its thread, lazily: the swap chain is made at the
    // window's first frame (begin), which waits for nothing
    let lazy = {
        let e = early();
        e.started && e.lazy && e.force_warp == force_warp && e.thread.is_some()
    };
    if lazy {
        let id = WINDOWS.with(|ws| {
            let ws = &mut *ws.borrow_mut();
            ws.force_warp = force_warp;
            keep_window(ws, t)
        });
        return Some((id, DeviceInfo::default()));
    }""")

# begin: the thread's device first
sub("""    WINDOWS.with(|ws| ws.borrow_mut().in_frame = false);
    if w <= 0 || h <= 0 {
        return false;
    }
    let gone = BE.with(|b| {""", """    WINDOWS.with(|ws| ws.borrow_mut().in_frame = false);
    if w <= 0 || h <= 0 {
        return false;
    }
    // the main window's first frame, its device made on the thread (start_device)
    if device_pending() {
        return false;
    }
    if !BE.with(|b| ready_early(&mut b.borrow_mut())) && early().started && EARLY_DONE.load(std::sync::atomic::Ordering::Acquire) && BE.with(|b| b.borrow().dev.is_none()) {
        return false;
    }
    let gone = BE.with(|b| {""")

# create_secondary: not while pending
sub("""pub fn create_secondary(hwnd: Hwnd, w: i32, h: i32, transparent: bool) -> Option<WindowId> {
    let mut t = new_target(hwnd, w, h, false, transparent);""", """pub fn create_secondary(hwnd: Hwnd, w: i32, h: i32, transparent: bool) -> Option<WindowId> {
    let mut t = new_target(hwnd, w, h, false, transparent);
    // the device still being made on the thread: not waited for here -- a Window built by
    // the app's first frame would hold that frame up for it. Its swap chain is made at its
    // first begin().
    if device_pending() {
        return Some(WINDOWS.with(|ws| keep_window(&mut ws.borrow_mut(), t)));
    }""")

P.write_text(s, encoding="utf-8")
print("ok")
