//! Picture checks: a draw list grabbed through the OpenGL backend and compared with a
//! golden PNG (DIL's dil_test_grab). Needs the `grab` feature and a machine with OpenGL.

use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};
use rdil_test::grab::{Bitmap, MatchOptions, grab_draw_list, prepare_grab_context};

fn scene(shift: f32) -> DrawList {
    let mut dl = DrawList::new();
    dl.begin(ClipRect::new(0.0, 0.0, 64.0, 48.0));
    dl.add_rect_filled(Vec2::new(4.0 + shift, 6.0), Vec2::new(40.0 + shift, 30.0), 0xFF30_60C0, Corners::all(0.0), Flush::default());
    dl.add_rect_filled(Vec2::new(20.0, 16.0), Vec2::new(60.0, 44.0), 0x8010_8040, Corners::all(6.0), Flush::default());
    dl
}

#[test]
fn a_grab_matches_its_golden_and_not_another() {
    if !prepare_grab_context() {
        eprintln!("no OpenGL here: skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("rdil-grab-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let golden = dir.join("golden").join("scene.png");
    let golden = golden.to_str().unwrap();
    let stem = golden.trim_end_matches(".png");

    let shot = grab_draw_list(&scene(0.0), 64, 48);
    assert!(shot.ok() && shot.w == 64 && shot.h == 48 && shot.rgba.len() == 64 * 48 * 4);
    // the first rectangle's colour, opaque, where only it is; nothing in the corner
    let at = |b: &Bitmap, x: usize, y: usize| -> [u8; 4] { b.rgba[(y * b.w as usize + x) * 4..][..4].try_into().unwrap() };
    assert_eq!(at(&shot, 8, 8), [0xC0, 0x60, 0x30, 0xFF]);
    assert_eq!(at(&shot, 63, 0), [0, 0, 0, 0]);

    // no golden yet: it fails and leaves the .actual.png beside where the golden goes
    assert!(!shot.matches(golden, MatchOptions::default()));
    assert!(std::path::Path::new(&format!("{stem}.actual.png")).exists());
    // the golden is the PNG of the grab: it then matches exactly
    std::fs::copy(format!("{stem}.actual.png"), golden).unwrap();
    assert!(shot.matches(golden, MatchOptions { tolerance: 0.0, max_px: 0 }));

    // another picture: fails, with a .diff.png; and passes once that many pixels are allowed
    let moved = grab_draw_list(&scene(3.0), 64, 48);
    assert!(!moved.matches(golden, MatchOptions::default()));
    assert!(std::path::Path::new(&format!("{stem}.diff.png")).exists());
    assert!(moved.matches(golden, MatchOptions { tolerance: 0.02, max_px: 64 * 48 }));
    // a golden of another size never matches
    assert!(!moved.crop(0.0, 0.0, 32.0, 48.0).matches(golden, MatchOptions { tolerance: 1.0, max_px: 64 * 48 }));

    let part = shot.crop(3.5, 5.5, 10.0, 10.0);
    assert_eq!((part.w, part.h), (11, 11));
    assert_eq!(at(&part, 5, 5), at(&shot, 8, 8));
    assert!(!shot.crop(70.0, 0.0, 5.0, 5.0).ok());
    let _ = std::fs::remove_dir_all(&dir);
}
