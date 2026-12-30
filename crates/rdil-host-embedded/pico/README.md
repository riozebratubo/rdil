# rdil on a microcontroller

`tools/embedded/thermostat-pico.ps1` builds `samples/thermostat` as firmware for a
Raspberry Pi Pico 2 (RP2350). **Nobody has run it: there was no board.** This note says how
it is put together, because one part of it is not what it looks like.

## The standard library, on a chip with no operating system

rdil is written against Rust's standard library: strings, collections, `thread_local!`,
mutexes. A microcontroller target (`thumbv8m.main-none-eabi`) has none -- `std` is not
built for it, and the toolchain rdil is pinned to no longer builds it for an unknown
operating system at all.

`std` does have one platform that asks almost nothing of what is under it: the one written
for a zero-knowledge virtual machine (`target_os = "zkvm"`). It has no threads, no files
and no clock, and everything else it needs is a dozen C functions -- write these bytes,
give me memory, stop. That is exactly what a microcontroller can give.

So `thumbv8m.main-rdil-eabi.json` here is the Pico's processor **described to the compiler
as that platform**: the ARM target's own description with `"os": "zkvm"` and
`"singlethread": true`, and the floating-point unit turned on under the soft-float calling
convention the Pico SDK uses. The dozen functions are at the end of `rdil_board_pico.c`.
`std` is compiled for it by cargo's `-Zbuild-std`, which the pinned nightly has.

It is a borrowed name, and it has the costs of one:

- it leans on how `std` is laid out inside, which a newer toolchain may move (the pin in
  `rust-toolchain.toml` is what it was written against);
- anything in rdil that is `#[cfg(target_os = ...)]` sees `zkvm`. rdil's own code asks
  `any(windows, unix)` where it means "is there a system under me";
- what `std` cannot do there panics when asked: `Instant::now()`, `SystemTime::now()`,
  files. rdil's runtime asks none of them on this path -- `rdil_core::sysclock` is what it
  asks in their place, and the frame clock is the board's -- and a thread that cannot be
  started (a picture's decoder) has its work done in place. The firmware was read for it:
  no function in the linked program still calls one of those.

The alternative is rdil without the standard library, which is every `HashMap`, every
`thread_local!` and every `f32::sqrt()` in it. That is a different port.

## The pieces

- `thumbv8m.main-rdil-eabi.json` -- the target.
- `rdil_board_pico.c` -- the chip brought up, an ST7789 panel on SPI taken in bands, three
  buttons, the clock, and the standard library's dozen functions. Its `main()` calls the
  app's `rdil_main()`.
- `CMakeLists.txt` -- the Pico SDK's build of that file, linked with the app's static
  library.
- an app's `firmware.rs` (`samples/thermostat`) -- the allocator (the C library's `malloc`),
  the board as a `rdil_host_embedded::Board`, and `rdil_main()`.

## What to check first on a board

That it starts: the heap an rdil app needs against the 520 KB there is has only been
measured on a PC. Then the panel's colours and orientation (the initialisation is DIL's
`dil_board_pico.cpp`, which nobody has run either), then the three buttons. What a panic
says, and rdil's log, come out of the UART.
