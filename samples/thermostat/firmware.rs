// The thermostat as firmware: a static library a board's C links (pico/), which calls
// rdil_main() once the chip is up.
//
// On a microcontroller the standard library has a platform under it that does next to
// nothing (rdil-host-embedded's pico/README.md): memory comes from the board's C library,
// which is what the allocator here asks, and the clock, the panel and the buttons are the
// board's functions below.
//
// Built, and never run, by whoever wrote it: there was no board.

mod app;

use rdil_host_embedded::{Board, Display, Event, Host, PixelFormat};
use std::alloc::{GlobalAlloc, Layout};
use std::ffi::c_void;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn memalign(align: usize, size: usize) -> *mut c_void;
    fn realloc(p: *mut c_void, size: usize) -> *mut c_void;
    fn free(p: *mut c_void);

    // the board (pico/rdil_board_pico.c)
    fn rdil_board_begin(width: *mut i32, height: *mut i32, band_rows: *mut i32, layer_budget: *mut u32) -> i32;
    fn rdil_board_flush(x: i32, y: i32, w: i32, h: i32, pixels: *const u8);
    fn rdil_board_poll(kind: *mut i32, key: *mut i32, x: *mut f32, y: *mut f32) -> i32;
    fn rdil_board_now_us() -> u64;
    fn rdil_board_wait_ms(ms: u32);
}

/// The C library's heap: the one the board's own code uses, so there is one.
struct CHeap;

// SAFETY: malloc, memalign, realloc and free are the C library's, which keeps its own
// books; a block from memalign is freed by free; alignments past malloc's own (8) go to
// memalign and are never handed to realloc.
unsafe impl GlobalAlloc for CHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: (see the impl)
        unsafe { if l.align() <= 8 { malloc(l.size()).cast() } else { memalign(l.align(), l.size()).cast() } }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: Layout) {
        // SAFETY: (see the impl)
        unsafe { free(p.cast()) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if l.align() <= 8 {
            // SAFETY: (see the impl)
            return unsafe { realloc(p.cast(), size).cast() };
        }
        // SAFETY: a new block of the same alignment, the old one's bytes moved into it.
        unsafe {
            let n = memalign(l.align(), size).cast::<u8>();
            if !n.is_null() {
                std::ptr::copy_nonoverlapping(p, n, l.size().min(size));
                free(p.cast());
            }
            n
        }
    }
}

#[global_allocator]
static HEAP: CHeap = CHeap;

/// The Pico: an ST7789 on SPI taken in bands, three buttons.
struct Pico;

impl Board for Pico {
    fn begin(&mut self) -> Option<Display> {
        let (mut w, mut h, mut rows, mut budget) = (0i32, 0i32, 0i32, 0u32);
        // SAFETY: four valid places for the board to write to.
        if unsafe { rdil_board_begin(&mut w, &mut h, &mut rows, &mut budget) } == 0 {
            return None;
        }
        // a full frame is 150 KB over the bus: no faster than 30 a second
        Some(Display { width: w, height: h, format: PixelFormat::Rgb565, band_rows: rows, refresh_hz: 30, layer_budget: budget as usize, ..Display::default() })
    }

    fn flush(&mut self, x: i32, y: i32, w: i32, h: i32, pixels: &[u8]) {
        if pixels.len() >= w.max(0) as usize * h.max(0) as usize * 2 {
            // SAFETY: `pixels` holds the w x h 16-bit pixels the board is told of.
            unsafe { rdil_board_flush(x, y, w, h, pixels.as_ptr()) };
        }
    }

    fn poll(&mut self) -> Option<Event> {
        let (mut kind, mut key, mut x, mut y) = (0i32, 0i32, 0f32, 0f32);
        // SAFETY: four valid places for the board to write to.
        if unsafe { rdil_board_poll(&mut kind, &mut key, &mut x, &mut y) } == 0 {
            return None;
        }
        Some(match kind {
            1 => Event::Down { id: 0, x, y },
            2 => Event::Move { id: 0, x, y },
            3 => Event::Up { id: 0, x, y },
            4 | 5 => Event::Key { down: kind == 4, code: key, mods: 0, text: String::new(), repeat: false },
            _ => return None,
        })
    }

    fn now(&mut self) -> f64 {
        // SAFETY: no arguments, no state of ours.
        unsafe { rdil_board_now_us() as f64 * 1e-6 }
    }

    fn wait(&mut self, seconds: Option<f64>) {
        // nothing to sleep on but the clock: a button is looked at every 5 ms
        let ms = seconds.map_or(5.0, |s| (s * 1000.0).clamp(0.0, 5.0)) as u32;
        if ms > 0 {
            // SAFETY: no state of ours.
            unsafe { rdil_board_wait_ms(ms) };
        }
    }
}

/// What the board's main() calls. It returns only if there is no panel.
#[unsafe(no_mangle)]
pub extern "C" fn rdil_main() -> i32 {
    app::fonts();
    match Host::<app::Thermostat, Pico>::new_with(Pico, app::dil_init_modules) {
        Some(host) => host.run(),
        None => 1,
    }
}
