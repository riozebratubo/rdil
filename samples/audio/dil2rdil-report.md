# dil2rdil report: ../dil/samples/audio

Converted to `build/dil2rdil/audio`.

| | count |
|---|---|
| native bodies translated whole | 5 of 5 |
| C++ items translated whole | 2 |
| C++ items translated in part | 4 |
| C++ items left out | 1 |
| statements left as `rdil::todo_cxx!` | 10 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `AudioSample.startMetronome`: translated
- `AudioSample.stopMetronome`: translated
- `AudioSample.setBpm`: translated
- `AudioSample.readBeat`: translated
- `AudioSample.deviceLine`: translated

## C++ translated in part

- `app::metronome_start`
  - audio_app.h:78: a call to `app::metronome`
  - audio_app.h:79: the variable `app::metronome_start::m`
  - audio_app.h:90: the variable `app::metronome_start::m`
  - audio_app.h:91: the variable `app::metronome_start::m`
  - audio_app.h:92: the variable `app::metronome_start::m`
- `app::metronome_stop`
  - audio_app.h:97: a call to `app::metronome`
  - audio_app.h:98: the variable `app::metronome_stop::m`
  - audio_app.h:100: the variable `app::metronome_stop::m`
- `app::metronome_bpm`
  - audio_app.h:105: a call to `app::metronome`
- `app::metronome_beat`
  - audio_app.h:111: a call to `app::metronome`

## C++ left out (commented in the Rust)

- `app::metronome`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `app::device_line`
- `dil_main`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- sounds
