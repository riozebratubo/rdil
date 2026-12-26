//! The file and folder pickers (DIL's dil_desktop_pick.cpp): the common Open dialog
//! (GetOpenFileNameW), the shell's Save dialog (IFileSaveDialog) and its Open dialog in
//! folder mode (IFileOpenDialog, FOS_PICKFOLDERS). Modal: each returns when the person
//! has answered.

use crate::com::{Apartment, Com, E_CANCELLED, Guid, Hresult, Obj, slot, take_co_string};
use crate::win::{Hwnd, wide};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

const CLSID_FILE_OPEN_DIALOG: Guid = Guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7]);
const CLSID_FILE_SAVE_DIALOG: Guid = Guid(0xC0B4_E2F3, 0xBA21, 0x4773, [0x8D, 0xBA, 0x33, 0x5E, 0xC9, 0x46, 0xEB, 0x8B]);
const IID_IFILE_OPEN_DIALOG: Guid = Guid(0xD57C_7288, 0xD4AD, 0x4768, [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60]);
const IID_IFILE_SAVE_DIALOG: Guid = Guid(0x84BC_CD23, 0x5FDE, 0x4CDB, [0xAE, 0xA4, 0xAF, 0x64, 0xB8, 0x3D, 0x78, 0xAB]);
const IID_ISHELL_ITEM: Guid = Guid(0x4382_6D1E, 0xE718, 0x42EE, [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE]);

// IModalWindow::Show, then IFileDialog's
const SLOT_SHOW: usize = 3;
const SLOT_SET_FILE_TYPES: usize = 4;
const SLOT_SET_FILE_TYPE_INDEX: usize = 5;
const SLOT_SET_OPTIONS: usize = 9;
const SLOT_GET_OPTIONS: usize = 10;
const SLOT_SET_FOLDER: usize = 12;
const SLOT_SET_FILE_NAME: usize = 15;
const SLOT_SET_TITLE: usize = 17;
const SLOT_SET_OK_BUTTON_LABEL: usize = 18;
const SLOT_GET_RESULT: usize = 20;
const SLOT_SET_DEFAULT_EXTENSION: usize = 22;
// IShellItem::GetDisplayName
const SLOT_GET_DISPLAY_NAME: usize = 5;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

const FOS_OVERWRITEPROMPT: u32 = 0x2;
const FOS_NOCHANGEDIR: u32 = 0x8;
const FOS_PICKFOLDERS: u32 = 0x20;
const FOS_FORCEFILESYSTEM: u32 = 0x40;
const FOS_PATHMUSTEXIST: u32 = 0x800;
const FOS_FILEMUSTEXIST: u32 = 0x1000;

const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_EXPLORER: u32 = 0x0008_0000;
const FNERR_BUFFERTOOSMALL: u32 = 0x3003;

#[repr(C)]
struct FilterSpec {
    name: *const u16,
    spec: *const u16,
}

#[repr(C)]
struct OpenFileNameW {
    size: u32,
    owner: *mut c_void,
    instance: *mut c_void,
    filter: *const u16,
    custom_filter: *mut u16,
    max_cust_filter: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    file_extension: u16,
    def_ext: *const u16,
    cust_data: isize,
    hook: *mut c_void,
    template_name: *const u16,
    reserved_ptr: *mut c_void,
    reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(o: *mut OpenFileNameW) -> i32;
    fn CommDlgExtendedError() -> u32;
    fn ChooseFontW(c: *mut ChooseFont) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, ctx: *mut c_void, iid: *const Guid, out: *mut Obj) -> Hresult;
}

/// A file type: its label and its patterns ("*.zip").
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub label: String,
    pub patterns: Vec<String>,
}

fn patterns_of(f: &Filter) -> String {
    let p = f.patterns.join(";");
    if p.is_empty() { "*.*".into() } else { p }
}

/// What a dialog answered: the paths picked, or why there are none (empty for a cancel).
#[derive(Clone, Debug, Default)]
pub struct Picked {
    pub paths: Vec<String>,
    pub error: String,
}

