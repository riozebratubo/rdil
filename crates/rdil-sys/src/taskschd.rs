//! Task Scheduler 2.0 and BITS through COM (DIL's dil_work_win32.cpp): what rdil-work and
//! rdil-alarm register and ask. Slot numbers from the SDK's taskschd.h and bits*.h
//! (tools/winrt/iface.py); a property's get/put are slots of their own after IDispatch's 7.

use crate::com::{Com, Guid, Hresult, Obj, SLOT_QUERY, slot};
use core::ffi::c_void;
use core::ptr::null_mut;

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(s: *const u16) -> *mut u16;
    fn SysFreeString(s: *mut u16);
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoCreateInstance(clsid: *const Guid, outer: Obj, ctx: u32, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn CoTaskMemFree(p: *mut c_void);
}

/// A BSTR for the length of one call.
struct Bstr(*mut u16);

impl Bstr {
    fn new(s: &str) -> Bstr {
        let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated string, copied.
        Bstr(unsafe { SysAllocString(w.as_ptr()) })
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        // SAFETY: the BSTR this made, freed once (SysFreeString takes null).
        unsafe { SysFreeString(self.0) };
    }
}

/// A BSTR handed back by a call, as text, freed.
fn take_bstr(p: *mut u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a BSTR's length is the u32 before it, in bytes.
    let s = unsafe {
        let n = *(p as *const u32).sub(1) as usize / 2;
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    };
    // SAFETY: freed once.
    unsafe { SysFreeString(p) };
    s
}

/// VARIANT, by value: VT_EMPTY is all zeros.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Variant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: [u64; 2],
}

const VARIANT_TRUE: i16 = -1;
const VARIANT_FALSE: i16 = 0;

fn vbool(b: bool) -> i16 {
    if b { VARIANT_TRUE } else { VARIANT_FALSE }
}

fn init_com() {
    // SAFETY: a plain call; COINIT_MULTITHREADED is 0 (or the thread's own already).
    let _ = unsafe { CoInitializeEx(null_mut(), 0) };
}

fn get(c: &Com, i: usize) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: the caller names a property getter writing one interface.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(c.0, i)(c.0, &mut out) };
    Com::made(hr, out).ok()
}

fn put_str(c: &Com, i: usize, s: &str) -> bool {
    let b = Bstr::new(s);
    // SAFETY: the caller names a slot taking one BSTR.
    unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16) -> Hresult>(c.0, i)(c.0, b.0) >= 0 }
}

fn put_bool(c: &Com, i: usize, v: bool) {
    // SAFETY: the caller names a slot taking one VARIANT_BOOL.
    unsafe { slot::<unsafe extern "system" fn(Obj, i16) -> Hresult>(c.0, i)(c.0, vbool(v)) };
}

fn put_int(c: &Com, i: usize, v: i32) {
    // SAFETY: the caller names a slot taking one 32-bit value (an int or an enum).
    unsafe { slot::<unsafe extern "system" fn(Obj, i32) -> Hresult>(c.0, i)(c.0, v) };
}

fn query(c: &Com, iid: &Guid) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: IUnknown::QueryInterface on a live object.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(c.0, SLOT_QUERY)(c.0, iid, &mut out) };
    Com::made(hr, out).ok()
}

const fn g(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    Guid(a, b, c, d)
}

const CLSID_TASK_SCHEDULER: Guid = g(0x0f87369f, 0xa4e5, 0x4cfc, [0xbd, 0x3e, 0x73, 0xe6, 0x15, 0x45, 0x72, 0xdd]);
const IID_TASK_SERVICE: Guid = g(0x2faba4c7, 0x4da9, 0x4013, [0x96, 0x97, 0x20, 0xcc, 0x3f, 0xd4, 0x0f, 0x85]);
const IID_EXEC_ACTION: Guid = g(0x4c3d624d, 0xfd6b, 0x49a3, [0xb9, 0xb7, 0x09, 0xcb, 0x3c, 0xd3, 0xf0, 0x47]);

