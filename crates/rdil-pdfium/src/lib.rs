//! PDFium (DIL's `PDFIUM` keyword, dil/pdfium): the prebuilt library fetched and linked by
//! build.rs, its C API in [`ffi`] (the part a reader uses: documents, pages, rendering,
//! text, image objects, bookmarks), and a thin safe layer over it.
//!
//! DIL has no wrapper of its own -- an app calls FPDF_* -- so [`ffi`] is the parity, and
//! the types here are what an rdil app writes instead of the handle juggling. PDFium is not
//! thread-safe: every type here holds a raw handle and is neither Send nor Sync, and the
//! library is initialised once, on first use, for the life of the process (an app's
//! pdfium_backend.cpp does the same).

use std::ffi::{CString, c_int, c_ulong, c_void};
use std::marker::PhantomData;

/// The C API, as fpdfview.h, fpdf_text.h, fpdf_doc.h and fpdf_edit.h declare it
/// (chromium/8066).
#[allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
pub mod ffi {
    use std::ffi::{c_char, c_double, c_float, c_int, c_uint, c_ulong, c_void};

    pub type FPDF_DOCUMENT = *mut c_void;
    pub type FPDF_PAGE = *mut c_void;
    pub type FPDF_BITMAP = *mut c_void;
    pub type FPDF_TEXTPAGE = *mut c_void;
    pub type FPDF_BOOKMARK = *mut c_void;
    pub type FPDF_DEST = *mut c_void;
    pub type FPDF_PAGEOBJECT = *mut c_void;
    pub type FPDF_BOOL = c_int;
    pub type FPDF_STRING = *const c_char;
    pub type FPDF_BYTESTRING = *const c_char;

    pub const FPDF_ERR_SUCCESS: c_ulong = 0;
    pub const FPDF_ERR_UNKNOWN: c_ulong = 1;
    pub const FPDF_ERR_FILE: c_ulong = 2;
    pub const FPDF_ERR_FORMAT: c_ulong = 3;
    pub const FPDF_ERR_PASSWORD: c_ulong = 4;
    pub const FPDF_ERR_SECURITY: c_ulong = 5;
    pub const FPDF_ERR_PAGE: c_ulong = 6;

    pub const FPDF_ANNOT: c_int = 0x01;
    pub const FPDF_LCD_TEXT: c_int = 0x02;

    pub const FPDFBitmap_Unknown: c_int = 0;
    pub const FPDFBitmap_Gray: c_int = 1;
    pub const FPDFBitmap_BGR: c_int = 2;
    pub const FPDFBitmap_BGRx: c_int = 3;
    pub const FPDFBitmap_BGRA: c_int = 4;

    pub const FPDF_PAGEOBJ_UNKNOWN: c_int = 0;
    pub const FPDF_PAGEOBJ_TEXT: c_int = 1;
    pub const FPDF_PAGEOBJ_PATH: c_int = 2;
    pub const FPDF_PAGEOBJ_IMAGE: c_int = 3;
    pub const FPDF_PAGEOBJ_SHADING: c_int = 4;
    pub const FPDF_PAGEOBJ_FORM: c_int = 5;

