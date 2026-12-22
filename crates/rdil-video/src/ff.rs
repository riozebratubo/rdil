//! The seam to FFmpeg (c/ffshim.cpp): loading it, and one opened file with its decoders.
//! A build without FFmpeg's headers has the same calls, each saying so.

/// What a file says of its video stream.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub duration: f64,
    pub start_time: f64,
    pub frame_dur: f64,
    /// degrees clockwise that make it upright
    pub rotation: i32,
    /// upright, sample aspect applied
    pub disp_w: i32,
    pub disp_h: i32,
    pub has_audio: i32,
    pub hdr: i32,
}

/// A decoded picture's facts (rv_receive_video).
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// seconds from the stream's start; NAN when it has none
    pub pts: f64,
    /// 0 when unknown
    pub dur: f64,
    /// 0 SDR, 1 PQ, 2 HLG
    pub transfer: i32,
    pub w: i32,
    pub h: i32,
    /// on the GPU: for crate::gpu, not File::scale
    pub gpu: bool,
}

/// What rv_read found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet {
    Video,
    Audio,
    Other,
    End,
    Error,
}

#[cfg(rdil_ffmpeg)]
mod real {
    use super::{Info, Packet, Picture};
    use std::ffi::{CString, c_char, c_int, c_void};

    #[repr(C)]
    struct RvFile {
        _p: [u8; 0],
    }

    unsafe extern "C" {
        fn rv_load(dirs: *const c_char, err: *mut c_char, cap: c_int) -> c_int;
        fn rv_open(path: *const c_char, threads: c_int, gpu: *mut c_void, err: *mut c_char, cap: c_int) -> *mut RvFile;
        fn rv_close(v: *mut RvFile);
        fn rv_get_info(v: *mut RvFile, out: *mut Info);
        fn rv_on_gpu(v: *const RvFile) -> c_int;
        fn rv_use_cpu(v: *mut RvFile) -> c_int;
        fn rv_gpu_device_ref(dev: *mut c_void) -> *mut c_void;
        fn rv_gpu_device_free(dev: *mut c_void);
        #[cfg(windows)]
        fn rv_gpu_device_d3d11(device: *mut c_void) -> *mut c_void;
        #[cfg(windows)]
        fn rv_surface(v: *const RvFile, out: *mut D3d11Surface) -> c_int;
        #[cfg(target_os = "linux")]
        fn rv_gpu_device_vaapi() -> *mut c_void;
        #[cfg(target_os = "android")]
        fn rv_gpu_device_mediacodec(window: *mut c_void) -> *mut c_void;
        #[cfg(target_os = "android")]
        fn rv_mediacodec_render(frame: *mut c_void) -> c_int;
        #[cfg(target_os = "macos")]
        fn rv_gpu_device_videotoolbox() -> *mut c_void;
        #[cfg(target_os = "macos")]
        fn rv_pixel_buffer_of(frame: *const c_void, out: *mut PixelBuffer) -> c_int;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
        fn rv_take_frame(v: *mut RvFile) -> *mut c_void;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
        fn rv_frame_free(frame: *mut c_void);
        #[cfg(target_os = "linux")]
        fn rv_map_dmabuf(frame: *const c_void, out: *mut DmaBuf) -> *mut c_void;
        fn rv_read(v: *mut RvFile) -> c_int;
        fn rv_send_video(v: *mut RvFile, flush: c_int) -> c_int;
        fn rv_receive_video(v: *mut RvFile, pts: *mut f64, dur: *mut f64, hdr: *mut c_int, w: *mut c_int, h: *mut c_int, gpu: *mut c_int) -> c_int;
        fn rv_scale(v: *mut RvFile, sw: c_int, sh: c_int, wide: c_int, out: *mut u8, stride: c_int) -> c_int;
        fn rv_open_audio(v: *mut RvFile, rate: c_int) -> c_int;
        fn rv_close_audio(v: *mut RvFile);
        fn rv_send_audio(v: *mut RvFile) -> c_int;
        fn rv_receive_audio(v: *mut RvFile, out: *mut *const f32, pts: *mut f64) -> c_int;
        fn rv_seek(v: *mut RvFile, seconds: f64);
        fn rv_flush(v: *mut RvFile);
    }

