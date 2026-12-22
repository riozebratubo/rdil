# Size floor (R0)

What Rust costs before rdil adds anything. rustc 1.102.0-nightly (75a3786af 2026-11-30), measured 2026-12-05 by measure.ps1.
Bytes, stripped. DIL's `samples/blank` for comparison: libmain.so 448,896 (arm64, stripped, 2026-10-19), APK 256 KB.

| binary | plain (prebuilt std) | bstd (build-std, immediate-abort) |
|---|---|---|
| Windows exe | 109568 | 22016 |
| Android arm64-v8a .so | 261472 | 17160 |
| Android armeabi-v7a .so | 198068 | 6972 |