    /// FPDF_LIBRARY_CONFIG at version 2 (what an app passes).
    #[repr(C)]
    pub struct FPDF_LIBRARY_CONFIG {
        pub version: c_int,
        pub m_pUserFontPaths: *const *const c_char,
        pub m_pIsolate: *mut c_void,
        pub m_v8EmbedderSlot: c_uint,
        pub m_pPlatform: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub struct FS_SIZEF {
        pub width: c_float,
        pub height: c_float,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub struct FPDF_IMAGEOBJ_METADATA {
        pub width: c_uint,
        pub height: c_uint,
        pub horizontal_dpi: c_float,
        pub vertical_dpi: c_float,
        pub bits_per_pixel: c_uint,
        pub colorspace: c_int,
        pub marked_content_id: c_int,
    }

    unsafe extern "C" {
        pub fn FPDF_InitLibraryWithConfig(config: *const FPDF_LIBRARY_CONFIG);
        pub fn FPDF_DestroyLibrary();
        pub fn FPDF_GetLastError() -> c_ulong;
        pub fn FPDF_LoadDocument(file_path: FPDF_STRING, password: FPDF_BYTESTRING) -> FPDF_DOCUMENT;
        pub fn FPDF_CloseDocument(document: FPDF_DOCUMENT);
        pub fn FPDF_GetPageCount(document: FPDF_DOCUMENT) -> c_int;
        pub fn FPDF_GetPageSizeByIndexF(document: FPDF_DOCUMENT, page_index: c_int, size: *mut FS_SIZEF) -> FPDF_BOOL;
        pub fn FPDF_LoadPage(document: FPDF_DOCUMENT, page_index: c_int) -> FPDF_PAGE;
        pub fn FPDF_ClosePage(page: FPDF_PAGE);
        pub fn FPDF_GetPageWidth(page: FPDF_PAGE) -> c_double;
        pub fn FPDF_GetPageHeight(page: FPDF_PAGE) -> c_double;
        pub fn FPDF_RenderPageBitmap(bitmap: FPDF_BITMAP, page: FPDF_PAGE, start_x: c_int, start_y: c_int, size_x: c_int, size_y: c_int, rotate: c_int, flags: c_int);

        pub fn FPDFBitmap_CreateEx(width: c_int, height: c_int, format: c_int, first_scan: *mut c_void, stride: c_int) -> FPDF_BITMAP;
        pub fn FPDFBitmap_Destroy(bitmap: FPDF_BITMAP);
        pub fn FPDFBitmap_GetBuffer(bitmap: FPDF_BITMAP) -> *mut c_void;
        pub fn FPDFBitmap_GetFormat(bitmap: FPDF_BITMAP) -> c_int;
        pub fn FPDFBitmap_GetWidth(bitmap: FPDF_BITMAP) -> c_int;
        pub fn FPDFBitmap_GetHeight(bitmap: FPDF_BITMAP) -> c_int;
        pub fn FPDFBitmap_GetStride(bitmap: FPDF_BITMAP) -> c_int;

        pub fn FPDFText_LoadPage(page: FPDF_PAGE) -> FPDF_TEXTPAGE;
        pub fn FPDFText_ClosePage(text_page: FPDF_TEXTPAGE);
        pub fn FPDFText_CountChars(text_page: FPDF_TEXTPAGE) -> c_int;
        pub fn FPDFText_GetUnicode(text_page: FPDF_TEXTPAGE, index: c_int) -> c_uint;
        pub fn FPDFText_GetCharBox(text_page: FPDF_TEXTPAGE, index: c_int, left: *mut c_double, right: *mut c_double, bottom: *mut c_double, top: *mut c_double) -> FPDF_BOOL;
        pub fn FPDFText_GetFontSize(text_page: FPDF_TEXTPAGE, index: c_int) -> c_double;
        pub fn FPDFText_GetFontInfo(text_page: FPDF_TEXTPAGE, index: c_int, buffer: *mut c_void, buflen: c_ulong, flags: *mut c_int) -> c_ulong;

        pub fn FPDFBookmark_GetFirstChild(document: FPDF_DOCUMENT, bookmark: FPDF_BOOKMARK) -> FPDF_BOOKMARK;
        pub fn FPDFBookmark_GetNextSibling(document: FPDF_DOCUMENT, bookmark: FPDF_BOOKMARK) -> FPDF_BOOKMARK;
        pub fn FPDFBookmark_GetTitle(bookmark: FPDF_BOOKMARK, buffer: *mut c_void, buflen: c_ulong) -> c_ulong;
        pub fn FPDFBookmark_GetDest(document: FPDF_DOCUMENT, bookmark: FPDF_BOOKMARK) -> FPDF_DEST;
        pub fn FPDFDest_GetDestPageIndex(document: FPDF_DOCUMENT, dest: FPDF_DEST) -> c_int;

        pub fn FPDFPage_CountObjects(page: FPDF_PAGE) -> c_int;
        pub fn FPDFPage_GetObject(page: FPDF_PAGE, index: c_int) -> FPDF_PAGEOBJECT;
        pub fn FPDFPageObj_GetType(page_object: FPDF_PAGEOBJECT) -> c_int;
        pub fn FPDFPageObj_GetBounds(page_object: FPDF_PAGEOBJECT, left: *mut c_float, bottom: *mut c_float, right: *mut c_float, top: *mut c_float) -> FPDF_BOOL;
        pub fn FPDFImageObj_GetImageMetadata(image_object: FPDF_PAGEOBJECT, page: FPDF_PAGE, metadata: *mut FPDF_IMAGEOBJ_METADATA) -> FPDF_BOOL;
        pub fn FPDFImageObj_GetRenderedBitmap(document: FPDF_DOCUMENT, page: FPDF_PAGE, image_object: FPDF_PAGEOBJECT) -> FPDF_BITMAP;
    }
}

/// Initialises the library, once for the process (and never destroys it: a document open
/// on another screen outlives any one user).
pub fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let config = ffi::FPDF_LIBRARY_CONFIG { version: 2, m_pUserFontPaths: std::ptr::null(), m_pIsolate: std::ptr::null_mut(), m_v8EmbedderSlot: 0, m_pPlatform: std::ptr::null_mut() };
        // SAFETY: a valid version-2 config, read during the call only.
        unsafe { ffi::FPDF_InitLibraryWithConfig(&config) };
    });
}

