//! JNI, as rdil calls it (DIL's JNI in dil/support/dil_android.cpp and its neighbours): no
//! bindings crate, the function table as jni.h declares it (`jni_raw`, generated), and a
//! safe surface over it.
//!
//! - An [`Env`] is this thread's: [`Env::here`] attaches the thread to the VM when it is
//!   not attached yet and detaches it as the thread ends (a thread that ends attached takes
//!   the process down with it). That is DIL's `jni()` and `jni_thread()` in one.
//! - An [`Obj`] is a local reference, let go when dropped; a [`Global`] lives until dropped
//!   and crosses threads.
//! - Every call names the method and its signature, as DIL's do, and the arguments are
//!   checked against the signature before the call: a wrong kind or count is a panic here
//!   rather than undefined behaviour there.
//! - **No exception is left pending.** Each call that threw answers `None` (or `false`) with
//!   the exception cleared; an env made [`loud`](Env::loud) prints it to the log first.
//!
//! Text goes over as UTF-16 (`NewString`, `GetStringRegion`), not through `NewStringUTF`,
//! which speaks Java's modified UTF-8: an emoji handed to that one aborts a debuggable app.

use super::jni_raw::{JNIEnv, JNINativeInterface, JNINativeMethod, JavaVM, jmethodID, jobject, jvalue};
use core::ffi::{CStr, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

const JNI_VERSION_1_6: i32 = 0x0001_0006;

/// The VM lives as long as the process: kept apart from the activity, which does not.
static VM: AtomicPtr<JavaVM> = AtomicPtr::new(null_mut());

/// # Safety
/// `vm` is the process's Java VM (an ANativeActivity's, or JNI_OnLoad's).
pub unsafe fn set_vm(vm: *mut JavaVM) {
    VM.store(vm, Ordering::Release);
}

/// Detaches the thread it belongs to as that thread ends.
struct Detacher;
impl Drop for Detacher {
    fn drop(&mut self) {
        let vm = VM.load(Ordering::Acquire);
        if !vm.is_null() {
            // SAFETY: the VM is the process's; this thread attached itself (Env::here).
            unsafe { ((**vm).DetachCurrentThread)(vm) };
        }
    }
}

thread_local! {
    static ATTACHED: core::cell::OnceCell<Detacher> = const { core::cell::OnceCell::new() };
}

thread_local! {
    /// What the last call that threw on this thread threw.
    static THROWN: core::cell::RefCell<Option<Thrown>> = const { core::cell::RefCell::new(None) };
}

/// A Java exception, as text: "java.net.SocketTimeoutException" and its toString().
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thrown {
    pub type_name: String,
    pub message: String,
}

/// What the last call that threw on this thread threw, taken (None when nothing has since
/// the last take).
pub fn take_thrown() -> Option<Thrown> {
    THROWN.try_with(|c| c.borrow_mut().take()).ok().flatten()
}

/// This thread's JNI environment.
#[derive(Clone, Copy)]
pub struct Env {
    raw: *mut JNIEnv,
    loud: bool,
}

impl core::fmt::Debug for Env {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Env")
    }
}

/// Anything that names a Java object.
pub trait Ref {
    #[doc(hidden)]
    fn raw(&self) -> jobject;
}

/// A local reference, deleted when dropped. Not for keeping: see [`Global`].
pub struct Obj {
    env: Env,
    raw: jobject,
}

impl Ref for Obj {
    fn raw(&self) -> jobject {
        self.raw
    }
}

impl Drop for Obj {
    fn drop(&mut self) {
        // SAFETY: a live local reference of this thread's, deleted once.
        unsafe { (self.env.f().DeleteLocalRef)(self.env.raw, self.raw) };
    }
}

impl core::fmt::Debug for Obj {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Obj")
    }
}

/// A global reference: any thread's, until dropped.
pub struct Global(jobject);

// SAFETY: a JNI global reference is valid on every thread of the VM.
unsafe impl Send for Global {}
// SAFETY: as above; nothing is changed through it without an Env.
unsafe impl Sync for Global {}

impl Ref for Global {
    fn raw(&self) -> jobject {
        self.0
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        if let Some(env) = Env::here() {
            // SAFETY: a live global reference, deleted once.
            unsafe { (env.f().DeleteGlobalRef)(env.raw, self.0) };
        }
    }
}

impl core::fmt::Debug for Global {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Global")
    }
}

/// A reference someone else holds (the glue's activity).
pub(super) struct Borrowed(jobject);

impl Borrowed {
    /// # Safety
    /// `raw` is a live reference on this thread for as long as this is used.
    pub(super) unsafe fn new(raw: jobject) -> Borrowed {
        Borrowed(raw)
    }
}

impl Ref for Borrowed {
    fn raw(&self) -> jobject {
        self.0
    }
}

/// An argument of a call.
#[derive(Clone, Copy)]
pub enum Val<'a> {
    Z(bool),
    I(i32),
    J(i64),
    F(f32),
    L(&'a dyn Ref),
    Null,
}

