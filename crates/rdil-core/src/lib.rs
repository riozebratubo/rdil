// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil-core: the pieces every rdil app runs on, with no platform and no drawing.
//!
//! - [`arena`]: `Arena<T>` and generational `Idx<T>` (DECISIONS.md D3, D13)
//! - [`bits`]: the dirty masks dilc's generated code ORs into (a write is one OR)
//! - [`entity`]: the component store, `Handle<T>`, and leasing a component out for a call,
//!   with re-entry queued until the lease ends (D13)
//! - [`signal`]: `Signal<C, A>`, `Connection`, `Receiver`
//! - [`post`]: tasks for the frame thread, from it or from any other thread
//! - [`timer`]: `after` / `every` for code, run by the frame loop
//! - [`trace`]: named slices for a system trace, where the host has one
//! - [`worker`]: `SerialWorker` (a thread of its own) and `Coalescer`
//! - [`text`]: a small formatter for numbers and text that avoids `core::fmt`
//! - [`log`]: one line to the platform's log, with a hook tests use
//! - [`hash`]: a fixed (unseeded) hasher for maps that need no DoS resistance
//! - [`strtab`]: static string tables packed for size (`str_table!`, `str_pairs!`)
//!
//! The concrete context an app's code receives (`Cx`) is put together by a higher crate:
//! everything here is generic over it, through the `*Host` traits.

// Visual Studio and WinDbg read these types from the PDB (R15; LLDB has
// debugger/lldb/rdil_lldb.py).
#![debugger_visualizer(natvis_file = "../natvis/rdil_core.natvis")]

pub mod arena;
pub mod background;
pub mod fs;
pub mod bits;
pub mod entity;
pub mod frame;
pub mod hash;
pub mod keys;
pub mod log;
pub mod pacing;
pub mod pod;
pub mod post;
pub mod signal;
pub mod strtab;
pub mod sysclock;
pub mod text;
pub mod timer;
pub mod trace;
pub mod used;
pub mod vecmap;
pub mod worker;

pub use arena::{Arena, Idx};
pub use bits::Bits;
pub use entity::{Entities, EntityHost, Handle};
pub use frame::{FrameHost, FrameTasks};
pub use post::{PostHost, Posted, Poster};
pub use signal::{Connection, Receiver, ScopedConnection, Signal};
pub use timer::{TimerHandle, TimerHost, Timers};
