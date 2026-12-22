# Debugging rdil apps (R15)

DIL's the plan for rdil, by DECISIONS.md D75. Rust has no `#line`, so the .dil lines
reach a debugger through a map and a proxy:

| Piece | What | Where |
|---|---|---|
| `rdilc --debug-lines` | beside each generated `<module>.rs`, a `<module>.rs.dilmap`: the .rs lines each .dil statement, binding and native body became, and DIL's names for what rdilc made up (`Kinds::h3` is `MouseArea.onClicked`, `l0_s` is `s`). On by itself in a build with debug info (cargo's `DEBUG`), or `RDIL_DEBUG_LINES=1`, `Options { debug_lines: true }`. The generated code is the same with or without it | `rdilc/src/emit/debug_lines.rs` |
| `profile.rdbg` | what the debugger runs: no optimisation, full debug info (`cargo build -p <app> --profile rdbg` -> `target\rdbg\<app>.exe`) | `Cargo.toml` |
| `rdil-dap` | a DAP adapter on stdin/stdout that runs lldb-dap and translates: .dil breakpoints to .rs lines and back, frames named and placed in DIL's terms, locals by their DIL names, expressions in DIL's names, a step one DIL statement long. Any DAP client: Zed (zed's `rdil` adapter), VS Code, rdbg | `debugger/dap` |
| formatters | LLDB: Rust's own (the toolchain's `lldb_lookup.py`) and `lldb/rdil_lldb.py` (Color, Rect, Size, Point, Bits, DirtyBits, ItemId, arena ids; a component's DIL properties and elements by name from the maps). Visual Studio / WinDbg: natvis embedded in the PDB by `#![debugger_visualizer]` (rdil-ui, rdil-core) | `debugger/lldb`, `crates/*/natvis` |
| `rdbg` | DILdbg's counterpart: `rdbg.dil` (DIL's `dildbg.dil`, forked) compiled by rdilc, its engine in Rust: builds with cargo (or `build.ps1 -Debug` for Android), runs rdil-dap, breakpoints (also "break when Component.property changes", on its setter), call stack, threads, variables, watches, console, app output, attach; Android by DIL's recipe (lldb-server under run-as, `debug.dil.wait`) | `debugger/` |

The LLDB is DIL's pinned one (`dil/third_party/lldb`, `tools/dil-debugger/fetch_llvm.sh`);
`RDIL_LLDB_DAP` names another. Probed on Rust's PDBs: line breakpoints, stacks and variables
work.

    cargo build -p rdbg -p rdil-dap
    .\debugger\rdbg.ps1 -Project tests\debugger-lines -Break kinds\kinds.dil:51 -Run

Tests: `tests\debugger-lines` (the .dilmap golden, and every marked line resolving in the
built probe's PDB), `debugger\dap\tests\dap_session.py` (a scripted session through
rdil-dap: 14 checks), both in `tests\tooling.ps1`. `RDIL_DAP_TRACE` / `RDBG_TRACE` write every
DAP message to a file.

The Inspector tab and Reload talk to the server every debug build runs (rdil_ui::inspect,
DIL's dil/debug/dil_inspect.cpp; docs/REFERENCE.md "The live inspector and hot reload"), through
src/inspect.rs. `rdbg --hidden --inspect-check=<pid>` and `--reload-check=<project>` drive
them with no hands on the desktop (tools/inspect/rdbg_check.ps1). An app outside rdil's
workspace is built against the rdil its Manifest.json asks for, as build.ps1 does (D76).

Not in rdil yet: the Locals node opening by itself on a stop (the data is there; the screen's expand did not take, not
yet looked into); the Android session and Visual Studio's natvis were not run here.
