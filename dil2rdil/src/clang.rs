//! libclang, loaded at run time (D77): the few entry points dil2rdil needs, declared by
//! hand, and a walk that copies what a translation unit holds into an owned tree
//! ([`crate::ast`]) so the translator never touches libclang's handles.

#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

use crate::ast::{Node, NodeId, Ref, Tree};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXString {
    data: *const c_void,
    flags: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXCursor {
    kind: c_int,
    xdata: c_int,
    data: [*const c_void; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXType {
    kind: c_int,
    data: [*mut c_void; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXSourceLocation {
    ptr_data: [*const c_void; 2],
    int_data: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXSourceRange {
    ptr_data: [*const c_void; 2],
    begin_int_data: c_uint,
    end_int_data: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CXToken {
    int_data: [c_uint; 4],
    ptr_data: *mut c_void,
}

type CXIndex = *mut c_void;
type CXTU = *mut c_void;
type CXDiag = *mut c_void;
type CXFile = *mut c_void;
type Visitor = extern "C" fn(CXCursor, CXCursor, *mut c_void) -> c_int;

/// The entry points, looked up once.
struct Api {
    createIndex: extern "C" fn(c_int, c_int) -> CXIndex,
    disposeIndex: extern "C" fn(CXIndex),
    parseTranslationUnit2: extern "C" fn(CXIndex, *const c_char, *const *const c_char, c_int, *mut c_void, c_uint, c_uint, *mut CXTU) -> c_int,
    disposeTranslationUnit: extern "C" fn(CXTU),
    getNumDiagnostics: extern "C" fn(CXTU) -> c_uint,
    getDiagnostic: extern "C" fn(CXTU, c_uint) -> CXDiag,
    getDiagnosticSeverity: extern "C" fn(CXDiag) -> c_int,
    formatDiagnostic: extern "C" fn(CXDiag, c_uint) -> CXString,
    disposeDiagnostic: extern "C" fn(CXDiag),
    getTranslationUnitCursor: extern "C" fn(CXTU) -> CXCursor,
    visitChildren: extern "C" fn(CXCursor, Visitor, *mut c_void) -> c_uint,
    getCursorKind: extern "C" fn(CXCursor) -> c_int,
    getCursorSpelling: extern "C" fn(CXCursor) -> CXString,
    getCString: extern "C" fn(CXString) -> *const c_char,
    disposeString: extern "C" fn(CXString),
    getCursorType: extern "C" fn(CXCursor) -> CXType,
    getTypeSpelling: extern "C" fn(CXType) -> CXString,
    getCanonicalType: extern "C" fn(CXType) -> CXType,
    getCursorLocation: extern "C" fn(CXCursor) -> CXSourceLocation,
    getPresumedLocation: extern "C" fn(CXSourceLocation, *mut CXString, *mut c_uint, *mut c_uint),
    getExpansionLocation: extern "C" fn(CXSourceLocation, *mut CXFile, *mut c_uint, *mut c_uint, *mut c_uint),
    getFileName: extern "C" fn(CXFile) -> CXString,
    getCursorExtent: extern "C" fn(CXCursor) -> CXSourceRange,
    tokenize: extern "C" fn(CXTU, CXSourceRange, *mut *mut CXToken, *mut c_uint),
    getTokenSpelling: extern "C" fn(CXTU, CXToken) -> CXString,
    disposeTokens: extern "C" fn(CXTU, *mut CXToken, c_uint),
    getCursorReferenced: extern "C" fn(CXCursor) -> CXCursor,
    Cursor_isNull: extern "C" fn(CXCursor) -> c_int,
    getCursorSemanticParent: extern "C" fn(CXCursor) -> CXCursor,
    getCursorUSR: extern "C" fn(CXCursor) -> CXString,
    getCursorBinaryOperatorKind: extern "C" fn(CXCursor) -> c_int,
    getCursorUnaryOperatorKind: extern "C" fn(CXCursor) -> c_int,
    getCursorResultType: extern "C" fn(CXCursor) -> CXType,
    getSpecializedCursorTemplate: extern "C" fn(CXCursor) -> CXCursor,
    isCursorDefinition: extern "C" fn(CXCursor) -> c_uint,
    Cursor_getStorageClass: extern "C" fn(CXCursor) -> c_int,
    CXXMethod_isStatic: extern "C" fn(CXCursor) -> c_uint,
    CXXMethod_isConst: extern "C" fn(CXCursor) -> c_uint,
    getRangeEnd: extern "C" fn(CXSourceRange) -> CXSourceLocation,
}

#[cfg(windows)]
mod dl {
    use std::ffi::{c_char, c_void};
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(m: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub fn open(path: &std::path::Path) -> *mut c_void {
        use std::os::windows::ffi::OsStrExt;
        let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated wide path
        unsafe { LoadLibraryW(w.as_ptr()) }
    }
    pub fn sym(m: *mut c_void, name: &std::ffi::CStr) -> *mut c_void {
        // SAFETY: m is a loaded module, name NUL-terminated
        unsafe { GetProcAddress(m, name.as_ptr()) }
    }
}

#[cfg(unix)]
mod dl {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(m: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub fn open(path: &std::path::Path) -> *mut c_void {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap_or_default();
        // SAFETY: a NUL-terminated path; RTLD_NOW
        unsafe { dlopen(c.as_ptr(), 2) }
    }
    pub fn sym(m: *mut c_void, name: &std::ffi::CStr) -> *mut c_void {
        // SAFETY: m is a loaded library, name NUL-terminated
        unsafe { dlsym(m, name.as_ptr()) }
    }
}

/// libclang, loaded.
pub struct Clang {
    api: Api,
    /// clang's own include folder (lib/clang/<v>/include), handed to every parse
    pub resource_dir: PathBuf,
}

/// Where libclang is: `RDIL_LIBCLANG`, or third_party/libclang (fetch-libclang.ps1);
/// on the Mac else Xcode's, or the Command Line Tools' (xcode-select). A root holds
/// bin/<lib> (LLVM's Windows layout) or lib/<lib> (the Unix one), and lib/clang/<v>.
pub fn find(rust_dir: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RDIL_LIBCLANG") {
        return Some(PathBuf::from(p));
    }
    let p = rust_dir.join("third_party").join("libclang");
    if lib_path(&p).exists() {
        return Some(p);
    }
    #[cfg(target_os = "macos")]
    {
        let dev = std::process::Command::new("xcode-select").arg("-p").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let roots = [format!("{dev}/Toolchains/XcodeDefault.xctoolchain/usr"), format!("{dev}/usr"), "/Library/Developer/CommandLineTools/usr".into()];
        if let Some(r) = roots.iter().map(PathBuf::from).find(|r| lib_path(r).exists()) {
            return Some(r);
        }
    }
    None
}

/// The library under `root`: bin/ (Windows), else lib/.
fn lib_path(root: &Path) -> PathBuf {
    let bin = root.join("bin").join(lib_name());
    if bin.exists() { bin } else { root.join("lib").join(lib_name()) }
}

/// What a parse needs on this system besides the app's own arguments: on the Mac the SDK
/// as the sysroot, where the C and C++ headers are (xcrun --show-sdk-path).
fn system_args() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let sdk = std::process::Command::new("xcrun").arg("--show-sdk-path").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        if !sdk.is_empty() {
            return vec!["-isysroot".into(), sdk, "-stdlib=libc++".into()];
        }
    }
    Vec::new()
}

fn lib_name() -> &'static str {
    if cfg!(windows) { "libclang.dll" } else if cfg!(target_os = "macos") { "libclang.dylib" } else { "libclang.so" }
}

impl Clang {
    #[allow(clippy::missing_transmute_annotations)] // (each target is the field it fills)
    pub fn load(root: &Path) -> Result<Clang, String> {
        let lib = lib_path(root);
        let m = dl::open(&lib);
        if m.is_null() {
            return Err(format!("cannot load {} (run dil2rdil/fetch-libclang.ps1)", lib.display()));
        }
        macro_rules! f {
            ($n:literal) => {{
                let c = CString::new(concat!("clang_", $n)).unwrap_or_default();
                let p = dl::sym(m, &c);
                if p.is_null() {
                    return Err(format!("libclang has no clang_{}", $n));
                }
                // SAFETY: the symbol is libclang's function of the declared signature
                // (clang-c/Index.h, LLVM 21)
                unsafe { std::mem::transmute::<*mut c_void, _>(p) }
            }};
        }
        let api = Api {
            createIndex: f!("createIndex"),
            disposeIndex: f!("disposeIndex"),
            parseTranslationUnit2: f!("parseTranslationUnit2"),
            disposeTranslationUnit: f!("disposeTranslationUnit"),
            getNumDiagnostics: f!("getNumDiagnostics"),
            getDiagnostic: f!("getDiagnostic"),
            getDiagnosticSeverity: f!("getDiagnosticSeverity"),
            formatDiagnostic: f!("formatDiagnostic"),
            disposeDiagnostic: f!("disposeDiagnostic"),
            getTranslationUnitCursor: f!("getTranslationUnitCursor"),
            visitChildren: f!("visitChildren"),
            getCursorKind: f!("getCursorKind"),
            getCursorSpelling: f!("getCursorSpelling"),
            getCString: f!("getCString"),
            disposeString: f!("disposeString"),
            getCursorType: f!("getCursorType"),
            getTypeSpelling: f!("getTypeSpelling"),
            getCanonicalType: f!("getCanonicalType"),
            getCursorLocation: f!("getCursorLocation"),
            getPresumedLocation: f!("getPresumedLocation"),
            getExpansionLocation: f!("getExpansionLocation"),
            getFileName: f!("getFileName"),
            getCursorExtent: f!("getCursorExtent"),
            tokenize: f!("tokenize"),
            getTokenSpelling: f!("getTokenSpelling"),
            disposeTokens: f!("disposeTokens"),
            getCursorReferenced: f!("getCursorReferenced"),
            Cursor_isNull: f!("Cursor_isNull"),
            getCursorSemanticParent: f!("getCursorSemanticParent"),
            getCursorUSR: f!("getCursorUSR"),
            getCursorBinaryOperatorKind: f!("getCursorBinaryOperatorKind"),
            getCursorUnaryOperatorKind: f!("getCursorUnaryOperatorKind"),
            getCursorResultType: f!("getCursorResultType"),
            getSpecializedCursorTemplate: f!("getSpecializedCursorTemplate"),
            isCursorDefinition: f!("isCursorDefinition"),
            Cursor_getStorageClass: f!("Cursor_getStorageClass"),
            CXXMethod_isStatic: f!("CXXMethod_isStatic"),
            CXXMethod_isConst: f!("CXXMethod_isConst"),
            getRangeEnd: f!("getRangeEnd"),
        };
        let resource_dir = std::fs::read_dir(root.join("lib").join("clang"))
            .ok()
            .and_then(|mut d| d.next())
            .and_then(|e| e.ok())
            .map(|e| e.path())
            .unwrap_or_default();
        Ok(Clang { api, resource_dir })
    }

    fn s(&self, s: CXString) -> String {
        let p = (self.api.getCString)(s);
        let out = if p.is_null() {
            String::new()
        } else {
            // SAFETY: libclang's NUL-terminated string, alive until disposeString
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        };
        (self.api.disposeString)(s);
        out
    }

    /// Parses one file with `args` and copies what `keep` accepts (by the file a
    /// top-level declaration is written in) into `tree`. Returns the errors.
    pub fn parse(&self, file: &Path, args: &[String], tree: &mut Tree, keep: &dyn Fn(&str) -> bool) -> Result<Vec<String>, String> {
        let idx = (self.api.createIndex)(0, 0);
        let cfile = CString::new(file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let mut all: Vec<String> = args.to_vec();
        all.extend(system_args());
        if !self.resource_dir.as_os_str().is_empty() {
            all.push("-resource-dir".into());
            all.push(self.resource_dir.to_string_lossy().into_owned());
        }
        let cargs: Vec<CString> = all.iter().map(|a| CString::new(a.as_bytes()).unwrap_or_default()).collect();
        let argv: Vec<*const c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
        let mut tu: CXTU = std::ptr::null_mut();
        // KeepGoing: an error in one function does not lose the rest
        let flags = 0x200;
        let rc = (self.api.parseTranslationUnit2)(idx, cfile.as_ptr(), argv.as_ptr(), argv.len() as c_int, std::ptr::null_mut(), 0, flags, &mut tu);
        if rc != 0 || tu.is_null() {
            (self.api.disposeIndex)(idx);
            return Err(format!("libclang could not parse {} (error {rc})", file.display()));
        }
        let mut errors = Vec::new();
        for i in 0..(self.api.getNumDiagnostics)(tu) {
            let d = (self.api.getDiagnostic)(tu, i);
            if (self.api.getDiagnosticSeverity)(d) >= 3 {
                errors.push(self.s((self.api.formatDiagnostic)(d, 0x1 | 0x2)));
            }
            (self.api.disposeDiagnostic)(d);
        }
        let mut w = Walker { cl: self, tu, tree, keep, files: HashMap::new(), stack: Vec::new() };
        let root = (self.api.getTranslationUnitCursor)(tu);
        w.top(root);
        (self.api.disposeTranslationUnit)(tu);
        (self.api.disposeIndex)(idx);
        Ok(errors)
    }
}

struct Walker<'a> {
    cl: &'a Clang,
    tu: CXTU,
    tree: &'a mut Tree,
    keep: &'a dyn Fn(&str) -> bool,
    files: HashMap<usize, String>,
    stack: Vec<NodeId>,
}

extern "C" fn visit_top(c: CXCursor, _parent: CXCursor, data: *mut c_void) -> c_int {
    // SAFETY: data is the Walker visit() handed libclang
    let w = unsafe { &mut *(data as *mut Walker<'_>) };
    w.top_one(c);
    1 // continue
}

extern "C" fn visit_kid(c: CXCursor, _parent: CXCursor, data: *mut c_void) -> c_int {
    // SAFETY: as visit_top
    let w = unsafe { &mut *(data as *mut Walker<'_>) };
    let id = w.copy(c);
    if let Some(&parent) = w.stack.last() {
        w.tree.nodes[parent].kids.push(id);
    }
    1
}

impl Walker<'_> {
    fn a(&self) -> &Api {
        &self.cl.api
    }

    fn top(&mut self, root: CXCursor) {
        let me = self as *mut Walker<'_> as *mut c_void;
        (self.a().visitChildren)(root, visit_top, me);
    }

    /// A top-level declaration: namespaces are entered (each kept as a node holding what
    /// is kept of it), anything else kept whole when its file is one of ours.
    fn top_one(&mut self, c: CXCursor) {
        let kind = (self.a().getCursorKind)(c);
        let (file, _, _) = self.expansion(c);
        if kind == 22 || kind == 23 {
            // namespace / extern "C": walk in, keep what is ours
            if !(self.keep)(&file) && !self.may_hold_ours(c) {
                return;
            }
            let id = self.node_only(c);
            self.stack.push(id);
            let me = self as *mut Walker<'_> as *mut c_void;
            (self.a().visitChildren)(c, visit_top, me);
            self.stack.pop();
            if !self.tree.nodes[id].kids.is_empty() {
                self.attach(id);
            }
            return;
        }
        if !(self.keep)(&file) {
            return;
        }
        // (a header read by several translation units is kept once)
        let (_, line, col) = self.expansion(c);
        if !self.tree.seen.insert((file, line, col, kind)) {
            return;
        }
        let id = self.copy(c);
        self.attach(id);
    }

    /// (a namespace of a system header may still hold a function of ours: dilc's
    /// generated namespace `ui` is opened in several files)
    fn may_hold_ours(&self, _c: CXCursor) -> bool {
        true
    }

    fn attach(&mut self, id: NodeId) {
        match self.stack.last() {
            Some(&p) => self.tree.nodes[p].kids.push(id),
            None => self.tree.top.push(id),
        }
    }

    fn file_name(&mut self, f: CXFile) -> String {
        if f.is_null() {
            return String::new();
        }
        if let Some(n) = self.files.get(&(f as usize)) {
            return n.clone();
        }
        let n = norm(&self.cl.s((self.a().getFileName)(f)));
        self.files.insert(f as usize, n.clone());
        n
    }

    fn expansion(&mut self, c: CXCursor) -> (String, u32, u32) {
        let loc = (self.a().getCursorLocation)(c);
        let (mut f, mut line, mut col, mut off): (CXFile, c_uint, c_uint, c_uint) = (std::ptr::null_mut(), 0, 0, 0);
        (self.a().getExpansionLocation)(loc, &mut f, &mut line, &mut col, &mut off);
        (self.file_name(f), line, col)
    }

    fn presumed(&self, c: CXCursor) -> (String, u32, u32) {
        let loc = (self.a().getCursorLocation)(c);
        let mut s = CXString { data: std::ptr::null(), flags: 0 };
        let (mut line, mut col): (c_uint, c_uint) = (0, 0);
        (self.a().getPresumedLocation)(loc, &mut s, &mut line, &mut col);
        (norm(&self.cl.s(s)), line, col)
    }

    fn ty(&self, t: CXType) -> (String, String) {
        let spell = self.cl.s((self.a().getTypeSpelling)(t));
        let canon = self.cl.s((self.a().getTypeSpelling)((self.a().getCanonicalType)(t)));
        (spell, canon)
    }

    fn tokens(&self, c: CXCursor) -> Vec<String> {
        let r = (self.a().getCursorExtent)(c);
        let mut toks: *mut CXToken = std::ptr::null_mut();
        let mut n: c_uint = 0;
        (self.a().tokenize)(self.tu, r, &mut toks, &mut n);
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n as usize {
            // SAFETY: libclang gave n tokens at toks
            let t = unsafe { *toks.add(i) };
            out.push(self.cl.s((self.a().getTokenSpelling)(self.tu, t)));
        }
        if !toks.is_null() {
            (self.a().disposeTokens)(self.tu, toks, n);
        }
        out
    }

    /// The fully qualified name of a declaration (its semantic parents').
    fn qualified(&self, c: CXCursor) -> String {
        let mut parts = Vec::new();
        let mut cur = c;
        for _ in 0..32 {
            if (self.a().Cursor_isNull)(cur) != 0 {
                break;
            }
            let k = (self.a().getCursorKind)(cur);
            if k == 300 || k == 350 {
                break; // translation unit
            }
            let s = self.cl.s((self.a().getCursorSpelling)(cur));
            // The standard library's inline namespaces (libc++'s `__1`, libstdc++'s `__cxx11`) are not
            // part of a name anyone writes: `std::__1::to_string` is `std::to_string`.
            if s != "__1" && s != "__cxx11" {
                parts.push(s);
            }
            cur = (self.a().getCursorSemanticParent)(cur);
        }
        parts.reverse();
        parts.join("::")
    }

    fn node_only(&mut self, c: CXCursor) -> NodeId {
        let kind = (self.a().getCursorKind)(c);
        let name = self.cl.s((self.a().getCursorSpelling)(c));
        let (ty, cty) = self.ty((self.a().getCursorType)(c));
        let (pfile, pline, pcol) = self.presumed(c);
        let (file, line, _) = self.expansion(c);
        let pend = {
            let end = (self.a().getRangeEnd)((self.a().getCursorExtent)(c));
            let mut s = CXString { data: std::ptr::null(), flags: 0 };
            let (mut l, mut col): (c_uint, c_uint) = (0, 0);
            (self.a().getPresumedLocation)(end, &mut s, &mut l, &mut col);
            let _ = self.cl.s(s);
            l
        };
        let mut n = Node { kind, name, ty, cty, pfile, pline, pcol, pend, file, line, ..Node::default() };
        match kind {
            // literals: their text
            106..=110 | 130 | 131 => n.toks = self.tokens(c),
            // a dependent member (in a template): its name is only in its tokens
            102 if n.name.is_empty() => {
                let toks = self.tokens(c);
                if let Some(last) = toks.iter().rev().find(|t| t.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')) {
                    n.name = last.clone();
                }
            }
            112 => n.op = (self.a().getCursorUnaryOperatorKind)(c),
            114 | 115 => n.op = (self.a().getCursorBinaryOperatorKind)(c),
            // a lambda's captures and a cast's written type: its tokens, read as needed
            144 | 117 | 124 | 128 => n.toks = self.tokens(c),
            _ => {}
        }
        if matches!(kind, 8 | 21 | 24 | 30) {
            let (rt, rc) = self.ty((self.a().getCursorResultType)(c));
            n.ret = rt;
            n.ret_c = rc;
            n.is_def = (self.a().isCursorDefinition)(c) != 0;
            n.is_static = kind == 21 && (self.a().CXXMethod_isStatic)(c) != 0;
            n.is_const = kind == 21 && (self.a().CXXMethod_isConst)(c) != 0;
            n.qual = self.qualified(c);
        }
        if matches!(kind, 6 | 9 | 10 | 8 | 21 | 30 | 2 | 4 | 5) {
            n.usr = self.cl.s((self.a().getCursorUSR)(c));
        }
        if matches!(kind, 2 | 4 | 5 | 9 | 31 | 20 | 36) {
            n.qual = self.qualified(c);
            n.is_def = (self.a().isCursorDefinition)(c) != 0;
            n.storage = (self.a().Cursor_getStorageClass)(c);
        }
        if matches!(kind, 101 | 102 | 103 | 43 | 45 | 46 | 47 | 49 | 50 | 128) || (kind == 100 && n.name.starts_with("operator")) {
            let r = (self.a().getCursorReferenced)(c);
            if (self.a().Cursor_isNull)(r) == 0 {
                let rk = (self.a().getCursorKind)(r);
                let tmpl = (self.a().getSpecializedCursorTemplate)(r);
                let template = if (self.a().Cursor_isNull)(tmpl) == 0 { self.qualified(tmpl) } else { String::new() };
                let (rfile, rline, _) = self.expansion(r);
                let (rty, rcty) = self.ty((self.a().getCursorType)(r));
                let parent = (self.a().getCursorSemanticParent)(r);
                let parent_kind = (self.a().getCursorKind)(parent);
                n.refd = Some(Ref {
                    kind: rk,
                    name: self.cl.s((self.a().getCursorSpelling)(r)),
                    qual: self.qualified(r),
                    usr: self.cl.s((self.a().getCursorUSR)(r)),
                    ty: rty,
                    cty: rcty,
                    file: rfile,
                    line: rline,
                    template,
                    parent_kind,
                    is_static: rk == 21 && (self.a().CXXMethod_isStatic)(r) != 0,
                });
            }
        }
        self.tree.nodes.push(n);
        self.tree.nodes.len() - 1
    }

    /// A cursor and everything under it.
    fn copy(&mut self, c: CXCursor) -> NodeId {
        let id = self.node_only(c);
        self.stack.push(id);
        let me = self as *mut Walker<'_> as *mut c_void;
        (self.a().visitChildren)(c, visit_kid, me);
        self.stack.pop();
        // an expression libclang does not expose holding two (a dependent assignment in a
        // template): its tokens say which operator
        if self.tree.nodes[id].kind == 100 && self.tree.nodes[id].kids.len() >= 2 {
            self.tree.nodes[id].toks = self.tokens(c);
        }
        id
    }
}

/// Forward slashes, as the paths are compared.
pub fn norm(p: &str) -> String {
    p.replace('\\', "/")
}
