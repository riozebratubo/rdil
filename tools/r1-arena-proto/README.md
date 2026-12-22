# R1 arena prototype (Q-R1.2)

How rdil's element arena should hold elements (DECISIONS.md D3). `main.rs` runs three forms
on a 20,001-node tree (a column of 4,000 rows; an app's ui::Main is about 19,000 nodes)
under a "component" of 64 properties with transitive dirty masks, as dilc emits them.

- **enum**: one `Vec` of slots. A slot holds the common fields plus an `enum Kind` payload.
  Generational ids are checked on every access.
- **dyn**: the same, with a `Box<dyn Element>` payload. That is an open set, but one heap
  allocation per node and a vtable call per operation.
- **unchecked**: the enum form with no bounds or generation check (the unsafe-core
  fallback).

The work measured:
- a frame: one property write, flush (its binding writes 40 text nodes), incremental
  layout, and paint of every node;
- write + flush + incremental layout alone;
- a full layout;
- a paint walk alone.

## Results (2026-12-05, Windows, x86_64, nightly-2026-12-01), µs

| build | form | frame | write+flush+incr layout | full layout | paint |
|---|---|---|---|---|---|
| opt z, `panic=abort` | enum | 1956-2292 | 32-35 | 292-325 | 1976-2088 |
| | dyn | 1998-2082 | 29-34 | 272-322 | 1887-2043 |
| | unchecked | 1898-1906 | 26 | 166-174 | 1710-1862 |
| **opt z, build-std + `immediate-abort` (rdil's release)** | **enum** | **1581** | **20** | **157** | **1534** |
| | dyn | 1604 | 26 | 166 | 1630 |
| | unchecked | 1798 | 25 | 164 | 1640 |
| opt 3, `panic=abort` | enum | 589 | 22 | 165 | 569 |
| | dyn | 596 | 24 | 164 | 550 |
| | unchecked | 565 | 20 | 150 | 547 |

What it shows:
1. **With rdil's release flags, the generation checks cost nothing measurable.** Under
   plain `panic=abort` the checks nearly doubled a full layout (292 vs 166 µs), because
   each failed check carries a formatted panic path that `opt-level = "z"` will not
   inline around. `immediate-abort` turns a check into a compare and a trap, and the
   difference goes away. So the unsafe form buys no speed here.
2. **enum vs dyn: the same speed.** The enum form saves 20,000 heap allocations (one `Vec`
   for the whole tree, like DIL's one allocation per screen, OPTIMIZATIONS #46) and 4 bytes
   a node. dyn is an open set.
3. **opt-level z is about 3x slower than 3 on the hot walks** (paint 1534 vs 569 µs).
   DIL already handles this: `DIL_SPEED_HOT` builds `dil_draw.cpp`, `dil.cpp`,
   `dil_item.cpp` and `dil_view.cpp` with -O2 on Android. rdil can do the same per crate
   (`[profile.release.package.<crate>] opt-level = 2`). This is OPTIMIZATIONS #53.
4. Paint dominates because this prototype paints every node every frame. DIL's paint
   caches and partial redraw (OPTIMIZATIONS #13, #14, #34) are what remove it.

Run: `cargo run --release -- <rounds>`. For rdil's release flags:
`RUSTFLAGS="-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none" cargo run --release -Zbuild-std=std,panic_abort --target x86_64-pc-windows-msvc --target-dir target/bstd`.