/// The common Open dialog: one file, or several with `multiple`.
/// `start`: the folder it opens in (backslashes); "" where it last was.
pub fn open_file(owner: Hwnd, title: &str, filters: &[Filter], multiple: bool, start: &str) -> Picked {
    // "Zip files\0*.zip\0All files\0*.*\0\0": what lpstrFilter wants
    let mut filter: Vec<u16> = Vec::new();
    for f in filters {
        let pats = patterns_of(f);
        filter.extend((if f.label.is_empty() { pats.clone() } else { f.label.clone() }).encode_utf16());
        filter.push(0);
        filter.extend(pats.encode_utf16());
        filter.push(0);
    }
    if filter.is_empty() {
        filter.extend("All files".encode_utf16());
        filter.push(0);
        filter.extend("*.*".encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    // several files come back as the folder, then each name, each ended by a NUL and
    // the list by two
    let mut file = vec![0u16; if multiple { 65536 } else { 260 * 4 }];
    let t = wide(title);
    let dir = wide(start);
    let mut o = OpenFileNameW {
        size: core::mem::size_of::<OpenFileNameW>() as u32,
        owner: owner.0 as *mut c_void,
        instance: null_mut(),
        filter: filter.as_ptr(),
        custom_filter: null_mut(),
        max_cust_filter: 0,
        filter_index: 0,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: null_mut(),
        max_file_title: 0,
        initial_dir: if start.is_empty() { null() } else { dir.as_ptr() },
        title: if title.is_empty() { null() } else { t.as_ptr() },
        flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER | if multiple { OFN_ALLOWMULTISELECT } else { 0 },
        file_offset: 0,
        file_extension: 0,
        def_ext: null(),
        cust_data: 0,
        hook: null_mut(),
        template_name: null(),
        reserved_ptr: null_mut(),
        reserved: 0,
        flags_ex: 0,
    };
    let mut r = Picked::default();
    // SAFETY: the struct's buffers live across the (modal) call, with their sizes said.
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        // SAFETY: a plain query.
        let err = unsafe { CommDlgExtendedError() };
        if err == FNERR_BUFFERTOOSMALL {
            r.error = "too many files were picked at once".into();
        } else if err != 0 {
            r.error = format!("the Open dialog failed ({err})");
        }
        return r;
    }
    let parts: Vec<String> = file.split(|&c| c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
    if multiple && parts.len() > 1 {
        let folder = &parts[0];
        for name in &parts[1..] {
            let sep = if folder.ends_with('\\') { "" } else { "\\" };
            r.paths.push(format!("{folder}{sep}{name}"));
        }
    } else if let Some(p) = parts.into_iter().next() {
        r.paths.push(p);
    }
    r
}

fn set_title(d: &Com, title: &str) {
    if title.is_empty() {
        return;
    }
    let t = wide(title);
    // SAFETY: IFileDialog::SetTitle with a NUL-terminated string.
    unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(d.0, SLOT_SET_TITLE)(d.0, t.as_ptr()) };
}

fn add_options(d: &Com, add: u32, remove: u32) {
    let mut opts = 0u32;
    // SAFETY: IFileDialog::GetOptions / SetOptions.
    unsafe {
        slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(d.0, SLOT_GET_OPTIONS)(d.0, &mut opts);
        slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(d.0, SLOT_SET_OPTIONS)(d.0, (opts | add) & !remove);
    }
}

/// Shows the dialog and answers the file-system path of what was chosen: Ok(None) for a
/// cancel.
fn show_and_take(d: &Com, owner: Hwnd, what: &str) -> Result<Option<String>, String> {
    // SAFETY: IModalWindow::Show, modal.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void) -> Hresult>(d.0, SLOT_SHOW)(d.0, owner.0 as *mut c_void) };
    if hr == E_CANCELLED {
        return Ok(None);
    }
    if hr < 0 {
        return Err(format!("the {what} dialog failed ({hr})"));
    }
    let mut item = null_mut();
    // SAFETY: IFileDialog::GetResult writes one IShellItem reference.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(d.0, SLOT_GET_RESULT)(d.0, &mut item) };
    let item = Com::made(hr, item).map_err(|_| format!("the {what} dialog gave no local file"))?;
    let mut path: *mut u16 = null_mut();
    // SAFETY: IShellItem::GetDisplayName writes a CoTaskMem string, taken and freed.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u16) -> Hresult>(item.0, SLOT_GET_DISPLAY_NAME)(item.0, SIGDN_FILESYSPATH, &mut path) };
    if hr < 0 || path.is_null() {
        return Err(format!("the {what} dialog gave no local file"));
    }
    // SAFETY: the string GetDisplayName allocated, ours to free.
    Ok(Some(unsafe { take_co_string(path) }))
}

/// The shell's Save dialog: it adds the default extension the usual way and
/// asks about overwriting the name it will really write. `suggested` may be a whole path,
/// which opens in its folder.
/// `start`: the folder it opens in, unless `suggested` names one of its own.
pub fn save_file(owner: Hwnd, title: &str, filters: &[Filter], default_suffix: &str, suggested: &str, confirm_overwrite: bool, start: &str) -> Picked {
    let _apt = Apartment::new();
    let mut r = Picked::default();
    let d = match Com::create(&CLSID_FILE_SAVE_DIALOG, &IID_IFILE_SAVE_DIALOG, true) {
        Ok(d) => d,
        Err(hr) => {
            r.error = format!("the Save dialog is not available ({hr})");
            return r;
        }
    };
    let base = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
    if confirm_overwrite { add_options(&d, base | FOS_OVERWRITEPROMPT, 0) } else { add_options(&d, base, FOS_OVERWRITEPROMPT) }
    // the file types, kept alive for the call
    let labels: Vec<Vec<u16>> = filters.iter().map(|f| wide(&(if f.label.is_empty() { patterns_of(f) } else { f.label.clone() }))).collect();
    let specs: Vec<Vec<u16>> = filters.iter().map(|f| wide(&patterns_of(f))).collect();
    let types: Vec<FilterSpec> = labels.iter().zip(&specs).map(|(l, s)| FilterSpec { name: l.as_ptr(), spec: s.as_ptr() }).collect();
    if !types.is_empty() {
        // SAFETY: an array of specs whose strings outlive the call.
        unsafe {
            slot::<unsafe extern "system" fn(Obj, u32, *const FilterSpec) -> Hresult>(d.0, SLOT_SET_FILE_TYPES)(d.0, types.len() as u32, types.as_ptr());
            slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(d.0, SLOT_SET_FILE_TYPE_INDEX)(d.0, 1);
        }
    }
    if !default_suffix.is_empty() {
        let s = wide(default_suffix);
        // SAFETY: a NUL-terminated string.
        unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(d.0, SLOT_SET_DEFAULT_EXTENSION)(d.0, s.as_ptr()) };
    }
    set_title(&d, title);
    set_folder(&d, start);
    // a suggestion that is a whole path opens in its folder, with its name in the box
    let mut name = suggested.replace('/', "\\");
    if let Some(slash) = name.rfind('\\') {
        // "C:\x.log": the folder is "C:\", not "C:"
        let folder = if slash == 2 && name.as_bytes().get(1) == Some(&b':') { &name[..3] } else { &name[..slash] };
        if !folder.is_empty() {
            let f = wide(folder);
            let mut at = null_mut();
            // SAFETY: a NUL-terminated path; the item written is released after SetFolder.
            let hr = unsafe { SHCreateItemFromParsingName(f.as_ptr(), null_mut(), &IID_ISHELL_ITEM, &mut at) };
            if let Ok(at) = Com::made(hr, at) {
                // SAFETY: IFileDialog::SetFolder with a live IShellItem.
                unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(d.0, SLOT_SET_FOLDER)(d.0, at.0) };
            }
        }
        name = name[slash + 1..].to_string();
    }
    if !name.is_empty() {
        let n = wide(&name);
        // SAFETY: a NUL-terminated string.
        unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(d.0, SLOT_SET_FILE_NAME)(d.0, n.as_ptr()) };
    }
    match show_and_take(&d, owner, "Save") {
        Ok(Some(p)) => r.paths.push(p),
        Ok(None) => {}
        Err(e) => r.error = e,
    }
    r
}

