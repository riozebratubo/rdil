//! rdil-sysstats: how busy the machine is: CPU, memory, GPU, network, disk and battery,
//! the figures a system monitor shows (DIL's dil/sysstats; the app's SYSTEM_STATS, the
//! facade's `system_stats` feature).
//!
//! ```ignore
//! let mut s = rdil_sysstats::Sampler::new(); // keep it: rates are between two samples
//! // ... every second or so:
//! let x = s.sample();
//! if x.cpu >= 0 { label = format!("{}%", x.cpu); }
//! ```
//!
//! Every figure is -1 when this machine cannot say: a desktop has no battery, macOS
//! reports no GPU or disk load to a program, and a rate (CPU, network, disk) needs the
//! sample before it, so the first one has none. -1 rather than a guess.
//!
//! - Windows: PDH counters, GlobalMemoryStatusEx, GetIfTable2, GetSystemPowerStatus
//!   (rdil-sys's sysstats.rs).
//! - Linux: /proc/stat, /proc/meminfo, /proc/net/dev, /proc/diskstats, the DRM driver's
//!   gpu_busy_percent, /sys/class/power_supply (here, as text: `linux` parses it).
//! - macOS: host_statistics, vm_statistics64, the interface list, IOPowerSources.
//! - Android, iOS: every figure -1.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// 0..100, every core together
    pub cpu: i32,
    /// 0..100 of physical memory in use
    pub ram_percent: i32,
    /// GiB in use
    pub ram_used_gib: f64,
    /// 0..100, the busiest engine of any adapter (Task Manager's figure)
    pub gpu: i32,
    /// KiB/s received, every interface but loopback
    pub net_down_kib: i32,
    /// KiB/s sent
    pub net_up_kib: i32,
    /// 0..100 of the time the disks were busy
    pub disk_percent: i32,
    /// 0..100; -1 with no battery
    pub battery_percent: i32,
    /// 1 charging (macOS: on mains), 0 not, -1 no battery
    pub battery_charging: i32,
}

impl Default for Sample {
    fn default() -> Sample {
        Sample { cpu: -1, ram_percent: -1, ram_used_gib: -1.0, gpu: -1, net_down_kib: -1, net_up_kib: -1, disk_percent: -1, battery_percent: -1, battery_charging: -1 }
    }
}

pub fn clamp_percent(v: f64) -> i32 {
    (v.clamp(0.0, 100.0) + 0.5) as i32
}

/// Bytes over seconds as KiB/s, held to an i32 rather than cast past it.
pub fn kib_per_s(bytes: u64, secs: f64) -> i32 {
    let v = bytes as f64 / secs / 1024.0 + 0.5;
    if v >= f64::from(i32::MAX) { i32::MAX } else { v as i32 }
}

/// Task Manager's GPU figure: per engine (the instance name from "luid_" on), the sum
/// over processes; the busiest engine.
pub fn busiest_gpu_engine(instances: &[(String, f64)]) -> f64 {
    let mut per: Vec<(&str, f64)> = Vec::new();
    for (name, v) in instances {
        let key = name.find("luid_").map_or(name.as_str(), |i| &name[i..]);
        match per.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 += v,
            None => per.push((key, *v)),
        }
    }
    per.iter().map(|e| e.1).fold(0.0, f64::max)
}

/// The figures now, the rates since the last call; used from one thread at a time.
pub struct Sampler {
    imp: imp::Impl,
}

impl Default for Sampler {
    fn default() -> Sampler {
        Sampler::new()
    }
}

impl Sampler {
    pub fn new() -> Sampler {
        Sampler { imp: imp::Impl::new() }
    }

    pub fn sample(&mut self) -> Sample {
        self.imp.sample()
    }
}

#[cfg(windows)]
mod imp {
    use super::{Sample, busiest_gpu_engine, clamp_percent, kib_per_s};
    use rdil_sys::sysstats as sys;
    use std::collections::HashMap;
    use std::time::Instant;

    pub struct Impl {
        pdh: Option<sys::Pdh>,
        primed: bool,
        net_last: HashMap<u64, (u64, u64)>,
        net_at: Option<Instant>,
    }

    impl Impl {
        pub fn new() -> Impl {
            Impl { pdh: sys::Pdh::open(), primed: false, net_last: HashMap::new(), net_at: None }
        }

