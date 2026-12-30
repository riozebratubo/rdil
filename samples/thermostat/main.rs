// The thermostat on a PC: the app on a board in memory (rdil-host-embedded's MemoryBoard),
// a 320 x 240 RGB565 panel taken in bands, as the Pico's is. It runs for a second of the
// board's clock, with the taps asked for, and writes what the panel then shows.
//
//     thermostat [--tap X,Y]... [--framebuffer] [--bake-glyphs <file>] <out.bmp>
//
// --bake-glyphs writes the glyph atlas the run ends with -- every character the faces
// have, at every size it drew -- for a build to carry (THERMOSTAT_GLYPHS=<file>); the run
// that makes them uses none made before.

mod app;

use rdil_host_embedded::{Host, MemoryBoard, PixelFormat};

fn main() -> std::process::ExitCode {
    let mut out = None;
    let mut taps = Vec::new();
    let mut bands = 20;
    let mut bake = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--tap" => {
                let v = args.next().unwrap_or_default();
                let Some((x, y)) = v.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))) else {
                    eprintln!("thermostat: --tap X,Y");
                    return 2.into();
                };
                taps.push((x, y));
            }
            "--framebuffer" => bands = 0,
            "--bake-glyphs" => bake = args.next(),
            _ => out = Some(a),
        }
    }
    let Some(out) = out else {
        eprintln!("thermostat [--tap X,Y]... [--framebuffer] <out.bmp>");
        return 2.into();
    };

    let (w, h) = (320, 240);
    let mut board = MemoryBoard::new(w, h, PixelFormat::Rgb565, bands);
    let mut at = 0.3;
    for (x, y) in &taps {
        board = board.tap(at, *x, *y);
        at += 0.5;
    }
    let board = board.end_at(at + 1.0);

    app::fonts();
    if bake.is_some() {
        rdil_host_embedded::add_glyphs(None);
    }
    let Some(mut host) = Host::<app::Thermostat, MemoryBoard>::new_with(board, app::dil_init_modules) else { return 1.into() };
    while host.step() {}
    let a = rdil_render::font::atlas_stats();
    let baked = rdil_render::font::baked_pages();
    println!("panel {w} x {h} RGB565: {} frames built, {} shown; {} bytes to the panel; glyph atlas {} page(s) of {} x {}, {} baked, {} glyphs", host.frames, host.shown, host.board.sent_bytes, a.pages, a.page_w, a.page_h, baked, a.glyphs);
    if let Some(file) = bake {
        match rdil_render::font::write_baked(true).map(|b| std::fs::write(&file, b)) {
            Some(Ok(())) => println!("glyphs baked: {file}"),
            _ => {
                eprintln!("thermostat: {file} could not be written");
                return 1.into();
            }
        }
    }

    // a 24-bit BMP, bottom row first
    let rgba = host.board.rgba();
    let row = (w as usize * 3).div_ceil(4) * 4;
    let mut bmp = Vec::with_capacity(54 + row * h as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((54 + row * h as usize) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&w.to_le_bytes());
    bmp.extend_from_slice(&h.to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&[0; 24]);
    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let p = &rgba[(y * w as usize + x) * 4..][..3];
            bmp.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        bmp.resize(bmp.len() + row - w as usize * 3, 0);
    }
    if let Err(e) = std::fs::write(&out, bmp) {
        eprintln!("thermostat: {out}: {e}");
        return 1.into();
    }
    0.into()
}
