//! Compiles the SQLite amalgamations in third_party (DECISIONS.md D14), as
//! dil/compiler/CMakeLists.txt and dil/sql/dil_sql.cmake do for DIL: each with its own -D
//! list (sqlite_defines.txt, sqlite322_defines.txt: copies of dil/sql's), and 3.22.0 with
//! every exported name renamed, read off its own `SQLITE_API` lines.

use std::fs;
use std::path::{Path, PathBuf};

/// One -D per line, `#` starts a comment.
fn defines(path: &Path) -> Vec<String> {
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read_to_string(path)
        .expect("a -D list")
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn apply(b: &mut cc::Build, defs: &[String]) {
    for d in defs {
        match d.split_once('=') {
            Some((k, v)) => b.define(k, v),
            None => b.define(d, None),
        };
    }
}

fn quiet(b: &mut cc::Build) {
    let msvc = b.get_compiler().is_like_msvc();
    // /W0, as dilc's CMake has it; -w elsewhere.
    b.warnings(false).cargo_warnings(false).flag(if msvc { "/W0" } else { "-w" });
}

/// Every name 3.22.0 exports, as dil/compiler/CMakeLists.txt finds them: on each line
/// that starts `SQLITE_API `, the first `sqlite3...` followed (after spaces) by one of
/// `(;=[`.
fn exported_names(amalgamation: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in amalgamation.lines().filter(|l| l.starts_with("SQLITE_API ")) {
        let b = line.as_bytes();
        let mut i = 0;
        while let Some(at) = line[i..].find("sqlite3").map(|x| x + i) {
            let mut end = at + 7;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                end += 1;
            }
            let mut k = end;
            while k < b.len() && b[k] == b' ' {
                k += 1;
            }
            if k < b.len() && b"(;=[".contains(&b[k]) {
                names.push(line[at..end].to_string());
                break;
            }
            i = at + 1;
        }
    }
    names.sort();
    names.dedup();
    names
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo"));
    let third = here.join("../../third_party");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo"));
    let metadata = std::env::var_os("CARGO_FEATURE_COLUMN_METADATA").is_some();

    if std::env::var_os("CARGO_FEATURE_BUNDLED").is_some() {
        let dir = third.join("sqlite");
        println!("cargo:rerun-if-changed={}", dir.join("sqlite3.c").display());
        let mut defs = defines(&here.join("sqlite_defines.txt"));
        if metadata {
            defs.retain(|d| d != "SQLITE_OMIT_DECLTYPE");
            defs.push("SQLITE_ENABLE_COLUMN_METADATA".into());
        }
        let mut b = cc::Build::new();
        b.file(dir.join("sqlite3.c")).include(&dir);
        apply(&mut b, &defs);
        clang_cl(&mut b);
        quiet(&mut b);
        no_unwind_tables(&mut b);
        b.compile("rdil_sqlite3");
    }

    if std::env::var_os("CARGO_FEATURE_ANDROID322").is_some() {
        let dir = third.join("sqlite-3.22.0");
        let src = dir.join("sqlite3.c");
        println!("cargo:rerun-if-changed={}", src.display());
        let text = String::from_utf8_lossy(&fs::read(&src).expect("SQLite 3.22.0's sqlite3.c")).into_owned();
        let mut rename = String::from("/* Written by rdil-sqlite's build.rs from SQLite 3.22.0's SQLITE_API lines: every\n * name the amalgamation exports, given rdil's own prefix. */\n#pragma once\n");
        for n in exported_names(&text) {
            rename += &format!("#define {n} rdil322_{n}\n");
        }
        let gen_dir = out.join("sqlite322");
        fs::create_dir_all(&gen_dir).expect("OUT_DIR");
        fs::write(gen_dir.join("rdil_sqlite322_rename.h"), rename).expect("OUT_DIR");
        fs::write(gen_dir.join("rdil_sqlite_322.c"), "#include \"rdil_sqlite322_rename.h\"\n#include \"sqlite3.c\"\n").expect("OUT_DIR");
        let mut defs = defines(&here.join("sqlite322_defines.txt"));
        if metadata {
            defs.push("SQLITE_ENABLE_COLUMN_METADATA".into());
        }
        let mut b = cc::Build::new();
        // Its own include path only: "sqlite3.c" must be 3.22's.
        b.file(gen_dir.join("rdil_sqlite_322.c")).include(&gen_dir).include(&dir);
        apply(&mut b, &defs);
        clang_cl(&mut b);
        quiet(&mut b);
        no_unwind_tables(&mut b);
        b.compile("rdil_sqlite322");
    }
}

/// DIL's release flags for C (dil/CMakeLists.txt): no unwind tables on Android and Linux, where
/// nothing walks a C frame (a panic aborts, and a native crash report reads the stack without
/// them). Measured on an app's Android library: -93 KB, SQLite's .eh_frame and its
/// outlined pieces. Debug builds keep them. DECISIONS D90.
fn no_unwind_tables(b: &mut cc::Build) {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if (os == "android" || os == "linux") && std::env::var("PROFILE").as_deref() == Ok("release") {
        b.flag("-fno-unwind-tables").flag("-fno-asynchronous-unwind-tables");
    }
}

/// Windows release builds: clang-cl at -Oz when build.ps1 found Visual Studio's (RDIL_CLANG_CL),
/// as DIL builds its C; MSVC's cl otherwise. An app's exe: -32 KB. DECISIONS D93.
fn clang_cl(b: &mut cc::Build) {
    println!("cargo:rerun-if-env-changed=RDIL_CLANG_CL");
    let windows = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if let Some(clang) = std::env::var_os("RDIL_CLANG_CL").map(std::path::PathBuf::from)
        && windows
        && std::env::var("PROFILE").as_deref() == Ok("release")
        && clang.is_file()
    {
        b.compiler(clang).flag("/clang:-Oz");
    }
}