        pub fn sample(&mut self) -> Sample {
            let mut s = Sample::default();
            let collected = self.pdh.as_ref().is_some_and(sys::Pdh::collect);
            let readable = collected && self.primed;
            if collected {
                self.primed = true;
            }
            if let (true, Some(p)) = (readable, &self.pdh) {
                let f = p.figures();
                if let Some(v) = f.cpu {
                    s.cpu = clamp_percent(v);
                }
                if let Some(e) = f.gpu {
                    s.gpu = clamp_percent(busiest_gpu_engine(&e));
                }
                if let Some(v) = f.disk_idle {
                    s.disk_percent = clamp_percent(100.0 - v);
                }
            }
            if let Some((load, used)) = sys::memory() {
                s.ram_percent = load;
                s.ram_used_gib = used as f64 / (1024.0 * 1024.0 * 1024.0);
            }
            if let Some(rows) = sys::interfaces() {
                // since the last sample, interfaces seen both times
                let (mut i, mut o) = (0u64, 0u64);
                let mut now = HashMap::new();
                for r in rows {
                    now.insert(r.luid, (r.received, r.sent));
                    if let Some(&(wi, wo)) = self.net_last.get(&r.luid) {
                        i += r.received.saturating_sub(wi);
                        o += r.sent.saturating_sub(wo);
                    }
                }
                let t = Instant::now();
                if let Some(was) = self.net_at {
                    let secs = (t - was).as_secs_f64();
                    if secs > 0.0 {
                        s.net_down_kib = kib_per_s(i, secs);
                        s.net_up_kib = kib_per_s(o, secs);
                    }
                }
                self.net_last = now;
                self.net_at = Some(t);
            }
            if let Some((pct, charging)) = sys::battery() {
                s.battery_percent = pct;
                if let Some(c) = charging {
                    s.battery_charging = i32::from(c);
                }
            }
            s
        }
    }
}