/// Why a document did not open: FPDF_GetLastError's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    Unknown,
    /// not found, or could not be read
    File,
    /// not a PDF, or a damaged one
    Format,
    /// a password is needed, or the one given is wrong
    Password,
    /// an unsupported security scheme
    Security,
    Page,
}

impl OpenError {
    fn from_code(c: c_ulong) -> OpenError {
        match c {
            ffi::FPDF_ERR_FILE => OpenError::File,
            ffi::FPDF_ERR_FORMAT => OpenError::Format,
            ffi::FPDF_ERR_PASSWORD => OpenError::Password,
            ffi::FPDF_ERR_SECURITY => OpenError::Security,
            ffi::FPDF_ERR_PAGE => OpenError::Page,
            _ => OpenError::Unknown,
        }
    }
}

/// An entry of the outline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bookmark {
    pub title: String,
    /// -1 when it leads nowhere in this document
    pub page: i32,
    pub children: Vec<Bookmark>,
}

/// An open PDF.
pub struct Document {
    raw: ffi::FPDF_DOCUMENT,
}

impl Document {
    /// Opens the file at `path` (UTF-8, which FPDF_LoadDocument takes on every platform).
    pub fn open(path: &str, password: Option<&str>) -> Result<Document, OpenError> {
        init();
        let p = CString::new(path).map_err(|_| OpenError::File)?;
        let pw = password.map(CString::new).transpose().map_err(|_| OpenError::Password)?;
        // SAFETY: both strings are NUL-terminated and live through the call.
        let raw = unsafe { ffi::FPDF_LoadDocument(p.as_ptr(), pw.as_ref().map_or(std::ptr::null(), |s| s.as_ptr())) };
        if raw.is_null() {
            // SAFETY: no arguments; the thread's last error
            return Err(OpenError::from_code(unsafe { ffi::FPDF_GetLastError() }));
        }
        Ok(Document { raw })
    }

    pub fn raw(&self) -> ffi::FPDF_DOCUMENT {
        self.raw
    }

    pub fn page_count(&self) -> i32 {
        // SAFETY: an open document
        unsafe { ffi::FPDF_GetPageCount(self.raw) }
    }

    /// A page's size in points, without loading it.
    pub fn page_size(&self, index: i32) -> Option<(f32, f32)> {
        let mut s = ffi::FS_SIZEF::default();
        // SAFETY: an open document; `s` is written
        (unsafe { ffi::FPDF_GetPageSizeByIndexF(self.raw, index, &mut s) } != 0).then_some((s.width, s.height))
    }

    pub fn page(&self, index: i32) -> Option<Page<'_>> {
        // SAFETY: an open document; a bad index answers null
        let raw = unsafe { ffi::FPDF_LoadPage(self.raw, index) };
        (!raw.is_null()).then_some(Page { raw, doc: self })
    }

    /// The outline, as a tree.
    pub fn outline(&self) -> Vec<Bookmark> {
        self.bookmarks(std::ptr::null_mut(), 0)
    }

    fn bookmarks(&self, parent: ffi::FPDF_BOOKMARK, depth: usize) -> Vec<Bookmark> {
        let mut out = Vec::new();
        // (a cyclic outline is a damaged file: held to a depth and a count)
        if depth > 64 {
            return out;
        }
        // SAFETY: an open document; null asks for the top level
        let mut b = unsafe { ffi::FPDFBookmark_GetFirstChild(self.raw, parent) };
        while !b.is_null() && out.len() < 100_000 {
            let title = bookmark_title(b);
            // SAFETY: `b` is this document's bookmark
            let dest = unsafe { ffi::FPDFBookmark_GetDest(self.raw, b) };
            // SAFETY: a destination of this document, or none
            let page = if dest.is_null() { -1 } else { unsafe { ffi::FPDFDest_GetDestPageIndex(self.raw, dest) } };
            let children = self.bookmarks(b, depth + 1);
            out.push(Bookmark { title, page, children });
            // SAFETY: as above
            b = unsafe { ffi::FPDFBookmark_GetNextSibling(self.raw, b) };
        }
        out
    }
}