fn set_folder(d: &Com, folder: &str) {
    if folder.is_empty() {
        return;
    }
    let f = wide(folder);
    let mut at = null_mut();
    // SAFETY: a NUL-terminated path; the item written is released after SetFolder.
    let hr = unsafe { SHCreateItemFromParsingName(f.as_ptr(), null_mut(), &IID_ISHELL_ITEM, &mut at) };
    if let Ok(at) = Com::made(hr, at) {
        // SAFETY: IFileDialog::SetFolder with a live IShellItem.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(d.0, SLOT_SET_FOLDER)(d.0, at.0) };
    }
}

/// The shell's Open dialog for one file -- or with `folder`, one folder -- opening in
/// `start` (a folder that is there; "" where it last was), with `types` (label, patterns
/// "*.exe;*.bat") listed for a file: the path picked, None for a cancel (or no dialog). The
/// new dialog, not GetOpenFileName's buffer: a path past 1024 characters is picked too
/// (an app's command editor, D95).
pub fn pick_one(owner: Hwnd, title: &str, folder: bool, types: &[(&str, &str)], start: &str) -> Option<String> {
    let _apt = Apartment::new();
    let d = Com::create(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG, true).ok()?;
    let mode = if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST };
    add_options(&d, mode | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR, 0);
    let labels: Vec<Vec<u16>> = types.iter().map(|t| wide(t.0)).collect();
    let specs: Vec<Vec<u16>> = types.iter().map(|t| wide(t.1)).collect();
    let list: Vec<FilterSpec> = labels.iter().zip(&specs).map(|(l, s)| FilterSpec { name: l.as_ptr(), spec: s.as_ptr() }).collect();
    if !folder && !list.is_empty() {
        // SAFETY: an array of specs whose strings outlive the call.
        unsafe {
            slot::<unsafe extern "system" fn(Obj, u32, *const FilterSpec) -> Hresult>(d.0, SLOT_SET_FILE_TYPES)(d.0, list.len() as u32, list.as_ptr());
            slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(d.0, SLOT_SET_FILE_TYPE_INDEX)(d.0, 1);
        }
    }
    set_title(&d, title);
    set_folder(&d, start);
    show_and_take(&d, owner, if folder { "folder" } else { "Open" }).ok().flatten()
}