const TASK_TRIGGER_TIME: i32 = 1;
const TASK_ACTION_EXEC: i32 = 0;
const TASK_CREATE_OR_UPDATE: i32 = 6;
const TASK_LOGON_INTERACTIVE_TOKEN: i32 = 3;
const TASK_RUNLEVEL_LUA: i32 = 0;
const TASK_INSTANCES_IGNORE_NEW: i32 = 2;

/// A task as Task Scheduler takes it: the exe with `args`, once at `start` (local time,
/// "2026-09-30T14:05:00") or every `period_minutes` after it.
#[derive(Clone, Debug, Default)]
pub struct ExecTask {
    /// `\<folder>\<name>`'s folder: "\\DIL\\<app id>"
    pub folder: String,
    pub name: String,
    pub exe: String,
    pub args: String,
    pub description: String,
    pub start: String,
    pub period_minutes: i64,
    pub charging: bool,
    pub network: bool,
    pub idle: bool,
    /// wake the machine for it (an alarm clock's)
    pub wake: bool,
    /// no execution time limit
    pub unlimited: bool,
    /// its time is already here: started at once as well
    pub run_now: bool,
}

/// The Task Scheduler service, connected.
pub struct Scheduler(Com);

impl Scheduler {
    pub fn connect() -> Option<Scheduler> {
        init_com();
        let mut out = null_mut();
        // SAFETY: CoCreateInstance writes one reference of the IID or nothing.
        let hr = unsafe { CoCreateInstance(&CLSID_TASK_SCHEDULER, null_mut(), 1, &IID_TASK_SERVICE, &mut out) };
        let svc = Com::made(hr, out).ok()?;
        let none = Variant::default();
        // SAFETY: ITaskService::Connect (slot 10): four VARIANTs by value.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Variant, Variant, Variant, Variant) -> Hresult>(svc.0, 10)(svc.0, none, none, none, none) };
        (hr >= 0).then_some(Scheduler(svc))
    }

    fn folder_of(&self, on: &Com, path: &str, i: usize) -> Option<Com> {
        let b = Bstr::new(path);
        let mut out = null_mut();
        // SAFETY: GetFolder (ITaskService slot 7, ITaskFolder slot 9): a BSTR in, a folder out.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, *mut Obj) -> Hresult>(on.0, i)(on.0, b.0, &mut out) };
        Com::made(hr, out).ok()
    }

    /// A folder by its path ("\\DIL\\app"), made (each level) when `create` says so.
    fn folder(&self, path: &str, create: bool) -> Option<Com> {
        if let Some(f) = self.folder_of(&self.0, path, 7) {
            return Some(f);
        }
        if !create {
            return None;
        }
        let mut at = self.folder_of(&self.0, "\\", 7)?;
        let mut so_far = String::new();
        for part in path.split('\\').filter(|p| !p.is_empty()) {
            so_far = format!("{so_far}\\{part}");
            if let Some(f) = self.folder_of(&self.0, &so_far, 7) {
                at = f;
                continue;
            }
            let b = Bstr::new(part);
            let mut out = null_mut();
            // SAFETY: ITaskFolder::CreateFolder (slot 11): a BSTR, an empty VARIANT, a folder out.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, Variant, *mut Obj) -> Hresult>(at.0, 11)(at.0, b.0, Variant::default(), &mut out) };
            at = Com::made(hr, out).ok()?;
        }
        Some(at)
    }

    fn task(folder: &Com, name: &str) -> Option<Com> {
        let b = Bstr::new(name);
        let mut out = null_mut();
        // SAFETY: ITaskFolder::GetTask (slot 13).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, *mut Obj) -> Hresult>(folder.0, 13)(folder.0, b.0, &mut out) };
        Com::made(hr, out).ok()
    }

