//! The Objective-C runtime as rdil calls it (D23, D73): messages sent with `objc_msgSend`
//! cast to the method's C type, classes made at run time (`objc_allocateClassPair`,
//! `class_addMethod`, an ivar for rdil's own slot), global blocks, autorelease pools and
//! NSString conversions. No Objective-C source.
//!
//! The rules every message here keeps:
//!
//! - A message is sent with the argument and return types the method is declared with in
//!   the SDK's headers (BOOL is `i8` on x86_64 and `bool` on arm64: [`Bool`]).
//! - On x86_64 a struct returned in memory (larger than 16 bytes: an NSRect) is sent through
//!   `objc_msgSend_stret`; arm64 has one entry for all ([`msg_rect`]).
//! - What `alloc`/`new`/`copy` returns is owned and released by [`Obj`]'s drop; anything
//!   else is autoreleased and retained by [`Obj::retain`] when it is kept.

// One safety argument serves the macros and the small wrappers: each sends a message the
// receiver's class answers, with that method's C types (the module docs).
#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations, unused_unsafe)]

use core::ffi::{CStr, c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

pub type Id = *mut c_void;
pub type Sel = *mut c_void;
pub type Class = *mut c_void;
pub type Imp = unsafe extern "C" fn();

/// Objective-C's BOOL: a signed char on x86_64, a C bool on arm64.
#[cfg(target_arch = "x86_64")]
pub type Bool = i8;
#[cfg(not(target_arch = "x86_64"))]
pub type Bool = bool;

#[cfg(target_arch = "x86_64")]
pub const YES: Bool = 1;
#[cfg(target_arch = "x86_64")]
pub const NO: Bool = 0;
#[cfg(not(target_arch = "x86_64"))]
pub const YES: Bool = true;
#[cfg(not(target_arch = "x86_64"))]
pub const NO: Bool = false;

pub fn yes(b: bool) -> Bool {
    if b { YES } else { NO }
}

pub fn is(b: Bool) -> bool {
    b != NO
}

#[link(name = "objc")]
unsafe extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Class;
    pub fn objc_getProtocol(name: *const c_char) -> *mut c_void;
    pub fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_stret();
    pub fn objc_msgSendSuper();
    pub fn objc_retain(obj: Id) -> Id;
    pub fn objc_release(obj: Id);
    pub fn objc_autorelease(obj: Id) -> Id;
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    fn objc_registerClassPair(cls: Class);
    fn class_addMethod(cls: Class, name: Sel, imp: Imp, types: *const c_char) -> Bool;
    fn class_addIvar(cls: Class, name: *const c_char, size: usize, alignment: u8, types: *const c_char) -> Bool;
    fn class_addProtocol(cls: Class, protocol: *mut c_void) -> Bool;
    fn class_getInstanceVariable(cls: Class, name: *const c_char) -> *mut c_void;
    fn ivar_getOffset(ivar: *mut c_void) -> isize;
    fn object_getClass(obj: Id) -> Class;
    fn class_getSuperclass(cls: Class) -> Class;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

/// A selector, looked up once at each place it is named.
macro_rules! objc_sel {
    ($name:literal) => {
        $crate::apple_sel!($name)
    };
}
pub(crate) use objc_sel as sel;

/// `[obj selector: arg ...]`, each argument with the C type the method takes it as.
macro_rules! objc_msg {
    ($ret:ty; $obj:expr, $name:literal $(, $arg:expr => $ty:ty)* $(,)?) => {{
        let f: unsafe extern "C" fn($crate::macos::objc::Id, $crate::macos::objc::Sel $(, $ty)*) -> $ret =
            unsafe { core::mem::transmute($crate::macos::objc::objc_msgSend as unsafe extern "C" fn()) };
        let s = $crate::macos::objc::sel!($name);
        unsafe { f($obj, s $(, $arg)*) }
    }};
}
pub(crate) use objc_msg as msg;

/// `[super selector: arg ...]` from a method of `class` (the class the method was added to).
macro_rules! msg_super {
    ($ret:ty; $class:expr, $obj:expr, $name:literal $(, $arg:expr => $ty:ty)* $(,)?) => {{
        let sup = $crate::macos::objc::Super { receiver: $obj, class: $crate::macos::objc::superclass_of($class) };
        let f: unsafe extern "C" fn(*const $crate::macos::objc::Super, $crate::macos::objc::Sel $(, $ty)*) -> $ret =
            unsafe { core::mem::transmute($crate::macos::objc::objc_msgSendSuper as unsafe extern "C" fn()) };
        let s = $crate::macos::objc::sel!($name);
        unsafe { f(&sup, s $(, $arg)*) }
    }};
}
pub(crate) use msg_super;

/// `objc_super`: the receiver, and the class whose superclass's method is called.
#[repr(C)]
pub struct Super {
    pub receiver: Id,
    pub class: Class,
}

pub fn superclass_of(cls: Class) -> Class {
    unsafe { class_getSuperclass(cls) }
}

// ---- geometry ----

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NSPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NSSize {
    pub w: f64,
    pub h: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NSRect {
    pub origin: NSPoint,
    pub size: NSSize,
}

impl NSRect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect { origin: NSPoint { x, y }, size: NSSize { w, h } }
    }
    pub fn max_x(&self) -> f64 {
        self.origin.x + self.size.w
    }
    pub fn max_y(&self) -> f64 {
        self.origin.y + self.size.h
    }
    pub fn intersect(&self, o: &NSRect) -> NSRect {
        let x0 = self.origin.x.max(o.origin.x);
        let y0 = self.origin.y.max(o.origin.y);
        let x1 = self.max_x().min(o.max_x());
        let y1 = self.max_y().min(o.max_y());
        if x1 <= x0 || y1 <= y0 { NSRect::default() } else { NSRect::new(x0, y0, x1 - x0, y1 - y0) }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NSRange {
    pub location: usize,
    pub length: usize,
}

pub const NOT_FOUND: usize = isize::MAX as usize;

/// The type encodings of the structs above, for methods rdil adds.
pub const ENC_RECT: &str = "{CGRect={CGPoint=dd}{CGSize=dd}}";
pub const ENC_POINT: &str = "{CGPoint=dd}";
pub const ENC_SIZE: &str = "{CGSize=dd}";
pub const ENC_RANGE: &str = "{_NSRange=QQ}";

/// `[obj selector]` answering an NSRect (a struct returned in memory on x86_64).
pub fn msg_rect(obj: Id, sel: Sel) -> NSRect {
    if obj.is_null() {
        return NSRect::default();
    }
    #[cfg(target_arch = "x86_64")]
    let f: unsafe extern "C" fn(Id, Sel) -> NSRect = unsafe { core::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn()) };
    #[cfg(not(target_arch = "x86_64"))]
    let f: unsafe extern "C" fn(Id, Sel) -> NSRect = unsafe { core::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(obj, sel) }
}

/// `[obj selector: rect]` answering an NSRect.
pub fn msg_rect_rect(obj: Id, sel: Sel, r: NSRect) -> NSRect {
    if obj.is_null() {
        return NSRect::default();
    }
    #[cfg(target_arch = "x86_64")]
    let f: unsafe extern "C" fn(Id, Sel, NSRect) -> NSRect = unsafe { core::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn()) };
    #[cfg(not(target_arch = "x86_64"))]
    let f: unsafe extern "C" fn(Id, Sel, NSRect) -> NSRect = unsafe { core::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(obj, sel, r) }
}

