//! DirectWrite, for the glyphs `font::set_raster()` asks Windows for (DIL's
//! dil_font_dwrite.cpp): a factory, faces made from font bytes already in memory, and one
//! glyph's coverage at a size. dwrite.dll is loaded when [`Factory::start`] is first
//! called, so a program that never asks neither links nor loads DirectWrite.
//!
//! Hand-written COM: each interface is its vtable, a method its slot in it (the numbers
//! are the compiler's own layout of dwrite_3.h, `cl /d1reportSingleClassLayout`). Nothing
//! here is `Send`: a factory and its faces stay on the thread that made them, which is the
//! thread whose fonts they draw.

use crate::win32::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

type Hresult = i32;
type Obj = *mut c_void;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const IID_IUNKNOWN: Guid = Guid(0x0000_0000, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_FACTORY5: Guid = Guid(0x958D_B99A, 0xBE2A, 0x4F09, [0xAF, 0x7D, 0x65, 0x18, 0x98, 0x03, 0xD1, 0xD3]);
const IID_RENDERING_PARAMS1: Guid = Guid(0x9441_3CF4, 0xA6FC, 0x4248, [0x8B, 0x50, 0x66, 0x74, 0x34, 0x8F, 0xCA, 0xD3]);

// vtable slots
const RELEASE: usize = 2;
const QUERY_INTERFACE: usize = 0;
const FACTORY_CREATE_FONT_FACE: usize = 9;
const FACTORY_CREATE_RENDERING_PARAMS: usize = 10;
const FACTORY_REGISTER_FONT_FILE_LOADER: usize = 13;
const FACTORY2_CREATE_GLYPH_RUN_ANALYSIS: usize = 30;
const FACTORY5_CREATE_IN_MEMORY_FONT_FILE_LOADER: usize = 44;
const LOADER_CREATE_IN_MEMORY_FONT_FILE_REFERENCE: usize = 4;
const FILE_ANALYZE: usize = 5;
const FACE_GET_TYPE: usize = 3;
const FACE_TRY_GET_FONT_TABLE: usize = 12;
const FACE_RELEASE_FONT_TABLE: usize = 13;
const PARAMS_GET_ENHANCED_CONTRAST: usize = 4;
const PARAMS_GET_CLEARTYPE_LEVEL: usize = 5;
const PARAMS_GET_PIXEL_GEOMETRY: usize = 6;
const PARAMS1_GET_GRAYSCALE_ENHANCED_CONTRAST: usize = 8;
const ANALYSIS_GET_ALPHA_TEXTURE_BOUNDS: usize = 3;
const ANALYSIS_CREATE_ALPHA_TEXTURE: usize = 4;

const FACTORY_TYPE_SHARED: i32 = 0;
const PIXEL_GEOMETRY_BGR: i32 = 2;
const FONT_FACE_TYPE_CFF: i32 = 0;
const FONT_SIMULATIONS_BOLD: i32 = 1;
const RENDERING_MODE_GDI_CLASSIC: i32 = 2;
const RENDERING_MODE_NATURAL_SYMMETRIC: i32 = 5;
const MEASURING_MODE_NATURAL: i32 = 0;
const MEASURING_MODE_GDI_CLASSIC: i32 = 1;
const GRID_FIT_MODE_DISABLED: i32 = 1;
const GRID_FIT_MODE_ENABLED: i32 = 2;
const TEXT_ANTIALIAS_MODE_CLEARTYPE: i32 = 0;
const TEXT_ANTIALIAS_MODE_GRAYSCALE: i32 = 1;
const TEXTURE_ALIASED_1X1: i32 = 0;
const TEXTURE_CLEARTYPE_3X1: i32 = 1;

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct GlyphOffset {
    advance: f32,
    ascender: f32,
}

#[repr(C)]
struct GlyphRun {
    font_face: Obj,
    font_em_size: f32,
    glyph_count: u32,
    glyph_indices: *const u16,
    glyph_advances: *const f32,
    glyph_offsets: *const GlyphOffset,
    is_sideways: i32,
    bidi_level: u32,
}

/// The method in slot `i` of a COM object's vtable, as the function type `F`.
///
/// # Safety
/// `obj` is a live COM object whose slot `i` has the signature `F`.
unsafe fn slot<F: Copy>(obj: Obj, i: usize) -> F {
    // SAFETY: a COM object starts with a pointer to its vtable, an array of function
    // pointers; the caller vouches for the slot and its type.
    unsafe {
        let vt = *(obj as *const *const *const c_void);
        core::mem::transmute_copy::<*const c_void, F>(&*vt.add(i))
    }
}

fn release(obj: Obj) {
    if !obj.is_null() {
        // SAFETY: IUnknown::Release, on an object this module holds a reference to.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(obj, RELEASE)(obj) };
    }
}

// What owns the font bytes as far as DirectWrite is concerned: nobody. rdil's faces are
// never freed, so the bytes outlive every reference; handing an owner keeps the loader
// from copying them. A COM object with no state: its vtable alone.
#[repr(C)]
struct ForeverVtbl {
    query_interface: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
}
#[repr(C)]
struct Forever {
    vtbl: &'static ForeverVtbl,
}
// SAFETY: it has no state at all; its methods read nothing but their arguments.
unsafe impl Sync for Forever {}

unsafe extern "system" fn forever_query(this: Obj, riid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: COM hands QueryInterface a valid IID and a valid place for the answer.
    unsafe {
        let r = &*riid;
        if r.0 == IID_IUNKNOWN.0 && r.1 == IID_IUNKNOWN.1 && r.2 == IID_IUNKNOWN.2 && r.3 == IID_IUNKNOWN.3 {
            *out = this;
            return 0;
        }
        *out = null_mut();
    }
    0x8000_4002u32 as i32 // E_NOINTERFACE
}
unsafe extern "system" fn forever_add_ref(_: Obj) -> u32 {
    2
}
unsafe extern "system" fn forever_release(_: Obj) -> u32 {
    1
}
static FOREVER_VTBL: ForeverVtbl = ForeverVtbl { query_interface: forever_query, add_ref: forever_add_ref, release: forever_release };
static FOREVER: Forever = Forever { vtbl: &FOREVER_VTBL };

/// The system's text settings (the ClearType tuner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub contrast_gray: f32,
    pub contrast_lcd: f32,
    pub lcd_level: f32,
    /// the subpixels run blue, green, red
    pub bgr: bool,
}

