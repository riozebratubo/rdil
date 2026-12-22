# What is in the binary, and why

Made for the size work of 2026-12-11 (`SIZES.md` has the results).

    .\tools\size\profile.ps1 -Sample blank -Name mine -Ship      builds it to be read, and as it ships
    python tools\size\reach.py target\size-profiles\blank-mine.so <command>

| command | question |
|---|---|
| `modules` | what is there, by crate and module |
| `retained [n] [re]` | what would go if nothing reached this function: the list to work down |
| `why <re>` | the chain of references from the app's entry to it |
| `who <re>` | what refers to it directly |
| `into <re>` | the doors: where code outside a part enters it |
| `cut <re>` / `only <re>` | the bytes that go with it, by module / by function |
| `lines <re>` / `inlined <re>` | one function's bytes, by its source lines / by what was inlined into it |
| `diff <other.so>` | two profiles |

- `generated.py <llvm-nm> <lib> [component]`: rdilc's code by what it is for.
- `dil_split.py <llvm-nm> <DIL's unstripped libmain.so>`: DIL's, to set beside it.
- `by_crate.py`: symbols alone, for a library built without `profile.ps1`.
- `guard.py <file> <Type> <fn>...`: puts an optional kind's flag in front of accessors.
- `profiles/`: the profiles of 2026-12-11, before and after.

The unstripped libraries are in `target\size-profiles` until `target` is cleaned.

On the Mac (Mach-O; after R12):

    tools/size/profile.sh blank mine [--arch aarch64] [--features a,b] [--lines]
    python3 -I tools/size/macho.py target/size-profiles/blank-mine.macho <command>

| command | question |
|---|---|
| `crates` / `modules` / `symbols [n]` | what is there (a function is the gap to the next symbol: Mach-O symbols carry no sizes) |
| `<prefix> [n]` | the functions of one crate or module |
| `diff <other.macho> [n]` | two profiles, by module |
| `lines <fn re> [n]` | the functions matching, their bytes by source file and line (a `--lines` build: line tables and a `.dSYM`; generated files show as `out/...`) |

`profile.sh` builds as `build-macos.sh` ships, unstripped and with ld64's deduplication off
(`-no_deduplicate`), so a byte stays in the function it came from; the shipped binary is a
few KB smaller.

## How an unused part stays out

`rdil_core::used` says it whole. In short: an optional kind has one flag, set by its
constructor and by nothing else. Where an app never reaches the constructor, the link-time
optimizer drops it, nothing sets the flag, the flag is the constant `false`, and all that is
behind it goes.

Adding a kind of element, or a service an app may not use:

1. `rdil_core::optional!(Kind);` and keep it in a `Store` (by index) or a `SideMap` (by
   item). Both set the flag when the first is put in, and answer "none" before.
2. The functions that always-running code calls into it (tick, paint, hit, forget...) ask
   the flag first, in an `#[inline(always)]` wrapper: `guard.py` writes it. The caller has to
   see the constant itself, or it keeps its side of the call.
3. Code behind the flag never sets it. One `set()` reachable from there keeps it all alive.
4. A host's service goes in a `Late` static, never in the `Cx`: a function pointer stored on
   the heap is linked whether or not anything calls it.
5. Check: `reach.py <blank> into <kind>` lists nothing.

## What made the rest big, to look for again

- A generic function with a cold path in it, used at hundreds of places (`Cx::with_global`,
  `Handle::update`): the part that is the same belongs in one `#[inline(never)]` function.
- A sort, a hash map or a tree for each pair of types: `ByItem`, `VecMap`, sorting places.
- The same sequence written by rdilc at every child (`kids.rs`), every anchor, every teardown.
- `f64` through `core::fmt` or `str::parse` in a log line: 23 KB. `rdil_core::text::fixed`,
  `rdil_sys::parse_f64`.
