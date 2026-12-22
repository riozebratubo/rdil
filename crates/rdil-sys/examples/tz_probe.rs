//! Prints what the machine's zone conversions give, both ways, around a moment: for
//! checking rdil-sys::time on a platform by hand (a phone's 32-bit localtime64_r/mktime64).
//!
//!   tz_probe <year> <month 1..12> <day> <hour> <minute> <second>
//!
//! For each second from 2 before to 2 after the wall-clock time given: the UTC ms
//! utc_of_local gives, and what local_time reads that back as.

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

fn main() {
    let a: Vec<i64> = std::env::args().skip(1).filter_map(|s| s.parse().ok()).collect();
    let [y, mo, d, h, mi, s] = a[..] else {
        eprintln!("tz_probe <year> <month 1..12> <day> <hour> <minute> <second>");
        std::process::exit(2);
    };
    for k in -2..=2 {
        let ms_of_day = ((h * 3600 + mi * 60 + s + k) * 1000 + 250) as i32;
        let local = days_from_civil(y, mo, d) * 86_400_000 + ms_of_day as i64;
        let utc = rdil_sys::time::utc_of_local(local, y as i32, mo as i32, d as i32, ms_of_day);
        let back = rdil_sys::time::local_time(utc);
        println!(
            "local {local} (+{k} s) -> utc {utc} -> {:?} {}",
            back,
            match &back {
                Some(b) if b.local_ms == local => "ok",
                _ => "DIFFERS",
            }
        );
    }
}