impl core::fmt::Debug for Val<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(core::str::from_utf8(&[self.kind()]).unwrap_or("?"))
    }
}

impl Val<'_> {
    fn kind(&self) -> u8 {
        match self {
            Val::Z(_) => b'Z',
            Val::I(_) => b'I',
            Val::J(_) => b'J',
            Val::F(_) => b'F',
            Val::L(_) | Val::Null => b'L',
        }
    }
    fn value(&self) -> jvalue {
        match *self {
            Val::Z(v) => jvalue { z: v as u8 },
            Val::I(v) => jvalue { i: v },
            Val::J(v) => jvalue { j: v },
            Val::F(v) => jvalue { f: v },
            Val::L(o) => jvalue { l: o.raw() },
            Val::Null => jvalue { l: null_mut() },
        }
    }
}

/// The most arguments any call of rdil's has (DilWork.schedule: eleven).
const MAX_ARGS: usize = 16;

/// The kinds of a signature's parameters, an array or an object as 'L', and what it
/// returns: "(ILjava/lang/String;[I)V" is (I, L, L) and 'V'.
fn kinds(sig: &[u8]) -> ([u8; MAX_ARGS], usize, u8) {
    let mut out = [0u8; MAX_ARGS];
    let mut n = 0;
    let mut i = 1;
    let kind_at = |i: &mut usize| -> u8 {
        let first = sig[*i];
        while sig[*i] == b'[' {
            *i += 1;
        }
        if sig[*i] == b'L' {
            while sig[*i] != b';' {
                *i += 1;
            }
        }
        *i += 1;
        if first == b'[' { b'L' } else { first }
    };
    while sig[i] != b')' {
        out[n] = kind_at(&mut i);
        n += 1;
    }
    i += 1;
    let ret = kind_at(&mut i);
    (out, n, ret)
}

