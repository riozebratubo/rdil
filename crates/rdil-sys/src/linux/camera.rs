//! A picture from the first camera on Linux, through V4L2 directly (D92 stage 4, CAMERA;
//! DIL's dil_camera_v4l2.cpp). What Media Foundation's capture_frame is on Windows:
//!
//! - the first /dev/videoN that captures video and is not an infrared sensor alone (one
//!   whose only formats are grey: Windows Hello's kind, listed beside the webcam);
//! - YUYV when it has it, else Motion JPEG (handed back as it is, for the caller's JPEG
//!   decoder, which takes a frame with no Huffman tables of its own);
//! - the largest size the driver gives for 1920x1080 asked;
//! - about a second of frames, for its exposure to settle; the last is the picture.
//!
//! Streaming through mmap()ed buffers: what every UVC driver has (read() is optional).
//! The structures are the kernel's (videodev2.h) on a 64-bit target; a 32-bit one is not
//! built (its v4l2_buffer has another size).

use core::ffi::{c_int, c_ulong, c_void};
use std::os::fd::{AsRawFd, OwnedFd};

const VIDEO_CAPTURE: u32 = 1; // V4L2_BUF_TYPE_VIDEO_CAPTURE
const CAP_VIDEO_CAPTURE: u32 = 0x1;
const CAP_DEVICE_CAPS: u32 = 0x8000_0000;
const CAP_STREAMING: u32 = 0x0400_0000;
const MEMORY_MMAP: u32 = 1;
const FIELD_NONE: u32 = 1;

const fn fourcc(s: &[u8; 4]) -> u32 {
    s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | (s[3] as u32) << 24
}
const YUYV: u32 = fourcc(b"YUYV");
const MJPG: u32 = fourcc(b"MJPG");
const JPEG: u32 = fourcc(b"JPEG");
const GREY: [u32; 4] = [fourcc(b"GREY"), fourcc(b"Y10 "), fourcc(b"Y12 "), fourcc(b"Y16 ")];

#[repr(C)]
#[derive(Default)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus_info: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Default)]
struct FmtDesc {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    pixelformat: u32,
    mbus_code: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    private: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
}

/// v4l2_format: the type, then a 200-byte union aligned as a pointer is (8 on 64 bits).
#[repr(C)]
struct Format {
    kind: u32,
    pad: u32,
    pix: PixFormat,
    rest: [u8; 200 - 48],
}

#[repr(C)]
#[derive(Default)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u8,
    reserved: [u8; 3],
}

#[repr(C)]
#[derive(Default)]
struct TimeVal {
    sec: i64,
    usec: i64,
}

#[repr(C)]
#[derive(Default)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    timestamp: TimeVal,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    /// the union m: an mmap offset (the low 32 bits), a pointer, an fd
    offset: u64,
    length: u32,
    reserved2: u32,
    request_fd: i32,
}

const _: () = assert!(size_of::<Capability>() == 104 && size_of::<FmtDesc>() == 64 && size_of::<RequestBuffers>() == 20);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Format>() == 208 && size_of::<Buffer>() == 88);

const fn ior(write: bool, read: bool, nr: u32, size: usize) -> c_ulong {
    let dir = (write as u32) | (read as u32) << 1;
    ((dir << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as c_ulong
}
const QUERYCAP: c_ulong = ior(false, true, 0, size_of::<Capability>());
const ENUM_FMT: c_ulong = ior(true, true, 2, size_of::<FmtDesc>());
const S_FMT: c_ulong = ior(true, true, 5, size_of::<Format>());
const REQBUFS: c_ulong = ior(true, true, 8, size_of::<RequestBuffers>());
const QUERYBUF: c_ulong = ior(true, true, 9, size_of::<Buffer>());
const QBUF: c_ulong = ior(true, true, 15, size_of::<Buffer>());
const DQBUF: c_ulong = ior(true, true, 17, size_of::<Buffer>());
const STREAMON: c_ulong = ior(true, false, 18, size_of::<c_int>());
const STREAMOFF: c_ulong = ior(true, false, 19, size_of::<c_int>());

const PROT_READ: c_int = 1;
const MAP_SHARED: c_int = 1;
const MAP_FAILED: *mut c_void = !0usize as *mut c_void;
const EINTR: i32 = 4;

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

/// One ioctl on `fd` with `arg`, again while a signal cuts it short.
fn xioctl<T>(fd: &OwnedFd, request: c_ulong, arg: &mut T) -> bool {
    loop {
        // SAFETY: `arg` is the structure `request` names (sizes checked above), and lives
        // across the call.
        let r = unsafe { ioctl(fd.as_raw_fd(), request, arg as *mut T) };
        if r >= 0 {
            return true;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return false;
        }
    }
}

/// A buffer the driver fills, mapped for reading; unmapped when it goes.
struct Mapped {
    ptr: *mut c_void,
    len: usize,
}

impl Mapped {
    fn bytes(&self, used: usize) -> &[u8] {
        // SAFETY: a live read mapping of `len` bytes; `used` is clamped to it.
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u8>(), used.min(self.len)) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping made in map(), once.
        unsafe { munmap(self.ptr, self.len) };
    }
}

/// What the camera gave: RGBA, or a Motion JPEG frame for the caller to decode.
pub struct Frame {
    /// empty when `jpeg` holds the picture
    pub rgba: Vec<u8>,
    pub jpeg: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// what the camera search said (each camera seen, which was skipped), for the log
    pub notes: Vec<String>,
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned()
}

fn open(path: &str) -> Option<OwnedFd> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NONBLOCK: i32 = 0o4000;
    std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NONBLOCK).open(path).ok().map(OwnedFd::from)
}

