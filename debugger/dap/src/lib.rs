//! rdil-dap (R15, DECISIONS.md D75): the Debug Adapter Protocol between a client and
//! lldb-dap, with the .dilmap between them, so .dil lines are what a debugger shows. The
//! maps are also what debugger names frames and locals with ([`dilmap`]).

pub mod dilmap;
pub mod proxy;
mod setup;

pub use setup::{find_lldb_dap, init_commands, rust_dir};