/// DirectWrite's factory (IDWriteFactory5, Windows 10 1703) and its in-memory font loader.
pub struct Factory {
    factory: Obj,
    loader: Obj,
}

/// A face as DirectWrite has it (IDWriteFontFace).
pub struct Face(Obj);

/// One glyph's coverage: a byte a pixel, or three (R, G, B) for ClearType, with its box
/// relative to the pen on the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// DirectWrite refused
    Failed,
    /// no ink: a space
    Empty,
    Bitmap {
        px: Vec<u8>,
        w: i32,
        h: i32,
        left: i32,
        top: i32,
    },
}

impl Factory {
    /// Loads dwrite.dll and makes the factory; None where DirectWrite (or its
    /// IDWriteFactory5) is missing.
    pub fn start() -> Option<Factory> {
        let name: Vec<u16> = "dwrite.dll\0".encode_utf16().collect();
        // SAFETY: plain Win32 calls with a NUL-terminated name; DWriteCreateFactory has the
        // signature given (dwrite.h), and the interfaces it and the factory hand back are
        // used by their own vtables.
        unsafe {
            let dll = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return None;
            }
            let create = GetProcAddress(dll, c"DWriteCreateFactory".as_ptr());
            if create.is_null() {
                return None;
            }
            let create: unsafe extern "system" fn(i32, *const Guid, *mut Obj) -> Hresult = core::mem::transmute(create);
            let mut factory: Obj = null_mut();
            if create(FACTORY_TYPE_SHARED, &IID_FACTORY5, &mut factory) < 0 || factory.is_null() {
                return None;
            }
            let mut loader: Obj = null_mut();
            let make: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult = slot(factory, FACTORY5_CREATE_IN_MEMORY_FONT_FILE_LOADER);
            let register: unsafe extern "system" fn(Obj, Obj) -> Hresult = slot(factory, FACTORY_REGISTER_FONT_FILE_LOADER);
            if make(factory, &mut loader) < 0 || loader.is_null() || register(factory, loader) < 0 {
                release(loader);
                release(factory);
                return None;
            }
            Some(Factory { factory, loader })
        }
    }

    /// The system's contrast, ClearType level and subpixel order; the defaults where it
    /// does not say.
    pub fn params(&self) -> Params {
        let mut out = Params { contrast_gray: 1.0, contrast_lcd: 0.5, lcd_level: 1.0, bgr: false };
        // SAFETY: IDWriteFactory::CreateRenderingParams, then the getters of
        // IDWriteRenderingParams and IDWriteRenderingParams1, each by its own signature.
        unsafe {
            let mut params: Obj = null_mut();
            let create: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult = slot(self.factory, FACTORY_CREATE_RENDERING_PARAMS);
            if create(self.factory, &mut params) >= 0 && !params.is_null() {
                let getf = |obj: Obj, i: usize| slot::<unsafe extern "system" fn(Obj) -> f32>(obj, i)(obj);
                out.contrast_lcd = getf(params, PARAMS_GET_ENHANCED_CONTRAST);
                out.lcd_level = getf(params, PARAMS_GET_CLEARTYPE_LEVEL);
                out.bgr = slot::<unsafe extern "system" fn(Obj) -> i32>(params, PARAMS_GET_PIXEL_GEOMETRY)(params) == PIXEL_GEOMETRY_BGR;
                let mut p1: Obj = null_mut();
                let qi: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult = slot(params, QUERY_INTERFACE);
                if qi(params, &IID_RENDERING_PARAMS1, &mut p1) >= 0 && !p1.is_null() {
                    out.contrast_gray = getf(p1, PARAMS1_GET_GRAYSCALE_ENHANCED_CONTRAST);
                    release(p1);
                }
                release(params);
            }
        }
        out
    }

    /// The face number `index` of a font file's bytes, with DirectWrite's bold simulation
    /// when `bold`. The bytes are not copied: they have to live as long as the process.
    pub fn face(&self, data: &'static [u8], index: u32, bold: bool) -> Option<Face> {
        let mut face: Obj = null_mut();
        // SAFETY: the loader, file and factory methods by their signatures (dwrite_3.h);
        // `data` is 'static, so the reference the loader keeps never dangles, and FOREVER
        // is a COM object (a vtable pointer first) that is never freed.
        unsafe {
            let mut file: Obj = null_mut();
            let make: unsafe extern "system" fn(Obj, Obj, *const c_void, u32, Obj, *mut Obj) -> Hresult = slot(self.loader, LOADER_CREATE_IN_MEMORY_FONT_FILE_REFERENCE);
            let owner = &FOREVER as *const Forever as Obj;
            if make(self.loader, self.factory, data.as_ptr() as *const c_void, data.len() as u32, owner, &mut file) >= 0 && !file.is_null() {
                let (mut supported, mut ftype, mut fctype, mut nfaces) = (0i32, 0i32, 0i32, 0u32);
                let analyze: unsafe extern "system" fn(Obj, *mut i32, *mut i32, *mut i32, *mut u32) -> Hresult = slot(file, FILE_ANALYZE);
                if analyze(file, &mut supported, &mut ftype, &mut fctype, &mut nfaces) >= 0 && supported != 0 {
                    let create: unsafe extern "system" fn(Obj, i32, u32, *const Obj, u32, i32, *mut Obj) -> Hresult = slot(self.factory, FACTORY_CREATE_FONT_FACE);
                    create(self.factory, fctype, 1, &file, index, if bold { FONT_SIMULATIONS_BOLD } else { 0 }, &mut face);
                }
                release(file);
            }
        }
        if face.is_null() { None } else { Some(Face(face)) }
    }

    /// Glyph `gi` of `face` at an em of `em_px` pixels: GDI-classic grid fitting (stems on
    /// whole pixels, rows not smoothed), or with `symmetric` smoothed both ways with
    /// nothing snapped; greyscale, or with `lcd` ClearType's three subpixels.
    pub fn glyph(&self, face: &Face, gi: u16, em_px: f32, symmetric: bool, lcd: bool) -> Glyph {
        let (adv, off) = (0.0f32, GlyphOffset { advance: 0.0, ascender: 0.0 });
        let run = GlyphRun { font_face: face.0, font_em_size: em_px, glyph_count: 1, glyph_indices: &gi, glyph_advances: &adv, glyph_offsets: &off, is_sideways: 0, bidi_level: 0 };
        // SAFETY: IDWriteFactory2::CreateGlyphRunAnalysis and the analysis' two methods by
        // their signatures; `run` and what it points at live through the call, and the
        // texture buffer is as long as it is said to be.
        unsafe {
            let mut an: Obj = null_mut();
            let create: unsafe extern "system" fn(Obj, *const GlyphRun, *const c_void, i32, i32, i32, i32, f32, f32, *mut Obj) -> Hresult = slot(self.factory, FACTORY2_CREATE_GLYPH_RUN_ANALYSIS);
            let hr = create(
                self.factory,
                &run,
                null(),
                if symmetric { RENDERING_MODE_NATURAL_SYMMETRIC } else { RENDERING_MODE_GDI_CLASSIC },
                if symmetric { MEASURING_MODE_NATURAL } else { MEASURING_MODE_GDI_CLASSIC },
                if symmetric { GRID_FIT_MODE_DISABLED } else { GRID_FIT_MODE_ENABLED },
                if lcd { TEXT_ANTIALIAS_MODE_CLEARTYPE } else { TEXT_ANTIALIAS_MODE_GRAYSCALE },
                0.0,
                0.0,
                &mut an,
            );
            if hr < 0 || an.is_null() {
                return Glyph::Failed;
            }
            // greyscale comes as one byte a pixel (ALIASED_1x1 under the greyscale mode);
            // ClearType as three
            let ty = if lcd { TEXTURE_CLEARTYPE_3X1 } else { TEXTURE_ALIASED_1X1 };
            let mut b = Rect::default();
            let bounds: unsafe extern "system" fn(Obj, i32, *mut Rect) -> Hresult = slot(an, ANALYSIS_GET_ALPHA_TEXTURE_BOUNDS);
            let mut ok = bounds(an, ty, &mut b) >= 0;
            if ok && (b.right <= b.left || b.bottom <= b.top) {
                release(an);
                return Glyph::Empty;
            }
            let (w, h) = (b.right.wrapping_sub(b.left), b.bottom.wrapping_sub(b.top));
            let mut px = Vec::new();
            if ok {
                px = vec![0u8; w as usize * h as usize * if lcd { 3 } else { 1 }];
                let texture: unsafe extern "system" fn(Obj, i32, *const Rect, *mut u8, u32) -> Hresult = slot(an, ANALYSIS_CREATE_ALPHA_TEXTURE);
                ok = texture(an, ty, &b, px.as_mut_ptr(), px.len() as u32) >= 0;
            }
            release(an);
            if !ok {
                return Glyph::Failed;
            }
            Glyph::Bitmap { px, w, h, left: b.left, top: b.top }
        }
    }
}

