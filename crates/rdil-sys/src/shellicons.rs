//! The system's own icons and thumbnails, as pixels (an app's icons.cpp, D95): an item's
//! picture through IShellItemImageFactory (its thumbnail, or its icon), an icon's place in
//! the system image list (by a kind of file, by an item, a stock icon), and that icon drawn
//! out of one of the lists (16, 32, 48, 256 px). The pixels come as GDI gives them -- BGRA,
//! top row first, premultiplied where the picture has alpha -- and the caller makes them
//! straight RGBA (an icon with no alpha is drawn over two backgrounds to find its mask).
//!
//! Call on a thread in an apartment (the shell's handlers want one). Slots and IIDs as the SDK
//! has them.

use crate::com::{Com, Guid, Hresult, Obj, slot};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

#[repr(C)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    width_bytes: i32,
    planes: u16,
    bits_pixel: u16,
    bits: *mut c_void,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
}

/// BITMAPINFO with its one (unused) colour.
#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

/// SHFILEINFOW.
#[repr(C)]
struct FileInfo {
    icon: *mut c_void,
    index: i32,
    attrs: u32,
    display: [u16; 260],
    type_name: [u16; 80],
}

/// SHSTOCKICONINFO.
#[repr(C)]
struct StockInfo {
    size: u32,
    icon: *mut c_void,
    sys_index: i32,
    icon_index: i32,
    path: [u16; 260],
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, bc: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHGetFileInfoW(path: *const u16, attrs: u32, info: *mut FileInfo, size: u32, flags: u32) -> usize;
    fn SHGetStockIconInfo(id: i32, flags: u32, info: *mut StockInfo) -> Hresult;
    fn SHGetImageList(which: i32, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHParseDisplayName(name: *const u16, bc: Obj, out: *mut *mut c_void, want: u32, got: *mut u32) -> Hresult;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetObjectW(h: *mut c_void, n: i32, out: *mut c_void) -> i32;
    fn GetDIBits(dc: *mut c_void, bmp: *mut c_void, start: u32, lines: u32, bits: *mut c_void, bi: *mut c_void, usage: u32) -> i32;
    fn DeleteObject(h: *mut c_void) -> i32;
    fn CreateCompatibleDC(dc: *mut c_void) -> *mut c_void;
    fn CreateDIBSection(dc: *mut c_void, bi: *const c_void, usage: u32, bits: *mut *mut c_void, section: *mut c_void, offset: u32) -> *mut c_void;
    fn SelectObject(dc: *mut c_void, h: *mut c_void) -> *mut c_void;
    fn DeleteDC(dc: *mut c_void) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(h: *mut c_void) -> *mut c_void;
    fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
    fn DrawIconEx(dc: *mut c_void, x: i32, y: i32, icon: *mut c_void, w: i32, h: i32, step: u32, brush: *mut c_void, flags: u32) -> i32;
    fn DestroyIcon(icon: *mut c_void) -> i32;
}

const IID_IMAGE_FACTORY: Guid = Guid(0xbcc1_8b79, 0xba16, 0x442f, [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b]);
const IID_IMAGE_LIST: Guid = Guid(0x46EB_5926, 0x582E, 0x4017, [0x9F, 0xDF, 0xE8, 0x99, 0x8D, 0xAA, 0x09, 0x50]);

/// SIIGBF_* for item_image().
pub const SIIGBF_RESIZETOFIT: u32 = 0x0;
pub const SIIGBF_ICONONLY: u32 = 0x4;
pub const SIIGBF_INCACHEONLY: u32 = 0x10;
/// SHIL_*: the system image lists.
pub const SHIL_LARGE: i32 = 0;
pub const SHIL_SMALL: i32 = 1;
pub const SHIL_EXTRALARGE: i32 = 2;
pub const SHIL_JUMBO: i32 = 4;
/// SIID_*: stock icons.
pub const SIID_DRIVEREMOVE: i32 = 7;
pub const SIID_DEVICECELLPHONE: i32 = 98;
pub const SIID_DEVICECAMERA: i32 = 99;
pub const SIID_DEVICEAUDIOPLAYER: i32 = 101;

const SHGFI_TYPENAME: u32 = 0x400;
const SHGFI_SYSICONINDEX: u32 = 0x4000;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x10;
const SHGFI_PIDL: u32 = 0x8;
const SHGSI_SYSICONINDEX: u32 = 0x4000;
const ILD_TRANSPARENT: u32 = 0x1;
const DI_NORMAL: u32 = 0x3;
const DIB_RGB_COLORS: u32 = 0;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

fn wz(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

fn header(w: i32, h: i32) -> BitmapInfo {
    // top row first (a negative height), 32 bits
    BitmapInfo { header: BitmapInfoHeader { size: core::mem::size_of::<BitmapInfoHeader>() as u32, width: w, height: -h, planes: 1, bit_count: 32, compression: 0, size_image: 0, x_ppm: 0, y_ppm: 0, clr_used: 0, clr_important: 0 }, colors: [0] }
}

/// Pixels as GDI gives them: BGRA, top row first, `width` x `height`.
pub struct Bgra {
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

/// An item's picture at `side` px (its thumbnail, or with SIIGBF_ICONONLY its icon), by its
/// parsing name. None when the shell gave none (SIIGBF_INCACHEONLY: none kept).
pub fn item_image(path: &OsStr, side: i32, flags: u32) -> Option<Bgra> {
    let w = wz(path);
    let mut f = null_mut();
    // SAFETY: the item's IShellItemImageFactory; GetImage (slot 3) with a SIZE passed by value
    // (two i32s, as one u64), a bitmap ours (deleted below); its bits read through GetDIBits
    // into a buffer of the size asked.
    unsafe {
        let factory = Com::made(SHCreateItemFromParsingName(w.as_ptr(), null_mut(), &IID_IMAGE_FACTORY, &mut f), f).ok()?;
        let size = (side as u32 as u64) | ((side as u32 as u64) << 32);
        let mut bmp = null_mut();
        let hr = slot::<unsafe extern "system" fn(Obj, u64, u32, *mut *mut c_void) -> Hresult>(factory.0, 3)(factory.0, size, flags, &mut bmp);
        if hr < 0 || bmp.is_null() {
            return None;
        }
        // asked for top row first: a bitmap the shell hands over may be kept either way up
        let mut bm = Bitmap { kind: 0, width: 0, height: 0, width_bytes: 0, planes: 0, bits_pixel: 0, bits: null_mut() };
        let mut out = None;
        if GetObjectW(bmp, core::mem::size_of::<Bitmap>() as i32, &mut bm as *mut Bitmap as *mut c_void) == core::mem::size_of::<Bitmap>() as i32 && bm.width > 0 && bm.height > 0 {
            let mut bi = header(bm.width, bm.height);
            let mut bits = vec![0u8; bm.width as usize * bm.height as usize * 4];
            let dc = GetDC(null_mut());
            if !dc.is_null() {
                if GetDIBits(dc, bmp, 0, bm.height as u32, bits.as_mut_ptr() as *mut c_void, &mut bi as *mut BitmapInfo as *mut c_void, DIB_RGB_COLORS) == bm.height {
                    out = Some(Bgra { pixels: bits, width: bm.width, height: bm.height });
                }
                ReleaseDC(null_mut(), dc);
            }
        }
        DeleteObject(bmp);
        out
    }
}

/// The system image list's index of a kind of file's icon: by `probe`'s extension (the
/// file is never touched), or a folder's.
pub fn type_icon_index(probe: &OsStr, folder: bool) -> i32 {
    let w = wz(probe);
    // SAFETY: an SHFILEINFOW to fill, by the attributes given (no file is read).
    unsafe {
        let mut info: FileInfo = core::mem::zeroed();
        SHGetFileInfoW(w.as_ptr(), if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, &mut info, core::mem::size_of::<FileInfo>() as u32, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES);
        info.index
    }
}

/// The shell's name for a kind of file ("PNG File", "File folder"), by `probe`'s extension
/// (the file is never touched), or a folder's. None when the shell has none.
pub fn type_name(probe: &OsStr, folder: bool) -> Option<Vec<u16>> {
    let w = wz(probe);
    // SAFETY: an SHFILEINFOW to fill, by the attributes given (no file is read).
    unsafe {
        let mut info: FileInfo = core::mem::zeroed();
        let ok = SHGetFileInfoW(w.as_ptr(), if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, &mut info, core::mem::size_of::<FileInfo>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES);
        let n = info.type_name.iter().position(|&c| c == 0).unwrap_or(info.type_name.len());
        (ok != 0 && n > 0).then(|| info.type_name[..n].to_vec())
    }
}

/// ...of one item's own icon (a program, a shortcut, a folder with its own), through its ID
/// list, which a shell folder's entries have and a path alone may not parse to. 0 when the
/// shell does not know it.
pub fn item_icon_index(path: &OsStr) -> i32 {
    let w = wz(path);
    // SAFETY: an ID list ours, freed below; SHGetFileInfoW reads it with SHGFI_PIDL.
    unsafe {
        let mut id = null_mut();
        if SHParseDisplayName(w.as_ptr(), null_mut(), &mut id, 0, null_mut()) < 0 || id.is_null() {
            return 0;
        }
        let mut info: FileInfo = core::mem::zeroed();
        SHGetFileInfoW(id as *const u16, 0, &mut info, core::mem::size_of::<FileInfo>() as u32, SHGFI_SYSICONINDEX | SHGFI_PIDL);
        CoTaskMemFree(id);
        info.index
    }
}

/// ...of a stock icon (SIID_*). 0 when the shell has none.
pub fn stock_icon_index(id: i32) -> i32 {
    // SAFETY: an SHSTOCKICONINFO with its size set.
    unsafe {
        let mut si: StockInfo = core::mem::zeroed();
        si.size = core::mem::size_of::<StockInfo>() as u32;
        if SHGetStockIconInfo(id, SHGSI_SYSICONINDEX, &mut si) >= 0 { si.sys_index } else { 0 }
    }
}

/// Icon `index` of the system image list `which` (SHIL_*), drawn over a background of bytes
/// `fill` (0 black, 0xFF white) at the list's size.
pub fn list_icon(which: i32, index: i32, fill: u8) -> Option<Bgra> {
    // SAFETY: the system's image list (GetIcon slot 10, GetIconSize slot 16), an icon of ours
    // destroyed below, drawn into a DIB section of ours (its bits `w * h * 4` bytes), every GDI
    // object put back and deleted.
    unsafe {
        let mut l = null_mut();
        let list = Com::made(SHGetImageList(which, &IID_IMAGE_LIST, &mut l), l).ok()?;
        let mut icon = null_mut();
        slot::<unsafe extern "system" fn(Obj, i32, u32, *mut *mut c_void) -> Hresult>(list.0, 10)(list.0, index, ILD_TRANSPARENT, &mut icon);
        let (mut w, mut h) = (0i32, 0i32);
        slot::<unsafe extern "system" fn(Obj, *mut i32, *mut i32) -> Hresult>(list.0, 16)(list.0, &mut w, &mut h);
        drop(list);
        if icon.is_null() {
            return None;
        }
        let mut out = None;
        if w > 0 && h > 0 {
            let bi = header(w, h);
            let mut bits = null_mut();
            let dc = CreateCompatibleDC(null_mut());
            let bmp = if dc.is_null() { null_mut() } else { CreateDIBSection(dc, &bi as *const BitmapInfo as *const c_void, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
            if !dc.is_null() && !bmp.is_null() && !bits.is_null() {
                let old = SelectObject(dc, bmp);
                let n = w as usize * h as usize * 4;
                core::ptr::write_bytes(bits as *mut u8, fill, n);
                DrawIconEx(dc, 0, 0, icon, w, h, 0, null_mut(), DI_NORMAL);
                GdiFlush();
                out = Some(Bgra { pixels: core::slice::from_raw_parts(bits as *const u8, n).to_vec(), width: w, height: h });
                SelectObject(dc, old);
            }
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !dc.is_null() {
                DeleteDC(dc);
            }
        }
        DestroyIcon(icon);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_of_kinds() {
        let _sta = crate::com::Apartment::new();
        let txt = type_icon_index(OsStr::new("x.txt"), false);
        let dir = type_icon_index(OsStr::new("folder"), true);
        assert!(txt > 0 && dir > 0 && txt != dir);
        let i = list_icon(SHIL_SMALL, dir, 0).unwrap();
        assert_eq!((i.width, i.height), (16, 16));
        assert!(i.pixels.chunks(4).any(|p| p != [0, 0, 0, 0]));
        assert!(stock_icon_index(SIID_DEVICECELLPHONE) > 0);
        let sys = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
        let note = format!("{sys}\\notepad.exe");
        assert!(item_icon_index(OsStr::new(&note)) > 0);
        let img = item_image(OsStr::new(&note), 48, SIIGBF_ICONONLY).unwrap();
        assert!(img.width > 0 && img.width <= 48);
    }
}