    /// Registers (or replaces) the task; the HRESULT when Task Scheduler refused it.
    pub fn register(&self, e: &ExecTask) -> Result<(), Hresult> {
        let folder = self.folder(&e.folder, true).ok_or(crate::com::E_FAIL)?;
        let mut d = null_mut();
        // SAFETY: ITaskService::NewTask (slot 9).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj) -> Hresult>(self.0.0, 9)(self.0.0, 0, &mut d) };
        let def = Com::made(hr, d)?;
        if let Some(info) = get(&def, 7) {
            put_str(&info, 10, "DIL"); // put_Author
            put_str(&info, 8, &e.description); // put_Description
        }
        if let Some(p) = get(&def, 15) {
            put_int(&p, 14, TASK_LOGON_INTERACTIVE_TOKEN); // put_LogonType
            put_int(&p, 18, TASK_RUNLEVEL_LUA); // put_RunLevel
        }
        if let Some(s) = get(&def, 11) {
            put_bool(&s, 22, true); // StartWhenAvailable: a run missed while off happens next boot
            put_bool(&s, 18, e.charging); // DisallowStartIfOnBatteries
            put_bool(&s, 16, e.charging); // StopIfGoingOnBatteries
            put_bool(&s, 26, e.network); // RunOnlyIfNetworkAvailable
            put_bool(&s, 42, e.idle); // RunOnlyIfIdle
            put_str(&s, 28, if e.unlimited { "PT0S" } else { "PT1H" }); // ExecutionTimeLimit
            put_int(&s, 14, TASK_INSTANCES_IGNORE_NEW); // MultipleInstances
            put_bool(&s, 8, true); // AllowDemandStart
            if e.wake {
                put_bool(&s, 44, true); // WakeToRun
                put_int(&s, 34, 5); // Priority: the normal class, not a background task's
            }
        }
        let triggers = get(&def, 9).ok_or(crate::com::E_FAIL)?;
        let mut t = null_mut();
        // SAFETY: ITriggerCollection::Create (slot 10).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, *mut Obj) -> Hresult>(triggers.0, 10)(triggers.0, TASK_TRIGGER_TIME, &mut t) };
        let trigger = Com::made(hr, t)?;
        put_str(&trigger, 15, &e.start); // put_StartBoundary
        if e.period_minutes > 0
            && let Some(rep) = get(&trigger, 10)
        {
            put_str(&rep, 8, &format!("PT{}M", e.period_minutes.max(1))); // put_Interval
        }
        let actions = get(&def, 17).ok_or(crate::com::E_FAIL)?;
        let mut a = null_mut();
        // SAFETY: IActionCollection::Create (slot 12).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, *mut Obj) -> Hresult>(actions.0, 12)(actions.0, TASK_ACTION_EXEC, &mut a) };
        let action = Com::made(hr, a)?;
        let exec = query(&action, &IID_EXEC_ACTION).ok_or(crate::com::E_FAIL)?;
        put_str(&exec, 11, &e.exe); // put_Path
        put_str(&exec, 13, &e.args); // put_Arguments
        let name = Bstr::new(&e.name);
        let mut done = null_mut();
        let none = Variant::default();
        // SAFETY: ITaskFolder::RegisterTaskDefinition (slot 17).
        let hr = unsafe {
            slot::<unsafe extern "system" fn(Obj, *mut u16, Obj, i32, Variant, Variant, i32, Variant, *mut Obj) -> Hresult>(folder.0, 17)(folder.0, name.0, def.0, TASK_CREATE_OR_UPDATE, none, none, TASK_LOGON_INTERACTIVE_TOKEN, none, &mut done)
        };
        let done = Com::made(hr, done)?;
        // a time trigger at "now" is already past when it is registered, and a missed
        // start waits for the service's next look: what is due at once starts at once
        if e.run_now {
            let mut running = null_mut();
            // SAFETY: IRegisteredTask::Run (slot 12): an empty VARIANT, a running task out.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Variant, *mut Obj) -> Hresult>(done.0, 12)(done.0, none, &mut running) };
            let _ = Com::made(hr, running);
        }
        Ok(())
    }

