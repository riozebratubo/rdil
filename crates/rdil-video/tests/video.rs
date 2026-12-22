//! rdil-video against real files (tests/data, made by tools/video/make_fixtures.py):
//! first frames, turning, the player's clock, seeking, looping, the end, the sound, the
//! warm list, and what a bad file says. Needs FFmpeg (rdil-video's build makes it, into third_party/ffmpeg);
//! without it each test says so and passes.

use rdil_video::{Player, available, first_frame};
use std::time::Duration;

fn data(name: &str) -> String {
    format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn ready() -> bool {
    match available() {
        Ok(()) => true,
        Err(e) => {
            eprintln!("no FFmpeg, nothing tested: {e}");
            false
        }
    }
}

/// Near enough to a colour (H.264's 4:2:0 and range rounding).
fn near(px: &[u8], want: [u8; 3]) -> bool {
    px.iter().zip(want).all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= 24) && px[3] == 255
}

fn middle(rgba: &[u8], w: i32, h: i32) -> &[u8] {
    let i = (((h / 2) * w + w / 2) * 4) as usize;
    &rgba[i..i + 4]
}

/// Drives a player on a clock of its own: `step` seconds a round, waiting a little for
/// the decoder each time, until `until` says stop or `rounds` run out.
fn drive(p: &mut Player, now: &mut f64, step: f64, rounds: usize, mut until: impl FnMut(&Player, bool) -> bool) -> bool {
    for _ in 0..rounds {
        let (fresh, _) = p.update(*now);
        if fresh {
            p.first_presented();
        }
        if until(p, fresh) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
        *now += step;
    }
    false
}

#[test]
fn first_frames() {
    if !ready() {
        return;
    }
    let (px, w, h) = first_frame(&data("redblue.mp4"), 0, 0).unwrap();
    assert_eq!((w, h), (64, 48));
    assert!(near(middle(&px, w, h), [255, 0, 0]), "{:?}", middle(&px, w, h));
    // fitted into a box, never enlarged
    let (_, w, h) = first_frame(&data("redblue.mp4"), 32, 32).unwrap();
    assert_eq!((w, h), (32, 24));
    let (_, w, h) = first_frame(&data("redblue.mp4"), 640, 640).unwrap();
    assert_eq!((w, h), (64, 48));
    // a portrait video marked to be turned: upright
    let (px, w, h) = first_frame(&data("turned.mp4"), 0, 0).unwrap();
    assert_eq!((w, h), (48, 64));
    assert!(near(middle(&px, w, h), [255, 0, 0]));
    // VP9 in WebM
    let (px, w, h) = first_frame(&data("silent.webm"), 0, 0).unwrap();
    assert_eq!((w, h), (32, 32));
    assert!(near(middle(&px, w, h), [0, 255, 0]), "{:?}", middle(&px, w, h));
}

