//! `rdilc --lsp`: a Language Server Protocol server for .dil, .req, .qry and .nav (dilc's
//! dil_lsp.cpp), so an editor (zed) shows what rdilc would say while a file is typed.
//!
//! Diagnostics are rdilc itself: the server runs this binary again with --check (and
//! --overlay for what the editor has not saved) against the options the app's build.rs
//! gives rdilc's build, so what the editor underlines is what the build would refuse.
//! Symbols, definitions, hover and completion come from rdilc's own lexer and parser.

pub mod config;
pub mod json;
pub mod proc;
mod server;
pub mod text;

pub use server::{check_app_main, lsp_main};

#[derive(Clone, Debug, Default)]
pub struct LspOptions {
    /// this binary, for the --check runs
    pub self_path: String,
    /// where the controls live (rdil's own when empty)
    pub controls_dir: String,
    /// the style an app that names none gets
    pub default_style: String,
    /// the --check runs lint too
    pub lint: bool,
    /// --lsp-child: what runs the checks instead of this binary (probes)
    pub child: String,
}