    fn said(buf: &[u8]) -> String {
        let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }

    /// Where the libraries are looked for: the program's folder (on the Mac its bundle's
    /// Frameworks and Resources too), then the install the crate was built against.
    fn folders() -> String {
        let mut v = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(d) = exe.parent()
        {
            v.push(d.to_string_lossy().into_owned());
            // a Mac app's bundle: its Frameworks, else its Resources
            if cfg!(target_os = "macos") {
                v.push(d.join("../Frameworks").to_string_lossy().into_owned());
                v.push(d.join("../Resources").to_string_lossy().into_owned());
            }
        }
        if let Some(b) = option_env!("RDIL_FFMPEG_BIN") {
            v.push(b.to_string());
        }
        v.join("\n")
    }

    pub fn load() -> Result<(), String> {
        let dirs = CString::new(folders()).unwrap_or_default();
        let mut err = [0u8; 512];
        // SAFETY: both strings are NUL-terminated and live across the call; err's capacity
        // is passed with it.
        let ok = unsafe { rv_load(dirs.as_ptr(), err.as_mut_ptr().cast(), err.len() as c_int) };
        if ok != 0 { Ok(()) } else { Err(said(&err)) }
    }

    /// The device the GPU decodes on, as FFmpeg holds it: counted, shared by the files.
    pub struct GpuDevice(*mut c_void);

    // SAFETY: FFmpeg's AVBufferRef: its count is atomic, and what it holds is FFmpeg's to
    // guard (the D3D11 context by its lock).
    unsafe impl Send for GpuDevice {}

    impl Clone for GpuDevice {
        fn clone(&self) -> GpuDevice {
            // SAFETY: a live reference; a new one for the clone.
            GpuDevice(unsafe { rv_gpu_device_ref(self.0) })
        }
    }

    impl Drop for GpuDevice {
        fn drop(&mut self) {
            // SAFETY: the reference this holds, once (null is left alone by FFmpeg).
            unsafe { rv_gpu_device_free(self.0) }
        }
    }

    impl GpuDevice {
        /// Over a device of rdil-sys's, the decoders' from now on.
        #[cfg(windows)]
        pub fn d3d11(device: rdil_sys::d3d11::video::AnyThreadDevice) -> Option<GpuDevice> {
            // SAFETY: the raw device comes with its reference, which FFmpeg lets go of.
            let d = unsafe { rv_gpu_device_d3d11(device.into_raw()) };
            (!d.is_null()).then_some(GpuDevice(d))
        }

        /// MediaCodec's, rendering into `window` (an ANativeWindow, an image reader's, which
        /// must outlive every file decoded on it).
        #[cfg(target_os = "android")]
        pub fn mediacodec(window: *mut c_void) -> Option<GpuDevice> {
            // SAFETY: FFmpeg keeps the pointer; the caller's promise keeps the window alive.
            let d = unsafe { rv_gpu_device_mediacodec(window) };
            (!d.is_null()).then_some(GpuDevice(d))
        }

        /// VideoToolbox's.
        #[cfg(target_os = "macos")]
        pub fn videotoolbox() -> Option<GpuDevice> {
            // SAFETY: a plain call.
            let d = unsafe { rv_gpu_device_videotoolbox() };
            (!d.is_null()).then_some(GpuDevice(d))
        }

        /// The system's own choice of one.
        #[cfg(target_os = "linux")]
        pub fn vaapi() -> Option<GpuDevice> {
            // SAFETY: a plain call.
            let d = unsafe { rv_gpu_device_vaapi() };
            (!d.is_null()).then_some(GpuDevice(d))
        }
    }

