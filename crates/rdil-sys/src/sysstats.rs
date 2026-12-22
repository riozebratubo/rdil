//! What rdil-sysstats reads from the system (DIL's dil_sysstats_win32.cpp and
//! dil_sysstats_macos.mm's calls; Linux's are /proc and /sys files, read in rdil-sysstats).
//!
//! - Windows: a PDH query (CPU utility, GPU engines, disk idle), GlobalMemoryStatusEx,
//!   GetIfTable2's octet counters, GetSystemPowerStatus.
//! - macOS: host_statistics (CPU ticks), hw.memsize + host_statistics64 (memory), the
//!   NET_RT_IFLIST2 sysctl (octets), IOPowerSources (battery). Written without a Mac.

/// Physical memory: (load percent, bytes in use).
pub type Memory = (i32, u64);

/// A battery: (percent, charging: Some(bool) when the system says).
pub type Battery = (i32, Option<bool>);

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::{Battery, Memory};
    use core::ffi::c_void;
    use core::ptr::null_mut;

    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(source: *const u16, user: usize, query: *mut isize) -> u32;
        fn PdhAddEnglishCounterW(query: isize, path: *const u16, user: usize, counter: *mut isize) -> u32;
        fn PdhCollectQueryData(query: isize) -> u32;
        fn PdhGetFormattedCounterValue(counter: isize, format: u32, kind: *mut u32, value: *mut FmtValue) -> u32;
        fn PdhGetFormattedCounterArrayW(counter: isize, format: u32, size: *mut u32, count: *mut u32, items: *mut c_void) -> u32;
        fn PdhCloseQuery(query: isize) -> u32;
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetIfTable2(table: *mut *mut u8) -> u32;
        fn FreeMibTable(p: *mut c_void);
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(m: *mut MemoryStatus) -> i32;
        fn GetSystemPowerStatus(p: *mut PowerStatus) -> i32;
    }

    const PDH_FMT_DOUBLE: u32 = 0x200;
    const PDH_MORE_DATA: u32 = 0x8000_07D2;

    /// PDH_FMT_COUNTERVALUE with the double of its union.
    #[repr(C)]
    #[derive(Default)]
    struct FmtValue {
        status: u32,
        value: f64,
    }

    /// PDH_FMT_COUNTERVALUE_ITEM_W.
    #[repr(C)]
    struct FmtItem {
        name: *const u16,
        value: FmtValue,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page: u64,
        avail_page: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct PowerStatus {
        ac_line: u8,
        flag: u8,
        percent: u8,
        status_flag: u8,
        life_time: u32,
        full_life_time: u32,
    }

    /// A PDH query of the three counters; closed when it goes.
    pub struct Pdh {
        query: isize,
        cpu: isize,
        gpu: isize,
        disk_idle: isize,
    }

    /// One collection's figures, each None when its counter is not there.
    #[derive(Default, Debug)]
    pub struct PdhFigures {
        pub cpu: Option<f64>,
        /// (instance name, utilisation) of every GPU engine
        pub gpu: Option<Vec<(String, f64)>>,
        pub disk_idle: Option<f64>,
    }

    impl Pdh {
        pub fn open() -> Option<Pdh> {
            let mut q = 0isize;
            // SAFETY: writes the query handle.
            if unsafe { PdhOpenQueryW(core::ptr::null(), 0, &mut q) } != 0 {
                return None;
            }
            let add = |path: &str| {
                let w = crate::win::wide(path);
                let mut c = 0isize;
                // SAFETY: a live query and a NUL-terminated path.
                if unsafe { PdhAddEnglishCounterW(q, w.as_ptr(), 0, &mut c) } == 0 { c } else { 0 }
            };
            let p = Pdh {
                query: q,
                cpu: add("\\Processor Information(_Total)\\% Processor Utility"),
                gpu: add("\\GPU Engine(*)\\Utilization Percentage"),
                disk_idle: add("\\LogicalDisk(_Total)\\% Idle Time"),
            };
            // primed: the rates are between two collections
            // SAFETY: a live query.
            unsafe { PdhCollectQueryData(q) };
            Some(p)
        }

        /// Collects; false when it could not (nothing is readable then).
        pub fn collect(&self) -> bool {
            // SAFETY: a live query.
            unsafe { PdhCollectQueryData(self.query) == 0 }
        }

        fn value(c: isize) -> Option<f64> {
            if c == 0 {
                return None;
            }
            let mut v = FmtValue::default();
            // SAFETY: a live counter, a value to write.
            (unsafe { PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, null_mut(), &mut v) } == 0).then_some(v.value)
        }

        fn wildcard(c: isize) -> Option<Vec<(String, f64)>> {
            if c == 0 {
                return None;
            }
            let (mut size, mut count) = (0u32, 0u32);
            // SAFETY: sized first, then filled into a buffer of that size (8-aligned).
            unsafe {
                if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut()) != PDH_MORE_DATA || size == 0 {
                    return None;
                }
                let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, buf.as_mut_ptr() as *mut c_void) != 0 {
                    return None;
                }
                let items = core::slice::from_raw_parts(buf.as_ptr() as *const FmtItem, count as usize);
                Some(items.iter().filter(|i| i.value.status == 0 && !i.name.is_null()).map(|i| (from_wide(i.name), i.value.value)).collect())
            }
        }

        /// The figures since the last collection (call collect() first).
        pub fn figures(&self) -> PdhFigures {
            PdhFigures { cpu: Self::value(self.cpu), gpu: Self::wildcard(self.gpu), disk_idle: Self::value(self.disk_idle) }
        }
    }

    impl Drop for Pdh {
        fn drop(&mut self) {
            // SAFETY: the query this opened.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// A NUL-terminated UTF-16 string.
    ///
    /// # Safety
    /// `p` points at one.
    unsafe fn from_wide(p: *const u16) -> String {
        // SAFETY: the caller's string, read up to its NUL.
        unsafe {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
        }
    }

    pub fn memory() -> Option<Memory> {
        let mut m = MemoryStatus { length: core::mem::size_of::<MemoryStatus>() as u32, ..Default::default() };
        // SAFETY: a sized MEMORYSTATUSEX.
        (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then(|| (m.load as i32, m.total_phys.saturating_sub(m.avail_phys)))
    }

    /// One interface of GetIfTable2 that is up, not loopback, and hardware.
    #[derive(Clone, Copy, Debug)]
    pub struct IfOctets {
        pub luid: u64,
        pub received: u64,
        pub sent: u64,
    }

    // MIB_IF_ROW2's offsets (x64 and x86 alike; 1352 bytes a row), from netioapi.h.
    const ROW: usize = 1352;
    const ROW_TYPE: usize = 1128;
    const ROW_FLAGS: usize = 1152;
    const ROW_OPER: usize = 1156;
    const ROW_IN: usize = 1208;
    const ROW_OUT: usize = 1280;
    const ROW_ALIAS: usize = 28;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;

    fn rows() -> Option<Vec<Vec<u8>>> {
        let mut t: *mut u8 = null_mut();
        // SAFETY: GetIfTable2 allocates the table, freed below; NumEntries then the rows,
        // 8-aligned, ROW bytes each.
        unsafe {
            if GetIfTable2(&mut t) != 0 || t.is_null() {
                return None;
            }
            let n = (t as *const u32).read_unaligned() as usize;
            let rows = (0..n).map(|i| core::slice::from_raw_parts(t.add(8 + i * ROW), ROW).to_vec()).collect();
            FreeMibTable(t as *mut c_void);
            Some(rows)
        }
    }

    fn u32_at(r: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(r[at..at + 4].try_into().unwrap_or_default())
    }
    fn u64_at(r: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(r[at..at + 8].try_into().unwrap_or_default())
    }

    /// The counted interfaces' octets so far.
    pub fn interfaces() -> Option<Vec<IfOctets>> {
        Some(
            rows()?
                .iter()
                .filter(|r| u32_at(r, ROW_TYPE) != IF_TYPE_SOFTWARE_LOOPBACK && u32_at(r, ROW_OPER) == 1 && r[ROW_FLAGS] & 1 != 0)
                .map(|r| IfOctets { luid: u64_at(r, 0), received: u64_at(r, ROW_IN), sent: u64_at(r, ROW_OUT) })
                .collect(),
        )
    }

    /// (type, alias) of every row: what checks the offsets above.
    pub fn interface_aliases() -> Vec<(u32, String)> {
        rows()
            .unwrap_or_default()
            .iter()
            .map(|r| {
                let w: Vec<u16> = r[ROW_ALIAS..ROW_ALIAS + 514].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                (u32_at(r, ROW_TYPE), String::from_utf16_lossy(&w))
            })
            .collect()
    }

    fn power_status() -> Option<PowerStatus> {
        let mut p = PowerStatus::default();
        // SAFETY: a SYSTEM_POWER_STATUS to fill.
        (unsafe { GetSystemPowerStatus(&mut p) } != 0).then_some(p)
    }

    pub fn battery() -> Option<Battery> {
        let p = power_status().filter(|p| p.percent != 255 && p.flag & 128 == 0)?;
        Some((i32::from(p.percent), (p.flag != 255).then_some(p.flag & 8 != 0)))
    }

    /// Whether the machine is on mains or has no battery at all, and the battery's level
    /// when it has one that says. None when Windows does not say.
    pub fn power() -> Option<(bool, Option<i32>)> {
        let p = power_status()?;
        let none = p.flag & 128 != 0;
        Some((p.ac_line == 1 || none, (!none && p.percent <= 100).then_some(i32::from(p.percent))))
    }
}

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(target_os = "macos")]
mod mac {
    use super::{Battery, Memory};
    use crate::macos::cf::{CFArrayGetCount, CFArrayGetValueAtIndex, CFDictionaryRef, CFEqual, CFRelease, CFTypeRef, cf_string};
    use core::ffi::{c_char, c_int, c_void};

    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics(host: u32, flavor: c_int, info: *mut c_int, count: *mut u32) -> c_int;
        fn host_statistics64(host: u32, flavor: c_int, info: *mut c_int, count: *mut u32) -> c_int;
        fn host_page_size(host: u32, size: *mut usize) -> c_int;
        fn sysctlbyname(name: *const c_char, old: *mut c_void, oldlen: *mut usize, new: *const c_void, newlen: usize) -> c_int;
        fn sysctl(mib: *const c_int, n: u32, old: *mut c_void, oldlen: *mut usize, new: *const c_void, newlen: usize) -> c_int;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
        fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
    }

    use crate::macos::cf::CFDictionaryGetValue;

    /// (busy ticks, all ticks): user + system + nice, and idle.
    pub fn cpu_ticks() -> Option<(u64, u64)> {
        let mut t = [0u32; 4];
        let mut n = 4u32;
        // SAFETY: HOST_CPU_LOAD_INFO (3) fills four naturals: user, system, idle, nice.
        if unsafe { host_statistics(mach_host_self(), 3, t.as_mut_ptr() as *mut c_int, &mut n) } != 0 {
            return None;
        }
        let busy = u64::from(t[0]) + u64::from(t[1]) + u64::from(t[3]);
        Some((busy, busy + u64::from(t[2])))
    }

    /// vm_statistics64 (152 bytes).
    #[repr(C)]
    #[derive(Default)]
    struct Vm {
        free: u32,
        active: u32,
        inactive: u32,
        wire: u32,
        counters: [u64; 9],
        purgeable: u32,
        speculative: u32,
        counters2: [u64; 4],
        compressor: u32,
        throttled: u32,
        external: u32,
        internal: u32,
        uncompressed: u64,
    }

    pub fn memory() -> Option<Memory> {
        let mut total = 0u64;
        let mut size = 8usize;
        let mut vm = Vm::default();
        let mut n = (core::mem::size_of::<Vm>() / 4) as u32;
        let mut page = 0usize;
        // SAFETY: buffers of the sizes said; HOST_VM_INFO64 is 4.
        let ok = unsafe {
            sysctlbyname(c"hw.memsize".as_ptr(), &mut total as *mut u64 as *mut c_void, &mut size, core::ptr::null(), 0) == 0
                && total > 0
                && host_statistics64(mach_host_self(), 4, &mut vm as *mut Vm as *mut c_int, &mut n) == 0
                && host_page_size(mach_host_self(), &mut page) == 0
        };
        if !ok {
            return None;
        }
        let anonymous = u64::from(vm.internal.saturating_sub(vm.purgeable));
        let used = (anonymous + u64::from(vm.wire) + u64::from(vm.compressor)) * page as u64;
        Some(((used as f64 / total as f64 * 100.0 + 0.5) as i32, used))
    }

    /// (received, sent) octets of every interface that is up and not loopback.
    pub fn octets() -> Option<(u64, u64)> {
        // CTL_NET 4, PF_ROUTE 17, NET_RT_IFLIST2 6
        let mib = [4, 17, 0, 0, 6, 0];
        let mut len = 0usize;
        // SAFETY: sized, then filled.
        if unsafe { sysctl(mib.as_ptr(), 6, core::ptr::null_mut(), &mut len, core::ptr::null(), 0) } != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len + len / 8];
        len = buf.len();
        // SAFETY: as above.
        if unsafe { sysctl(mib.as_ptr(), 6, buf.as_mut_ptr() as *mut c_void, &mut len, core::ptr::null(), 0) } != 0 {
            return None;
        }
        let (mut i, mut o) = (0u64, 0u64);
        let mut at = 0;
        // if_msghdr2: msglen u16, version u8, type u8, addrs, flags (at 8), ..., if_data64 at
        // 32: ibytes at its 64, obytes at its 72; 160 bytes in all. RTM_IFINFO2 is 0x12.
        while at + 4 <= len {
            let m = &buf[at..len];
            let msglen = usize::from(u16::from_ne_bytes([m[0], m[1]]));
            if msglen == 0 || msglen > m.len() {
                break;
            }
            if m[3] == 0x12 && msglen >= 160 {
                let flags = i32::from_ne_bytes(m[8..12].try_into().unwrap_or_default());
                if flags & 1 != 0 && flags & 8 == 0 {
                    i += u64::from_ne_bytes(m[96..104].try_into().unwrap_or_default());
                    o += u64::from_ne_bytes(m[104..112].try_into().unwrap_or_default());
                }
            }
            at += msglen;
        }
        Some((i, o))
    }

    fn number(d: CFDictionaryRef, key: &str) -> Option<f64> {
        let k = cf_string(key);
        crate::macos::cf::dict_get(d, k.0).and_then(crate::macos::cf::number_value_f64)
    }

    pub fn battery() -> Option<Battery> {
        // SAFETY: the blob and list are released here; descriptions are borrowed from them.
        unsafe {
            let blob = IOPSCopyPowerSourcesInfo();
            if blob.is_null() {
                return None;
            }
            let list = IOPSCopyPowerSourcesList(blob);
            let mut out = None;
            if !list.is_null() {
                for i in 0..CFArrayGetCount(list) {
                    let d = IOPSGetPowerSourceDescription(blob, CFArrayGetValueAtIndex(list, i));
                    if d.is_null() {
                        continue;
                    }
                    let (Some(cap), Some(max)) = (number(d, "Current Capacity"), number(d, "Max Capacity")) else { continue };
                    if max <= 0.0 {
                        continue;
                    }
                    let state = CFDictionaryGetValue(d, cf_string("Power Source State").0);
                    let ac = !state.is_null() && CFEqual(state, cf_string("AC Power").0) != 0;
                    out = Some(((cap / max * 100.0 + 0.5).clamp(0.0, 100.0) as i32, Some(ac)));
                    break;
                }
                CFRelease(list);
            }
            CFRelease(blob);
            out
        }
    }
}
