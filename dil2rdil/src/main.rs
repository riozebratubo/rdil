//! dil2rdil <dil app folder> <out folder> [--dilc <exe>] [--dil <dil folder>]
//!          [--libclang <folder>] [--name <package>] [--keep-gen]
//! dil2rdil --dump <dil app folder>      what libclang read of the native bodies (debug)

use dil2rdil::ast::Tree;
use dil2rdil::{clang, dilc, project};
use std::path::{Path, PathBuf};

fn usage() -> ! {
    eprintln!("usage: dil2rdil <dil app folder> <out folder> [--dilc <exe>] [--dil <dil folder>] [--libclang <folder>] [--name <package>] [--keep-gen]");
    std::process::exit(2)
}

/// rdil's repository (where this crate is) and the folder above it.
fn rust_dir() -> PathBuf {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.parent().map(Path::to_path_buf).unwrap_or(here)
}

fn dump(dir: &Path) -> Result<(), String> {
    let rust = rust_dir();
    let repo = rust.parent().map(|p| p.join("dil")).unwrap_or_default(); // the sibling DIL checkout (dils/dil)
    let app = project::read(dir)?;
    println!("{app:#?}");
    let dilc_exe = dilc::find_dilc(&repo).ok_or("no dilc")?;
    let out = std::env::temp_dir().join("dil2rdil-dump");
    let g = dilc::generate(&app, &dilc_exe, &repo.join("dil"), &out)?;
    for w in &g.warnings {
        println!("warning: {w}");
    }
    let cl = clang::Clang::load(&clang::find(&rust).ok_or("no libclang")?)?;
    let args: Vec<String> = vec![
        "-x".into(),
        "c++".into(),
        "-std=c++20".into(),
        format!("-I{}", repo.display()),
        format!("-I{}", out.display()),
        format!("-I{}", dir.display()),
    ];
    for (dil, cpp) in &g.units {
        let mut t = Tree::default();
        let dils = dil.to_string_lossy().replace('\\', "/");
        let d2 = dir.to_string_lossy().replace('\\', "/");
        let cpps = cpp.to_string_lossy().replace('\\', "/");
        let errs = cl.parse(cpp, &args, &mut t, &|f: &str| f == cpps || f == dils || f.starts_with(&d2) || f.ends_with(".dil.h"))?;
        for e in errs.iter().take(20) {
            println!("error: {e}");
        }
        println!("{} nodes, {} top", t.nodes.len(), t.top.len());
        for &id in &t.top {
            print_node(&t, id, 0, &dils);
        }
    }
    Ok(())
}

fn print_node(t: &Tree, id: usize, depth: usize, dil: &str) {
    let n = t.n(id);
    // only what is written in the .dil, or a function holding some of it
    let want = std::env::var("DUMP_FILE").unwrap_or_else(|_| dil.to_string());
    let mut ours = n.pfile.ends_with(want.as_str());
    if !ours {
        t.walk(id, &mut |c| ours |= t.n(c).pfile.ends_with(want.as_str()) && t.n(c).kind >= 100);
    }
    if !ours && depth > 0 {
        return;
    }
    if !ours && depth == 0 {
        return;
    }
    let r = n.refd.as_ref().map(|r| format!(" -> [{} {} '{}' tmpl='{}' {}:{}]", r.kind, r.qual, r.cty, r.template, r.file.rsplit('/').next().unwrap_or(""), r.line)).unwrap_or_default();
    println!("{:indent$}{} '{}' ty='{}' canon='{}' op={} toks={:?} @{}:{}{r}", "", n.kind, n.name, n.ty, n.cty, n.op, n.toks, n.pfile.rsplit('/').next().unwrap_or(""), n.pline, indent = depth * 2);
    for &c in &n.kids {
        print_node(t, c, depth + 1, dil);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--dump") {
        let Some(d) = args.get(1) else { usage() };
        if let Err(e) = dump(Path::new(d)) {
            eprintln!("dil2rdil: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut pos = Vec::new();
    let mut o = dil2rdil::convert::Options { app_dir: PathBuf::new(), out_dir: PathBuf::new(), rust: rust_dir(), dilc: None, dil_root: None, libclang: None, keep_gen: false, verbose: false };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dilc" => o.dilc = it.next().map(PathBuf::from),
            "--dil" => o.dil_root = it.next().map(PathBuf::from),
            "--libclang" => o.libclang = it.next().map(PathBuf::from),
            "--rust" => o.rust = it.next().map(PathBuf::from).unwrap_or(o.rust),
            "--keep-gen" => o.keep_gen = true,
            "-v" | "--verbose" => o.verbose = true,
            "-h" | "--help" => usage(),
            _ if a.starts_with('-') => usage(),
            _ => pos.push(a),
        }
    }
    if pos.len() != 2 {
        usage();
    }
    // its own form: the C++ is matched to the .dil by the file names dilc writes, and a
    // path through ".." named the same file another way (a native block found no method)
    // (not on Windows: canonicalize answers a \\?\ path there, which nothing else expects)
    o.app_dir = if cfg!(windows) { PathBuf::from(&pos[0]) } else { std::fs::canonicalize(&pos[0]).unwrap_or_else(|_| PathBuf::from(&pos[0])) };
    o.out_dir = PathBuf::from(&pos[1]);
    if let Err(e) = std::fs::create_dir_all(&o.out_dir) {
        eprintln!("dil2rdil: {}: {e}", o.out_dir.display());
        std::process::exit(1);
    }
    match dil2rdil::convert::convert(&o) {
        Ok(r) => {
            let natives_ok = r.natives.iter().filter(|(_, f)| f.is_empty()).count();
            println!(
                "dil2rdil: {} -> {}: native bodies {natives_ok}/{} whole, C++ items {} whole / {} in part / {} left out, {} todo_cxx! (dil2rdil-report.md)",
                o.app_dir.display(),
                o.out_dir.display(),
                r.natives.len(),
                r.done.len(),
                r.partial.len(),
                r.left_out.len(),
                r.todo_count()
            );
        }
        Err(e) => {
            eprintln!("dil2rdil: {e}");
            std::process::exit(1);
        }
    }
}