    /// A decoded surface (rv_d3d11), FFmpeg's lock and the context it is for.
    #[cfg(windows)]
    #[repr(C)]
    pub struct D3d11Surface {
        pub device: *mut c_void,
        pub context: *mut c_void,
        lock: Option<unsafe extern "C" fn(*mut c_void)>,
        unlock: Option<unsafe extern "C" fn(*mut c_void)>,
        lock_ctx: *mut c_void,
        pub texture: *mut c_void,
        pub slice: u32,
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
        pub matrix: i32,
        pub full: i32,
        pub transfer: i32,
    }

    #[cfg(windows)]
    impl D3d11Surface {
        /// `f` with FFmpeg's lock on the context held: the other files' decoders use it too.
        pub fn locked<R>(&self, f: impl FnOnce() -> R) -> R {
            struct Unlock<'a>(&'a D3d11Surface);
            impl Drop for Unlock<'_> {
                fn drop(&mut self) {
                    if let Some(u) = self.0.unlock {
                        // SAFETY: FFmpeg's own pair, as it set them.
                        unsafe { u(self.0.lock_ctx) };
                    }
                }
            }
            if let Some(l) = self.lock {
                // SAFETY: as above.
                unsafe { l(self.lock_ctx) };
            }
            let _held = Unlock(self);
            f()
        }
    }

    /// Where a picture's two planes are (rv_dmabuf): the descriptors are the mapping's.
    #[cfg(target_os = "linux")]
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub struct DmaBuf {
        pub fd: [i32; 2],
        pub offset: [u32; 2],
        pub pitch: [u32; 2],
        pub ten: i32,
        pub w: i32,
        pub h: i32,
        pub matrix: i32,
        pub full: i32,
        pub transfer: i32,
    }

    /// A picture's CVPixelBuffer (rv_pixel_buffer): the frame's, while it is kept.
    #[cfg(target_os = "macos")]
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct PixelBuffer {
        pub buffer: *mut c_void,
        pub w: i32,
        pub h: i32,
        pub matrix: i32,
        pub full: i32,
        pub transfer: i32,
    }

    /// A picture taken out of its file, or its mapping.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    pub struct TakenFrame(*mut c_void);

    // SAFETY: an AVFrame with one owner; its buffers' counts are atomic.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    unsafe impl Send for TakenFrame {}

    #[cfg(target_os = "android")]
    impl TakenFrame {
        /// The picture to its decoder's window, once: true when it went (its image then
        /// comes to the reader).
        pub fn render(&mut self) -> bool {
            // SAFETY: a live frame; the shim marks it released.
            unsafe { rv_mediacodec_render(self.0) != 0 }
        }
    }

    #[cfg(target_os = "macos")]
    impl TakenFrame {
        /// Its CVPixelBuffer, which lives as long as this does.
        pub fn pixel_buffer(&self) -> Option<PixelBuffer> {
            let mut p = std::mem::MaybeUninit::uninit();
            // SAFETY: a live frame; the mirror of rv_pixel_buffer, written whole when the
            // answer is 1.
            unsafe { (rv_pixel_buffer_of(self.0, p.as_mut_ptr()) == 1).then(|| p.assume_init()) }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    impl Drop for TakenFrame {
        fn drop(&mut self) {
            // SAFETY: the frame this holds, once.
            unsafe { rv_frame_free(self.0) }
        }
    }

    #[cfg(target_os = "linux")]
    impl TakenFrame {
        /// Its planes, and what keeps them there.
        pub fn map(&self) -> Option<(DmaBuf, TakenFrame)> {
            let mut d = DmaBuf::default();
            // SAFETY: a live frame; `d` is the #[repr(C)] mirror of rv_dmabuf.
            let m = unsafe { rv_map_dmabuf(self.0, &mut d) };
            (!m.is_null()).then(|| (d, TakenFrame(m)))
        }
    }

    /// One opened file, its video decoder open; the sound's when asked. Owned by one
    /// thread at a time.
    pub struct File(*mut RvFile);

    // SAFETY: the shim's file is used by whichever single thread holds this (the player's
    // decoding thread); nothing in it is tied to the thread that opened it.
    unsafe impl Send for File {}

    impl File {
        /// Decoded on `gpu` when it is given and can, else by `threads` threads of the CPU's,
        /// 0 for as many as there are cores.
        pub fn open(path: &str, threads: i32, gpu: Option<&GpuDevice>) -> Result<File, String> {
            load()?;
            let p = CString::new(path).map_err(|_| "a NUL in the path".to_string())?;
            let mut err = [0u8; 512];
            // SAFETY: as in load(); the device is live and the shim takes a reference of its
            // own to it; it returns null or a file only rv_close frees.
            let v = unsafe { rv_open(p.as_ptr(), threads, gpu.map_or(std::ptr::null_mut(), |g| g.0), err.as_mut_ptr().cast(), err.len() as c_int) };
            if v.is_null() { Err(said(&err)) } else { Ok(File(v)) }
        }

        pub fn info(&self) -> Info {
            let mut i = Info::default();
            // SAFETY: self.0 is a live file (open() made it, Drop frees it); `i` is the
            // #[repr(C)] mirror of rv_info.
            unsafe { rv_get_info(self.0, &mut i) };
            i
        }

        /// Whether the GPU decodes it.
        pub fn on_gpu(&self) -> bool {
            // SAFETY: a live file.
            unsafe { rv_on_gpu(self.0) != 0 }
        }

        /// Decodes on the CPU from the next packet sent, which must be a keyframe's (a seek
        /// comes first). False when there is no decoder for that either.
        pub fn use_cpu(&mut self) -> bool {
            // SAFETY: a live file.
            unsafe { rv_use_cpu(self.0) != 0 }
        }

        /// The picture received, as the decoder's surface: good until the next receive.
        #[cfg(windows)]
        pub fn surface(&self) -> Option<D3d11Surface> {
            let mut s = std::mem::MaybeUninit::uninit();
            // SAFETY: a live file; the mirror of rv_d3d11, written whole when the answer is 1.
            unsafe { (rv_surface(self.0, s.as_mut_ptr()) == 1).then(|| s.assume_init()) }
        }

        /// The picture received, taken out: it outlives the file.
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
        pub fn take(&mut self) -> Option<TakenFrame> {
            // SAFETY: a live file.
            let f = unsafe { rv_take_frame(self.0) };
            (!f.is_null()).then_some(TakenFrame(f))
        }

        pub fn read(&mut self) -> Packet {
            // SAFETY: a live file, this thread's.
            match unsafe { rv_read(self.0) } {
                1 => Packet::Video,
                2 => Packet::Audio,
                0 => Packet::Other,
                -1 => Packet::End,
                _ => Packet::Error,
            }
        }

        /// The packet read, or with `flush` the stream's end, to the video decoder.
        pub fn send_video(&mut self, flush: bool) -> i32 {
            // SAFETY: a live file.
            unsafe { rv_send_video(self.0, i32::from(flush)) }
        }

        pub fn receive_video(&mut self) -> Option<Picture> {
            let (mut pts, mut dur, mut tr, mut w, mut h, mut gpu) = (0.0, 0.0, 0, 0, 0, 0);
            // SAFETY: a live file; every out pointer is a local.
            let got = unsafe { rv_receive_video(self.0, &mut pts, &mut dur, &mut tr, &mut w, &mut h, &mut gpu) };
            (got == 1).then_some(Picture { pts, dur, transfer: tr, w, h, gpu: gpu != 0 })
        }

        /// The picture received, scaled to sw x sh, 4 bytes a pixel (6 when `wide`), rows
        /// `stride` bytes apart, into `out` (which must hold stride x sh).
        pub fn scale(&mut self, sw: i32, sh: i32, wide: bool, out: &mut [u8], stride: i32) -> bool {
            if sw <= 0 || sh <= 0 || out.len() < (stride as usize) * (sh as usize) || stride < sw * if wide { 6 } else { 4 } {
                return false;
            }
            // SAFETY: a live file; `out` holds stride x sh bytes, checked above, which is
            // all swscale writes (its block overrun lands in the stride's slack).
            unsafe { rv_scale(self.0, sw, sh, i32::from(wide), out.as_mut_ptr(), stride) == 1 }
        }

        pub fn open_audio(&mut self, rate: i32) -> bool {
            // SAFETY: a live file.
            unsafe { rv_open_audio(self.0, rate) == 1 }
        }

        pub fn close_audio(&mut self) {
            // SAFETY: a live file.
            unsafe { rv_close_audio(self.0) }
        }

        pub fn send_audio(&mut self) -> i32 {
            // SAFETY: a live file.
            unsafe { rv_send_audio(self.0) }
        }

        /// The next sound decoded, as stereo frames, and its time (NAN when it has none).
        pub fn receive_audio(&mut self, into: &mut Vec<f32>) -> Option<f64> {
            let mut p: *const f32 = std::ptr::null();
            let mut pts = 0.0;
            // SAFETY: a live file; locals out.
            let n = unsafe { rv_receive_audio(self.0, &mut p, &mut pts) };
            if n < 0 {
                return None;
            }
            into.clear();
            if n > 0 && !p.is_null() {
                // SAFETY: the shim's buffer holds n stereo frames and stays as it is until
                // the next call on this file, which this borrow of self rules out.
                into.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n as usize * 2) });
            }
            Some(pts)
        }

        /// To the keyframe at or before `seconds` (negative: the stream's start), the
        /// decoders emptied.
        pub fn seek(&mut self, seconds: f64) {
            // SAFETY: a live file.
            unsafe { rv_seek(self.0, seconds) }
        }

        pub fn flush(&mut self) {
            // SAFETY: a live file.
            unsafe { rv_flush(self.0) }
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            // SAFETY: open() made it and nothing else frees it.
            unsafe { rv_close(self.0) }
        }
    }
}

