//! The Linux board: a screen with no window system (DIL's dil_board_linuxfb.cpp).
//!
//! For a board that boots straight into its app. Nothing is linked but libc -- the kernel's
//! own interfaces, by ioctl:
//!
//! - the screen: DRM/KMS first -- the first connected connector at its preferred mode, two
//!   dumb buffers flipped on the vertical blank. Where there is no KMS driver, /dev/fb0,
//!   drawn in place.
//! - input: evdev -- every /dev/input/event* that is a touch screen (multi-touch protocol
//!   B, or a single point), a mouse (the host draws its arrow) or a keyboard (by the layout `DIL_KEYMAP` names: keymap.rs).
//!
//! From the environment: `DIL_DRM_DEVICE` (/dev/dri/card0), `DIL_FB_DEVICE` (/dev/fb0),
//! `DIL_FB=1` to skip KMS, `DIL_DPI` (160: a dp is a pixel), `DIL_ROTATE` (90, 180 or 270: the
//! picture turned that far clockwise, for a panel mounted turned).
//!
//! The structures and request numbers below are the kernel's (drm_mode.h, fb.h, input.h),
//! written out: there is no libdrm here to have them from.
//!
//! Not built into a program or run by whoever wrote it, only type-checked for
//! aarch64-unknown-linux-gnu: this machine has no Linux.

use crate::{Board, Display, Event, KeyTyper, Keymap, PixelFormat};
use std::collections::VecDeque;
use std::ffi::{CString, c_char, c_int, c_long, c_ulong, c_void};

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
    fn clock_gettime(clock: c_int, t: *mut Timespec) -> c_int;
}

const O_RDWR: c_int = 2;
const O_RDONLY: c_int = 0;
const O_NONBLOCK: c_int = 0o4000;
const O_CLOEXEC: c_int = 0o2000000;
const PROT_RW: c_int = 1 | 2;
const MAP_SHARED: c_int = 1;
const POLLIN: i16 = 1;
const CLOCK_MONOTONIC: c_int = 1;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
#[repr(C)]
struct Timespec {
    sec: c_long,
    nsec: c_long,
}

// ---- the kernel's structures ----

const fn iowr(ty: u8, nr: u8, size: usize) -> c_ulong {
    ((3u64 << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64) as c_ulong
}
const fn ior(ty: u8, nr: u8, size: usize) -> c_ulong {
    ((2u64 << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64) as c_ulong
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    kind: u32,
    name: [u8; 32],
}
#[repr(C)]
#[derive(Default)]
struct CardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}
#[repr(C)]
#[derive(Default)]
struct GetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}
#[repr(C)]
#[derive(Default)]
struct GetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Crtc {
    set_connectors_ptr: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}
#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}
#[repr(C)]
#[derive(Default)]
struct FbCmd {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}
#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}
#[repr(C)]
#[derive(Default)]
struct PageFlip {
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    reserved: u32,
    user_data: u64,
}

const DRM_GETRESOURCES: c_ulong = iowr(b'd', 0xA0, size_of::<CardRes>());
const DRM_GETCRTC: c_ulong = iowr(b'd', 0xA1, size_of::<Crtc>());
const DRM_SETCRTC: c_ulong = iowr(b'd', 0xA2, size_of::<Crtc>());
const DRM_GETENCODER: c_ulong = iowr(b'd', 0xA6, size_of::<GetEncoder>());
const DRM_GETCONNECTOR: c_ulong = iowr(b'd', 0xA7, size_of::<GetConnector>());
const DRM_ADDFB: c_ulong = iowr(b'd', 0xAE, size_of::<FbCmd>());
const DRM_PAGE_FLIP: c_ulong = iowr(b'd', 0xB0, size_of::<PageFlip>());
const DRM_CREATE_DUMB: c_ulong = iowr(b'd', 0xB2, size_of::<CreateDumb>());
const DRM_MAP_DUMB: c_ulong = iowr(b'd', 0xB3, size_of::<MapDumb>());
const DRM_MODE_TYPE_PREFERRED: u32 = 1 << 3;
const DRM_PAGE_FLIP_EVENT: u32 = 1;
const DRM_EVENT_FLIP_COMPLETE: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}
#[repr(C)]
#[derive(Default)]
struct FbVar {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    timing: [u32; 9],
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}
#[repr(C)]
#[derive(Default)]
struct FbFix {
    id: [u8; 16],
    smem_start: c_ulong,
    smem_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}
