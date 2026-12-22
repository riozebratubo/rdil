//! The Video element (video_element.dil) driven headless on real files: a source set
//! plays (the frame up, the element the active one), fillMode fits it, pausing holds
//! the clock, an emptied source lets go, a bad file fails quietly. A step: the decoder
//! thread gets a moment, the screen takes a frame. Needs DIL's FFmpeg install; without
//! it the cases say so and pass.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-media-video/video_element_test

use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_media_video::video_element::VideoElement;
use rdil_ui::reflect::Value;
use rdil_video::VideoItem;
use std::time::Duration;

type S = Screen<VideoElement>;

fn data(name: &str) -> String {
    format!("{}/../../crates/rdil-video/tests/data/{name}", env!("CARGO_MANIFEST_DIR")).replace('\\', "/")
}

fn ready() -> bool {
    match rdil_video::available() {
        Ok(()) => true,
        Err(e) => {
            eprintln!("no FFmpeg, nothing tested: {e}");
            false
        }
    }
}

fn screen() -> S {
    rdil_audio::mixer::use_offline(48000, 2);
    let mut s: S = Screen::new();
    s.frames(2);
    s
}

fn step(s: &mut S) {
    std::thread::sleep(Duration::from_millis(4));
    s.frames(1);
}

fn settle(s: &mut S, mut done: impl FnMut(&mut S) -> bool) -> bool {
    for _ in 0..600 {
        step(s);
        if done(s) {
            return true;
        }
    }
    done(s)
}

/// The element's payload, read.
fn video<R>(s: &mut S, f: impl FnOnce(&VideoItem) -> R) -> R {
    let it = s.find("#v").item().expect("the Video");
    f(s.cx().tree.custom::<VideoItem>(it).expect("a VideoItem"))
}

/// The middle pixel of the frame up, and its size.
fn shown(s: &mut S) -> Option<([u8; 4], i32, i32)> {
    video(s, |v| {
        let p = v.player()?;
        let f = p.current()?;
        let i = (((f.h / 2) * f.w + f.w / 2) * 4) as usize;
        Some(([f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]], f.w, f.h))
    })
}

fn near(px: [u8; 4], want: [u8; 3]) -> bool {
    px.iter().zip(want).all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= 24)
}

rdil_test!(VideoElement, a_source_plays, {
    if !ready() {
        return;
    }
    let mut s = screen();
    // nothing until a source
    verify!(video(&mut s, |v| v.player().is_none()));
    s.set_prop("#root", "src", Value::String(data("redblue.mp4")));
    verify!(settle(&mut s, |s| shown(s).is_some()));
    let (px, w, h) = shown(&mut s).unwrap();
    verify2!(near(px, [255, 0, 0]), format!("{px:?}"));
    // fitted to the 200 x 200 box, shape kept, never enlarged past the file
    compare!((w, h), (64, 48));
    verify!(rdil_video::active());
    verify!((rdil_video::active_duration() - 2.0).abs() < 0.15);
    verify!(rdil_video::active_has_audio());
    verify!(rdil_video::active_failed().is_none());
    // it plays on: blue by the second second (the screen's clock, a 60th a frame)
    verify!(settle(&mut s, |_| rdil_video::active_position() > 1.2));
    verify!(settle(&mut s, |s| shown(s).is_some_and(|(px, _, _)| near(px, [0, 0, 255]))));
    // a seek from the app's Rust
    rdil_video::active_seek(0.2);
    verify!(settle(&mut s, |s| shown(s).is_some_and(|(px, _, _)| near(px, [255, 0, 0]))));
    // emptied: the player let go of, nothing active
    s.set_prop("#root", "src", Value::String(String::new()));
    step(&mut s);
    verify!(video(&mut s, |v| v.player().is_none()));
    verify!(!rdil_video::active());
});

rdil_test!(VideoElement, paused_holds_the_clock, {
    if !ready() {
        return;
    }
    let mut s = screen();
    s.set_prop("#root", "src", Value::String(data("redblue.mp4")));
    verify!(settle(&mut s, |_| rdil_video::active_position() > 0.3));
    s.set_prop("#root", "play", Value::Bool(false));
    let at = rdil_video::active_position();
    for _ in 0..30 {
        step(&mut s);
    }
    compare!(rdil_video::active_position(), at);
    // and on again
    s.set_prop("#root", "play", Value::Bool(true));
    verify!(settle(&mut s, |_| rdil_video::active_position() > at + 0.2));
    s.set_prop("#root", "src", Value::String(String::new()));
});

rdil_test!(VideoElement, a_turned_video_upright, {
    if !ready() {
        return;
    }
    let mut s = screen();
    s.set_prop("#root", "src", Value::String(data("turned.mp4")));
    verify!(settle(&mut s, |s| shown(s).is_some()));
    let (_, w, h) = shown(&mut s).unwrap();
    compare!((w, h), (48, 64));
    verify!(video(&mut s, |v| v.player().is_some_and(|p| p.display_size() == (48, 64))));
    s.set_prop("#root", "src", Value::String(String::new()));
});

rdil_test!(VideoElement, a_bad_file_fails_quietly, {
    if !ready() {
        return;
    }
    let mut s = screen();
    s.set_prop("#root", "src", Value::String(data("nothing-here.mp4")));
    verify!(settle(&mut s, |s| video(s, |v| v.player().is_some_and(|p| p.failed().is_some()))));
    // never a frame, never the active one
    verify!(shown(&mut s).is_none());
    verify!(!rdil_video::active());
    s.set_prop("#root", "src", Value::String(String::new()));
});

rdil_test_main!();