fn bookmark_title(b: ffi::FPDF_BOOKMARK) -> String {
    // SAFETY: a null buffer asks for the length in bytes (UTF-16LE with its NUL)
    let n = unsafe { ffi::FPDFBookmark_GetTitle(b, std::ptr::null_mut(), 0) } as usize;
    if n <= 2 {
        return String::new();
    }
    let mut buf = vec![0u16; n / 2];
    // SAFETY: the buffer holds n bytes
    unsafe { ffi::FPDFBookmark_GetTitle(b, buf.as_mut_ptr().cast(), (buf.len() * 2) as c_ulong) };
    String::from_utf16_lossy(&buf[..buf.len() - 1])
}

impl Drop for Document {
    fn drop(&mut self) {
        // SAFETY: every Page borrows the document, so none is open
        unsafe { ffi::FPDF_CloseDocument(self.raw) };
    }
}

/// A picture on a page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageObject {
    pub index: i32,
    /// in page points, bottom-left origin
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub top: f32,
    /// the picture's own pixels
    pub width: u32,
    pub height: u32,
}

/// A loaded page.
pub struct Page<'d> {
    raw: ffi::FPDF_PAGE,
    doc: &'d Document,
}

impl Page<'_> {
    pub fn raw(&self) -> ffi::FPDF_PAGE {
        self.raw
    }

    /// In points.
    pub fn size(&self) -> (f64, f64) {
        // SAFETY: a loaded page
        unsafe { (ffi::FPDF_GetPageWidth(self.raw), ffi::FPDF_GetPageHeight(self.raw)) }
    }

    /// The page drawn at `width` x `height` pixels into BGRA, white first, annotations
    /// included (an app's flags). Row by row, `width * 4` bytes a row.
    pub fn render_bgra(&self, width: i32, height: i32, flags: i32) -> Vec<u8> {
        if width <= 0 || height <= 0 {
            return Vec::new();
        }
        let mut px = vec![0xFFu8; width as usize * height as usize * 4];
        // SAFETY: the buffer is width * height * 4 bytes, the stride given, and outlives
        // the bitmap, which is destroyed before it is returned
        unsafe {
            let bm = ffi::FPDFBitmap_CreateEx(width, height, ffi::FPDFBitmap_BGRA, px.as_mut_ptr().cast::<c_void>(), width * 4);
            if bm.is_null() {
                return Vec::new();
            }
            ffi::FPDF_RenderPageBitmap(bm, self.raw, 0, 0, width, height, 0, flags);
            ffi::FPDFBitmap_Destroy(bm);
        }
        px
    }

    pub fn text(&self) -> Option<TextPage<'_>> {
        // SAFETY: a loaded page
        let raw = unsafe { ffi::FPDFText_LoadPage(self.raw) };
        (!raw.is_null()).then_some(TextPage { raw, _page: PhantomData })
    }

    /// The image objects on the page, with their bounds and pixel sizes.
    pub fn images(&self) -> Vec<ImageObject> {
        let mut out = Vec::new();
        // SAFETY: a loaded page; each object is the page's
        unsafe {
            for i in 0..ffi::FPDFPage_CountObjects(self.raw) {
                let o = ffi::FPDFPage_GetObject(self.raw, i);
                if o.is_null() || ffi::FPDFPageObj_GetType(o) != ffi::FPDF_PAGEOBJ_IMAGE {
                    continue;
                }
                let mut im = ImageObject { index: i, ..ImageObject::default() };
                ffi::FPDFPageObj_GetBounds(o, &mut im.left, &mut im.bottom, &mut im.right, &mut im.top);
                let mut md = ffi::FPDF_IMAGEOBJ_METADATA::default();
                if ffi::FPDFImageObj_GetImageMetadata(o, self.raw, &mut md) != 0 {
                    (im.width, im.height) = (md.width, md.height);
                }
                out.push(im);
            }
        }
        out
    }

    /// An image object as it is drawn (its mask and matrix applied), as BGRA rows:
    /// (width, height, pixels).
    pub fn image_bgra(&self, index: i32) -> Option<(i32, i32, Vec<u8>)> {
        // SAFETY: a loaded page; the bitmap is read and destroyed here
        unsafe {
            let o = ffi::FPDFPage_GetObject(self.raw, index);
            if o.is_null() || ffi::FPDFPageObj_GetType(o) != ffi::FPDF_PAGEOBJ_IMAGE {
                return None;
            }
            let bm = ffi::FPDFImageObj_GetRenderedBitmap(self.doc.raw, self.raw, o);
            if bm.is_null() {
                return None;
            }
            let (w, h, stride, format) = (ffi::FPDFBitmap_GetWidth(bm), ffi::FPDFBitmap_GetHeight(bm), ffi::FPDFBitmap_GetStride(bm), ffi::FPDFBitmap_GetFormat(bm));
            let buf = ffi::FPDFBitmap_GetBuffer(bm).cast::<u8>();
            let mut px = Vec::new();
            if !buf.is_null() && w > 0 && h > 0 && stride > 0 {
                px.reserve(w as usize * h as usize * 4);
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts(buf.add(y * stride as usize), stride as usize);
                    for x in 0..w as usize {
                        match format {
                            ffi::FPDFBitmap_Gray => px.extend_from_slice(&[row[x], row[x], row[x], 255]),
                            ffi::FPDFBitmap_BGR => px.extend_from_slice(&[row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 255]),
                            ffi::FPDFBitmap_BGRx => px.extend_from_slice(&[row[x * 4], row[x * 4 + 1], row[x * 4 + 2], 255]),
                            _ => px.extend_from_slice(&row[x * 4..x * 4 + 4]),
                        }
                    }
                }
            }
            ffi::FPDFBitmap_Destroy(bm);
            (!px.is_empty()).then_some((w, h, px))
        }
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: every TextPage borrows the page, so none is open
        unsafe { ffi::FPDF_ClosePage(self.raw) };
    }
}