const FBIOGET_VSCREENINFO: c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: c_ulong = 0x4602;
const KDSETMODE: c_ulong = 0x4B3A;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputEvent {
    sec: c_long,
    usec: c_long,
    kind: u16,
    code: u16,
    value: i32,
}
#[repr(C)]
#[derive(Default)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}
const fn eviocgbit(ev: u8, len: usize) -> c_ulong {
    ior(b'E', 0x20 + ev, len)
}
const fn eviocgabs(abs: u8) -> c_ulong {
    ior(b'E', 0x40 + abs, size_of::<AbsInfo>())
}
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_WHEEL: u16 = 8;
const BTN_LEFT: u16 = 0x110;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const BTN_TOUCH: u16 = 0x14a;
const KEY_A: u16 = 30;
const KEY_ENTER: u16 = 28;

// The sizes the kernel has for them: a field too many or too few is a request it refuses,
// or worse, takes.
const _: () = assert!(size_of::<ModeInfo>() == 68 && size_of::<CardRes>() == 64 && size_of::<GetConnector>() == 80);
const _: () = assert!(size_of::<Crtc>() == 104 && size_of::<CreateDumb>() == 32 && size_of::<FbCmd>() == 28);
const _: () = assert!(size_of::<MapDumb>() == 16 && size_of::<PageFlip>() == 24 && size_of::<GetEncoder>() == 20);
const _: () = assert!(size_of::<FbVar>() == 160 && size_of::<AbsInfo>() == 24);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<FbFix>() == 80 && size_of::<InputEvent>() == 24);

fn open_path(path: &str, flags: c_int) -> Option<c_int> {
    let c = CString::new(path).ok()?;
    // SAFETY: `c` is a NUL-terminated string that outlives the call.
    let fd = unsafe { open(c.as_ptr(), flags | O_CLOEXEC) };
    (fd >= 0).then_some(fd)
}

/// One request of the kernel with a structure of its own to fill.
fn request<T>(fd: c_int, req: c_ulong, arg: &mut T) -> bool {
    // SAFETY: `arg` is the structure this request reads and writes, of the size its number
    // was made with (the `iowr`/`ior` above), alive for the call.
    unsafe { ioctl(fd, req, arg as *mut T) == 0 }
}

struct Buffer {
    fb: u32,
    pitch: u32,
    map: *mut u8,
    size: usize,
}

struct Slot {
    id: i32,
    x: f32,
    y: f32,
    down: bool,
    moved: bool,
}

struct Device {
    fd: c_int,
    touch: bool,
    multi: bool,
    keys: bool,
    mouse: bool,
    range: [i32; 4],
    slots: Vec<Slot>,
    slot: usize,
    touching: bool,
    was_touching: bool,
}

/// See the module's note.
pub struct LinuxFb {
    drm: c_int,
    crtc: u32,
    connector: u32,
    bufs: Vec<Buffer>,
    front: usize,
    drawn: i32,
    flip_pending: bool,
    saved: Option<Crtc>,
    fb_map: *mut u8,
    fb_size: usize,
    fb_stride: usize,
    tty: c_int,
    w: i32,
    h: i32,
    devs: Vec<Device>,
    events: VecDeque<Event>,
    keys: Option<Keys>,
    /// where the mouse's arrow is
    mouse_at: (f32, f32),
}

impl Default for LinuxFb {
    fn default() -> LinuxFb {
        LinuxFb { drm: -1, crtc: 0, connector: 0, bufs: Vec::new(), front: 0, drawn: 0, flip_pending: false, saved: None, fb_map: std::ptr::null_mut(), fb_size: 0, fb_stride: 0, tty: -1, w: 0, h: 0, devs: Vec::new(), events: VecDeque::new(), keys: None, mouse_at: (0.0, 0.0) }
    }
}