- Constants as large as what they stand for: `&[0; 65536]` was 64 KB of zeros.
- A `match` that dispatches to every kind (input handlers, a host's events): each arm behind
  its kind's flag, or the arm keeps the kind (`input::made`, `pick::OPENED`).
- A table of names loaded one by one, each written out (GL's entry points: 2.4 KB): one loop
  over a `const` list.
- On Apple platforms, `sel_registerName` at each message: selector references the loader fixes
  (`rdil_sys::apple_sel!`), as clang's `@selector` is. 17 KB in blank.
- A `retain(|&k| k != x)` written at each site: one `rdil_core::vecmap::remove_all`.
- A rule DIL's build applies that rdil's did not (`--no-tips`): compare the switches dilc gets.

## Setting rdil beside DIL (D90)

DIL's unstripped `build/arm64-v8a-<app>/libmain.so` is its shipped build (outliner, ICF, full
DWARF). Set it beside rdil's as shipped, not beside a `profile.ps1` profile:

    .\tools\size\profile.ps1 -Project ..\myapp -Name shipped -AsShipped
    python tools\size\shapes.py an app's files "^<main::\w+::\w+>::(flush|flush_level|rep\d+_flush)$"
    python tools\size\shapes.py an app's files "^ui::\w+(::Rep\d+)?::(flush|dil_flush_)\(" --dil

- `profile.ps1 -AsShipped`: outliner and ICF kept, into `target\size-shipped`. `-Project`
  takes an app outside the workspace (`..\myapp`), built against this tree.
- `shapes.py`: generated code by the shape of the site (a store into a node, a property handed
  to a child, a dirty test...): sites, bytes, bytes a site. `--dil` for dilc's C++,
  `--lines <shape>` to see a shape's lines. `--map <file.map>` reads a Windows exe (functions
  from link.exe's map, lines from its PDB through llvm-pdbutil; the build line is in its
  docstring).
- `try_flags.ps1 -Label x [-RustFlags ..] [-CFlags ..]`: one flag experiment, stripped size
  and the sections that move. `RDIL_CFLAGS` (tools/android/sdk.ps1) reaches the C crates.
- `try_flags_win.ps1 -Project <app> -Label x [-Msvc] [-Lld] [-RustFlags ..]`: the same for a
  Windows exe, its map kept in `target\maps`. `try_flags.sh [app]`: the Linux and macOS flags,
  each alone and together.
- `generics.py <file.map> [n]`: generic functions of a Windows exe by what all their copies weigh
  (`--lines <file>`: `cargo llvm-lines` output, those with copies). Where a shared body would pay.
- `wincalls.py <exe> <file.map> <re> [n]`: who calls a function in a Windows exe, by crate and by
  function: what keeps `core::fmt`'s float printer in, say.
- `lease-pointer.patch`: the component lease as one pointer, measured and not taken (D93).
- `winmap.py <file.map> [crate]`: a Windows exe's `.text` by crate (`-Clink-arg=/MAP:<file>`).
- Static text: `rdil_core::str_table!` / `str_pairs!` (4 B a string; a `&[&str]` is 16 B and a
  relocation each). Colours known at build time: numbers, not "#AARRGGBB" text.
- Vendored C: `no_unwind_tables` in the crate's build.rs (Android and Linux release).
- `dil_win_pdb.ps1 -Project <DIL app folder>`: a DIL app for Windows as shipped plus a PDB and a
  map, in `build\win64-<app>-sizepdb` (out\ untouched); then
  `shapes.py build\win64-<app>-sizepdb\<app>.exe "^ui::\w+(::Rep\d+)?::(flush|dil_flush_)\(" --dil --map build\win64-<app>-sizepdb\<app>.map`.
- `bykind.py <file.map> <re> [n] [--split]`: a Windows exe's generated code by method name, over
  every component; reads rdil's and DIL's maps.
- `inner.py <exe> <file.map> [--fn] [--in <re>] [--callee]`: generated code through inlining: each
  sample on the innermost line rdilc wrote (an exe built with `-Cdebuginfo=1`; ~2 minutes).
- `dis.py <exe> <file.map> <name end>`: one function of a Windows exe, disassembled, calls by name.
