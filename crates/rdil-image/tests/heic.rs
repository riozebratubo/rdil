//! HEIC through the platform (image-heic): the imageformats sample's sunset beside ffmpeg's
//! decode of it (tests/android-device/sunset_heic_ref.png), on this thread and a worker's;
//! something that is not a picture refused in words. Runs where the platform decodes HEIC
//! by itself: the Mac (ImageIO).

#![cfg(target_os = "macos")]

static HEIC: &[u8] = include_bytes!("../../../samples/imageformats/images/sunset.heic");
static PNG: &[u8] = include_bytes!("../../../tests/android-device/sunset_heic_ref.png");

#[test]
fn a_heic_is_ffmpegs() {
    let png = rdil_image::png::decode_png(PNG).expect("the reference");
    for heic in [rdil_image::heic::decode_heic(HEIC), std::thread::spawn(|| rdil_image::heic::decode_heic(HEIC)).join().expect("the worker")] {
        let p = heic.expect("decoded");
        assert_eq!((p.width, p.height, p.rgba.len()), (png.width, png.height, png.rgba.len()));
        let off: u64 = p.rgba.iter().zip(&png.rgba).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        let mean = off as f64 / p.rgba.len() as f64;
        eprintln!("{mean:.3} off a channel");
        assert!(mean < 1.5, "{mean:.2} off a channel");
    }
    assert_eq!(rdil_image::heic::decode_heic(b"not a picture").err().unwrap_or_default(), "ImageIO could not read the HEIC");
}