/// A page's text.
pub struct TextPage<'p> {
    raw: ffi::FPDF_TEXTPAGE,
    _page: PhantomData<&'p ()>,
}

impl TextPage<'_> {
    pub fn count(&self) -> i32 {
        // SAFETY: a loaded text page
        unsafe { ffi::FPDFText_CountChars(self.raw) }
    }

    /// The character at `index` (a UTF-16 unit, as PDFium counts them).
    pub fn unicode(&self, index: i32) -> u32 {
        // SAFETY: a loaded text page; an index out of range answers 0
        unsafe { ffi::FPDFText_GetUnicode(self.raw, index) }
    }

    /// The whole page's text.
    pub fn all(&self) -> String {
        let units: Vec<u16> = (0..self.count()).map(|i| self.unicode(i) as u16).collect();
        String::from_utf16_lossy(&units)
    }

    /// (left, right, bottom, top) in page points.
    pub fn char_box(&self, index: i32) -> Option<(f64, f64, f64, f64)> {
        let (mut l, mut r, mut b, mut t) = (0.0, 0.0, 0.0, 0.0);
        // SAFETY: a loaded text page; the four are written
        (unsafe { ffi::FPDFText_GetCharBox(self.raw, index, &mut l, &mut r, &mut b, &mut t) } != 0).then_some((l, r, b, t))
    }

    pub fn font_size(&self, index: i32) -> f64 {
        // SAFETY: a loaded text page
        unsafe { ffi::FPDFText_GetFontSize(self.raw, index) }
    }

    /// The font's name and its flags.
    pub fn font_info(&self, index: i32) -> Option<(String, i32)> {
        let mut flags: c_int = 0;
        // SAFETY: a null buffer asks for the length, NUL included
        let n = unsafe { ffi::FPDFText_GetFontInfo(self.raw, index, std::ptr::null_mut(), 0, &mut flags) } as usize;
        if n == 0 {
            return None;
        }
        let mut buf = vec![0u8; n];
        // SAFETY: the buffer holds n bytes
        unsafe { ffi::FPDFText_GetFontInfo(self.raw, index, buf.as_mut_ptr().cast(), n as c_ulong, &mut flags) };
        while buf.last() == Some(&0) {
            buf.pop();
        }
        Some((String::from_utf8_lossy(&buf).into_owned(), flags))
    }
}

impl Drop for TextPage<'_> {
    fn drop(&mut self) {
        // SAFETY: a loaded text page, closed once
        unsafe { ffi::FPDFText_ClosePage(self.raw) };
    }
}
