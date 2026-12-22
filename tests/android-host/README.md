# The Android host, driven on a phone

`hostprobe` is one screen with a button for everything rdil's Android host does for an app.
`android-host.ps1` builds it with accessibility, installs it as `com.example.rdil.hostprobe`,
presses the buttons, types, turns the phone, and reads what the app logs.

    .\tests\android-host\android-host.ps1 -Serial <adb serial>
    .\tests\android-host\android-host.ps1 -NoBuild -Only ime,window

`-NoBuild` drives what is installed. The a11y section needs a build with `-Accessibility`,
which the script's own build is.

The driver puts back the rotation, night mode, font scale and debug properties it found, so
set the phone as you want it left before starting. Nothing rings; one pulse of 30 ms buzzes.

The positions pressed are for a 1080 x 2400 phone in portrait.

## What is left to a person

- A share sheet, "open with" and the pickers are opened and backed out of. That the app
  chosen receives the right thing, and that a file picked comes back, is not driven.
- The camera: its permission is asked and refused, and no picture is taken.
- TalkBack: the tree it reads is checked (names, roles, places), not its voice or gestures.
- How a fling feels, and any keyboard but the one the phone has.
- Another phone: one with 16 KB pages, an older Android, a 120 Hz screen.

## Beside it

- `tests/rdil-test-device.ps1`: the suites that run inside an app on the phone (JNI, files,
  fonts, settings), arm64 and `-Abi armeabi-v7a`.
- `tests/android-bench/compare.ps1`: the same `.dil` built by DIL and by rdil, its size,
  start, memory and frames side by side.
