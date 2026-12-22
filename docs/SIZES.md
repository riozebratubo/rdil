# Sizes: APK, Windows exe, Linux binary and AppImage, Mac executable and .app

How big an rdil app is, and how to find out where its bytes go.

The measured numbers, each sample next to DIL's, are in [../SIZES.md](../SIZES.md): filled a
platform at a time, both sides built from the same working tree. The goal (DECISIONS D12)
is an app no bigger than DIL's, or about 10 % over with the reason written there.

## What is measured

Stripped release binaries. A release build:

- rebuilds the standard library with the app (`-Zbuild-std`) at `opt-level = "z"`, with
  full LTO and one codegen unit;
- aborts on a panic (`-Cpanic=immediate-abort`), with no location strings or `Debug`
  formatting (`-Zlocation-detail=none`, `-Zfmt-debug=none`);
- links only what the app uses: every opt-in module is a Cargo feature (an app without
  `sql` has no SQLite), and a part of rdil-ui an app's screens never name is left out
  (D71: `rdil_core::used`).

| Platform | What the size is |
|---|---|
| Android | the APK (`out\<app>.apk`): `libmain.so` for arm64-v8a, the dex bridges, the resources, `dil.assets` |
| Windows | the exe in `out\<app>-win64\` |
| Linux | the binary in `out/<app>-linux-<arch>/` and the AppImage (the binary, `dil.assets`, the .desktop file and the icons under the AppImage runtime) |
| macOS | the executable in the `.app` (universal: arm64 + x86_64) and the `.app` zipped |

## Measuring an app

```powershell
.\build.ps1 samples\blank                     # out\blank.apk
.\build.ps1 samples\blank -Platform windows   # out\blank-win64\
.\tools\size-report.ps1 -Sample blank         # where the bytes went
```

`tools\size-report.ps1` (DIL's tool of the same name) prints the ELF sections, a table of
bytes per rdil crate and feature, the largest symbols and the APK's entries. `tools/size`
has the scripts behind it and the profiles (`tools/size/README.md`): `by_crate.py`,
`features.py` and `reach.py` say which crate or module a symbol belongs to and what pulled
it in.

## Keeping an app small

- Turn on only the features the app uses. A feature is code: `default = [...]` in the
  app's `Cargo.toml` is the list to keep short.
- Name only the controls a screen needs. rdilc compiles the controls the app's `.dil` files
  reach, nothing more.
- Leave `panic_messages` off in release unless a field report needs the messages.
- An app that writes no `ToolTip.*` gets no tooltip code (rdilc decides that from the
  app's files, as DIL does).