impl LinuxFb {
    pub fn new() -> LinuxFb {
        LinuxFb::default()
    }

    fn make_buffer(&self, w: u32, h: u32) -> Option<Buffer> {
        let mut c = CreateDumb { width: w, height: h, bpp: 32, ..CreateDumb::default() };
        if !request(self.drm, DRM_CREATE_DUMB, &mut c) {
            return None;
        }
        let mut f = FbCmd { width: w, height: h, pitch: c.pitch, bpp: 32, depth: 24, handle: c.handle, ..FbCmd::default() };
        if !request(self.drm, DRM_ADDFB, &mut f) {
            return None;
        }
        let mut m = MapDumb { handle: c.handle, ..MapDumb::default() };
        if !request(self.drm, DRM_MAP_DUMB, &mut m) {
            return None;
        }
        // SAFETY: a new mapping of the dumb buffer the kernel just described, `c.size` bytes
        // of it; nothing else maps over an address the kernel chooses.
        let map = unsafe { mmap(std::ptr::null_mut(), c.size as usize, PROT_RW, MAP_SHARED, self.drm, m.offset as i64) };
        if map as isize == -1 {
            return None;
        }
        Some(Buffer { fb: f.fb_id, pitch: c.pitch, map: map.cast(), size: c.size as usize })
    }

    /// KMS: the first connected connector, its preferred mode, a CRTC it can use, two
    /// buffers. The mode and how wide the panel says it is, in millimetres.
    fn begin_drm(&mut self) -> Option<(ModeInfo, u32)> {
        let dev = std::env::var("DIL_DRM_DEVICE").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/dev/dri/card0".into());
        self.drm = open_path(&dev, O_RDWR)?;
        let mut res = CardRes::default();
        if !request(self.drm, DRM_GETRESOURCES, &mut res) || res.count_connectors == 0 || res.count_crtcs == 0 {
            return None;
        }
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut encs = vec![0u32; res.count_encoders as usize];
        let mut fbs = vec![0u32; res.count_fbs as usize];
        res.connector_id_ptr = conns.as_mut_ptr() as u64;
        res.crtc_id_ptr = crtcs.as_mut_ptr() as u64;
        res.encoder_id_ptr = encs.as_mut_ptr() as u64;
        res.fb_id_ptr = fbs.as_mut_ptr() as u64;
        if !request(self.drm, DRM_GETRESOURCES, &mut res) {
            return None;
        }
        let mut found: Option<(ModeInfo, u32)> = None;
        for &id in &conns {
            let mut c = GetConnector { connector_id: id, ..GetConnector::default() };
            if !request(self.drm, DRM_GETCONNECTOR, &mut c) || c.connection != 1 || c.count_modes == 0 {
                continue;
            }
            let mut modes = vec![ModeInfo::default(); c.count_modes as usize];
            let mut cencs = vec![0u32; c.count_encoders as usize];
            let mut props = vec![0u32; c.count_props as usize];
            let mut vals = vec![0u64; c.count_props as usize];
            let mut c2 = GetConnector { connector_id: id, count_modes: c.count_modes, count_encoders: c.count_encoders, count_props: c.count_props, modes_ptr: modes.as_mut_ptr() as u64, encoders_ptr: cencs.as_mut_ptr() as u64, props_ptr: props.as_mut_ptr() as u64, prop_values_ptr: vals.as_mut_ptr() as u64, ..GetConnector::default() };
            if !request(self.drm, DRM_GETCONNECTOR, &mut c2) || c2.count_modes == 0 {
                continue;
            }
            let mode = modes.iter().find(|m| m.kind & DRM_MODE_TYPE_PREFERRED != 0).copied().unwrap_or(modes[0]);
            // the CRTC: the one its encoder drives now, else the first an encoder of it may use
            let mut crtc = 0u32;
            if c2.encoder_id != 0 {
                let mut e = GetEncoder { encoder_id: c2.encoder_id, ..GetEncoder::default() };
                if request(self.drm, DRM_GETENCODER, &mut e) {
                    crtc = e.crtc_id;
                }
            }
            for &enc in &cencs {
                if crtc != 0 {
                    break;
                }
                let mut e = GetEncoder { encoder_id: enc, ..GetEncoder::default() };
                if request(self.drm, DRM_GETENCODER, &mut e) {
                    crtc = crtcs.iter().enumerate().find(|(i, _)| e.possible_crtcs & (1 << i) != 0).map_or(0, |(_, &c)| c);
                }
            }
            if crtc == 0 {
                continue;
            }
            self.connector = id;
            self.crtc = crtc;
            found = Some((mode, c2.mm_width));
            break;
        }
        let (mode, mm_w) = found?;
        for _ in 0..2 {
            let b = self.make_buffer(mode.hdisplay as u32, mode.vdisplay as u32)?;
            self.bufs.push(b);
        }
        let mut saved = Crtc { crtc_id: self.crtc, ..Crtc::default() };
        self.saved = request(self.drm, DRM_GETCRTC, &mut saved).then_some(saved);
        let mut set = Crtc { crtc_id: self.crtc, fb_id: self.bufs[0].fb, set_connectors_ptr: std::ptr::from_ref(&self.connector) as u64, count_connectors: 1, mode, mode_valid: 1, ..Crtc::default() };
        if !request(self.drm, DRM_SETCRTC, &mut set) {
            rdil_core::log::error("rdil", "KMS: the mode could not be set; is another program the DRM master?");
            return None;
        }
        self.front = 0;
        Some((mode, mm_w))
    }