/// LOGFONTW.
#[repr(C)]
struct LogFont {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike_out: u8,
    char_set: u8,
    out_precision: u8,
    clip_precision: u8,
    quality: u8,
    pitch_and_family: u8,
    face: [u16; 32],
}

/// CHOOSEFONTW.
#[repr(C)]
struct ChooseFont {
    size: u32,
    owner: *mut c_void,
    dc: *mut c_void,
    log_font: *mut LogFont,
    point_size: i32,
    flags: u32,
    colors: u32,
    cust_data: isize,
    hook: *mut c_void,
    template_name: *const u16,
    instance: *mut c_void,
    style: *mut u16,
    font_type: u16,
    align: u16,
    size_min: i32,
    size_max: i32,
}

/// Windows' font dialog, TrueType faces only, the family alone (no size, no style): the
/// family picked ("Georgia"), None for a cancel. Opens on `family` when it is one.
pub fn pick_font_family(owner: Hwnd, family: &str) -> Option<String> {
    const CF_SCREENFONTS: u32 = 0x1;
    const CF_INITTOLOGFONTSTRUCT: u32 = 0x40;
    const CF_TTONLY: u32 = 0x0004_0000;
    const CF_NOSTYLESEL: u32 = 0x0010_0000;
    const CF_NOSIZESEL: u32 = 0x0020_0000;
    const CF_NOSCRIPTSEL: u32 = 0x0080_0000;
    const CF_NOVERTFONTS: u32 = 0x0100_0000;
    const DEFAULT_CHARSET: u8 = 1;
    let mut lf = LogFont { height: 0, width: 0, escapement: 0, orientation: 0, weight: 0, italic: 0, underline: 0, strike_out: 0, char_set: DEFAULT_CHARSET, out_precision: 0, clip_precision: 0, quality: 0, pitch_and_family: 0, face: [0; 32] };
    for (d, s) in lf.face.iter_mut().zip(family.encode_utf16().take(31)) {
        *d = s;
    }
    let mut cf = ChooseFont {
        size: core::mem::size_of::<ChooseFont>() as u32,
        owner: owner.0 as *mut c_void,
        dc: null_mut(),
        log_font: &mut lf,
        point_size: 0,
        flags: CF_SCREENFONTS | CF_TTONLY | CF_NOVERTFONTS | CF_NOSCRIPTSEL | CF_NOSIZESEL | CF_NOSTYLESEL | if family.is_empty() { 0 } else { CF_INITTOLOGFONTSTRUCT },
        colors: 0,
        cust_data: 0,
        hook: null_mut(),
        template_name: null(),
        instance: null_mut(),
        style: null_mut(),
        font_type: 0,
        align: 0,
        size_min: 0,
        size_max: 0,
    };
    // SAFETY: a filled CHOOSEFONTW whose LOGFONTW outlives the (modal) call.
    if unsafe { ChooseFontW(&mut cf) } == 0 || lf.face[0] == 0 {
        return None;
    }
    let n = lf.face.iter().position(|&c| c == 0).unwrap_or(32);
    Some(String::from_utf16_lossy(&lf.face[..n]))
}

/// The shell's Open dialog in folder mode: the folder itself is the answer.
/// `start`: the folder it opens in. `accept`: the word on the button that takes the
/// folder; "" the shell's own.
pub fn pick_folder(owner: Hwnd, title: &str, start: &str, accept: &str) -> Picked {
    let _apt = Apartment::new();
    let mut r = Picked::default();
    let d = match Com::create(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG, true) {
        Ok(d) => d,
        Err(hr) => {
            r.error = format!("the folder dialog is not available ({hr})");
            return r;
        }
    };
    add_options(&d, FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR, 0);
    set_title(&d, title);
    set_folder(&d, start);
    if !accept.is_empty() {
        let a = wide(accept);
        // SAFETY: IFileDialog::SetOkButtonLabel with a NUL-terminated string.
        unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(d.0, SLOT_SET_OK_BUTTON_LABEL)(d.0, a.as_ptr()) };
    }
    match show_and_take(&d, owner, "folder") {
        Ok(Some(p)) => r.paths.push(p),
        Ok(None) => {}
        Err(e) => r.error = e,
    }
    r
}