impl Drop for Factory {
    fn drop(&mut self) {
        release(self.loader);
        release(self.factory);
    }
}

impl Face {
    /// CFF outlines (an .otf), which keep their hints in the outlines.
    pub fn is_cff(&self) -> bool {
        // SAFETY: IDWriteFontFace::GetType.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> i32>(self.0, FACE_GET_TYPE)(self.0) == FONT_FACE_TYPE_CFF }
    }

    /// The table `tag` ("gasp", "fpgm"): its bytes, or None when the face has none.
    pub fn table(&self, tag: &[u8; 4]) -> Option<Vec<u8>> {
        let tag = u32::from_le_bytes(*tag);
        let (mut data, mut size, mut context, mut exists): (*const u8, u32, *mut c_void, i32) = (null(), 0, null_mut(), 0);
        // SAFETY: IDWriteFontFace::TryGetFontTable and ReleaseFontTable; the table's bytes
        // are copied before they are released.
        unsafe {
            let get: unsafe extern "system" fn(Obj, u32, *mut *const u8, *mut u32, *mut *mut c_void, *mut i32) -> Hresult = slot(self.0, FACE_TRY_GET_FONT_TABLE);
            if get(self.0, tag, &mut data, &mut size, &mut context, &mut exists) < 0 || exists == 0 {
                return None;
            }
            let out = if !data.is_null() && size != 0 { core::slice::from_raw_parts(data, size as usize).to_vec() } else { Vec::new() };
            slot::<unsafe extern "system" fn(Obj, *mut c_void)>(self.0, FACE_RELEASE_FONT_TABLE)(self.0, context);
            Some(out)
        }
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        release(self.0);
    }
}
