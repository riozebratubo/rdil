// rdil-audio on the phone (R14i; DIL's dil::audio on Android): AAudio opened through
// libaaudio.so, an output stream of zeros -- silent -- that runs, and the mixer's shared
// output opened by a voice of silence. Nothing is heard.
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs AudioPhone

use rdil_audio::mixer::{self, Voice};
use rdil_audio::{Out, StreamOptions};
use rdil_test::*;

struct Silence(usize);

impl Voice for Silence {
    fn sample_rate(&self) -> i32 {
        44100
    }
    fn channels(&self) -> i32 {
        1
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let n = frames.min(self.0);
        out[..n].fill(0.0);
        self.0 -= n;
        n
    }
}

rdil_test!(AudioPhone, aaudio_is_there, {
    verify!(rdil_audio::can_play());
});

rdil_test!(AudioPhone, a_silent_stream_runs, {
    let out = Out::open(&StreamOptions::default(), Box::new(|f: &mut [f32], frames, ch| f[..frames * ch].fill(0.0)));
    verify2!(out.valid(), out.error());
    let g = out.granted();
    verify2!(g.sample_rate >= 8000 && g.buffer_frames > 0, format!("{g:?}"));
    // two seconds, as DIL's device test (a phone takes a moment to start the stream)
    std::thread::sleep(std::time::Duration::from_millis(2000));
    let frames = out.frames();
    verify2!(frames as f64 > f64::from(g.sample_rate) * 1.5, format!("frames {frames} at {} Hz", g.sample_rate));
    out.stop();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let held = out.frames();
    std::thread::sleep(std::time::Duration::from_millis(300));
    compare!(out.frames(), held);
});

rdil_test!(AudioPhone, the_mixer_opens_and_a_resampled_voice_ends, {
    mixer::use_device();
    let id = mixer::play(Box::new(Silence(44100 / 5)), 1.0, None);
    verify2!(id != 0, mixer::error());
    let g = mixer::granted();
    verify!(g.sample_rate > 0);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while mixer::active(id) && std::time::Instant::now() < until {
        mixer::drain_now();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    verify!(!mixer::active(id));
});

// OpenSL ES (audio_opensl), straight: this phone has AAudio, which an app's streams take.
rdil_test!(AudioPhone, a_silent_opensl_stream_runs, {
    use rdil_sys::android::opensl::Device;
    use rdil_sys::audio_io::{Callbacks, Latency};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let heard = Arc::new(AtomicUsize::new(0));
    let h = heard.clone();
    let render = move |f: &mut [f32], frames: usize, ch: usize| {
        f[..frames * ch].fill(0.0);
        h.fetch_add(frames, Ordering::Relaxed);
    };
    let d = Device::open(false, 44100, 2, Latency::Normal, Callbacks { render: Some(Box::new(render)), capture: None, moved: None });
    let d = match d {
        Ok(d) => d,
        Err(e) => {
            verify2!(false, e);
            return;
        }
    };
    compare!((d.granted().sample_rate, d.granted().channels, d.granted().buffer_frames), (44100, 2, 441));
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    pause(2000);
    let frames = heard.load(Ordering::Relaxed);
    verify2!(frames > 44100 * 3 / 2 && frames < 44100 * 5 / 2, format!("{frames} frames in 2 s"));
    d.stop();
    pause(200);
    let held = heard.load(Ordering::Relaxed);
    pause(300);
    compare!(heard.load(Ordering::Relaxed), held);
    d.start(); // and goes on
    pause(500);
    verify!(heard.load(Ordering::Relaxed) > held + 44100 / 4);
    drop(d);
    let held = heard.load(Ordering::Relaxed);
    pause(100);
    compare!(heard.load(Ordering::Relaxed), held);
    // the test app has no RECORD_AUDIO: refused in words, and let go of whole
    let r = Device::open(true, 48000, 1, Latency::Normal, Callbacks { render: None, capture: Some(Box::new(|_, _, _| {})), moved: None });
    compare!(r.err().unwrap_or_default(), "OpenSL ES: could not open the microphone".to_string());
});

// Another listener of the system's takes the focus for a moment and gives it back, as a
// call or a voice assistant does: the app hears both, on its frame thread.
rdil_test!(AudioPhone, focus_lost_and_gained_is_heard, {
    use rdil_audio::focus::{self, Change};
    use rdil_sys::android::glue;
    use rdil_sys::android::jni::{Env, Val};
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut cx = rdil_ui::Cx::new();
    rdil_audio::install(&mut cx);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let h = heard.clone();
    let before = rdil_audio::focus_held();
    let id = focus::request(move |c| h.borrow_mut().push(c));
    verify2!(id != 0, "refused (a call under way?)");
    compare!(rdil_audio::focus_held(), before + 1);

    let (Some(env), Some(a)) = (Env::here(), glue::activity()) else {
        verify2!(false, "no activity");
        return;
    };
    let Some(am) = env.jstring("audio").and_then(|s| env.obj(&a.object, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;", &[Val::L(&s)])) else {
        verify2!(false, "no AudioManager");
        return;
    };
    let mut until = |n: usize| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while heard.borrow().len() < n && std::time::Instant::now() < end {
            rdil_core::post::run_posted(&mut cx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        heard.borrow().clone()
    };
    const ASK: &std::ffi::CStr = c"(Landroid/media/AudioManager$OnAudioFocusChangeListener;II)I";
    const LEAVE: &std::ffi::CStr = c"(Landroid/media/AudioManager$OnAudioFocusChangeListener;)I";
    // STREAM_MUSIC, AUDIOFOCUS_GAIN_TRANSIENT, with no listener: a client of its own
    compare!(env.int(&am, c"requestAudioFocus", ASK, &[Val::Null, Val::I(3), Val::I(2)]), Some(1));
    compare!(until(1), vec![Change::LostTransient]);
    env.int(&am, c"abandonAudioFocus", LEAVE, &[Val::Null]);
    compare!(until(2), vec![Change::LostTransient, Change::Gained]);
    focus::abandon(id);
    compare!(rdil_audio::focus_held(), before);
});
