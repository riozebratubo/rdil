//! rdil's dav1d: the AV1 decoder, behind a safe surface (DECISIONS.md D20). One decoder,
//! one temporal unit in, the picture it shows out: its planes, their strides, bit depth
//! and layout, and the sequence header's colour description.
//!
//! dav1d's own structs stay on the C side (shim.c); Rust sees only the small `Info` the
//! shim fills.

use core::ffi::{c_int, c_uint, c_void};
use core::marker::PhantomData;

/// The picture's chroma layout (Dav1dPixelLayout).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// monochrome
    I400,
    /// 4:2:0
    I420,
    /// 4:2:2
    I422,
    /// 4:4:4
    I444,
}

/// What the AV1 sequence header says of colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeqColour {
    pub matrix: i32,
    pub primaries: i32,
    pub full_range: bool,
}

/// Why a unit gave no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// data the decoder would not take
    NotTaken,
    /// data that shows no picture
    NoPicture,
    /// data that does not decode
    Failed,
}

#[repr(C)]
struct Info {
    w: c_int,
    h: c_int,
    bpc: c_int,
    layout: c_int,
    data: [*const c_void; 3],
    stride: [isize; 2],
    has_seq: c_int,
    mtrx: c_int,
    pri: c_int,
    full_range: c_int,
}

unsafe extern "C" {
    fn rdil_dav1d_open(frame_size_limit: c_uint) -> *mut c_void;
    fn rdil_dav1d_close(c: *mut c_void);
    fn rdil_dav1d_flush(c: *mut c_void);
    fn rdil_dav1d_decode(c: *mut c_void, data: *const u8, size: usize, out: *mut *mut c_void) -> c_int;
    fn rdil_dav1d_picture_free(p: *mut c_void);
    fn rdil_dav1d_picture_info(p: *const c_void, out: *mut Info);
}

/// One AV1 decoder (one thread, no frame delay), closed when it goes.
pub struct Decoder(*mut c_void);

// SAFETY: a dav1d context belongs to no thread: it is one heap object behind this pointer,
// opened with one worker thread of its own inside the library, and every call takes
// `&mut self`, so it is never used from two threads at once. An AnimatedImage's reader is
// made on the frame thread and moved on by a decode worker (UNSAFE_LEDGER #5).
unsafe impl Send for Decoder {}

/// A decoded frame. It borrows the data it was decoded from and is freed when it goes.
pub struct Picture<'a> {
    p: *mut c_void,
    info: Info,
    _data: PhantomData<&'a [u8]>,
}

impl Decoder {
    /// A decoder that refuses frames of more than `frame_size_limit` pixels; None when
    /// dav1d did not start.
    pub fn open(frame_size_limit: u32) -> Option<Decoder> {
        // SAFETY: the shim returns a context of its own or null.
        let c = unsafe { rdil_dav1d_open(frame_size_limit) };
        if c.is_null() { None } else { Some(Decoder(c)) }
    }

    /// Forgets every frame it holds: the next data starts afresh, as on a new one.
    pub fn flush(&mut self) {
        // SAFETY: the context is this decoder's, open.
        unsafe { rdil_dav1d_flush(self.0) };
    }

    /// One temporal unit in, the frame it shows out.
    pub fn decode<'a>(&mut self, data: &'a [u8]) -> Result<Picture<'a>, DecodeError> {
        let mut p: *mut c_void = core::ptr::null_mut();
        // SAFETY: `data` outlives the picture (its lifetime is the picture's), which is
        // what the shim's wrap of it needs; on 0 the shim hands back a picture to free.
        let r = unsafe { rdil_dav1d_decode(self.0, data.as_ptr(), data.len(), &mut p) };
        match r {
            0 if !p.is_null() => {
                let mut info = Info { w: 0, h: 0, bpc: 0, layout: 0, data: [core::ptr::null(); 3], stride: [0; 2], has_seq: 0, mtrx: 0, pri: 0, full_range: 0 };
                // SAFETY: `p` is the picture just decoded; `info` is the shim's struct.
                unsafe { rdil_dav1d_picture_info(p, &mut info) };
                Ok(Picture { p, info, _data: PhantomData })
            }
            1 => Err(DecodeError::NotTaken),
            2 => Err(DecodeError::NoPicture),
            _ => Err(DecodeError::Failed),
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: closed once, here.
        unsafe { rdil_dav1d_close(self.0) };
    }
}

impl Picture<'_> {
    pub fn width(&self) -> i32 {
        self.info.w
    }
    pub fn height(&self) -> i32 {
        self.info.h
    }
    /// Bits a sample: 8, 10 or 12.
    pub fn bpc(&self) -> i32 {
        self.info.bpc
    }
    pub fn layout(&self) -> Layout {
        match self.info.layout {
            0 => Layout::I400,
            1 => Layout::I420,
            2 => Layout::I422,
            _ => Layout::I444,
        }
    }
    /// The sequence header's colour description, when the picture has one.
    pub fn seq_colour(&self) -> Option<SeqColour> {
        if self.info.has_seq != 0 { Some(SeqColour { matrix: self.info.mtrx, primaries: self.info.pri, full_range: self.info.full_range != 0 }) } else { None }
    }

    /// The size of plane `plane` (0 Y, 1 U, 2 V) in samples.
    fn plane_size(&self, plane: usize) -> (usize, usize) {
        let (w, h) = (self.info.w.max(0) as usize, self.info.h.max(0) as usize);
        if plane == 0 {
            return (w, h);
        }
        let (sx, sy) = match self.layout() {
            Layout::I420 => (1, 1),
            Layout::I422 => (1, 0),
            _ => (0, 0),
        };
        ((w + sx) >> sx, (h + sy) >> sy)
    }

    /// Sample `x` of row `y` of plane `plane`: a byte at 8 bits, a 16-bit word above.
    /// 0 outside the plane (or for a plane a monochrome picture does not have).
    #[inline]
    pub fn sample(&self, plane: usize, x: usize, y: usize) -> u16 {
        let (w, h) = self.plane_size(plane);
        let base = self.info.data[plane] as *const u8;
        if x >= w || y >= h || base.is_null() {
            return 0;
        }
        let stride = self.info.stride[if plane != 0 { 1 } else { 0 }];
        // SAFETY: (x, y) is inside the plane, whose rows are `stride` bytes apart (the
        // stride may be negative, hence the signed offset) and hold `w` samples each.
        unsafe {
            let row = base.offset(y as isize * stride);
            if self.info.bpc > 8 { (row.add(x * 2) as *const u16).read_unaligned() } else { *row.add(x) as u16 }
        }
    }

    /// Row `y` of plane `plane`, as 16-bit samples whatever the depth, into `out`.
    pub fn row(&self, plane: usize, y: usize, out: &mut Vec<u16>) {
        let (w, h) = self.plane_size(plane);
        out.clear();
        let base = self.info.data[plane] as *const u8;
        if y >= h || base.is_null() {
            out.resize(w, 0);
            return;
        }
        let stride = self.info.stride[if plane != 0 { 1 } else { 0 }];
        // SAFETY: row `y` is inside the plane and holds `w` samples of the picture's depth.
        unsafe {
            let row = base.offset(y as isize * stride);
            if self.info.bpc > 8 {
                out.extend((0..w).map(|x| (row.add(x * 2) as *const u16).read_unaligned()));
            } else {
                out.extend(core::slice::from_raw_parts(row, w).iter().map(|&v| v as u16));
            }
        }
    }
}

impl Drop for Picture<'_> {
    fn drop(&mut self) {
        // SAFETY: freed once, here.
        unsafe { rdil_dav1d_picture_free(self.p) };
    }
}