/// `[obj selector: rect toView/fromView: view]` answering an NSRect.
pub fn msg_rect_rect_id(obj: Id, sel: Sel, r: NSRect, other: Id) -> NSRect {
    if obj.is_null() {
        return NSRect::default();
    }
    #[cfg(target_arch = "x86_64")]
    let f: unsafe extern "C" fn(Id, Sel, NSRect, Id) -> NSRect = unsafe { core::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn()) };
    #[cfg(not(target_arch = "x86_64"))]
    let f: unsafe extern "C" fn(Id, Sel, NSRect, Id) -> NSRect = unsafe { core::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(obj, sel, r, other) }
}

// ---- objects ----

pub fn class(name: &CStr) -> Class {
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn class_of(obj: Id) -> Class {
    if obj.is_null() { null_mut() } else { unsafe { object_getClass(obj) } }
}

pub fn retain(o: Id) -> Id {
    if o.is_null() { o } else { unsafe { objc_retain(o) } }
}

pub fn release(o: Id) {
    if !o.is_null() {
        unsafe { objc_release(o) };
    }
}

pub fn autorelease(o: Id) -> Id {
    if o.is_null() { o } else { unsafe { objc_autorelease(o) } }
}

/// `[[Class alloc] init]`: owned.
pub fn new_object(name: &CStr) -> Obj {
    let a: Id = msg!(Id; class(name), "alloc");
    Obj(msg!(Id; a, "init"))
}

/// `[obj isKindOfClass: Class]`.
pub fn is_kind(obj: Id, name: &CStr) -> bool {
    !obj.is_null() && is(msg!(Bool; obj, "isKindOfClass:", class(name) => Class))
}

/// An object rdil holds a reference to: released when dropped.
#[derive(Debug)]
pub struct Obj(pub Id);

impl Obj {
    pub const NONE: Obj = Obj(null_mut());

    /// Holds an object it does not own (an autoreleased one) by retaining it.
    pub fn retain(o: Id) -> Obj {
        Obj(retain(o))
    }
    pub fn id(&self) -> Id {
        self.0
    }
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
}

impl Clone for Obj {
    fn clone(&self) -> Obj {
        Obj::retain(self.0)
    }
}

impl Drop for Obj {
    fn drop(&mut self) {
        release(self.0);
    }
}

/// An autorelease pool for the length of a scope.
pub struct Pool(*mut c_void);

impl Pool {
    pub fn new() -> Pool {
        Pool(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Default for Pool {
    fn default() -> Pool {
        Pool::new()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

// ---- strings ----

/// An NSString of `s`, autoreleased.
pub fn ns_string(s: &str) -> Id {
    let a: Id = msg!(Id; class(c"NSString"), "alloc");
    let o: Id = msg!(Id; a, "initWithBytes:length:encoding:", s.as_ptr().cast::<c_void>() => *const c_void, s.len() => usize, 4usize => usize);
    autorelease(o)
}

/// An NSString's text ("" for nil).
pub fn string_of(ns: Id) -> String {
    if ns.is_null() {
        return String::new();
    }
    let p: *const c_char = msg!(*const c_char; ns, "UTF8String");
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// The text of an NSString or of an NSAttributedString.
pub fn plain_string(o: Id) -> String {
    if is_kind(o, c"NSAttributedString") { string_of(msg!(Id; o, "string")) } else { string_of(o) }
}

/// The elements of an NSArray.
pub fn array_items(a: Id) -> Vec<Id> {
    if a.is_null() {
        return Vec::new();
    }
    let n: usize = msg!(usize; a, "count");
    (0..n).map(|i| msg!(Id; a, "objectAtIndex:", i => usize)).collect()
}

/// An NSArray of the objects, autoreleased.
pub fn ns_array(items: &[Id]) -> Id {
    msg!(Id; class(c"NSArray"), "arrayWithObjects:count:", items.as_ptr() => *const Id, items.len() => usize)
}

// ---- classes made here ----

/// A class being made: methods, ivars and protocols added, then registered.
pub struct ClassBuilder(Class);

impl ClassBuilder {
    /// None when a class of that name exists already (made by another copy of rdil in the
    /// process: the preview's reloaded worlds make theirs under new names).
    pub fn new(name: &CStr, superclass: &CStr) -> Option<ClassBuilder> {
        let sup = class(superclass);
        if sup.is_null() {
            return None;
        }
        let c = unsafe { objc_allocateClassPair(sup, name.as_ptr(), 0) };
        (!c.is_null()).then_some(ClassBuilder(c))
    }

    /// A class registered already, to add methods to (`class_addMethod` takes them at any
    /// time; ivars and protocols it does not).
    pub fn existing(cls: Class) -> ClassBuilder {
        ClassBuilder(cls)
    }

    /// A method: `imp` must be an `extern "C" fn(Id, Sel, ...)` of the types `types`
    /// encodes ("v@:@" is `-(void)x:(id)`).
    ///
    /// # Safety
    /// `imp`'s signature must match `types` and the selector's use by AppKit.
    pub unsafe fn add(&mut self, sel: Sel, imp: Imp, types: &CStr) {
        unsafe { class_addMethod(self.0, sel, imp, types.as_ptr()) };
    }

    /// A pointer-sized ivar named `name`: rdil's own slot.
    pub fn add_slot(&mut self, name: &CStr) {
        unsafe { class_addIvar(self.0, name.as_ptr(), 8, 3, c"Q".as_ptr()) };
    }

    pub fn add_protocol(&mut self, name: &CStr) {
        let p = unsafe { objc_getProtocol(name.as_ptr()) };
        if !p.is_null() {
            unsafe { class_addProtocol(self.0, p) };
        }
    }

    pub fn register(self) -> Class {
        unsafe { objc_registerClassPair(self.0) };
        self.0
    }
}

/// The byte offset of the slot ivar `name` of `cls`.
pub fn slot_offset(cls: Class, name: &CStr) -> isize {
    let iv = unsafe { class_getInstanceVariable(cls, name.as_ptr()) };
    if iv.is_null() { -1 } else { unsafe { ivar_getOffset(iv) } }
}

/// Reads an object's slot (its ivar at `offset`, from [`slot_offset`]).
pub fn slot_get(obj: Id, offset: isize) -> usize {
    if obj.is_null() || offset < 0 {
        return 0;
    }
    unsafe { obj.cast::<u8>().offset(offset).cast::<usize>().read_unaligned() }
}

/// Writes an object's slot.
pub fn slot_set(obj: Id, offset: isize, v: usize) {
    if obj.is_null() || offset < 0 {
        return;
    }
    unsafe { obj.cast::<u8>().offset(offset).cast::<usize>().write_unaligned(v) };
}

// ---- blocks ----

#[link(name = "System")]
unsafe extern "C" {
    static _NSConcreteGlobalBlock: [*const c_void; 32];
}

/// A block literal with no captures (`BLOCK_IS_GLOBAL`): what a callback needs when its
/// state is rdil's own, kept elsewhere. Never copied to the heap, never freed.
#[repr(C)]
pub struct GlobalBlock {
    /// written once on first use (an atomic, so the static is in writable memory)
    isa: AtomicPtr<c_void>,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
    descriptor: *const BlockDescriptor,
}

#[repr(C)]
pub struct BlockDescriptor {
    reserved: usize,
    size: usize,
    signature: *const c_char,
}

// SAFETY: a global block is immutable and points only at statics (its invoke function and
// its descriptor), as the compiler's own global blocks do.
unsafe impl Sync for GlobalBlock {}
// SAFETY: as above.
unsafe impl Sync for BlockDescriptor {}

const BLOCK_IS_GLOBAL: i32 = 1 << 28;
const BLOCK_HAS_SIGNATURE: i32 = 1 << 30;

impl GlobalBlock {
    /// A block calling `invoke(block, args...)`; `signature` is its type encoding ("v@?q").
    pub const fn new(invoke: *const c_void, descriptor: &'static BlockDescriptor) -> GlobalBlock {
        GlobalBlock { isa: AtomicPtr::new(null_mut()), flags: BLOCK_IS_GLOBAL | BLOCK_HAS_SIGNATURE, reserved: 0, invoke, descriptor }
    }

    /// The block as an object to pass: its isa filled in on first use (a static cannot name
    /// another crate's static's address).
    pub fn as_id(&'static self) -> Id {
        let isa = unsafe { (&raw const _NSConcreteGlobalBlock).cast::<c_void>() };
        self.isa.store(isa.cast_mut(), Ordering::Relaxed);
        core::ptr::from_ref(self).cast_mut().cast()
    }
}

impl BlockDescriptor {
    pub const fn new(signature: &'static CStr) -> BlockDescriptor {
        BlockDescriptor { reserved: 0, size: core::mem::size_of::<GlobalBlock>(), signature: signature.as_ptr() }
    }
}

/// The function a block calls (its `invoke`), to be transmuted to the block's signature
/// with the block as the first argument.
///
/// # Safety
/// `block` is a live block.
pub(crate) unsafe fn block_invoke(block: Id) -> *const c_void {
    #[repr(C)]
    struct Layout {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: *const c_void,
    }
    // SAFETY: per the contract; every block begins with this layout.
    unsafe { (*(block as *const Layout)).invoke }
}
