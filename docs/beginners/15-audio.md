# 15. Audio: rdil::audio

**Module:** `rdil-audio` — play sounds and music, record the microphone, make
sound from code. **Switch it on:** the `audio` feature, plus a feature per
extra format (`audio_mp3`, ...).

## Before you start

```toml
# Cargo.toml: `audio` alone plays WAV; add audio_mp3, audio_ogg, audio_flac,
# audio_opus, audio_record as needed
[features]
default = ["audio", "audio_mp3", "audio_ogg"]
audio = ["rdil/audio"]
audio_mp3 = ["rdil/audio_mp3"]
audio_ogg = ["rdil/audio_ogg"]

[package.metadata.rdil]
assets = ["sounds", "music"]
```

```rust
// build.rs: the audio elements (MediaPlayer, SoundEffect, ...)
rdilc::build::app(&["main.dil"], &rdilc::build::Options { modules: vec!["audio".to_string()], ..Default::default() });
```

- Each word adds only what it needs: `AUDIO` alone (WAV) costs about 30 KB;
  `mp3` adds 24 KB, `ogg` 26 KB, `flac` 40 KB.
- `record` adds the microphone (and its Android permission).
- `ASSETS` packs folders of sound files into the app. The folder must sit
  next to (or under) your `.dil` file, and a file in it is named by its path
  from there: `sounds/click.wav`.

Without `AUDIO`, writing `Audio { }` in a `.dil` is an error that tells you to
add the word.

## A click: SoundEffect

For short sounds — a tap, a ding — use `SoundEffect`. The sound is loaded once
and each `play()` starts a fresh copy, so quick taps overlap instead of cutting
each other off:

```dil
Clicker : Column {
    SoundEffect { id: click; source: "sounds/click.wav" }
    Button { text: "Tap"; onClicked: { click.play() } }
}
```

## Music: Audio

For longer sounds — music, a podcast — use `Audio`. It reads the file a little
at a time, and has play, pause, seek and position:

```dil
Jukebox : ColumnLayout {
    Audio {
        id: music
        source: "music/theme.ogg"
        loops: Audio.Infinite
        volume: 0.8
        onFocusLost: { music.pause() }      // another app started playing
    }

    Button {
        text: music.playing ? "Pause" : "Play"
        onClicked: { music.toggle() }
    }
    Slider {
        Layout.fillWidth: true
        to: music.duration                  // milliseconds
        value: music.position
        onMoved: { music.seek(value) }
    }
    Label { text: "{Math.round(music.position / 1000)} s of {Math.round(music.duration / 1000)} s" }
}
```

`playing`, `position`, `duration` and `status` update by themselves, so the
button label and the slider follow the music with no code.

**Audio focus.** On a phone, only one app should play at a time. When another
app starts (or a call comes in), your `Audio` gets `focusLost`. Nothing pauses
by itself — you decide, as `onFocusLost` does here.

## Recording

With `AUDIO record`:

```dil
Memo : Column {
    AudioRecorder {
        id: rec
        outputLocation: "memo.wav"          // in the app's own folder
    }
    Button {
        text: rec.recording ? "Stop" : "Record"
        onClicked: { if (rec.recording) { rec.stop() } else { rec.record() } }
    }
    ProgressBar { value: rec.level }        // a live loudness meter, 0..1
}
```

`record()` asks for the microphone permission the first time.

## Sound from code

For a synthesiser, a metronome or a tuner, Rust can fill the speaker's buffer
directly. The function runs on a special high-priority audio thread, many
times a second:

```rust
use rdil::audio::{Out, StreamOptions};

/// Keep what this returns: dropping it stops the sound.
fn start_tone() -> Out {
    let mut phase = 0.0f64;
    Out::open(&StreamOptions::default(), Box::new(move |out: &mut [f32], frames: usize, channels: usize| {
        let step = 2.0 * std::f64::consts::PI * 440.0 / rdil::audio::callback_rate() as f64; // an A, 440 Hz
        for i in 0..frames {
            for c in 0..channels {
                out[i * channels + c] = 0.2 * phase.sin() as f32;
            }
            phase += step;
        }
    }))
}
```

The one rule on the audio thread: **be quick**. No waiting on locks, no
memory allocation, no files. Anything slow there is heard as a click.

## Going further

- [Audio guide](../AUDIO.md) — effects, music, focus, recording, encoding MP3
  and Opus, latency
- `samples/audio` — the sample and device check
- [Audio reference](../REFERENCE.md#audio)

## Next

[16. Notifications](16-notifications.md)