    pub fn delete(&self, folder: &str, name: &str) {
        let Some(f) = self.folder(folder, false) else { return };
        let b = Bstr::new(name);
        // SAFETY: ITaskFolder::DeleteTask (slot 15).
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, i32) -> Hresult>(f.0, 15)(f.0, b.0, 0) };
    }

    pub fn exists(&self, folder: &str, name: &str) -> bool {
        self.folder(folder, false).is_some_and(|f| Self::task(&f, name).is_some())
    }

    /// The task's exec action's arguments.
    pub fn arguments(&self, folder: &str, name: &str) -> Option<String> {
        let t = Self::task(&self.folder(folder, false)?, name)?;
        let def = get(&t, 19)?; // get_Definition
        let actions = get(&def, 17)?;
        let mut a = null_mut();
        // SAFETY: IActionCollection::get_Item (slot 8), 1-based.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, *mut Obj) -> Hresult>(actions.0, 8)(actions.0, 1, &mut a) };
        let exec = query(&Com::made(hr, a).ok()?, &IID_EXEC_ACTION)?;
        let mut b = null_mut();
        // SAFETY: IExecAction::get_Arguments (slot 12).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut *mut u16) -> Hresult>(exec.0, 12)(exec.0, &mut b) };
        (hr >= 0).then(|| take_bstr(b))
    }
}

// ---- BITS ----

const CLSID_BITS: Guid = g(0x4991d34b, 0x80a1, 0x4291, [0x83, 0xb6, 0x33, 0x28, 0x36, 0x6b, 0x90, 0x97]);
const IID_BITS_MANAGER: Guid = g(0x5ce34c0d, 0x0dc9, 0x4c1f, [0x89, 0x7c, 0xda, 0xa1, 0xb7, 0x8c, 0xee, 0x7c]);
const IID_BITS_JOB2: Guid = g(0x54b50739, 0x686f, 0x45eb, [0x9d, 0xff, 0xd6, 0xa9, 0xa0, 0xfa, 0xa9, 0xaf]);
const IID_BITS_JOB5: Guid = g(0xe847030c, 0xbbba, 0x4657, [0xaf, 0x6d, 0x48, 0x4a, 0xa4, 0x2b, 0xf1, 0xfe]);
const IID_BITS_HTTP: Guid = g(0xf1bd1079, 0x9f01, 0x4bdc, [0x80, 0x36, 0xf0, 0x9b, 0x70, 0x09, 0x50, 0x66]);

/// BG_JOB_STATE.
pub mod bg {
    pub const QUEUED: i32 = 0;
    pub const CONNECTING: i32 = 1;
    pub const TRANSFERRING: i32 = 2;
    pub const SUSPENDED: i32 = 3;
    pub const ERROR: i32 = 4;
    pub const TRANSIENT_ERROR: i32 = 5;
    pub const TRANSFERRED: i32 = 6;
    pub const ACKNOWLEDGED: i32 = 7;
    pub const CANCELLED: i32 = 8;
}

#[repr(C)]
#[derive(Default)]
struct Progress {
    total: u64,
    transferred: u64,
    files_total: u32,
    files_transferred: u32,
}

#[repr(C)]
union PropValue {
    dword: u32,
    guid: Guid,
    big: u64,
}

fn bits() -> Option<Com> {
    init_com();
    let mut out = null_mut();
    // SAFETY: CoCreateInstance (CLSCTX_LOCAL_SERVER 4).
    let hr = unsafe { CoCreateInstance(&CLSID_BITS, null_mut(), 4, &IID_BITS_MANAGER, &mut out) };
    Com::made(hr, out).ok()
}

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// "{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}", as StringFromGUID2 writes it.
pub fn guid_text(g: &Guid) -> String {
    format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", g.0, g.1, g.2, g.3[0], g.3[1], g.3[2], g.3[3], g.3[4], g.3[5], g.3[6], g.3[7])
}

