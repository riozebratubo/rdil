# DIL in Zed, for rdil (zed)

DIL's `zed/` for rdil (R15, DECISIONS.md D75). `.\zed\install.ps1 [-Project <dir>]
[-Keymap]`, then in Zed: command palette → `zed: install dev extension` →
`zed\extension`. Run the script again after rebuilding rdilc
(`cargo build -p rdilc --release`) and restart the language server. Install this extension
or DIL's `zed\extension`, not both: both claim `.dil`.

| What | Where |
|---|---|
| Language server: `rdilc --lsp [--no-lint]` -- diagnostics from `rdilc --check --lint` (unsaved buffers included; options read from the app's `build.rs`, its `Cargo.toml` features and `[package.metadata.rdil]`), completion, hover, go to definition, outline, workspace symbols, formatting | `rdilc/src/lsp/` (dilc's dil_lsp.cpp) |
| Which server: the worktree's build file -- a `Cargo.toml` naming rdil starts `rdilc`, a `CMakeLists.txt` starts `dilc` (D75). Zed starts one server per worktree, not per file, so the worktree's root decides; `"lsp": {"dil-lsp": {"settings": {"server": "rdilc"}}}` picks one for a folder holding both (this repository's root) | `zed/extension/src/lib.rs` |
| Formatter: `rdilc --format [--write\|-i\|--check] [--path p] [--native-cxx] [file...]`, byte for byte dilc's | `rdilc/src/format.rs` |
| Linter: `rdilc --lint <file...>`, `rdilc --lint-rules`, `.dillint`, `// dil-lint: disable <rule>`; in a build with `[package.metadata.rdil] lint = true` (DIL's `LINT`) or `Options { lint: true }` | `rdilc/src/lint.rs` |
| Whole-app check: `rdilc --check-app --all [--lint] <file\|dir>` | `rdilc/src/lsp/server.rs` |
| Debugger: the extension's `rdil` debug adapter is rdil-dap (lldb-dap with .dil lines); `install.ps1` writes `.zed/debug.json` with a scenario per app built with `cargo build -p <app> --profile rdbg` | `debugger/dap` |
| Grammars: `.dil` (`tree-sitter-dil`, its scanner counting `native { }` bodies as Rust), `.req`/`.qry` (`tree-sitter-dilblocks`), `.nav` (`tree-sitter-dilnav`); Rust injected in `native {}`, SQL in `.qry` | `zed/tree-sitter-*` |
| Tasks (check, check app, format, build APK / exe, install, preview, screenshot, debugger, logcat), settings, debug scenarios → `<project>\.zed\` | `zed/project`, `install.ps1` |
| Snippets → `%APPDATA%\Zed\snippets` (the same as DIL's); key bindings `-Keymap` (`ctrl-k r` then c check, a app, p preview, s shot, b build, i install, l logcat, d debugger) | `zed/snippets`, `zed/keymap.json` |

Tests (`tests\tooling.ps1` runs them with the rest of R15's):
`python zed/tools/lsp-smoke.py` (the server, 16 checks),
`python zed/tools/grammar-errors.py` (the grammar over the repository's .dil files; the same 16 of
633 fail with DIL's grammar: grammar gaps, not the Rust scanner), and `cargo check` in
`zed/extension`. Not checked here: Zed itself loading the extension, the debug
adapter in Zed's debugger, VS Code.