/// The Linux figures from their files' text (what the Linux sampler reads; parsed here so
/// any machine tests them).
pub mod linux {
    /// /proc/stat's first line: (busy, total) ticks.
    pub fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
        let rest = stat.strip_prefix("cpu ")?;
        let v: Vec<u64> = rest.lines().next()?.split_whitespace().take(8).map_while(|x| x.parse().ok()).collect();
        if v.len() < 4 {
            return None;
        }
        let idle = v[3] + v.get(4).copied().unwrap_or(0);
        let total: u64 = v.iter().sum();
        Some((total - idle, total))
    }

    /// /proc/meminfo: (percent in use, GiB in use), from MemTotal and MemAvailable.
    pub fn memory(meminfo: &str) -> Option<(i32, f64)> {
        let field = |name: &str| meminfo.lines().find_map(|l| l.strip_prefix(name)).and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok());
        let total = field("MemTotal:")?;
        let avail = field("MemAvailable:")?;
        if total == 0 {
            return None;
        }
        let used = total.saturating_sub(avail);
        Some((super::clamp_percent(used as f64 * 100.0 / total as f64), used as f64 / (1024.0 * 1024.0)))
    }

    /// /proc/net/dev: (received, sent) bytes over every interface but lo.
    pub fn net_bytes(dev: &str) -> (u64, u64) {
        let (mut i, mut o) = (0, 0);
        for line in dev.lines() {
            let Some((name, rest)) = line.split_once(':') else { continue };
            if name.trim() == "lo" {
                continue;
            }
            let f: Vec<u64> = rest.split_whitespace().take(9).map_while(|x| x.parse().ok()).collect();
            if f.len() == 9 {
                i += f[0];
                o += f[8];
            }
        }
        (i, o)
    }

    /// /proc/diskstats: (name, ms spent doing I/O) of each whole disk `is_disk` says.
    pub fn disk_ms(stats: &str, is_disk: impl Fn(&str) -> bool) -> Vec<(String, u64)> {
        stats
            .lines()
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                if w.len() < 13 {
                    return None;
                }
                let ms = w[12].parse().ok()?;
                is_disk(w[2]).then(|| (w[2].to_string(), ms))
            })
            .collect()
    }

    /// Not a partition's or a pseudo device's name.
    pub fn whole_disk_name(name: &str) -> bool {
        !["loop", "ram", "zram", "dm-", "sr"].iter().any(|p| name.starts_with(p))
    }

    /// A power supply's status: charging (Full counts).
    pub fn charging(status: &str) -> bool {
        matches!(status.trim(), "Charging" | "Full")
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod imp {
    use super::{Sample, clamp_percent, kib_per_s, linux};
    use std::collections::HashMap;
    use std::time::Instant;

    pub struct Impl {
        cpu: Option<(u64, u64)>,
        net: Option<(Instant, u64, u64)>,
        disk: Option<(Instant, HashMap<String, u64>)>,
    }

    fn read(path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    impl Impl {
        pub fn new() -> Impl {
            Impl { cpu: None, net: None, disk: None }
        }

        pub fn sample(&mut self) -> Sample {
            let mut s = Sample::default();
            let t = Instant::now();
            if let Some((busy, total)) = read("/proc/stat").as_deref().and_then(linux::cpu_ticks) {
                if let Some((wb, wt)) = self.cpu
                    && total > wt
                {
                    s.cpu = if busy >= wb { clamp_percent((busy - wb) as f64 * 100.0 / (total - wt) as f64) } else { 0 };
                }
                self.cpu = Some((busy, total));
            }
            if let Some((pct, gib)) = read("/proc/meminfo").as_deref().and_then(linux::memory) {
                s.ram_percent = pct;
                s.ram_used_gib = gib;
            }
            if let Some(text) = read("/proc/net/dev") {
                let (i, o) = linux::net_bytes(&text);
                if let Some((at, wi, wo)) = self.net {
                    let secs = (t - at).as_secs_f64();
                    if secs > 0.0 {
                        s.net_down_kib = kib_per_s(i.saturating_sub(wi), secs);
                        s.net_up_kib = kib_per_s(o.saturating_sub(wo), secs);
                    }
                }
                self.net = Some((t, i, o));
            }
            if let Some(text) = read("/proc/diskstats") {
                let now: HashMap<String, u64> = linux::disk_ms(&text, |n| linux::whole_disk_name(n) && std::path::Path::new(&format!("/sys/block/{n}")).exists()).into_iter().collect();
                if let Some((at, was)) = &self.disk {
                    let secs = (t - *at).as_secs_f64();
                    if secs > 0.0 && !now.is_empty() {
                        let busiest = now.iter().filter_map(|(n, ms)| was.get(n).filter(|w| ms >= w).map(|w| (ms - w) as f64 / (secs * 1000.0) * 100.0)).fold(0.0, f64::max);
                        s.disk_percent = clamp_percent(busiest);
                    }
                }
                self.disk = Some((t, now));
            }
            if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
                for e in dir.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if !n.starts_with("card") || n.contains('-') {
                        continue;
                    }
                    if let Some(v) = read(&format!("/sys/class/drm/{n}/device/gpu_busy_percent")).and_then(|t| t.trim().parse::<i32>().ok())
                        && v > s.gpu
                    {
                        s.gpu = v.clamp(0, 100);
                    }
                }
            }
            if let Ok(dir) = std::fs::read_dir("/sys/class/power_supply") {
                for e in dir.flatten() {
                    let base = e.path();
                    if read(&base.join("type").to_string_lossy()).is_none_or(|t| t.trim() != "Battery") {
                        continue;
                    }
                    // a mouse's or a headset's battery, not this machine's
                    if read(&base.join("scope").to_string_lossy()).is_some_and(|t| t.trim() == "Device") {
                        continue;
                    }
                    if let Some(c) = read(&base.join("capacity").to_string_lossy()).and_then(|t| t.trim().parse::<i32>().ok()) {
                        s.battery_percent = c.clamp(0, 100);
                        if let Some(st) = read(&base.join("status").to_string_lossy()) {
                            s.battery_charging = i32::from(linux::charging(&st));
                        }
                        break;
                    }
                }
            }
            s
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Sample, clamp_percent, kib_per_s};
    use rdil_sys::sysstats as sys;
    use std::time::Instant;

    pub struct Impl {
        cpu: Option<(u64, u64)>,
        net: Option<(Instant, u64, u64)>,
    }

    impl Impl {
        pub fn new() -> Impl {
            Impl { cpu: None, net: None }
        }

        pub fn sample(&mut self) -> Sample {
            let mut s = Sample::default();
            if let Some((busy, total)) = sys::cpu_ticks() {
                if let Some((wb, wt)) = self.cpu
                    && total > wt
                {
                    s.cpu = clamp_percent(busy.saturating_sub(wb) as f64 / (total - wt) as f64 * 100.0);
                }
                self.cpu = Some((busy, total));
            }
            if let Some((pct, used)) = sys::memory() {
                s.ram_percent = pct.clamp(0, 100);
                s.ram_used_gib = used as f64 / (1024.0 * 1024.0 * 1024.0);
            }
            if let Some((i, o)) = sys::octets() {
                let t = Instant::now();
                if let Some((at, wi, wo)) = self.net {
                    let secs = (t - at).as_secs_f64();
                    if secs > 0.0 {
                        s.net_down_kib = kib_per_s(i.saturating_sub(wi), secs);
                        s.net_up_kib = kib_per_s(o.saturating_sub(wo), secs);
                    }
                }
                self.net = Some((t, i, o));
            }
            if let Some((pct, ac)) = sys::battery() {
                s.battery_percent = pct;
                s.battery_charging = ac.map_or(-1, i32::from);
            }
            s
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))))]
mod imp {
    use super::Sample;