/// The same read back (braces optional, any case).
pub fn guid_parse(s: &str) -> Option<Guid> {
    let h: String = s.trim().trim_start_matches('{').trim_end_matches('}').chars().filter(|&c| c != '-').collect();
    if h.len() != 32 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = |a: usize, b: usize| u64::from_str_radix(&h[a..b], 16).ok();
    let mut d = [0u8; 8];
    for (i, x) in d.iter_mut().enumerate() {
        *x = n(16 + i * 2, 18 + i * 2)? as u8;
    }
    Some(Guid(n(0, 8)? as u32, n(8, 12)? as u16, n(12, 16)? as u16, d))
}

/// A BITS download job.
pub struct BitsJob(Com);

/// What a job says of itself.
#[derive(Clone, Debug, Default)]
pub struct BitsStatus {
    pub state: i32,
    pub transferred: u64,
    /// u64::MAX when the server did not say
    pub total: u64,
}

impl BitsJob {
    /// A download of `url` to `path`, not yet started (resume() starts it): its GUID.
    pub fn create(display: &str, url: &str, path: &str) -> Option<(BitsJob, Guid)> {
        let m = bits()?;
        let name = wz(display);
        let mut id = Guid(0, 0, 0, [0; 8]);
        let mut out = null_mut();
        // SAFETY: IBackgroundCopyManager::CreateJob (slot 3): BG_JOB_TYPE_DOWNLOAD is 0.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, i32, *mut Guid, *mut Obj) -> Hresult>(m.0, 3)(m.0, name.as_ptr(), 0, &mut id, &mut out) };
        let job = BitsJob(Com::made(hr, out).ok()?);
        let (u, p) = (wz(url), wz(path));
        // SAFETY: IBackgroundCopyJob::AddFile (slot 4).
        if unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, *const u16) -> Hresult>(job.0.0, 4)(job.0.0, u.as_ptr(), p.as_ptr()) } < 0 {
            job.cancel();
            return None;
        }
        Some((job, id))
    }

    pub fn open(id: &Guid) -> Option<BitsJob> {
        let m = bits()?;
        let mut out = null_mut();
        // SAFETY: IBackgroundCopyManager::GetJob (slot 4).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(m.0, 4)(m.0, id, &mut out) };
        Com::made(hr, out).ok().map(BitsJob)
    }

    fn call0(&self, i: usize) -> bool {
        // SAFETY: a slot taking nothing.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.0.0, i)(self.0.0) >= 0 }
    }

    pub fn resume(&self) -> bool {
        self.call0(7)
    }
    pub fn cancel(&self) -> bool {
        self.call0(8)
    }
    pub fn complete(&self) -> bool {
        self.call0(9)
    }

    pub fn set_headers(&self, headers: &str) {
        if let Some(h) = query(&self.0, &IID_BITS_HTTP) {
            let w = wz(headers);
            // SAFETY: IBackgroundCopyJobHttpOptions::SetCustomHeaders (slot 7).
            unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(h.0, 7)(h.0, w.as_ptr()) };
        }
    }

    /// Only over a network that costs nothing (BITS 5's cost flags).
    pub fn unmetered_only(&self) {
        if let Some(j5) = query(&self.0, &IID_BITS_JOB5) {
            // BITS_JOB_PROPERTY_ID_COST_FLAGS 1, BITS_COST_STATE_UNRESTRICTED 1
            let v = PropValue { dword: 1 };
            // SAFETY: IBackgroundCopyJob5::SetProperty (slot 53): the id and the union by value.
            unsafe { slot::<unsafe extern "system" fn(Obj, i32, PropValue) -> Hresult>(j5.0, 53)(j5.0, 1, v) };
        }
    }

    /// Foreground priority, told on transferred and on error, and `program args` run then.
    pub fn notify_with(&self, program: &str, args: &str) {
        // SAFETY: SetPriority (slot 21) BG_JOB_PRIORITY_FOREGROUND 0; SetNotifyFlags (slot 23)
        // BG_NOTIFY_JOB_TRANSFERRED | BG_NOTIFY_JOB_ERROR = 3.
        unsafe {
            slot::<unsafe extern "system" fn(Obj, i32) -> Hresult>(self.0.0, 21)(self.0.0, 0);
            slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(self.0.0, 23)(self.0.0, 3);
        }
        if let Some(j2) = query(&self.0, &IID_BITS_JOB2) {
            let (p, a) = (wz(program), wz(args));
            // SAFETY: IBackgroundCopyJob2::SetNotifyCmdLine (slot 35).
            unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, *const u16) -> Hresult>(j2.0, 35)(j2.0, p.as_ptr(), a.as_ptr()) };
        }
    }

    pub fn status(&self) -> BitsStatus {
        let mut p = Progress::default();
        let mut st = bg::ERROR;
        // SAFETY: GetProgress (slot 12) writes a BG_JOB_PROGRESS; GetState (slot 14) an enum.
        unsafe {
            slot::<unsafe extern "system" fn(Obj, *mut Progress) -> Hresult>(self.0.0, 12)(self.0.0, &mut p);
            slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(self.0.0, 14)(self.0.0, &mut st);
        }
        BitsStatus { state: st, transferred: p.transferred, total: p.total }
    }

    /// What the job's error says, in the user's language.
    pub fn error_text(&self) -> String {
        let mut e = null_mut();
        // SAFETY: GetError (slot 15).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(self.0.0, 15)(self.0.0, &mut e) };
        let Ok(err) = Com::made(hr, e) else { return String::new() };
        let mut text: *mut u16 = null_mut();
        // SAFETY: IBackgroundCopyError::GetErrorDescription (slot 5): LANG_USER_DEFAULT 0x400; CoTaskMem text.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u16) -> Hresult>(err.0, 5)(err.0, 0x400, &mut text) };
        if hr < 0 || text.is_null() {
            return String::new();
        }
        // SAFETY: a NUL-terminated CoTaskMem string, read then freed once.
        unsafe {
            let mut n = 0;
            while *text.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(core::slice::from_raw_parts(text, n));
            CoTaskMemFree(text as *mut c_void);
            s.trim_end().to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_read_back() {
        let g = Guid(0x0f87369f, 0xa4e5, 0x4cfc, [0xbd, 0x3e, 0x73, 0xe6, 0x15, 0x45, 0x72, 0xdd]);
        let t = guid_text(&g);
        assert_eq!(t, "{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}");
        assert_eq!(guid_parse(&t), Some(g));
        assert_eq!(guid_parse(&t.to_lowercase()), Some(g));
        assert_eq!(guid_parse("{nope}"), None);
    }
}

#[cfg(test)]
mod scheduler_tests {
    use super::*;

    /// A one-shot task a year out, under a test folder: registered, found, its arguments
    /// read back, deleted. Nothing runs.
    #[test]
    fn a_task_registers_and_goes() {
        let Some(s) = Scheduler::connect() else { panic!("Task Scheduler") };
        let folder = "\\DIL\\rdil.sys.test";
        let e = ExecTask { folder: folder.into(), name: "probe".into(), exe: "C:\\Windows\\System32\\cmd.exe".into(), args: "/c rem \"a b\"".into(), description: "rdil-sys test".into(), start: "2099-01-01T00:00:00".into(), ..ExecTask::default() };
        assert_eq!(s.register(&e), Ok(()));
        assert!(s.exists(folder, "probe"));
        assert_eq!(s.arguments(folder, "probe").as_deref(), Some("/c rem \"a b\""));
        s.delete(folder, "probe");
        assert!(!s.exists(folder, "probe"));
    }
}
