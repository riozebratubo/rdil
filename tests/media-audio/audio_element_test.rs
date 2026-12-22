//! DIL's tests/media-audio/audio_element_dtest.cpp: audio_element.dil (Audio,
//! MediaPlayer, SoundEffect) driven headless, the mixer offline. A step: the decoder
//! threads get a moment, the mixer renders 1024 frames (~21 ms at 48 kHz), the screen
//! takes a frame (posts, frame tasks, then the timers due, as a host's loop).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-media-audio/audio_element_test

use rdil_audio::mixer;
use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_media_audio::audio_element::AudioElement;
use rdil_ui::generated::NoUp;
use std::time::{Duration, Instant};

type S = Screen<AudioElement>;

fn dir() -> String {
    let d = std::env::temp_dir().join("rdil-audio-element");
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().replace('\\', "/")
}

fn tone(name: &str, rate: i32, ch: usize, seconds: f64) -> String {
    let n = (f64::from(rate) * seconds) as usize;
    let mut bytes = Vec::with_capacity(n * ch * 2);
    for i in 0..n {
        let v = (8000.0 * (2.0 * 3.14159265 * 440.0 * i as f64 / f64::from(rate)).sin()) as i16;
        for _ in 0..ch {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let path = format!("{}/{name}", dir());
    assert!(rdil_wav::write_wav_file(&path, &bytes, n, ch, rate as u32, rdil_wav::Format::Pcm16));
    path
}

fn screen() -> S {
    let mut s: S = Screen::new();
    rdil_audio::install(s.cx());
    mixer::use_offline(48000, 2);
    // what an earlier case left fading out, rendered away
    let mut buf = vec![0.0f32; 1024 * 2];
    for _ in 0..4 {
        mixer::render_offline(&mut buf, 1024);
    }
    s.frames(2);
    s
}

fn step(s: &mut S) {
    std::thread::sleep(Duration::from_millis(2));
    let mut buf = vec![0.0f32; 1024 * 2];
    mixer::render_offline(&mut buf, 1024);
    rdil_core::post::run_posted(s.cx());
    s.frames(1);
    // what a host's loop runs each turn (rdil-test's host_loop): the timers due
    rdil_core::timer::run_due_timers(s.cx());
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

/// A function's answer.
fn ask<R: Default>(s: &mut S, f: impl FnOnce(&mut AudioElement, &mut rdil_ui::Cx, &rdil_ui::Ctx) -> R) -> R {
    let mut r = R::default();
    s.call_with(|k, cx, c| r = f(k, cx, c));
    r
}

fn status(s: &mut S) -> i32 {
    ask(s, |k, cx, c| k.fn_status(cx, c))
}
fn loaded_const(s: &mut S) -> i32 {
    ask(s, |k, cx, c| k.fn_loaded_const(cx, c))
}
fn playing(s: &mut S) -> bool {
    ask(s, |k, cx, c| k.fn_playing(cx, c))
}
fn position(s: &mut S) -> i32 {
    ask(s, |k, cx, c| k.fn_position(cx, c))
}
fn duration(s: &mut S) -> i32 {
    ask(s, |k, cx, c| k.fn_duration(cx, c))
}

rdil_test!(AudioElement, plays_reports_and_finishes_once, {
    let mut s = screen();
    let half = tone("half.wav", 48000, 1, 0.5);
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, half));
    verify!(settle(&mut s, |s| status(s) == loaded_const(s)));
    compare!(duration(&mut s), 500);
    verify!(!playing(&mut s));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    s.frames(1);
    verify!(playing(&mut s));
    compare!(s.playing_changes(), 1);
    verify!(s.last_playing());
    for _ in 0..10 {
        step(&mut s);
    }
    let p = position(&mut s);
    verify2!((150..=260).contains(&p), p.to_string());
    verify!(s.position_events() > 0);
    verify!(settle(&mut s, |s| s.finishes() > 0));
    for _ in 0..20 {
        step(&mut s);
    }
    compare!(s.finishes(), 1);
    verify!(!playing(&mut s));
    compare!(position(&mut s), 0);
    compare!(s.playing_changes(), 2);
    verify!(!s.last_playing());
});

rdil_test!(AudioElement, pause_seek_and_loops, {
    let mut s = screen();
    let one = tone("one.wav", 44100, 2, 1.0);
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, one));
    verify!(settle(&mut s, |s| duration(s) == 1000));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    for _ in 0..5 {
        step(&mut s);
    }
    s.call_with(|k, cx, c| k.fn_pause(cx, c, &mut NoUp));
    step(&mut s);
    let held = position(&mut s);
    for _ in 0..10 {
        step(&mut s);
    }
    compare!(position(&mut s), held);
    verify!(!playing(&mut s));
    s.call_with(|k, cx, c| k.fn_seek(cx, c, &mut NoUp, 900));
    step(&mut s);
    compare!(position(&mut s), 900);
    // three times through from 900 ms: 100 ms, then two full seconds
    s.call_with(|k, cx, c| k.fn_dil_p_set_loops(cx, c, &mut NoUp, 3));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    let mut steps = 0;
    verify!(settle(&mut s, |s| {
        steps += 1;
        s.finishes() > 0
    }));
    // 2.1 s of audio at 1024 frames a step is ~98 steps
    verify2!(steps > 85 && steps < 115, steps.to_string());
});