    pub struct Impl;

    impl Impl {
        pub fn new() -> Impl {
            Impl
        }
        pub fn sample(&mut self) -> Sample {
            Sample::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_range(x: i32, lo: i32, hi: i32, what: &str) {
        assert!(x == -1 || (lo..=hi).contains(&x), "{what} is -1 or in range ({x})");
    }

    /// DIL's desktop-system sysstats case, against this machine.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn samples_this_machine() {
        let mut s = Sampler::new();
        let a = s.sample();
        assert_eq!((a.net_down_kib, a.net_up_kib), (-1, -1), "no network rate in the first sample");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let b = s.sample();
        for x in [a, b] {
            in_range(x.cpu, 0, 100, "cpu");
            in_range(x.ram_percent, 0, 100, "ram");
            in_range(x.gpu, 0, 100, "gpu");
            in_range(x.disk_percent, 0, 100, "disk");
            in_range(x.battery_percent, 0, 100, "battery");
            in_range(x.battery_charging, 0, 1, "charging");
        }
        assert!(b.ram_percent > 0, "some memory is in use");
        assert!(b.ram_used_gib > 0.0, "in GiB too");
        assert!(b.cpu >= 0, "the cpu rate is there the second time");
        assert!(b.net_down_kib >= 0 && b.net_up_kib >= 0, "so is the network's");
    }

    #[test]
    fn gpu_engines_sum_per_engine() {
        let e = |n: &str, v: f64| (n.to_string(), v);
        let engines = [
            e("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0),
            e("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.0),
            e("pid_1_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 30.0),
        ];
        assert_eq!(busiest_gpu_engine(&engines), 35.0, "gpu is the busiest engine, summed over processes");
        assert_eq!(busiest_gpu_engine(&[]), 0.0, "no engines, no load");
        assert_eq!(kib_per_s(u64::MAX, 0.001), i32::MAX);
    }

    #[test]
    fn linux_files_parse() {
        assert_eq!(linux::cpu_ticks("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 1 2 3 4\n"), Some((20, 100)));
        assert_eq!(linux::memory("MemTotal:       1048576 kB\nMemFree: 1 kB\nMemAvailable:    524288 kB\n"), Some((50, 0.5)));
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 500 1 0 0 0 0 0 0 500 1 0 0 0 0 0 0\n  eth0: 1000 5 0 0 0 0 0 0 2000 6 0 0 0 0 0 0\n";
        assert_eq!(linux::net_bytes(dev), (1000, 2000));
        let stats = "   8       0 sda 1 0 0 0 0 0 0 0 0 1234 0\n   8       1 sda1 1 0 0 0 0 0 0 0 0 99 0\n   7       0 loop0 1 0 0 0 0 0 0 0 0 5 0\n";
        assert_eq!(linux::disk_ms(stats, |n| linux::whole_disk_name(n) && !n.ends_with('1')), vec![("sda".to_string(), 1234)]);
        assert!(linux::charging("Full\n") && !linux::charging("Discharging"));
    }

    /// GetIfTable2's row offsets, checked against the loopback row's alias.
    #[cfg(windows)]
    #[test]
    fn if_table_offsets() {
        let rows = rdil_sys::sysstats::interface_aliases();
        assert!(rows.iter().any(|(t, a)| *t == 24 && a.starts_with("Loopback")), "{rows:?}");
    }
}
