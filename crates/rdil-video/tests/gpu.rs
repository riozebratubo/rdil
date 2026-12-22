//! The GPU's route on Windows against the CPU's: the same file decoded both ways gives the
//! same picture, upright, its quarters where they belong; and the player's clock, seek and
//! loop over it. A machine with no video decoder on its GPU says so and passes.
#![cfg(windows)]

use rdil_render::draw::{ClipRect, DrawList, Vec2};
use rdil_render::gpu;
use rdil_video::{Player, Presenter, available, first_frame};
use std::time::Duration;

fn data(name: &str) -> String {
    format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Until a new picture is up; false when none came.
fn next(p: &mut Player, show: &mut Presenter, now: &mut f64) -> bool {
    for _ in 0..600 {
        if p.update(*now).0 {
            assert!(show.present(p.current().expect("fresh")), "the picture is shown");
            p.first_presented();
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
        *now += 0.005;
    }
    false
}

/// What the presenter's texture holds.
fn pixels(show: &Presenter, w: i32, h: i32) -> Vec<u8> {
    let mut dl = DrawList::new();
    dl.begin(ClipRect { x0: 0.0, y0: 0.0, x1: w as f32, y1: h as f32 });
    dl.add_image(show.texture(), Vec2::new(0.0, 0.0), Vec2::new(w as f32, h as f32), Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), 0xFFFF_FFFF);
    let mut rgba = Vec::new();
    assert!(gpu::render_to_rgba(&dl, w, h, &mut rgba));
    rgba
}

#[test]
fn the_gpus_picture_is_the_cpus() {
    gpu::select(gpu::Api::D3d11);
    if available().is_err() || gpu::d3d11::create_device(false).is_none() {
        eprintln!("no FFmpeg or no Direct3D 11 device: nothing tested");
        return;
    }
    for name in ["quarters.mp4", "quarters-turned.mp4"] {
        let (cpu, w, h) = first_frame(&data(name), 0, 0).unwrap();
        let (mut p, mut show, mut now) = (Player::new(&data(name)), Presenter::new(), 0.0);
        p.set_target(w, h);
        p.set_playing(true, now);
        assert!(next(&mut p, &mut show, &mut now), "{name}: {:?}", p.failed());
        if !p.on_gpu() {
            eprintln!("this GPU decodes no H.264: nothing tested");
            return;
        }
        let gpu = pixels(&show, w, h);
        // the middle of each quarter: the edges between them blur differently
        for (qx, qy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            let i = ((h * qy / 4 * w + w * qx / 4) * 4) as usize;
            let (a, b) = (&cpu[i..i + 4], &gpu[i..i + 4]);
            assert!(a.iter().zip(b).all(|(&a, &b)| a.abs_diff(b) <= 8), "{name} at {qx},{qy}: the CPU's {a:?}, the GPU's {b:?}");
        }

        // it plays on, and round again
        let before = p.position();
        for _ in 0..20 {
            assert!(next(&mut p, &mut show, &mut now));
        }
        assert!(p.position() > before);
        p.seek(1.9);
        for _ in 0..12 {
            assert!(next(&mut p, &mut show, &mut now), "past the end, looping");
        }
        assert!(p.on_gpu() && p.failed().is_none());
        // a size of its own: smaller
        p.set_target(w / 2, h / 2);
        for _ in 0..12 {
            assert!(next(&mut p, &mut show, &mut now));
        }
        assert_eq!((p.current().unwrap().w, p.current().unwrap().h), (w / 2, h / 2));
        p.stop();
    }

    // drawn with something else, the device beside it is no use
    gpu::select(gpu::Api::OpenGl);
    let (mut p, mut now) = (Player::new(&data("quarters.mp4")), 0.0);
    while !p.update(now).0 && now < 5.0 {
        std::thread::sleep(Duration::from_millis(5));
        now += 0.005;
    }
    assert!(!p.on_gpu() && !p.current().expect("a picture").rgba.is_empty());
}
