//! Where lldb-dap, Rust's formatters and rdil's are.

use std::path::{Path, PathBuf};

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// rdil's repository (the folder with rust-toolchain.toml) at or above `from`.
pub fn rust_dir(from: &Path) -> Option<PathBuf> {
    let mut d = Some(from);
    while let Some(p) = d {
        if p.join("rust-toolchain.toml").exists() && p.join("rdilc").is_dir() {
            return Some(p.to_path_buf());
        }
        d = p.parent();
    }
    None
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// lldb-dap: `RDIL_LLDB_DAP` (or DIL's `DIL_LLDB_DAP`), the pinned LLDB DIL fetched
/// (dil/third_party/lldb, tools/dil-debugger/fetch_llvm.sh), one beside this program, or
/// one on PATH.
pub fn find_lldb_dap() -> Option<PathBuf> {
    for v in ["RDIL_LLDB_DAP", "DIL_LLDB_DAP"] {
        if let Ok(p) = std::env::var(v)
            && Path::new(&p).exists()
        {
            return Some(PathBuf::from(p));
        }
    }
    let name = format!("lldb-dap{EXE}");
    let mut d = Some(exe_dir());
    while let Some(p) = d {
        for c in [
            p.join("third_party").join("lldb").join("bin").join(&name),
            p.join("dil").join("third_party").join("lldb").join("bin").join(&name),
            p.join("lldb").join("bin").join(&name),
        ] {
            if c.exists() {
                return Some(c);
            }
        }
        d = p.parent().map(Path::to_path_buf);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(&name)).find(|c| c.exists())
}

fn rust_sysroot(rust: Option<&Path>) -> Option<PathBuf> {
    if let Ok(s) = std::env::var("RDIL_RUST_SYSROOT") {
        return Some(PathBuf::from(s));
    }
    let mut cmd = std::process::Command::new("rustc");
    cmd.args(["--print", "sysroot"]);
    if let Some(r) = rust {
        cmd.current_dir(r);
    }
    let out = cmd.output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// What lldb-dap runs first: Rust's formatters (the pinned toolchain's lldb_lookup.py),
/// rdil's (debugger/lldb/rdil_lldb.py), and a step-in that keeps out of std and the
/// runtime. Imported silently: an echo through lldb-dap's stream ends it on Windows.
pub fn init_commands() -> Vec<String> {
    let rust = rust_dir(&exe_dir()).or_else(|| std::env::current_dir().ok().and_then(|d| rust_dir(&d)));
    let mut c = Vec::new();
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "/"));
    if let Some(sys) = rust_sysroot(rust.as_deref()) {
        let lookup = sys.join("lib").join("rustlib").join("etc").join("lldb_lookup.py");
        if lookup.exists() {
            c.push(format!("command script import {}", q(&lookup)));
        }
    }
    if let Some(r) = &rust {
        let ours = r.join("debugger").join("lldb").join("rdil_lldb.py");
        if ours.exists() {
            c.push(format!("command script import {}", q(&ours)));
        }
    }
    c.push("settings set target.process.thread.step-avoid-regexp ^(std::|core::|alloc::|rdil_[a-z_]+::|<)".into());
    c.push("settings set plugin.jit-loader.gdb.enable off".into());
    c
}
