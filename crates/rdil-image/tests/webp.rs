//! rdil's WebP decoder against libwebp's, frame by frame (DIL's
//! tests/media-image-formats/webp-test.cpp, ported).
//!
//!     cargo test -p rdil-image --features image-webp --test webp
//!
//! DIL's make-webps.py writes lossy, lossless, alpha and animated WebPs with Pillow (some by
//! hand: raw and filtered alpha planes, blended partial frames) and, beside each, the RGBA
//! of every frame as libwebp composes it. The decoder does what libwebp does, so every
//! pixel of every frame has to match exactly. Needs Python with Pillow; without them the
//! reference cases are skipped (said), the hostile-file cases still run.
#![cfg(feature = "image-webp")]

use rdil_image::frames::shown_delay_ms;
use rdil_image::webp::{decode_webp, open_webp, webp_info};
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("rdil")
}

fn compare(what: &str, got: &[u8], want: &[u8], w: i32) -> Result<(), String> {
    let mut bad = 0usize;
    let mut first = None;
    let mut worst = 0;
    for (i, (g, x)) in got.iter().zip(want).enumerate() {
        let d = (*g as i32 - *x as i32).abs();
        if d != 0 {
            first.get_or_insert(i);
            bad += 1;
            worst = worst.max(d);
        }
    }
    if got.len() != want.len() {
        return Err(format!("{what}: {} bytes, not {}", got.len(), want.len()));
    }
    match first {
        None => Ok(()),
        Some(f) => {
            let px = f / 4;
            Err(format!("{what}: {bad} of {} bytes differ, by up to {worst}; first at ({}, {}) channel {}: {}, not {}", want.len(), px % w as usize, px / w as usize, f % 4, got[f], want[f]))
        }
    }
}

fn one(dir: &Path, name: &str) -> Result<(), String> {
    let base = dir.join(name);
    let txt = std::fs::read_to_string(base.with_extension("txt")).map_err(|e| e.to_string())?;
    let nums: Vec<i32> = txt.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    let (w, h, n) = (nums[0], nums[1], nums[2]);
    let durations = &nums[3..];
    let file = std::fs::read(base.with_extension("webp")).map_err(|e| e.to_string())?;
    let info = webp_info(&file)?;
    if (info.width, info.height, info.frames) != (w, h, n) {
        return Err(format!("{name}: webp_info says {}x{} {} frames", info.width, info.height, info.frames));
    }
    let mut r = open_webp(&file)?;
    if (r.width(), r.height(), r.frame_count()) != (w, h, n) {
        return Err(format!("{name}: the reader's size or frame count"));
    }
    let frame_ref = |i: i32| std::fs::read(dir.join(format!("{name}.{i}.rgba"))).map_err(|_| format!("{name} frame {i}: no reference"));
    for i in 0..n {
        let what = format!("{name} frame {i}");
        if n > 1 && r.delay_ms(i) != shown_delay_ms(durations[i as usize]) {
            return Err(format!("{what}: delay {} not {}", r.delay_ms(i), shown_delay_ms(durations[i as usize])));
        }
        r.next().map_err(|e| format!("{what}: {e}"))?;
        compare(&what, r.canvas(), &frame_ref(i)?, w)?;
    }
    // Round again, and seek back: an animation has to come out the same the second time,
    // and from a rewind.
    if n > 1 {
        r.seek(n - 1)?;
        r.seek(1)?;
        compare(&format!("{name} frame 1 after seeking back"), r.canvas(), &frame_ref(1)?, w)?;
    }
    let still = decode_webp(&file).map_err(|e| format!("{name}: decode_webp {e}"))?;
    compare(&format!("{name} decode_webp"), &still.rgba, &frame_ref(0)?, w)
}

#[test]
fn matches_libwebp_frame_by_frame() {
    let out = std::env::temp_dir().join("rdil-webp-test");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let script = repo().join("from-dil/tests/media-image-formats/make-webps.py");
    let made = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" }).arg("-I").arg(&script).arg(&out).status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("SKIPPED: make-webps.py did not run (Python with Pillow is needed)");
        return;
    }
    let list = std::fs::read_to_string(out.join("list.txt")).expect("list.txt");
    let mut fails = Vec::new();
    let mut count = 0;
    for name in list.lines().filter(|l| !l.is_empty()) {
        count += 1;
        match one(&out, name) {
            Ok(()) => eprintln!("ok   {name}"),
            Err(e) => {
                eprintln!("FAIL {name}: {e}");
                fails.push(e);
            }
        }
    }
    assert!(count > 10, "make-webps.py made only {count} files");
    assert!(fails.is_empty(), "{} of {count} WebPs differ from libwebp:\n{}", fails.len(), fails.join("\n"));

    // Cut short anywhere: either a clear refusal or a picture, never a crash.
    for f in ["lossy_q75.webp", "lossless_photo.webp"] {
        if let Ok(file) = std::fs::read(out.join(f)) {
            let mut cut = 12;
            while cut < file.len() {
                let _ = decode_webp(&file[..cut]);
                cut += file.len() / 7 + 1;
            }
        }
    }
}

#[test]
fn hostile_files_are_refused() {
    let junk = b"RIFF\x10\0\0\0WEBPVP8 \x04\0\0\0abcd";
    assert!(decode_webp(junk).is_err_and(|e| !e.is_empty()), "junk refused");

    // A simple WebP (no VP8X) whose header asks for 16383 x 16383: refused from the header,
    // before 1 GB of canvas is allocated for it.
    let huge_lossy = [b'R', b'I', b'F', b'F', 22, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b' ', 10, 0, 0, 0, 0x10, 0, 0, 0x9D, 0x01, 0x2A, 0xFF, 0x3F, 0xFF, 0x3F];
    let huge_lossless = [b'R', b'I', b'F', b'F', 18, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b'L', 5, 0, 0, 0, 0x2F, 0xFF, 0xFF, 0xFF, 0x0F, 0];
    assert!(webp_info(&huge_lossy).is_err(), "16383 x 16383 lossy refused from its header");
    assert!(webp_info(&huge_lossless).is_err(), "16383 x 16383 lossless refused from its header");
    assert!(decode_webp(&huge_lossy).is_err(), "16383 x 16383 lossy not decoded");
    assert!(open_webp(&huge_lossless).is_err(), "16383 x 16383 lossless not opened");

    // A VP8X chunk whose size runs past the file is refused as broken (DIL review
    // 2026-11-02h), and one of 4 GB - 1 too.
    let mut vp8x = [0u8; 40];
    vp8x[..20].copy_from_slice(&[b'R', b'I', b'F', b'F', 32, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b'X', 0x00, 0xFF, 0xFF, 0xFF]);
    assert!(decode_webp(&vp8x).is_err_and(|e| e.contains("VP8X")));
    vp8x[16] = 0xFF;
    assert!(decode_webp(&vp8x).is_err_and(|e| e.contains("VP8X")));

    // An animated VP8X canvas of 65536 x 65536 is too large (DIL review 2026-11-05c).
    let wide = [b'R', b'I', b'F', b'F', 22, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b'X', 10, 0, 0, 0, 0x02, 0, 0, 0, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0x00];
    assert!(webp_info(&wide).is_err_and(|e| e.contains("too large")));
    assert!(open_webp(&wide).is_err());
}