#[test]
fn what_bad_files_say() {
    if !ready() {
        return;
    }
    let e = first_frame(&data("nothing-here.mp4"), 0, 0).unwrap_err();
    assert!(e.contains("cannot open"), "{e}");
    let e = first_frame(&format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR")), 0, 0).unwrap_err();
    assert!(e.contains("not a video"), "{e}");
    let mut p = Player::new(&data("nothing-here.mp4"));
    let mut now = 0.0;
    assert!(drive(&mut p, &mut now, 0.01, 400, |p, _| p.failed().is_some()));
    assert!(p.failed().unwrap().contains("cannot open"));
}

#[test]
fn playing_seeking_and_the_end() {
    if !ready() {
        return;
    }
    let mut p = Player::new(&data("redblue.mp4"));
    p.set_target(64, 48);
    p.set_loop(false);
    let mut now = 100.0;
    p.set_playing(true, now);
    // the first frame: red, and the facts read
    assert!(drive(&mut p, &mut now, 0.0, 400, |p, fresh| fresh && p.current().is_some()));
    let f = p.current().unwrap();
    assert_eq!((f.w, f.h), (64, 48));
    assert!(near(middle(&f.rgba, f.w, f.h), [255, 0, 0]));
    assert!((p.duration() - 2.0).abs() < 0.15, "{}", p.duration());
    assert!(p.has_audio());
    assert_eq!(p.display_size(), (64, 48));
    // the clock runs: by 1.2 s the picture is blue
    assert!(drive(&mut p, &mut now, 0.05, 400, |p, _| p.position() > 1.2));
    let f = p.current().unwrap();
    assert!(near(middle(&f.rgba, f.w, f.h), [0, 0, 255]), "{:?} at {}", middle(&f.rgba, f.w, f.h), p.position());
    // a seek back lands red
    p.seek(0.3);
    assert!((p.position() - 0.3).abs() < 1e-9);
    assert!(drive(&mut p, &mut now, 0.0, 400, |_, fresh| fresh));
    let f = p.current().unwrap();
    assert!(near(middle(&f.rgba, f.w, f.h), [255, 0, 0]));
    assert!(f.pts >= 0.2 && f.pts < 0.5, "{}", f.pts);
    // played out, no loop: nothing more is due
    let mut ended = false;
    for _ in 0..800 {
        let (fresh, due) = p.update(now);
        if fresh {
            p.first_presented();
        }
        if due >= 1e8 {
            ended = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        now += 0.1;
    }
    assert!(ended, "never played out at {}", p.position());
    // paused: the clock holds
    p.set_playing(false, now);
    let at = p.position();
    now += 5.0;
    p.update(now);
    assert_eq!(p.position(), at);
}

#[test]
fn looping() {
    if !ready() {
        return;
    }
    let mut p = Player::new(&data("redblue.mp4"));
    p.set_target(32, 24);
    let mut now = 0.0;
    p.set_playing(true, now);
    // the loop's second pass: frames on past the file's length, the size asked for
    assert!(drive(&mut p, &mut now, 0.05, 1500, |p, _| p.current().is_some_and(|f| f.pts > 2.3)));
    let f = p.current().unwrap();
    assert_eq!((f.w, f.h), (32, 24));
    assert!(near(middle(&f.rgba, f.w, f.h), [255, 0, 0]), "the second pass starts red");
    assert!(p.position() < 1.0, "position wraps: {}", p.position());
}

#[test]
fn the_sound_follows_the_picture() {
    if !ready() {
        return;
    }
    rdil_audio::mixer::use_offline(48000, 2);
    let mut p = Player::new(&data("redblue.mp4"));
    let mut now = 0.0;
    p.set_playing(true, now);
    assert!(drive(&mut p, &mut now, 0.0, 400, |p, fresh| fresh && p.has_audio()));
    p.set_muted(false);
    let mut heard = 0.0f32;
    let mut buf = vec![0f32; 1024 * 2];
    assert!(drive(&mut p, &mut now, 1024.0 / 48000.0, 400, |_, _| {
        rdil_audio::mixer::render_offline(&mut buf, 1024);
        heard = heard.max(buf.iter().fold(0f32, |m, s| m.max(s.abs())));
        heard > 0.05
    }), "the tone was never heard");
    p.set_muted(true);
    drop(p);
    rdil_audio::mixer::use_device();
}

#[test]
fn the_warm_list() {
    if !ready() {
        return;
    }
    let paths = vec![data("redblue.mp4"), data("silent.webm")];
    rdil_video::set_warm(&paths);
    // loaded already (ready() loaded it): both opened
    assert_eq!(rdil_video::warm_count(), 2);
    rdil_video::set_warm(&paths[..1]);
    assert_eq!(rdil_video::warm_count(), 1);
    rdil_video::set_warm(&[]);
    assert_eq!(rdil_video::warm_count(), 0);
    assert!(!rdil_video::active());
    assert_eq!(rdil_video::active_position(), 0.0);
}