    fn begin_fbdev(&mut self) -> Option<(FbVar, FbFix)> {
        let dev = std::env::var("DIL_FB_DEVICE").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/dev/fb0".into());
        let fd = open_path(&dev, O_RDWR)?;
        let (mut v, mut f) = (FbVar::default(), FbFix::default());
        if !request(fd, FBIOGET_VSCREENINFO, &mut v) || !request(fd, FBIOGET_FSCREENINFO, &mut f) {
            return None;
        }
        if v.bits_per_pixel != 32 && v.bits_per_pixel != 16 {
            rdil_core::log::error("rdil", &format!("fbdev: {} bits a pixel; rdil draws 32 (XRGB8888) or 16 (RGB565)", v.bits_per_pixel));
            return None;
        }
        let size = f.line_length as usize * v.yres_virtual as usize;
        // SAFETY: a new mapping of the framebuffer device, as long as the kernel says its
        // lines are; the address is the kernel's to choose.
        let map = unsafe { mmap(std::ptr::null_mut(), size, PROT_RW, MAP_SHARED, fd, 0) };
        if map as isize == -1 {
            return None;
        }
        self.fb_map = map.cast();
        self.fb_size = size;
        self.fb_stride = f.line_length as usize;
        Some((v, f))
    }

    fn open_inputs(&mut self) {
        let Ok(dir) = std::fs::read_dir("/dev/input") else { return };
        for e in dir.flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str().filter(|n| n.starts_with("event")) else { continue };
            let path = format!("/dev/input/{name}");
            let Some(fd) = open_path(&path, O_RDONLY | O_NONBLOCK) else { continue };
            let (mut ev, mut abs, mut key, mut rel) = ([0u8; 8], [0u8; 8], [0u8; 96], [0u8; 8]);
            let bit = |b: &[u8], i: u16| b[i as usize / 8] >> (i % 8) & 1 == 1;
            // SAFETY: each buffer is as long as the length its request number carries.
            unsafe {
                ioctl(fd, eviocgbit(0, ev.len()), ev.as_mut_ptr());
                ioctl(fd, eviocgbit(EV_ABS as u8, abs.len()), abs.as_mut_ptr());
                ioctl(fd, eviocgbit(EV_KEY as u8, key.len()), key.as_mut_ptr());
                ioctl(fd, eviocgbit(EV_REL as u8, rel.len()), rel.as_mut_ptr());
            }
            let multi = bit(&ev, EV_ABS) && bit(&abs, ABS_MT_POSITION_X) && bit(&abs, ABS_MT_POSITION_Y);
            let touch = multi || (bit(&ev, EV_ABS) && bit(&abs, ABS_X) && bit(&abs, ABS_Y) && bit(&key, BTN_TOUCH));
            let keys = bit(&ev, EV_KEY) && bit(&key, KEY_A) && bit(&key, KEY_ENTER);
            let mouse = bit(&ev, EV_REL) && bit(&rel, REL_X) && bit(&rel, REL_Y) && bit(&key, BTN_LEFT);
            if !touch && !keys && !mouse {
                // SAFETY: a descriptor this function opened and hands to nobody.
                unsafe { close(fd) };
                continue;
            }
            let mut range = [0i32; 4];
            if touch {
                let (mut ax, mut ay) = (AbsInfo::default(), AbsInfo::default());
                request(fd, eviocgabs(if multi { ABS_MT_POSITION_X } else { ABS_X } as u8), &mut ax);
                request(fd, eviocgabs(if multi { ABS_MT_POSITION_Y } else { ABS_Y } as u8), &mut ay);
                range = [ax.minimum, ax.maximum, ay.minimum, ay.maximum];
            }
            rdil_core::log::info("rdil", &format!("input: {path} ({}{}{})", if touch { "touch " } else { "" }, if mouse { "mouse " } else { "" }, if keys { "keys" } else { "" }));
            let slots = (0..10).map(|_| Slot { id: -1, x: 0.0, y: 0.0, down: false, moved: false }).collect();
            self.devs.push(Device { fd, touch, multi, keys, mouse, range, slots, slot: 0, touching: false, was_touching: false });
        }
    }

    fn read_devices(&mut self) {
        let (w, h) = (self.w, self.h);
        let (mut mx, mut my) = self.mouse_at;
        let scale = |v: i32, lo: i32, hi: i32, size: i32| if hi <= lo { v as f32 } else { ((v - lo) as f32 + 0.5) * size as f32 / (hi - lo + 1) as f32 };
        for d in &mut self.devs {
            loop {
                let mut ev = [InputEvent::default(); 32];
                // SAFETY: `ev` is 32 events long, and that many bytes are what is asked for.
                let n = unsafe { read(d.fd, ev.as_mut_ptr().cast(), size_of_val(&ev)) };
                if n < size_of::<InputEvent>() as isize {
                    break;
                }
                for e in &ev[..n as usize / size_of::<InputEvent>()] {
                    match (e.kind, e.code) {
                        (EV_ABS, ABS_MT_SLOT) if d.multi => d.slot = e.value.clamp(0, 9) as usize,
                        (EV_ABS, ABS_MT_TRACKING_ID) if d.multi => d.slots[d.slot].id = e.value,
                        (EV_ABS, ABS_MT_POSITION_X) if d.multi => {
                            d.slots[d.slot].x = scale(e.value, d.range[0], d.range[1], w);
                            d.slots[d.slot].moved = true;
                        }
                        (EV_ABS, ABS_MT_POSITION_Y) if d.multi => {
                            d.slots[d.slot].y = scale(e.value, d.range[2], d.range[3], h);
                            d.slots[d.slot].moved = true;
                        }
                        (EV_ABS, ABS_X) if d.touch && !d.multi => {
                            d.slots[0].x = scale(e.value, d.range[0], d.range[1], w);
                            d.slots[0].moved = true;
                        }
                        (EV_ABS, ABS_Y) if d.touch && !d.multi => {
                            d.slots[0].y = scale(e.value, d.range[2], d.range[3], h);
                            d.slots[0].moved = true;
                        }
                        (EV_REL, REL_WHEEL) if d.mouse => self.events.push_back(Event::Wheel { x: mx, y: my, delta: e.value as f32 }),
                        (EV_REL, REL_X | REL_Y) if d.mouse => {
                            if e.code == REL_X {
                                mx += e.value as f32;
                            } else {
                                my += e.value as f32;
                            }
                            mx = mx.clamp(0.0, (w - 1) as f32);
                            my = my.clamp(0.0, (h - 1) as f32);
                            self.events.push_back(Event::MouseMove { x: mx, y: my });
                        }
                        (EV_KEY, BTN_LEFT) if d.mouse => self.events.push_back(if e.value != 0 { Event::MouseDown { x: mx, y: my } } else { Event::MouseUp { x: mx, y: my } }),
                        (EV_KEY, BTN_TOUCH) if d.touch && !d.multi => d.touching = e.value != 0,
                        (EV_KEY, code) if d.keys && code < 0x100 => {
                            if let Some(k) = self.keys.as_mut().and_then(|keys| keys.event(code, e.value)) {
                                self.events.push_back(k);
                            }
                        }
                        (EV_SYN, 0) if d.touch => {
                            // one report: every finger's state is whole now
                            if d.multi {
                                for (k, s) in d.slots.iter_mut().enumerate() {
                                    let id = k as i32;
                                    if s.id >= 0 && !s.down {
                                        s.down = true;
                                        self.events.push_back(Event::Down { id, x: s.x, y: s.y });
                                    } else if s.id >= 0 && s.moved {
                                        self.events.push_back(Event::Move { id, x: s.x, y: s.y });
                                    } else if s.id < 0 && s.down {
                                        s.down = false;
                                        self.events.push_back(Event::Up { id, x: s.x, y: s.y });
                                    }
                                    s.moved = false;
                                }
                            } else {
                                let s = &mut d.slots[0];
                                if d.touching && !d.was_touching {
                                    self.events.push_back(Event::Down { id: 0, x: s.x, y: s.y });
                                } else if d.touching && s.moved {
                                    self.events.push_back(Event::Move { id: 0, x: s.x, y: s.y });
                                } else if !d.touching && d.was_touching {
                                    self.events.push_back(Event::Up { id: 0, x: s.x, y: s.y });
                                }
                                d.was_touching = d.touching;
                                s.moved = false;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.mouse_at = (mx, my);
    }

    /// A page flip's event, when one is waiting: the flip is done.
    fn read_drm(&mut self) {
        if self.drm < 0 {
            return;
        }
        let mut buf = [0u8; 256];
        // SAFETY: `buf` is 256 bytes long, and that many are asked for.
        let n = unsafe { read(self.drm, buf.as_mut_ptr().cast(), buf.len()) };
        let mut at = 0usize;
        while n > 0 && at + 8 <= n as usize {
            let kind = u32::from_ne_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]);
            let len = u32::from_ne_bytes([buf[at + 4], buf[at + 5], buf[at + 6], buf[at + 7]]) as usize;
            if kind == DRM_EVENT_FLIP_COMPLETE {
                self.flip_pending = false;
            }
            if len < 8 {
                break;
            }
            at += len;
        }
    }

    fn wait_fds(&mut self, ms: c_int) {
        let mut fds: Vec<PollFd> = self.devs.iter().map(|d| PollFd { fd: d.fd, events: POLLIN, revents: 0 }).collect();
        if self.drm >= 0 {
            fds.push(PollFd { fd: self.drm, events: POLLIN, revents: 0 });
        }
        // SAFETY: `fds` holds as many entries as the count handed with it.
        unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, ms) };
    }
}

/// The keyboard: which modifiers are down, and the layout that says what a key types
/// (keymap.rs): `DIL_KEYMAP` -- one of the built-in names, or a layout file -- else the one
/// LANG's country has, else US.
struct Keys {
    mods: i32,
    typer: KeyTyper,
    /// the layout has an AltGr level, and the key is down
    altgr_key: bool,
    altgr: bool,
}

impl Keys {
    fn new() -> Keys {
        let mut map = None;
        if let Ok(want) = std::env::var("DIL_KEYMAP")
            && !want.is_empty()
        {
            map = Keymap::named(&want);
            if map.is_none() {
                match std::fs::read_to_string(&want).map_err(|e| e.to_string()).and_then(|t| Keymap::parse(&t)) {
                    Ok(m) => map = Some(m),
                    Err(why) => rdil_core::log::error("rdil", &format!("keyboard: DIL_KEYMAP={want} is neither a layout (us gb de fr es it pt br) nor a file that reads: {why}")),
                }
            }
        }
        let map = map.or_else(|| std::env::var("LANG").ok().and_then(|l| Keymap::for_locale(&l))).or_else(|| Keymap::named("us")).expect("the US layout is built in");
        rdil_core::log::info("rdil", &format!("keyboard: the {} layout", map.name));
        Keys { mods: 0, altgr_key: map.has_altgr(), altgr: false, typer: KeyTyper::new(map) }
    }

    /// A key as the screen gets it.
    fn event(&mut self, code: u16, value: i32) -> Option<Event> {
        use rdil_core::keys;
        let down = value != 0;
        if code == 100 && self.altgr_key {
            self.altgr = down; // the third level, not an Alt
            return None;
        }
        let m = match code {
            42 | 54 => keys::ShiftModifier,
            29 | 97 => keys::ControlModifier,
            56 | 100 => keys::AltModifier,
            _ => 0,
        };
        if m != 0 {
            self.mods = if down { self.mods | m } else { self.mods & !m };
            return None;
        }
        if code == 58 {
            if value == 1 {
                self.typer.caps = !self.typer.caps;
            }
            return None;
        }
        // The key is named by what it types unshifted in this layout -- Ctrl+Z is the key
        // that types z -- and what it types now is the layout's to say: the level, Caps
        // Lock, a dead key before it.
        let base = self.typer.at(code, false, false);
        let key = match code {
            1 | 158 => keys::Key_Back,
            15 => keys::Key_Tab,
            14 => keys::Key_Backspace,
            28 | 96 => keys::Key_Return,
            111 => keys::Key_Delete,
            102 => keys::Key_Home,
            107 => keys::Key_End,
            105 => keys::Key_Left,
            103 => keys::Key_Up,
            106 => keys::Key_Right,
            108 => keys::Key_Down,
            _ if (0x61..=0x7A).contains(&base) => base as i32 - 32,
            _ if base != 0 => base as i32,
            _ => return None,
        };
        let shift = self.mods & keys::ShiftModifier != 0;
        let text = if down && self.mods & (keys::ControlModifier | keys::AltModifier) == 0 { self.typer.type_key(code, shift, self.altgr) } else { String::new() };
        Some(Event::Key { down, code: key, mods: self.mods, text, repeat: value == 2 })
    }
}

impl Board for LinuxFb {
    fn begin(&mut self) -> Option<Display> {
        let mut d = Display::default();
        let mut dpi = std::env::var("DIL_DPI").ok().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        let only_fb = std::env::var("DIL_FB").is_ok_and(|v| v == "1");
        let kms = if only_fb { None } else { self.begin_drm() };
        if let Some((mode, mm_w)) = kms {
            self.w = mode.hdisplay as i32;
            self.h = mode.vdisplay as i32;
            d.format = PixelFormat::Bgrx8888;
            d.buffer_age = 0;
            d.refresh_hz = if mode.vrefresh > 0 { mode.vrefresh as i32 } else { 60 };
            if dpi == 0 && mm_w > 0 {
                dpi = (self.w as f32 * 25.4 / mm_w as f32 + 0.5) as i32;
            }
            rdil_core::log::info("rdil", &format!("screen: KMS {} x {} at {} Hz", self.w, self.h, d.refresh_hz));
        } else {
            if self.drm >= 0 {
                // SAFETY: the card's descriptor, opened by begin_drm() and used by nothing now.
                unsafe { close(self.drm) };
                self.drm = -1;
                self.bufs.clear();
            }
            let Some((v, _f)) = self.begin_fbdev() else {
                rdil_core::log::error("rdil", "no screen: neither KMS (/dev/dri/card0) nor fbdev (/dev/fb0) could be opened");
                return None;
            };
            self.w = v.xres as i32;
            self.h = v.yres as i32;
            d.format = if v.bits_per_pixel == 16 { PixelFormat::Rgb565 } else { PixelFormat::Bgrx8888 };
            d.buffer_age = 1;
            if dpi == 0 && v.width > 0 && v.width < 100_000 {
                dpi = (self.w as f32 * 25.4 / v.width as f32 + 0.5) as i32;
            }
            rdil_core::log::info("rdil", &format!("screen: fbdev {} x {}, {} bits a pixel", self.w, self.h, v.bits_per_pixel));
        }
        d.width = self.w;
        d.height = self.h;
        d.dpi = if dpi >= 120 { dpi } else { 160 };
        d.band_rows = 0;
        // a panel mounted turned: the picture turned to match
        d.rotation = std::env::var("DIL_ROTATE").ok().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        // the console stops drawing text over the app
        if let Some(tty) = open_path("/dev/tty0", O_RDWR) {
            self.tty = tty;
            // SAFETY: KDSETMODE takes its mode as the argument itself (1: graphics).
            unsafe { ioctl(tty, KDSETMODE, 1 as c_ulong) };
        }
        self.keys = Some(Keys::new());
        self.open_inputs();
        Some(d)
    }

    fn frame_begin(&mut self, d: &mut Display) -> bool {
        if self.drm < 0 {
            return true;
        }
        // the last flip has to be on screen before its old buffer is drawn into
        for _ in 0..100 {
            if !self.flip_pending {
                break;
            }
            self.wait_fds(20);
            self.read_drm();
        }
        if self.flip_pending {
            return false;
        }
        // the buffer not on screen was drawn two frames ago, once both have been
        d.buffer_age = if self.drawn >= 2 { 2 } else { 0 };
        true
    }

    fn framebuffer(&mut self) -> Option<(&mut [u8], usize)> {
        if self.drm >= 0 {
            let b = self.bufs.get(1 - self.front)?;
            // SAFETY: the mapping make_buffer() made, `size` bytes long, kept for the life
            // of the board; the slice is handed out for one frame, on this thread alone.
            return Some((unsafe { std::slice::from_raw_parts_mut(b.map, b.size) }, b.pitch as usize));
        }
        if self.fb_map.is_null() {
            return None;
        }
        // SAFETY: the mapping begin_fbdev() made, `fb_size` bytes long, as above.
        Some((unsafe { std::slice::from_raw_parts_mut(self.fb_map, self.fb_size) }, self.fb_stride))
    }

    fn frame_end(&mut self, _x: i32, _y: i32, w: i32, _h: i32) {
        if self.drm < 0 || w <= 0 {
            return;
        }
        let back = 1 - self.front;
        let mut f = PageFlip { crtc_id: self.crtc, fb_id: self.bufs[back].fb, flags: DRM_PAGE_FLIP_EVENT, ..PageFlip::default() };
        if request(self.drm, DRM_PAGE_FLIP, &mut f) {
            self.flip_pending = true;
            self.front = back;
            self.drawn = (self.drawn + 1).min(2);
        } else {
            // not flipped: what was drawn is not on screen, so the next frame is drawn whole
            self.drawn = 0;
        }
    }

    fn poll(&mut self) -> Option<Event> {
        self.read_devices();
        self.read_drm();
        self.events.pop_front()
    }

    fn now(&mut self) -> f64 {
        let mut t = Timespec { sec: 0, nsec: 0 };
        // SAFETY: `t` is the structure the call fills.
        unsafe { clock_gettime(CLOCK_MONOTONIC, &mut t) };
        t.sec as f64 + t.nsec as f64 * 1e-9
    }

    fn wait(&mut self, seconds: Option<f64>) {
        self.wait_fds(seconds.map_or(-1, |s| (s * 1000.0 + 0.999) as c_int));
    }

    fn end(&mut self) {
        if self.drm >= 0
            && let Some(mut s) = self.saved
        {
            // the screen as it was found: the console's own picture
            s.set_connectors_ptr = std::ptr::from_ref(&self.connector) as u64;
            s.count_connectors = 1;
            request(self.drm, DRM_SETCRTC, &mut s);
        }
        if self.tty >= 0 {
            // SAFETY: KDSETMODE with 0, text, on the console this board opened; then that
            // descriptor let go.
            unsafe {
                ioctl(self.tty, KDSETMODE, 0 as c_ulong);
                close(self.tty);
            }
        }
        for d in self.devs.drain(..) {
            // SAFETY: a descriptor open_inputs() opened and nothing else holds.
            unsafe { close(d.fd) };
        }
    }
}