#[cfg(not(rdil_ffmpeg))]
mod real {
    use super::{Info, Packet, Picture};

    const NONE: &str = "this build has no FFmpeg (rdil-video's build builds it into third_party/ffmpeg: see its warning and log)";

    pub fn load() -> Result<(), String> {
        Err(NONE.into())
    }

    /// No device without FFmpeg.
    #[derive(Clone)]
    pub struct GpuDevice;

    pub struct File;

    impl File {
        pub fn open(_path: &str, _threads: i32, _gpu: Option<&GpuDevice>) -> Result<File, String> {
            Err(NONE.into())
        }
        pub fn on_gpu(&self) -> bool {
            false
        }
        pub fn use_cpu(&mut self) -> bool {
            false
        }
        pub fn info(&self) -> Info {
            Info::default()
        }
        pub fn read(&mut self) -> Packet {
            Packet::Error
        }
        pub fn send_video(&mut self, _flush: bool) -> i32 {
            -1
        }
        pub fn receive_video(&mut self) -> Option<Picture> {
            None
        }
        pub fn scale(&mut self, _sw: i32, _sh: i32, _wide: bool, _out: &mut [u8], _stride: i32) -> bool {
            false
        }
        pub fn open_audio(&mut self, _rate: i32) -> bool {
            false
        }
        pub fn close_audio(&mut self) {}
        pub fn send_audio(&mut self) -> i32 {
            -1
        }
        pub fn receive_audio(&mut self, _into: &mut Vec<f32>) -> Option<f64> {
            None
        }
        pub fn seek(&mut self, _seconds: f64) {}
        pub fn flush(&mut self) {}
    }
}

pub use real::{File, GpuDevice, load};
#[cfg(all(rdil_ffmpeg, target_os = "linux"))]
pub use real::{DmaBuf, TakenFrame};
#[cfg(all(rdil_ffmpeg, target_os = "macos"))]
pub use real::{PixelBuffer, TakenFrame};
#[cfg(all(rdil_ffmpeg, target_os = "android"))]
pub use real::TakenFrame;