rdil_test!(AudioElement, two_at_once_and_a_missing_file, {
    let mut s = screen();
    let (x, y) = (tone("x.wav", 48000, 1, 0.3), tone("y.wav", 22050, 2, 0.3));
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, x));
    s.call_with(|k, cx, c| k.fn_load_b(cx, c, &mut NoUp, y));
    verify!(settle(&mut s, |s| duration(s) == 300));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    s.call_with(|k, cx, c| k.fn_play_b(cx, c, &mut NoUp));
    step(&mut s);
    verify!(playing(&mut s) && ask(&mut s, |k, cx, c| k.fn_b_playing(cx, c)));
    verify!(settle(&mut s, |s| !playing(s) && !ask(s, |k, cx, c| k.fn_b_playing(cx, c))));
    compare!(s.finishes(), 1);
    let missing = format!("{}/nothing.wav", dir());
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, missing));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    verify!(settle(&mut s, |s| !s.errors().is_empty()));
    verify!(!playing(&mut s));
});

rdil_test!(AudioElement, media_player_uses_player_numbers, {
    let mut s = screen();
    let q = tone("q.wav", 48000, 2, 0.4);
    s.call_with(|k, cx, c| k.fn_mp_load(cx, c, &mut NoUp, q));
    // LoadedMedia
    verify!(settle(&mut s, |s| s.mp_status() == 2));
    s.call_with(|k, cx, c| k.fn_mp_play(cx, c, &mut NoUp));
    step(&mut s);
    let (st, pc) = (ask(&mut s, |k, cx, c| k.fn_mp_state(cx, c)), ask(&mut s, |k, cx, c| k.fn_mp_playing_const(cx, c)));
    compare!(st, pc);
    // BufferedMedia while playing
    compare!(s.mp_status(), 5);
    s.call_with(|k, cx, c| k.fn_mp_set_position(cx, c, &mut NoUp, 200));
    step(&mut s);
    verify!(ask(&mut s, |k, cx, c| k.fn_mp_position(cx, c)) >= 200);
    verify!(settle(&mut s, |s| ask(s, |k, cx, c| k.fn_mp_state(cx, c)) == 0));
    verify!(s.mp_states() >= 2);
    // played through: EndOfMedia (review 2026-11-22c #1)
    compare!(s.mp_status(), 6);
    verify!(ask(&mut s, |k, cx, c| k.fn_mp_has_audio(cx, c)));
    s.call_with(|k, cx, c| k.fn_mp_stop(cx, c, &mut NoUp));
    step(&mut s);
    // LoadedMedia again
    compare!(s.mp_status(), 2);
    let bad = format!("{}/q.txt", dir());
    s.call_with(|k, cx, c| k.fn_mp_load(cx, c, &mut NoUp, bad));
    s.call_with(|k, cx, c| k.fn_mp_play(cx, c, &mut NoUp));
    verify!(settle(&mut s, |s| s.mp_errors() > 0));
    // ResourceError: no such file
    compare!(s.mp_error_code(), 1);
});