/// The formats a device captures in.
fn formats(fd: &OwnedFd) -> Vec<u32> {
    let mut out = Vec::new();
    for index in 0..64 {
        let mut d = FmtDesc { index, kind: VIDEO_CAPTURE, ..FmtDesc::default() };
        if !xioctl(fd, ENUM_FMT, &mut d) {
            break;
        }
        out.push(d.pixelformat);
    }
    out
}

/// YUYV (Y0 U Y1 V, BT.601 limited range) to RGBA.
pub fn yuyv_to_rgba(src: &[u8], w: usize, h: usize, stride: usize) -> Vec<u8> {
    let mut out = vec![255u8; w * h * 4];
    let clamp = |v: i32| (v >> 8).clamp(0, 255) as u8;
    for y in 0..h {
        let row = &src[y * stride..];
        for x in (0..w & !1).step_by(2) {
            let p = &row[x * 2..x * 2 + 4];
            let (u, v) = (i32::from(p[1]) - 128, i32::from(p[3]) - 128);
            for (k, yy) in [p[0], p[2]].into_iter().enumerate() {
                let c = 298 * (i32::from(yy) - 16) + 128;
                let o = (y * w + x + k) * 4;
                out[o] = clamp(c + 409 * v);
                out[o + 1] = clamp(c - 100 * u - 208 * v);
                out[o + 2] = clamp(c + 516 * u);
            }
        }
    }
    out
}

/// The first camera's picture, or why there is none.
pub fn capture_frame() -> Result<Frame, String> {
    let mut notes = Vec::new();
    let mut nodes: Vec<String> = std::fs::read_dir("/dev").map(|d| d.flatten().filter_map(|e| e.file_name().to_str().filter(|n| n.starts_with("video")).map(str::to_string)).collect()).unwrap_or_default();
    nodes.sort_by_key(|n| n[5..].parse::<u32>().unwrap_or(u32::MAX));
    let mut busy = false;
    for node in nodes {
        let path = format!("/dev/{node}");
        let Some(fd) = open(&path) else {
            busy = true; // there, but not ours to open (in use, or no permission)
            continue;
        };
        let mut cap = Capability::default();
        if !xioctl(&fd, QUERYCAP, &mut cap) {
            continue;
        }
        let caps = if cap.capabilities & CAP_DEVICE_CAPS != 0 { cap.device_caps } else { cap.capabilities };
        if caps & CAP_VIDEO_CAPTURE == 0 || caps & CAP_STREAMING == 0 {
            continue; // a metadata node, an output
        }
        let have = formats(&fd);
        let name = text(&cap.card);
        let pick = [YUYV, MJPG, JPEG].into_iter().find(|f| have.contains(f));
        let ir = !have.is_empty() && have.iter().all(|f| GREY.contains(f));
        notes.push(format!("camera {path}: {name}{}", if ir { " (infrared, skipped)" } else if pick.is_none() { " (no format DIL reads, skipped)" } else { "" }));
        let Some(pixelformat) = pick.filter(|_| !ir) else { continue };
        return capture(&fd, pixelformat).map(|mut f| {
            notes.append(&mut f.notes);
            f.notes = notes;
            f
        });
    }
    Err(if busy { "the camera could not be opened (is it in use, or is this user not in the video group?)" } else { "there is no camera" }.into())
}

