// Pages of the sample apps, each drawn once and written as a PNG (DIL's
// tests/soft-render/soft_shots.cpp, the same pages at the same sizes). The pictures are
// what is compared, by DIL's compare.py; what this checks itself is only that every page
// drew.
//
//     soft_shots <out dir>

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_ui::Component;

fn shoot<T: Component>(dir: &str, name: &str, scale: f32, failed: &mut u32) {
    let mut s: Screen<T> = Screen::with_setup(ScreenOptions { width: 400.0, height: 800.0, scale, ..Default::default() }, dil_init_modules);
    s.frames(20);
    let b = s.grab();
    let path = format!("{dir}/{name}.png");
    if !b.ok() || !rdil_image::encode::write_image_file(&path, &b.rgba, b.w, b.h, 90) {
        eprintln!("{name}: not drawn, or {path} not written");
        *failed += 1;
        return;
    }
    println!("{name}: {} x {}", b.w, b.h);
}

fn main() -> std::process::ExitCode {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("soft_shots <out dir>");
        return 2.into();
    };
    let _ = std::fs::create_dir_all(&dir);
    let _: &[&str] = DIL_NOT_COMPILED;
    let mut failed = 0;
    shoot::<gallery::GalleryButtons>(&dir, "buttons", 1.5, &mut failed);
    shoot::<gallery::GalleryChecks>(&dir, "checks", 1.5, &mut failed);
    shoot::<gallery::GalleryText>(&dir, "text", 1.5, &mut failed);
    shoot::<gallery::GallerySliders>(&dir, "sliders", 1.5, &mut failed);
    shoot::<gallery::GalleryColor>(&dir, "color", 1.5, &mut failed);
    shoot::<gallery::GalleryIndicators>(&dir, "indicators", 1.5, &mut failed);
    shoot::<gallery::GalleryContainers>(&dir, "containers", 1.5, &mut failed);
    shoot::<gallery::GalleryNavigation>(&dir, "navigation", 1.5, &mut failed);
    shoot::<gallery::GalleryDelegates>(&dir, "delegates", 1.5, &mut failed);
    shoot::<gallery::GalleryButtons>(&dir, "buttons-1x", 1.0, &mut failed);
    shoot::<effects::Effects>(&dir, "effects", 1.5, &mut failed);
    shoot::<gfx::Gfx>(&dir, "gfx", 1.5, &mut failed);
    if failed > 0 { 1.into() } else { 0.into() }
}