rdil_test!(AudioElement, sound_effect_overlaps, {
    let mut s = screen();
    let fx = tone("fx.wav", 48000, 1, 0.1);
    s.call_with(|k, cx, c| k.fn_fx_load(cx, c, &mut NoUp, fx));
    verify!(settle(&mut s, |s| ask(s, |k, cx, c| k.fn_fx_loaded(cx, c))));
    compare!(s.effect_loads(), 1);
    s.call_with(|k, cx, c| k.fn_fx_play(cx, c, &mut NoUp));
    s.call_with(|k, cx, c| k.fn_fx_play(cx, c, &mut NoUp));
    step(&mut s);
    verify!(ask(&mut s, |k, cx, c| k.fn_fx_playing(cx, c)));
    compare!(s.effect_changes(), 1);
    verify!(settle(&mut s, |s| !ask(s, |k, cx, c| k.fn_fx_playing(cx, c))));
    compare!(s.effect_changes(), 2);
});

// Review 2026-11-22c #3: a play() while loading plays once loaded; start and end said.
rdil_test!(AudioElement, sound_effect_played_while_loading_says_so, {
    let mut s = screen();
    let fx = tone("fx2.wav", 48000, 1, 0.1);
    s.call_with(|k, cx, c| k.fn_fx_load(cx, c, &mut NoUp, fx));
    s.call_with(|k, cx, c| k.fn_fx_play(cx, c, &mut NoUp));
    verify!(!ask(&mut s, |k, cx, c| k.fn_fx_loaded(cx, c)));
    verify!(settle(&mut s, |s| ask(s, |k, cx, c| k.fn_fx_playing(cx, c))));
    compare!(s.effect_changes(), 1);
    verify!(settle(&mut s, |s| !ask(s, |k, cx, c| k.fn_fx_playing(cx, c))));
    compare!(s.effect_changes(), 2);
});

// Review 2026-11-22c #1: EndOfMedia once played through; play() takes it off.
rdil_test!(AudioElement, audio_status_end_of_media, {
    let mut s = screen();
    let end = tone("end.wav", 48000, 2, 0.2);
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, end));
    verify!(settle(&mut s, |s| status(s) == loaded_const(s)));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    step(&mut s);
    let end_const = ask(&mut s, |k, cx, c| k.fn_end_const(cx, c));
    verify!(status(&mut s) != end_const);
    verify!(settle(&mut s, |s| !playing(s)));
    compare!(status(&mut s), end_const);
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    step(&mut s);
    let lc = loaded_const(&mut s);
    compare!(status(&mut s), lc);
    verify!(playing(&mut s));
    s.call_with(|k, cx, c| k.fn_stop(cx, c, &mut NoUp));
});

// Review 2026-11-22c #5: notifyInterval written while it plays takes at once. The
// screen's clock moves a frame's time per step: events per steps, slow against fast.
rdil_test!(AudioElement, notify_interval_changes_while_playing, {
    let mut s = screen();
    let long = tone("long.wav", 48000, 2, 30.0);
    s.call_with(|k, cx, c| k.fn_load(cx, c, &mut NoUp, long));
    verify!(settle(&mut s, |s| status(s) == loaded_const(s)));
    s.call_with(|k, cx, c| k.fn_dil_p_set_notify(cx, c, &mut NoUp, 2000));
    s.call_with(|k, cx, c| k.fn_play(cx, c, &mut NoUp));
    step(&mut s);
    let count_for = |s: &mut S, steps: usize| {
        let before = ask(s, |k, cx, c| k.fn_events(cx, c));
        let t = Instant::now();
        for _ in 0..steps {
            step(s);
        }
        let _ = t;
        ask(s, |k, cx, c| k.fn_events(cx, c)) - before
    };
    // 36 steps of a 60th of a second each: 600 ms on the screen's clock
    let slow = count_for(&mut s, 36);
    s.call_with(|k, cx, c| k.fn_dil_p_set_notify(cx, c, &mut NoUp, 20));
    let fast = count_for(&mut s, 36);
    verify2!(slow <= 1, slow.to_string());
    verify2!(fast >= 10, fast.to_string());
    s.call_with(|k, cx, c| k.fn_stop(cx, c, &mut NoUp));
});

rdil_test_main!();