fn capture(fd: &OwnedFd, pixelformat: u32) -> Result<Frame, String> {
    let mut f = Format { kind: VIDEO_CAPTURE, pad: 0, pix: PixFormat { width: 1920, height: 1080, pixelformat, field: FIELD_NONE, ..PixFormat::default() }, rest: [0; 152] };
    if !xioctl(fd, S_FMT, &mut f) {
        return Err("the camera refused its picture format".into());
    }
    let (w, h, stride, got) = (f.pix.width as usize, f.pix.height as usize, f.pix.bytesperline as usize, f.pix.pixelformat);
    if w == 0 || h == 0 || (got != YUYV && got != MJPG && got != JPEG) {
        return Err("the camera gave a picture format DIL does not read".into());
    }
    let mut req = RequestBuffers { count: 4, kind: VIDEO_CAPTURE, memory: MEMORY_MMAP, ..RequestBuffers::default() };
    if !xioctl(fd, REQBUFS, &mut req) || req.count == 0 {
        return Err("the camera gave no buffers".into());
    }
    let mut maps = Vec::new();
    for index in 0..req.count {
        let mut b = Buffer { index, kind: VIDEO_CAPTURE, memory: MEMORY_MMAP, ..Buffer::default() };
        if !xioctl(fd, QUERYBUF, &mut b) {
            return Err("the camera's buffer could not be found".into());
        }
        // SAFETY: the driver's buffer `index`, at the offset and length it named, read only.
        let ptr = unsafe { mmap(core::ptr::null_mut(), b.length as usize, PROT_READ, MAP_SHARED, fd.as_raw_fd(), i64::from(b.offset as u32)) };
        if ptr == MAP_FAILED {
            return Err("the camera's buffer could not be mapped".into());
        }
        maps.push(Mapped { ptr, len: b.length as usize });
        if !xioctl(fd, QBUF, &mut b) {
            return Err("the camera would not take its buffer".into());
        }
    }
    let mut on = VIDEO_CAPTURE as c_int;
    if !xioctl(fd, STREAMON, &mut on) {
        return Err("the camera would not start (is it in use?)".into());
    }
    // a second of frames, the last kept; 3 s at most for a slow one
    let start = std::time::Instant::now();
    let mut last: Option<Vec<u8>> = None;
    let mut frames = 0;
    while start.elapsed() < std::time::Duration::from_secs(3) && (frames < 30 || start.elapsed() < std::time::Duration::from_secs(1)) {
        if !crate::linux::sys::readable(fd.as_raw_fd(), 1000) {
            continue;
        }
        let mut b = Buffer { kind: VIDEO_CAPTURE, memory: MEMORY_MMAP, ..Buffer::default() };
        if !xioctl(fd, DQBUF, &mut b) {
            continue;
        }
        if let Some(m) = maps.get(b.index as usize)
            && b.bytesused > 0
        {
            last = Some(m.bytes(b.bytesused as usize).to_vec());
            frames += 1;
        }
        let _ = xioctl(fd, QBUF, &mut b);
    }
    let _ = xioctl(fd, STREAMOFF, &mut on);
    drop(maps);
    let data = last.ok_or("the camera gave no picture")?;
    let notes = vec![format!("camera: {w}x{h} {}, {frames} frames", if got == YUYV { "YUYV" } else { "Motion JPEG" })];
    if got == YUYV {
        let stride = if stride >= w * 2 { stride } else { w * 2 };
        if data.len() < stride * (h - 1) + w * 2 {
            return Err("the camera's picture is smaller than its format says".into());
        }
        return Ok(Frame { rgba: yuyv_to_rgba(&data, w, h, stride), jpeg: Vec::new(), width: w as i32, height: h as i32, notes });
    }
    Ok(Frame { rgba: Vec::new(), jpeg: data, width: w as i32, height: h as i32, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuyv_greys_and_colours() {
        // white, black; then pure red's Y U V (82, 90, 240)
        let src = [235, 128, 16, 128, 82, 90, 82, 240];
        let out = yuyv_to_rgba(&src, 2, 2, 4);
        assert_eq!(&out[..8], &[255, 255, 255, 255, 0, 0, 0, 255]);
        assert!(out[8] > 250 && out[9] < 5 && out[10] < 5, "{:?}", &out[8..12]);
    }

    #[test]
    fn request_numbers_are_the_kernels() {
        assert_eq!(QUERYCAP, 0x8068_5600);
        assert_eq!(S_FMT, 0xc0d0_5605);
        assert_eq!(DQBUF, 0xc058_5611);
        assert_eq!(STREAMON, 0x4004_5612);
    }
}