/// The arguments as jvalues, checked against the signature, which must return `ret`.
fn pack(sig: &CStr, ret: u8, args: &[Val<'_>]) -> [jvalue; MAX_ARGS] {
    let (want, n, r) = kinds(sig.to_bytes());
    let fits = r == ret && n == args.len() && args.iter().zip(&want).all(|(a, k)| a.kind() == *k);
    assert!(fits, "jni: the arguments do not fit the signature");
    let mut v = [jvalue { j: 0 }; MAX_ARGS];
    for (o, a) in v.iter_mut().zip(args) {
        *o = a.value();
    }
    v
}

impl Env {
    /// This thread's env, the thread attached to the VM if it is not yet. None before
    /// there is a VM.
    pub fn here() -> Option<Env> {
        let vm = VM.load(Ordering::Acquire);
        if vm.is_null() {
            return None;
        }
        // SAFETY: the process's VM; GetEnv and AttachCurrentThread write the env of the
        // calling thread or fail.
        unsafe {
            let mut e: *mut c_void = null_mut();
            if ((**vm).GetEnv)(vm, &mut e, JNI_VERSION_1_6) == 0 && !e.is_null() {
                return Some(Env { raw: e.cast(), loud: false });
            }
            let mut e: *mut JNIEnv = null_mut();
            if ((**vm).AttachCurrentThread)(vm, &mut e, null_mut()) != 0 || e.is_null() {
                return None;
            }
            // what runs when the thread ends. A thread already ending has no thread-locals
            // left to hold it: it is detached at once, and has no env
            if ATTACHED.try_with(|a| drop(a.set(Detacher))).is_err() {
                ((**vm).DetachCurrentThread)(vm);
                return None;
            }
            Some(Env { raw: e, loud: false })
        }
    }

    /// # Safety
    /// `raw` is the calling thread's env.
    pub(super) unsafe fn of(raw: *mut JNIEnv) -> Env {
        Env { raw, loud: false }
    }

    pub(super) fn raw_ptr(&self) -> *mut JNIEnv {
        self.raw
    }

    fn f(&self) -> &JNINativeInterface {
        // SAFETY: an env points at its function table for the life of the thread's attach.
        unsafe { &**self.raw }
    }

    /// The process's VM from this env, where nothing has named it yet: a library the
    /// system's Java loaded with no activity.
    pub fn adopt_vm(&self) {
        let mut vm: *mut JavaVM = null_mut();
        // SAFETY: one pointer of ours to write; the VM is the process's.
        if unsafe { (self.f().GetJavaVM)(self.raw, &mut vm) } == 0 && !vm.is_null() {
            let _ = VM.compare_exchange(null_mut(), vm, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// The same env, whose exceptions are printed to the log before they are cleared.
    pub fn loud(self) -> Env {
        Env { loud: true, ..self }
    }

    /// Whether the last call threw; the exception is cleared, its class name and text kept
    /// for [`take_thrown`].
    fn threw(&self) -> bool {
        // SAFETY: the thread's env; these three may be called with an exception pending.
        unsafe {
            if (self.f().ExceptionCheck)(self.raw) == 0 {
                return false;
            }
            if self.loud {
                (self.f().ExceptionDescribe)(self.raw);
            }
            let t = (self.f().ExceptionOccurred)(self.raw);
            (self.f().ExceptionClear)(self.raw);
            let what = self.describe(t);
            let _ = THROWN.try_with(|c| *c.borrow_mut() = Some(what));
            if !t.is_null() {
                (self.f().DeleteLocalRef)(self.raw, t);
            }
            true
        }
    }

    /// What a throwable is: its class's name and its toString(). Calls made here that
    /// throw are cleared and say nothing.
    ///
    /// # Safety
    /// `t` is null or a live local reference of this thread's; no exception is pending.
    unsafe fn describe(&self, t: jobject) -> Thrown {
        let mut out = Thrown::default();
        if t.is_null() {
            out.message = "a Java exception with nothing in it".into();
            return out;
        }
        let f = self.f();
        // SAFETY: (all below) live local references, NUL-terminated names and signatures of
        // methods java.lang has; each result is checked and each reference deleted once.
        let text = |o: jobject, cls: &CStr, name: &CStr| -> String {
            // SAFETY: live local references and NUL-terminated names of java.lang's; each
            // result checked, each reference deleted once.
            unsafe {
                let c = (f.FindClass)(self.raw, cls.as_ptr());
                if (f.ExceptionCheck)(self.raw) != 0 || c.is_null() {
                    (f.ExceptionClear)(self.raw);
                    return String::new();
                }
                let m = (f.GetMethodID)(self.raw, c, name.as_ptr(), c"()Ljava/lang/String;".as_ptr());
                let mut out = String::new();
                if (f.ExceptionCheck)(self.raw) == 0 && !m.is_null() {
                    let s = (f.CallObjectMethodA)(self.raw, o, m, core::ptr::null());
                    if (f.ExceptionCheck)(self.raw) == 0 && !s.is_null() {
                        let n = (f.GetStringLength)(self.raw, s).max(0);
                        let mut u = vec![0u16; n as usize];
                        (f.GetStringRegion)(self.raw, s, 0, n, u.as_mut_ptr());
                        out = String::from_utf16_lossy(&u);
                    }
                    if !s.is_null() {
                        (f.DeleteLocalRef)(self.raw, s);
                    }
                }
                (f.ExceptionClear)(self.raw);
                (f.DeleteLocalRef)(self.raw, c);
                out
            }
        };
        out.message = text(t, c"java/lang/Object", c"toString");
        // SAFETY: as above.
        let cls = unsafe { (f.GetObjectClass)(self.raw, t) };
        if !cls.is_null() {
            out.type_name = text(cls, c"java/lang/Class", c"getName");
            // SAFETY: a local reference just made.
            unsafe { (f.DeleteLocalRef)(self.raw, cls) };
        }
        if out.message.is_empty() {
            out.message = if out.type_name.is_empty() { "a Java exception".into() } else { out.type_name.clone() };
        }
        out
    }

    /// Whether `o` is an instance of `cls`.
    pub fn is_instance_of(&self, o: &dyn Ref, cls: &dyn Ref) -> bool {
        if o.raw().is_null() {
            return false;
        }
        // SAFETY: live references.
        unsafe { (self.f().IsInstanceOf)(self.raw, o.raw(), cls.raw()) != 0 }
    }

    /// A static object field (`Proxy.Type.HTTP`): `sig` is its class ("Ljava/net/Proxy$Type;").
    pub fn s_get_obj(&self, cls: &dyn Ref, name: &CStr, sig: &CStr) -> Option<Obj> {
        // SAFETY: a live class and NUL-terminated names; the field read is the object found.
        unsafe {
            let f = (self.f().GetStaticFieldID)(self.raw, cls.raw(), name.as_ptr(), sig.as_ptr());
            if self.threw() || f.is_null() {
                return None;
            }
            self.take((self.f().GetStaticObjectField)(self.raw, cls.raw(), f))
        }
    }

    /// The first `n` bytes of a byte[] into `buf` (n at most its length); false when it threw.
    pub fn read_region(&self, a: &dyn Ref, buf: &mut [u8], n: usize) -> bool {
        let n = n.min(buf.len()).min(self.array_len(a).max(0) as usize);
        // SAFETY: the region is within the array and `buf` has room for it.
        unsafe { (self.f().GetByteArrayRegion)(self.raw, a.raw(), 0, n as i32, buf.as_mut_ptr().cast()) };
        !self.threw()
    }

    /// `data` into the start of a byte[] (as much as fits); false when it threw.
    pub fn write_region(&self, a: &dyn Ref, data: &[u8]) -> bool {
        let n = data.len().min(self.array_len(a).max(0) as usize);
        // SAFETY: the region is within the array and `data` holds that many bytes.
        unsafe { (self.f().SetByteArrayRegion)(self.raw, a.raw(), 0, n as i32, data.as_ptr().cast()) };
        !self.threw()
    }

    /// A local reference the VM handed out, unless it threw or is null.
    fn take(&self, raw: jobject) -> Option<Obj> {
        if self.threw() || raw.is_null() { None } else { Some(Obj { env: *self, raw }) }
    }

    // ---- classes and references ----

    /// A framework class ("android/net/Uri"). Not one of the app's own: a thread the VM
    /// did not start sees the framework's class loader alone.
    pub fn class(&self, name: &CStr) -> Option<Obj> {
        // SAFETY: a NUL-terminated name.
        let c = unsafe { (self.f().FindClass)(self.raw, name.as_ptr()) };
        self.take(c)
    }

    pub fn class_of(&self, o: &dyn Ref) -> Option<Obj> {
        if o.raw().is_null() {
            return None;
        }
        // SAFETY: a live reference.
        let c = unsafe { (self.f().GetObjectClass)(self.raw, o.raw()) };
        self.take(c)
    }

    pub fn global(&self, o: &dyn Ref) -> Option<Global> {
        // SAFETY: a live reference; a null one answers null.
        let g = unsafe { (self.f().NewGlobalRef)(self.raw, o.raw()) };
        if self.threw() || g.is_null() { None } else { Some(Global(g)) }
    }

    /// A local reference of this thread's to what `o` names.
    pub fn local(&self, o: &dyn Ref) -> Option<Obj> {
        // SAFETY: a live reference.
        let l = unsafe { (self.f().NewLocalRef)(self.raw, o.raw()) };
        self.take(l)
    }

    fn method(&self, cls: &dyn Ref, is_static: bool, name: &CStr, sig: &CStr) -> Option<jmethodID> {
        let get = if is_static { self.f().GetStaticMethodID } else { self.f().GetMethodID };
        // SAFETY: a live class and NUL-terminated names.
        let m = unsafe { get(self.raw, cls.raw(), name.as_ptr(), sig.as_ptr()) };
        if self.threw() || m.is_null() { None } else { Some(m) }
    }

    /// Whether the class has a static method of that name and signature.
    pub fn has_static(&self, cls: &dyn Ref, name: &CStr, sig: &CStr) -> bool {
        self.method(cls, true, name, sig).is_some()
    }

    // ---- calls ----

    /// `new Class(args)`.
    pub fn new_object(&self, cls: &dyn Ref, sig: &CStr, args: &[Val<'_>]) -> Option<Obj> {
        let a = pack(sig, b'V', args);
        let m = self.method(cls, false, c"<init>", sig)?;
        // SAFETY: the constructor the signature names; the arguments fit it (pack).
        let o = unsafe { (self.f().NewObjectA)(self.raw, cls.raw(), m, a.as_ptr()) };
        self.take(o)
    }

    /// A method answering an object; None for null too.
    pub fn obj(&self, this: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<Obj> {
        let (m, a) = self.prepare(this, name, sig, b'L', args)?;
        // SAFETY: `this` has the method; the arguments and the return fit the signature.
        let o = unsafe { (self.f().CallObjectMethodA)(self.raw, this.raw(), m, a.as_ptr()) };
        self.take(o)
    }

    /// A void method: whether it ran without throwing.
    pub fn void(&self, this: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> bool {
        let Some((m, a)) = self.prepare(this, name, sig, b'V', args) else { return false };
        // SAFETY: as in obj().
        unsafe { (self.f().CallVoidMethodA)(self.raw, this.raw(), m, a.as_ptr()) };
        !self.threw()
    }

    pub fn int(&self, this: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<i32> {
        let (m, a) = self.prepare(this, name, sig, b'I', args)?;
        // SAFETY: as in obj().
        let v = unsafe { (self.f().CallIntMethodA)(self.raw, this.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v)
    }

    pub fn long(&self, this: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<i64> {
        let (m, a) = self.prepare(this, name, sig, b'J', args)?;
        // SAFETY: as in obj().
        let v = unsafe { (self.f().CallLongMethodA)(self.raw, this.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v)
    }

    pub fn boolean(&self, this: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<bool> {
        let (m, a) = self.prepare(this, name, sig, b'Z', args)?;
        // SAFETY: as in obj().
        let v = unsafe { (self.f().CallBooleanMethodA)(self.raw, this.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v != 0)
    }

    /// A method answering a String, as text.
    pub fn string(&self, this: &dyn Ref, name: &CStr, args: &[Val<'_>]) -> Option<String> {
        debug_assert!(args.is_empty());
        self.obj(this, name, c"()Ljava/lang/String;", args).map(|s| self.text(&s))
    }

    /// A File-answering method's path.
    pub fn path(&self, file: &dyn Ref) -> Option<String> {
        self.string(file, c"getAbsolutePath", &[])
    }

    fn prepare(&self, this: &dyn Ref, name: &CStr, sig: &CStr, ret: u8, args: &[Val<'_>]) -> Option<(jmethodID, [jvalue; MAX_ARGS])> {
        let a = pack(sig, ret, args);
        let cls = self.class_of(this)?;
        Some((self.method(&cls, false, name, sig)?, a))
    }

    pub fn s_obj(&self, cls: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<Obj> {
        let a = pack(sig, b'L', args);
        let m = self.method(cls, true, name, sig)?;
        // SAFETY: a static method of the class; the arguments fit its signature.
        let o = unsafe { (self.f().CallStaticObjectMethodA)(self.raw, cls.raw(), m, a.as_ptr()) };
        self.take(o)
    }

    pub fn s_void(&self, cls: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> bool {
        let a = pack(sig, b'V', args);
        let Some(m) = self.method(cls, true, name, sig) else { return false };
        // SAFETY: as in s_obj().
        unsafe { (self.f().CallStaticVoidMethodA)(self.raw, cls.raw(), m, a.as_ptr()) };
        !self.threw()
    }

    pub fn s_int(&self, cls: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<i32> {
        let a = pack(sig, b'I', args);
        let m = self.method(cls, true, name, sig)?;
        // SAFETY: as in s_obj().
        let v = unsafe { (self.f().CallStaticIntMethodA)(self.raw, cls.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v)
    }

    pub fn s_long(&self, cls: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<i64> {
        let a = pack(sig, b'J', args);
        let m = self.method(cls, true, name, sig)?;
        // SAFETY: as in s_obj().
        let v = unsafe { (self.f().CallStaticLongMethodA)(self.raw, cls.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v)
    }

    pub fn s_boolean(&self, cls: &dyn Ref, name: &CStr, sig: &CStr, args: &[Val<'_>]) -> Option<bool> {
        let a = pack(sig, b'Z', args);
        let m = self.method(cls, true, name, sig)?;
        // SAFETY: as in s_obj().
        let v = unsafe { (self.f().CallStaticBooleanMethodA)(self.raw, cls.raw(), m, a.as_ptr()) };
        (!self.threw()).then_some(v != 0)
    }

    // ---- fields ----

    fn field(&self, this: &dyn Ref, name: &CStr, sig: &CStr) -> Option<super::jni_raw::jfieldID> {
        let cls = self.class_of(this)?;
        // SAFETY: a live class and NUL-terminated names.
        let f = unsafe { (self.f().GetFieldID)(self.raw, cls.raw, name.as_ptr(), sig.as_ptr()) };
        if self.threw() || f.is_null() { None } else { Some(f) }
    }

    pub fn get_int(&self, this: &dyn Ref, name: &CStr) -> Option<i32> {
        let f = self.field(this, name, c"I")?;
        // SAFETY: an int field of the object's class.
        Some(unsafe { (self.f().GetIntField)(self.raw, this.raw(), f) })
    }

    pub fn get_float(&self, this: &dyn Ref, name: &CStr) -> Option<f32> {
        let f = self.field(this, name, c"F")?;
        // SAFETY: a float field of the object's class.
        Some(unsafe { (self.f().GetFloatField)(self.raw, this.raw(), f) })
    }

    pub fn set_int(&self, this: &dyn Ref, name: &CStr, v: i32) -> bool {
        let Some(f) = self.field(this, name, c"I") else { return false };
        // SAFETY: an int field of the object's class.
        unsafe { (self.f().SetIntField)(self.raw, this.raw(), f, v) };
        !self.threw()
    }

    /// An object field of the class `sig` names ("Ljava/lang/String;").
    pub fn get_obj(&self, this: &dyn Ref, name: &CStr, sig: &CStr) -> Option<Obj> {
        assert!(matches!(sig.to_bytes().first(), Some(b'L' | b'[')), "jni: not an object field");
        let f = self.field(this, name, sig)?;
        // SAFETY: an object field of the object's class.
        let o = unsafe { (self.f().GetObjectField)(self.raw, this.raw(), f) };
        self.take(o)
    }

    pub fn s_get_int(&self, cls: &dyn Ref, name: &CStr) -> Option<i32> {
        // SAFETY: a live class and NUL-terminated names; the field read is the int found.
        unsafe {
            let f = (self.f().GetStaticFieldID)(self.raw, cls.raw(), name.as_ptr(), c"I".as_ptr());
            if self.threw() || f.is_null() {
                return None;
            }
            Some((self.f().GetStaticIntField)(self.raw, cls.raw(), f))
        }
    }

    pub fn s_set_boolean(&self, cls: &dyn Ref, name: &CStr, v: bool) -> bool {
        // SAFETY: as in s_get_int(), a boolean field.
        unsafe {
            let f = (self.f().GetStaticFieldID)(self.raw, cls.raw(), name.as_ptr(), c"Z".as_ptr());
            if self.threw() || f.is_null() {
                return false;
            }
            (self.f().SetStaticBooleanField)(self.raw, cls.raw(), f, v as u8);
            !self.threw()
        }
    }

    // ---- text and arrays ----

    /// A java.lang.String of the text.
    pub fn jstring(&self, s: &str) -> Option<Obj> {
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: `u`'s own length.
        let o = unsafe { (self.f().NewString)(self.raw, u.as_ptr(), u.len() as i32) };
        self.take(o)
    }

    /// The memory of a direct java.nio.ByteBuffer (null for any other object). It stays
    /// where it is while the buffer is reachable from Java.
    pub fn direct_buffer(&self, b: &dyn Ref) -> *mut u8 {
        if b.raw().is_null() {
            return null_mut();
        }
        // SAFETY: a live object; the VM answers null for one that is not a direct buffer.
        unsafe { (self.f().GetDirectBufferAddress)(self.raw, b.raw()).cast() }
    }

    /// A String's UTF-16 units.
    pub fn utf16(&self, s: &dyn Ref) -> Vec<u16> {
        if s.raw().is_null() {
            return Vec::new();
        }
        // SAFETY: a live String; the region read is its whole length, into room for it.
        unsafe {
            let n = (self.f().GetStringLength)(self.raw, s.raw()).max(0);
            let mut u = vec![0u16; n as usize];
            (self.f().GetStringRegion)(self.raw, s.raw(), 0, n, u.as_mut_ptr());
            if self.threw() { Vec::new() } else { u }
        }
    }

    /// A String as text; an unpaired surrogate is U+FFFD.
    pub fn text(&self, s: &dyn Ref) -> String {
        String::from_utf16_lossy(&self.utf16(s))
    }

    /// A CharSequence (or anything) as text, through its toString().
    pub fn text_of(&self, o: &dyn Ref) -> String {
        self.string(o, c"toString", &[]).unwrap_or_default()
    }

    /// A String[] of the texts.
    pub fn strings(&self, v: &[impl AsRef<str>]) -> Option<Obj> {
        let cls = self.class(c"java/lang/String")?;
        // SAFETY: a live class, a length and a null first element.
        let a = unsafe { (self.f().NewObjectArray)(self.raw, v.len() as i32, cls.raw, null_mut()) };
        let a = self.take(a)?;
        for (i, s) in v.iter().enumerate() {
            let s = self.jstring(s.as_ref())?;
            // SAFETY: an index within the array just made; a String into a String[].
            unsafe { (self.f().SetObjectArrayElement)(self.raw, a.raw, i as i32, s.raw) };
            if self.threw() {
                return None;
            }
        }
        Some(a)
    }

    pub fn array_len(&self, a: &dyn Ref) -> i32 {
        // SAFETY: a live array.
        unsafe { (self.f().GetArrayLength)(self.raw, a.raw()) }
    }

    /// An element of an Object[].
    pub fn element(&self, a: &dyn Ref, i: i32) -> Option<Obj> {
        // SAFETY: a live Object[]; an index out of it throws, which take() clears.
        let o = unsafe { (self.f().GetObjectArrayElement)(self.raw, a.raw(), i) };
        self.take(o)
    }

    /// A byte[] of zeros, for Java to fill.
    pub fn zeroed_bytes(&self, n: usize) -> Option<Obj> {
        // SAFETY: a new array of that length; an exception is taken away by take().
        unsafe { self.take((self.f().NewByteArray)(self.raw, n as i32)) }
    }

    pub fn bytes(&self, v: &[u8]) -> Option<Obj> {
        // SAFETY: an array of the slice's length, filled from the slice.
        unsafe {
            let a = self.take((self.f().NewByteArray)(self.raw, v.len() as i32))?;
            (self.f().SetByteArrayRegion)(self.raw, a.raw, 0, v.len() as i32, v.as_ptr().cast());
            (!self.threw()).then_some(a)
        }
    }

    /// A byte[]'s bytes, at most `most` of them.
    pub fn read_bytes(&self, a: &dyn Ref, most: usize) -> Vec<u8> {
        let n = (self.array_len(a).max(0) as usize).min(most);
        let mut v = vec![0u8; n];
        // SAFETY: the region is within the array and `v` has room for it.
        unsafe { (self.f().GetByteArrayRegion)(self.raw, a.raw(), 0, n as i32, v.as_mut_ptr().cast()) };
        if self.threw() { Vec::new() } else { v }
    }

    pub fn ints(&self, v: &[i32]) -> Option<Obj> {
        // SAFETY: an array of the slice's length, filled from the slice.
        unsafe {
            let a = self.take((self.f().NewIntArray)(self.raw, v.len() as i32))?;
            (self.f().SetIntArrayRegion)(self.raw, a.raw, 0, v.len() as i32, v.as_ptr());
            (!self.threw()).then_some(a)
        }
    }

    /// An int[]'s values.
    pub fn read_ints(&self, a: &dyn Ref) -> Vec<i32> {
        let n = self.array_len(a).max(0) as usize;
        let mut out = vec![0i32; n];
        // SAFETY: a live int[] of `n` elements, copied into a buffer of that size.
        unsafe { (self.f().GetIntArrayRegion)(self.raw, a.raw(), 0, n as i32, out.as_mut_ptr()) };
        if self.threw() { Vec::new() } else { out }
    }

    /// A long[]'s values.
    pub fn read_longs(&self, a: &dyn Ref) -> Vec<i64> {
        let n = self.array_len(a).max(0) as usize;
        let mut out = vec![0i64; n];
        // SAFETY: a live long[] of `n` elements, copied into a buffer of that size.
        unsafe { (self.f().GetLongArrayRegion)(self.raw, a.raw(), 0, n as i32, out.as_mut_ptr()) };
        if self.threw() { Vec::new() } else { out }
    }

    pub fn longs(&self, v: &[i64]) -> Option<Obj> {
        // SAFETY: an array of the slice's length, filled from the slice.
        unsafe {
            let a = self.take((self.f().NewLongArray)(self.raw, v.len() as i32))?;
            (self.f().SetLongArrayRegion)(self.raw, a.raw, 0, v.len() as i32, v.as_ptr());
            (!self.threw()).then_some(a)
        }
    }

    // ---- pictures ----

    /// An ARGB_8888 Bitmap's pixels as RGBA, read through jnigraphics (a photo is never an
    /// int[] on the Java heap): straight colour, divided out when the bitmap holds it
    /// premultiplied. None when it is of another kind or its pixels cannot be locked.
    pub fn bitmap_rgba(&self, bmp: &dyn Ref) -> Option<(Vec<u8>, usize, usize)> {
        #[repr(C)]
        #[derive(Default)]
        struct Info {
            width: u32,
            height: u32,
            stride: u32,
            format: i32,
            flags: u32,
        }
        const RGBA_8888: i32 = 1;
        const UNPREMUL: u32 = 2;
        type GetInfo = unsafe extern "C" fn(*mut JNIEnv, jobject, *mut Info) -> i32;
        type Lock = unsafe extern "C" fn(*mut JNIEnv, jobject, *mut *mut c_void) -> i32;
        type Unlock = unsafe extern "C" fn(*mut JNIEnv, jobject) -> i32;
        let f = |name| super::ndk::library_symbol(c"libjnigraphics.so", name);
        let (info_f, lock_f, unlock_f) = (f(c"AndroidBitmap_getInfo")?, f(c"AndroidBitmap_lockPixels")?, f(c"AndroidBitmap_unlockPixels")?);
        // SAFETY: the NDK's three functions with their signatures; a live Bitmap; the pixels
        // are `height` rows `stride` apart, read only between the lock and the unlock.
        let (mut out, w, h, flags) = unsafe {
            let info_f = core::mem::transmute::<*mut c_void, GetInfo>(info_f);
            let lock_f = core::mem::transmute::<*mut c_void, Lock>(lock_f);
            let unlock_f = core::mem::transmute::<*mut c_void, Unlock>(unlock_f);
            let mut i = Info::default();
            if info_f(self.raw, bmp.raw(), &mut i) != 0 || i.format != RGBA_8888 || i.width == 0 || i.height == 0 {
                return None;
            }
            let (w, h, stride) = (i.width as usize, i.height as usize, i.stride as usize);
            let mut px: *mut c_void = null_mut();
            if stride < w * 4 || lock_f(self.raw, bmp.raw(), &mut px) != 0 || px.is_null() {
                return None;
            }
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                out.extend_from_slice(core::slice::from_raw_parts(px.cast::<u8>().add(y * stride), w * 4));
            }
            unlock_f(self.raw, bmp.raw());
            (out, w, h, i.flags)
        };
        if flags & UNPREMUL == 0 {
            for p in out.as_chunks_mut::<4>().0 {
                let a = u32::from(p[3]);
                if a != 0 && a != 255 {
                    for c in &mut p[..3] {
                        *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
        Some((out, w, h))
    }

    // ---- classes out of a dex of ours ----

    /// The class of that name ("dil.DilInputView") in a dex that lives as long as the
    /// process, whose parent is the context's class loader. From memory on API 26 and
    /// later; before it, from a read-only file in the code cache (`file`, one name a
    /// class, so two threads loading two never write the same one).
    pub fn dex_class(&self, context: &dyn Ref, sdk: i32, dex: &'static [u8], name: &str, file: &str) -> Option<Obj> {
        let e = self.loud();
        let parent = e.obj(context, c"getClassLoader", c"()Ljava/lang/ClassLoader;", &[])?;
        let loader = if sdk >= 26 {
            // SAFETY: the bytes are 'static and the loader only reads them.
            let buf = e.take(unsafe { (e.f().NewDirectByteBuffer)(e.raw, dex.as_ptr().cast_mut().cast(), dex.len() as i64) })?;
            let cls = e.class(c"dalvik/system/InMemoryDexClassLoader")?;
            e.new_object(&cls, c"(Ljava/nio/ByteBuffer;Ljava/lang/ClassLoader;)V", &[Val::L(&buf), Val::L(&parent)])?
        } else {
            // API 24 and 25 load dex only from a file: read-only, as later Androids insist
            let dir = e.obj(context, c"getCodeCacheDir", c"()Ljava/io/File;", &[])?;
            let dir = e.path(&dir)?;
            let path = format!("{dir}/{file}");
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, dex).ok()?;
            let mut perm = std::fs::metadata(&path).ok()?.permissions();
            perm.set_readonly(true);
            let _ = std::fs::set_permissions(&path, perm);
            let cls = e.class(c"dalvik/system/DexClassLoader")?;
            let (jpath, jdir) = (e.jstring(&path)?, e.jstring(&dir)?);
            e.new_object(&cls, c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/ClassLoader;)V", &[Val::L(&jpath), Val::L(&jdir), Val::Null, Val::L(&parent)])?
        };
        e.load_class(&loader, name)
    }

    /// `loader.loadClass(name)`; None (the exception cleared) when it has none.
    pub fn load_class(&self, loader: &dyn Ref, name: &str) -> Option<Obj> {
        let n = self.jstring(name)?;
        self.obj(loader, c"loadClass", c"(Ljava/lang/String;)Ljava/lang/Class;", &[Val::L(&n)])
    }

    /// The natives of a class: whether the VM took them all.
    pub fn register(&self, cls: &dyn Ref, natives: &[Native]) -> bool {
        let raw: Vec<JNINativeMethod> = natives.iter().map(|n| JNINativeMethod { name: n.name.as_ptr(), signature: n.sig.as_ptr(), fn_ptr: n.f }).collect();
        // SAFETY: each entry is a function whose parameters Native::new checked against its
        // signature.
        let r = unsafe { (self.f().RegisterNatives)(self.raw, cls.raw(), raw.as_ptr(), raw.len() as i32) };
        !self.threw() && r == 0
    }
}

// ---- functions Java calls ----------------------------------------------------------------

/// The env a native function is handed. Only the VM makes one.
#[repr(transparent)]
pub struct NativeEnv(*mut JNIEnv);

impl NativeEnv {
    pub fn env(&self) -> Env {
        Env { raw: self.0, loud: false }
    }
}

impl core::fmt::Debug for NativeEnv {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("NativeEnv")
    }
}

/// An object a native function is handed (the class, a String...): the VM's to let go of.
#[repr(transparent)]
pub struct Arg(jobject);

impl Arg {
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
}

impl Ref for Arg {
    fn raw(&self) -> jobject {
        self.0
    }
}

impl core::fmt::Debug for Arg {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Arg")
    }
}

/// A parameter type of a native function.
pub trait NativeArg {
    const KIND: u8;
}
impl NativeArg for i32 {
    const KIND: u8 = b'I';
}
impl NativeArg for i64 {
    const KIND: u8 = b'J';
}
impl NativeArg for f32 {
    const KIND: u8 = b'F';
}
/// jboolean
impl NativeArg for u8 {
    const KIND: u8 = b'Z';
}
impl NativeArg for Arg {
    const KIND: u8 = b'L';
}

/// `extern "system" fn(NativeEnv, Arg, ...)`: a static native method returning nothing, or
/// an int (a JobService's run answers one).
pub trait NativeFn: Copy {
    const KINDS: &'static [u8];
    /// what it returns: 'V' or 'I'
    const RET: u8;
    fn ptr(self) -> *const c_void;
}

macro_rules! native_fns {
    ($(($($t:ident),*))*) => {
        $(impl<$($t: NativeArg),*> NativeFn for extern "system" fn(NativeEnv, Arg $(, $t)*) {
            const KINDS: &'static [u8] = &[$($t::KIND),*];
            const RET: u8 = b'V';
            fn ptr(self) -> *const c_void {
                self as *const c_void
            }
        }
        impl<$($t: NativeArg),*> NativeFn for extern "system" fn(NativeEnv, Arg $(, $t)*) -> i32 {
            const KINDS: &'static [u8] = &[$($t::KIND),*];
            const RET: u8 = b'I';
            fn ptr(self) -> *const c_void {
                self as *const c_void
            }
        })*
    };
}
native_fns! { () (A) (A, B) (A, B, C) (A, B, C, D) (A, B, C, D, E) (A, B, C, D, E, F) (A, B, C, D, E, F, G) (A, B, C, D, E, F, G, H) }

/// A native method: its Java name, signature and function.
pub struct Native {
    name: &'static CStr,
    sig: &'static CStr,
    f: *const c_void,
}

impl Native {
    /// Panics when the function's parameters are not the signature's.
    pub fn new<F: NativeFn>(name: &'static CStr, sig: &'static CStr, f: F) -> Native {
        let (want, n, ret) = kinds(sig.to_bytes());
        assert!(ret == F::RET && want[..n] == *F::KINDS, "jni: the native does not fit its signature");
        Native { name, sig, f: f.ptr() }
    }
}

impl core::fmt::Debug for Native {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Native").field("name", &self.name).field("sig", &self.sig).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        let k = |s: &str| {
            let (a, n, r) = kinds(s.as_bytes());
            (String::from_utf8(a[..n].to_vec()).unwrap(), r as char)
        };
        assert_eq!(k("()V"), (String::new(), 'V'));
        assert_eq!(k("(ILjava/lang/String;IIII)V"), ("ILIIII".into(), 'V'));
        assert_eq!(k("([I[Ljava/lang/String;Z)Ljava/lang/Object;"), ("LLZ".into(), 'L'));
        assert_eq!(k("([JI)[[I"), ("LI".into(), 'L'));
    }
}
