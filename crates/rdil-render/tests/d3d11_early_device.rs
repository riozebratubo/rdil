//! The Direct3D 11 device made on a thread (start_device): a texture asked for after the
//! thread is done but before any window's first begin() took the device is still made.
//! Before 2026-12-13 it got id 0 -- an app's glyph atlas pages, so its text came only
//! when a later page was made and its Font Awesome icons never did. DIL's be() waits for
//! the thread and ready_be() makes what waited; rdil's ready_be() now does both.
//! Its own file and one test: the device thread is once a process, the backend a thread's.
#![cfg(all(windows, feature = "d3d11"))]

use rdil_render::gpu::{self, Format, d3d11};

fn woke() {}

#[test]
fn textures_asked_for_before_the_first_frame_are_made() {
    // A build with another backend too (the workspace's, where `gl` is on) forwards to
    // whichever was selected, OpenGL until told: the host selects Direct3D 11 first (R20)
    #[cfg(any(feature = "gl", feature = "vulkan"))]
    gpu::select(gpu::Api::D3d11);
    // WARP: there on every Windows, a machine with no GPU included
    d3d11::start_device(true, true, woke);
    // while the thread runs (when it is still running): an id now, the texture later
    let early = gpu::create_texture(4, 4, Format::Rgba8, Some(&[7u8; 64]));
    assert_ne!(early, 0);
    for _ in 0..500 {
        if !d3d11::device_pending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!d3d11::device_pending(), "the device thread did not end in 5 s");
    // the thread done, no begin() yet: this one takes the device (and makes the one that
    // waited) instead of getting id 0
    let id = gpu::create_texture(8, 8, Format::R8, None);
    assert_ne!(id, 0, "a texture asked for before the first frame got no texture");
    gpu::update_texture(id, 0, 0, 8, 8, Format::R8, &[255u8; 64]);
    gpu::update_texture(early, 0, 0, 4, 4, Format::Rgba8, &[9u8; 64]);
    assert!(gpu::ready());
}
