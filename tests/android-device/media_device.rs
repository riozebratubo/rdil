// rdil-media on the phone (R14i; DIL's dil::media on Android): the DilMedia bridge loads
// from the embedded dex and answers -- MediaStore's version, a content URI, the access the
// test app has (none: its manifest asks for no media permission, so nothing of the
// phone's own pictures is read).
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs MediaPhone

use rdil_media::{Access, Kind, Query};
use rdil_test::*;

rdil_test!(MediaPhone, the_bridge_answers, {
    // MediaStore's volumes and their versions (API 29 on): only a loaded bridge says
    let v = rdil_media::version();
    verify2!(v.contains('='), v.clone());
    compare!(rdil_media::uri(Kind::Image, 42), "content://media/external/images/media/42".to_string());
    compare!(rdil_media::uri(Kind::Video, 7), "content://media/external/video/media/7".to_string());
    compare!(rdil_media::watch_uris().len(), 2);
    verify!(rdil_media::generation() >= 0);
});

rdil_test!(MediaPhone, no_permission_no_library, {
    compare!(rdil_media::access(), Access::None);
    // an app sees only what it put there itself without the permission: nothing here
    match rdil_media::items(&Query::default()) {
        Ok(v) => verify2!(v.iter().all(|i| i.id != 0), format!("{} items", v.len())),
        Err(e) => verify2!(!e.is_empty(), e),
    }
    verify!(rdil_media::thumbnail(Kind::Image, 1, 64, 64).is_err());
});

// HEIC (image_heic) through ImageDecoder: the sample's sunset beside ffmpeg's decode
// of it (sunset_heic_ref.png), on this thread and on a worker's; no HEIC, refused in words.
rdil_test!(HeicPhone, a_heic_is_ffmpegs, {
    static HEIC: &[u8] = include_bytes!("../../samples/imageformats/images/sunset.heic");
    static PNG: &[u8] = include_bytes!("sunset_heic_ref.png");
    let png = rdil_image::png::decode_png(PNG).expect("the reference");
    for heic in [rdil_image::heic::decode_heic(HEIC), std::thread::spawn(|| rdil_image::heic::decode_heic(HEIC)).join().expect("the worker")] {
        match heic {
            Ok(p) => {
                compare!((p.width, p.height, p.rgba.len()), (png.width, png.height, png.rgba.len()));
                let off: u64 = p.rgba.iter().zip(&png.rgba).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
                let mean = off as f64 / p.rgba.len() as f64;
                verify2!(mean < 1.5, format!("{mean:.2} off a channel"));
            }
            Err(e) => verify2!(false, e),
        }
    }
    compare!(rdil_image::heic::decode_heic(b"not a picture").err().unwrap_or_default(), "Android could not decode the HEIC".to_string());
});
