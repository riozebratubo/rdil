//! perfguide's screen headless: how long each frame takes, per step (1..5).
//!
//!     cargo run --release --manifest-path tools/samples/perfprobe/Cargo.toml --target-dir target/perfprobe -- [step] [frames]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

use rdil_test::screen::{Screen, ScreenOptions};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let step: i32 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let n: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(30);
    let t = std::time::Instant::now();
    let mut s: Screen<perfprobe::PerfGuide> = Screen::with(ScreenOptions { width: 1000.0, height: 750.0, scale: 1.0, ..ScreenOptions::default() });
    eprintln!("made in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    s.call_with(|k, cx, c| k.set_step(cx, c, step));
    rdil_ui::phase::set_on(true);
    let mut times = Vec::new();
    for _ in 0..n {
        let t = std::time::Instant::now();
        rdil_ui::phase::begin();
        s.frame();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let st = rdil_ui::phase::take();
    let per: Vec<String> = rdil_ui::phase::NAMES.iter().zip(st.ms.iter()).filter(|(_, m)| **m > 0.0).map(|(n, m)| format!("{n} {:.2}", m / n_f(n))).collect();
    fn n_f(_: &str) -> f64 { 1.0 }
    eprintln!("phases (ms over all frames): {}; layout {:.2}; builds {}", per.join(", "), st.layout_ms, st.builds);
    let tail: Vec<f64> = times.iter().skip(2).copied().collect();
    let avg = tail.iter().sum::<f64>() / tail.len().max(1) as f64;
    eprintln!("step {step}: first {:.1} ms, second {:.1} ms, then avg {:.2} ms, max {:.2} ms", times[0], times.get(1).copied().unwrap_or(0.0), avg, tail.iter().copied().fold(0.0, f64::max));
    let t = std::time::Instant::now();
    s.call_with(|k, cx, _| rdil_ui::Component::destroy(k, cx));
    eprintln!("destroyed in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    let t = std::time::Instant::now();
    drop(s);
    eprintln!("dropped in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
}
