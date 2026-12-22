//! rdil-volume: the system's master output volume and mute, what the taskbar's speaker or
//! the menu bar's sound slider moves (DIL's dil/volume; the app's SYSTEM_VOLUME, the
//! facade's `system_volume` feature).
//!
//! ```ignore
//! let v = rdil_volume::level();     // 0..100, -1 when it cannot say
//! rdil_volume::adjust(5);           // and unmutes, as a volume key does
//! rdil_volume::set_muted(true);
//! let m = rdil_volume::muted();     // 1, 0, or -1 when it cannot say
//! ```
//!
//! Always the current default output device, asked then and there (rdil-sys's volume.rs
//! has the backends): a caller that shows the level polls it.

/// Whether there is an output device whose volume can be read.
pub fn available() -> bool {
    rdil_sys::volume::available()
}

/// 0..100; -1 when there is no device, or it has no volume of its own.
pub fn level() -> i32 {
    rdil_sys::volume::level().map_or(-1, |v| v.clamp(0, 100))
}

/// Sets the level (clamped to 0..100); false when it could not be set.
pub fn set_level(percent: i32) -> bool {
    rdil_sys::volume::set_level(percent.clamp(0, 100))
}

/// level() + delta, clamped; a positive delta unmutes first, as a volume key does.
pub fn adjust(delta: i32) -> bool {
    let now = level();
    if now < 0 {
        return false;
    }
    if delta > 0 && muted() == 1 {
        set_muted(false);
    }
    // summed wide (DIL review 2026-11-04h: a delta near i32::MAX)
    set_level((i64::from(now) + i64::from(delta)).clamp(0, 100) as i32)
}

/// 1 muted, 0 not, -1 when it cannot say.
pub fn muted() -> i32 {
    rdil_sys::volume::muted().map_or(-1, i32::from)
}

pub fn set_muted(m: bool) -> bool {
    rdil_sys::volume::set_muted(m)
}

/// Mutes when not muted, and the other way round.
pub fn toggle_muted() -> bool {
    match muted() {
        m if m < 0 => false,
        m => set_muted(m == 0),
    }
}

#[cfg(test)]
mod tests {
    /// DIL's desktop-system volume case: reads, and sets what it has (nothing heard moves).
    #[test]
    fn reads_and_sets_what_it_has() {
        if !super::available() {
            eprintln!("no output device: skipped");
            return;
        }
        let v = super::level();
        let m = super::muted();
        assert!((0..=100).contains(&v), "level in range ({v})");
        assert!(m == 0 || m == 1, "mute known");
        assert!(super::set_level(v), "setting the level it has");
        assert_eq!(super::level(), v, "still that level");
        assert!(super::set_muted(m == 1), "setting the mute it has");
        assert_eq!(super::muted(), m, "still that mute");
    }
}
