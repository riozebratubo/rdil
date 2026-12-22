//! What rdil-process needs past std::process (DIL's dil_process.cpp): a child that dies
//! with this process (a kill-on-close job on Windows, PR_SET_PDEATHSIG on Linux), and a
//! wait for its end that does not reap it, so a kill() made meanwhile under the same lock
//! never reaches a pid the system has handed on.

/// Windows: a job that kills what it holds when its last handle closes.
#[cfg(windows)]
pub struct KillJob(*mut core::ffi::c_void);

// SAFETY: a kernel handle, usable from any thread.
#[cfg(windows)]
unsafe impl Send for KillJob {}

#[cfg(windows)]
mod win {
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateJobObjectW(sa: *const c_void, name: *const u16) -> *mut c_void;
        pub fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        pub fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        pub fn CloseHandle(h: *mut c_void) -> i32;
        pub fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct BasicLimits {
        pub per_process_user_time: i64,
        pub per_job_user_time: i64,
        pub flags: u32,
        pub min_working_set: usize,
        pub max_working_set: usize,
        pub active_process_limit: u32,
        pub affinity: usize,
        pub priority_class: u32,
        pub scheduling_class: u32,
    }

    /// JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
    #[repr(C)]
    #[derive(Default)]
    pub struct ExtendedLimits {
        pub basic: BasicLimits,
        pub io: [u64; 6],
        pub process_memory: usize,
        pub job_memory: usize,
        pub peak_process_memory: usize,
        pub peak_job_memory: usize,
    }
}

#[cfg(windows)]
impl KillJob {
    /// A job holding `process` (a raw process handle), or None when it could not be
    /// made (the child then lives on its own, as DIL's does).
    pub fn holding(process: &std::process::Child) -> Option<KillJob> {
        use std::os::windows::io::AsRawHandle;
        let process = process.as_raw_handle();
        // SAFETY: plain calls; the job's handle is closed by Drop. JobObjectExtended-
        // LimitInformation is 9, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE 0x2000.
        unsafe {
            let job = win::CreateJobObjectW(core::ptr::null(), core::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut lim = win::ExtendedLimits::default();
            lim.basic.flags = 0x2000;
            let j = KillJob(job);
            if win::SetInformationJobObject(job, 9, &lim as *const _ as *const _, core::mem::size_of::<win::ExtendedLimits>() as u32) == 0 || win::AssignProcessToJobObject(job, process) == 0 {
                return None;
            }
            Some(j)
        }
    }
}

#[cfg(windows)]
impl Drop for KillJob {
    fn drop(&mut self) {
        // SAFETY: the job this made; what it still holds ends now.
        unsafe { win::CloseHandle(self.0) };
    }
}

/// Windows: waits for a process handle to be signalled (it ended), `ms` at most
/// (u32::MAX: for ever); true when it has.
#[cfg(windows)]
pub fn wait_handle(process: &std::os::windows::io::OwnedHandle, ms: u32) -> bool {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: a live handle, owned by the caller for the call.
    unsafe { win::WaitForSingleObject(process.as_raw_handle(), ms) == 0 }
}

#[cfg(unix)]
mod unix {
    use core::ffi::c_int;

    unsafe extern "C" {
        pub fn waitid(idtype: c_int, id: u32, info: *mut [u8; 128], options: c_int) -> c_int;
        pub fn kill(pid: c_int, sig: c_int) -> c_int;
        #[cfg(target_os = "linux")]
        pub fn prctl(option: c_int, arg: u64, a3: u64, a4: u64, a5: u64) -> c_int;
    }
}

/// Unix: blocks until the child has exited, without reaping it (waitid with WNOWAIT);
/// false when the wait failed (it was reaped already, or is not ours).
#[cfg(unix)]
pub fn wait_exited_nowait(pid: u32) -> bool {
    // P_PID 1; WEXITED 4; WNOWAIT 0x1000000 on Linux, 0x20 on the BSDs and macOS
    #[cfg(target_os = "linux")]
    const WNOWAIT: core::ffi::c_int = 0x0100_0000;
    #[cfg(not(target_os = "linux"))]
    const WNOWAIT: core::ffi::c_int = 0x20;
    let mut info = [0u8; 128];
    loop {
        // SAFETY: a siginfo_t-sized buffer (128 bytes everywhere).
        let r = unsafe { unix::waitid(1, pid, &mut info, 4 | WNOWAIT) };
        if r == 0 {
            return true;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(4) {
            // not EINTR
            return false;
        }
    }
}

/// Unix: SIGTERM, asking it to end.
#[cfg(unix)]
pub fn terminate(pid: u32) -> bool {
    // SAFETY: a plain call; the caller holds the lock that reaps this pid.
    unsafe { unix::kill(pid as core::ffi::c_int, 15) == 0 }
}

/// Linux: the child is sent SIGKILL when the thread that started it ends.
#[cfg(target_os = "linux")]
pub fn die_with_parent(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs between fork and exec and only calls prctl, which is
    // async-signal-safe (PR_SET_PDEATHSIG 1, SIGKILL 9).
    unsafe {
        cmd.pre_exec(|| {
            unix::prctl(1, 9, 0, 0, 0);
            Ok(())
        });
    }
}
