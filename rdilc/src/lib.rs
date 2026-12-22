//! rdilc: rdil's compiler, DIL's dilc re-created.
//!
//! The front end reads `.dil` (and `.req`, `.qry`, `.nav`) exactly as dilc does: the same
//! tokens, the same AST, the same checks, and byte-identical diagnostics (DECISIONS.md
//! D14). `native { }` bodies are Rust by default, or C++ with `--native-cxx` (the
//! differential tool, dil2rdil).
//!
//! - [`diag`]: locations and diagnostics
//! - [`lexer`]: the tokenizer
//! - [`ast`]: the syntax tree

/// rdil's version, from rdil_version.txt (DECISIONS.md D12): what `--version` says
/// and every generated file is stamped with.
pub const VERSION: &str = include_str!("../../rdil_version.txt").trim_ascii();

pub mod ast;
pub mod build;
pub mod build_android;
pub mod build_linux;
pub mod build_macos;
pub mod build_assets;
pub mod build_windows;
pub mod catalog;
pub mod icons_mode;
pub mod diag;
pub mod cxx_names;
pub mod dump_load;
pub mod emit;
pub mod font_subset;
pub mod format;
pub mod glsl;
pub mod infer_id;
pub mod inherit;
pub mod lexer;
pub mod lint;
pub mod lsp;
pub mod loader;
pub mod nav;
pub mod parser;
pub mod qry;
pub mod req;
pub mod sema;
pub mod stack;
pub mod svg;
