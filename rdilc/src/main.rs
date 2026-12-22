//! rdilc's command line. It grows with the front end:
//!
//! - `--tokens <file>`: the token stream
//! - `--parse <file>...`: lex and parse each file as dilc's `--registry` run does (no
//!   imports, no sema), reporting as dilc reports: what the differential tool compares
//!
//! `--native-cxx` reads native bodies as C++, as dilc does (DECISIONS.md D14).

use rdilc::diag::Diags;
use rdilc::lexer::{LexOptions, NativeLang, lex};
use rdilc::loader::source_text;
use rdilc::parser::{NEST_COMPILING, parse};

/// dilc's report_warnings().
fn report_warnings(d: &Diags) {
    for w in d.warnings() {
        eprintln!("{}:{}:{}: warning: {}", d.file(), w.loc.line, w.loc.col, w.msg);
    }
}

/// dilc's check_unused_components(): a Component nothing in its file names is never made,
/// so the run checks nothing inside it. Each is said once as a warning, and the file is
/// loaded and checked again with them made as if created; that run's errors inside them
/// join `diags`. Nothing of the second run is kept.
fn check_unused_components(input: &str, file: &rdilc::ast::File, diags: &mut Diags, opt: &rdilc::sema::info::SemaOptions) {
    use std::sync::atomic::Ordering;
    if file.unused_components.is_empty() {
        return;
    }
    for u in &file.unused_components {
        diags.warn(
            u.begin,
            format!(
                "Component '{}' is never used: nothing creates it, and no delegate, sourceComponent or initialItem names it, so nothing is made of it (it is still checked)",
                u.id
            ),
        );
    }
    rdilc::parser::MAKE_UNUSED_COMPONENTS.store(true, Ordering::Relaxed);
    let mut again = Diags::new(input);
    let mut copy = rdilc::ast::File::default();
    let mut stack = Vec::new();
    let mut infos = Vec::new();
    if rdilc::loader::load_file(std::path::Path::new(input), &mut copy, &mut again, &mut stack, false) {
        rdilc::sema::run::Sema::new(&mut again, opt).run(&mut copy, &mut infos);
    }
    rdilc::parser::MAKE_UNUSED_COMPONENTS.store(false, Ordering::Relaxed);
    let before = |a: &rdilc::diag::Loc, b: &rdilc::diag::Loc| a.line < b.line || (a.line == b.line && a.col <= b.col);
    for d in again.items() {
        for u in &file.unused_components {
            if d.loc.file == 0 && before(&u.begin, &d.loc) && before(&d.loc, &u.end) {
                diags.error(d.loc, d.msg.clone());
                break;
            }
        }
    }
}

/// dilc's `--lint` over several inputs: one file a run, the same options, the worst exit.
fn lint_each(args: &[String], inputs: &[String]) -> i32 {
    let me = std::env::current_exe().unwrap_or_else(|_| "rdilc".into());
    let mut worst = 0;
    for input in inputs {
        let mut cmd = std::process::Command::new(&me);
        for a in args {
            if !inputs.contains(a) {
                cmd.arg(a);
            }
        }
        cmd.arg(input);
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let rc = cmd.status().ok().and_then(|s| s.code()).unwrap_or(2);
        worst = worst.max(rc);
    }
    worst
}

/// dilc's report(): warnings, then each error (an imported file's under its own name),
/// then the count.
fn report(d: &Diags) -> i32 {
    report_warnings(d);
    for e in d.items() {
        let file = rdilc::diag::loc_file_name(e.loc.file).unwrap_or_else(|| d.file().to_string());
        eprintln!("{file}:{}:{}: error: {}", e.loc.line, e.loc.col, e.msg);
    }
    let n = d.items().len();
    eprintln!("dilc: {n} {}", if n == 1 { "error" } else { "errors" });
    1
}

/// One file as dilc's write_registry() reads it: lexed, then parsed.
fn parse_file(input: &str, native: NativeLang) -> i32 {
    let Ok(bytes) = std::fs::read(input) else {
        eprintln!("dilc: cannot read {input}");
        return 1;
    };
    let src = source_text(&bytes);
    let mut diags = Diags::new(input);
    let toks = lex(&src, &mut diags, LexOptions { native, ..LexOptions::default() });
    if diags.failed() {
        return report(&diags);
    }
    let file = parse(&toks, &mut diags, false, NEST_COMPILING);
    if diags.failed() {
        return report(&diags);
    }
    // a file of globals alone -- a style's theme.dil -- is fine
    if file.components.is_empty() && file.globals.is_empty() && file.native_elements.is_empty() && file.native_types.is_empty() {
        eprintln!("{input}: error: no component declared");
        return 1;
    }
    // two classes of one name in one namespace would not link (dilc's registry check, here
    // within the one file)
    let mut names: Vec<&str> = Vec::new();
    for c in &file.components {
        if names.contains(&c.name.as_str()) {
            eprintln!("{input}:{}:{}: error: component '{}' is also declared in {input}", c.loc.line, c.loc.col, c.name);
            return 1;
        }
        names.push(&c.name);
    }
    0
}

/// `--dump-req <file.req>`: the file's blocks as they stand once `use` is resolved
/// (dilc's compile_req() with dump set; the emitters are R3's).
fn dump_req(input: &str, native: NativeLang, check_only: bool) -> i32 {
    use rdilc::req::{ast::ReqSemaOptions, parser::req_parse, req_file_ns, sema};
    let Some(src) = rdilc::loader::read_file(std::path::Path::new(input)) else {
        eprintln!("dilc: cannot read {input}");
        return 1;
    };
    let mut diags = Diags::new(input);
    let toks = lex(&src, &mut diags, LexOptions { native, ..LexOptions::default() });
    let mut file = req_parse(&toks, &mut diags);
    // fs::path::parent_path().generic_string()
    let dir = std::path::Path::new(input).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let sopt = ReqSemaOptions { dir, file_ns: req_file_ns(input) };
    if !sema::req_analyze(&mut file, &mut diags, &sopt) {
        return report(&diags);
    }
    report_warnings(&diags);
    if file.blocks.is_empty() {
        eprintln!("{input}: error: no request declared");
        return 1;
    }
    if check_only {
        return 0;
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(&rdilc::loader::source_bytes(&sema::req_dump(&file)));
    0
}

/// `rdilc api.req -o <dir>`: one .req compiled alone (dilc's own: its .req.h/.req.cpp), its
/// Rust written as `<dir>/<stem>.req.rs` -- what DIL's tests/net-req/req-error-test.ps1
/// runs for its cases (added in R18; before, a lone .req fell through to the usage).
fn compile_req(args: &[String], native: NativeLang) -> i32 {
    use rdilc::req::{ast::ReqSemaOptions, emit::{req_emit_rust, ReqEmitOptions}, parser::req_parse, req_file_ns, sema};
    let out = args.iter().position(|a| a == "-o").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| ".".into());
    let Some(input) = args.iter().enumerate().find(|(i, a)| a.ends_with(".req") && !(*i > 0 && args[i - 1] == "-o")).map(|(_, a)| a.clone()) else {
        eprintln!("dilc: no .req file given");
        return 2;
    };
    let Some(src) = rdilc::loader::read_file(std::path::Path::new(&input)) else {
        eprintln!("dilc: cannot read {input}");
        return 1;
    };
    let mut diags = Diags::new(&input);
    let toks = lex(&src, &mut diags, LexOptions { native, ..LexOptions::default() });
    let mut file = req_parse(&toks, &mut diags);
    let dir = std::path::Path::new(&input).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let ns = req_file_ns(&input);
    let sopt = ReqSemaOptions { dir, file_ns: ns.clone() };
    if !sema::req_analyze(&mut file, &mut diags, &sopt) {
        return report(&diags);
    }
    report_warnings(&diags);
    if file.blocks.is_empty() {
        eprintln!("{input}: error: no request declared");
        return 1;
    }
    let name = std::path::Path::new(&input).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let runnable = rdilc::req::http::req_emit_http(&file, &rdilc::req::http::ReqHttpOptions { source_name: name.clone(), secrets: args.iter().any(|a| a == "--dump-secrets") });
    let text = req_emit_rust(&file, &ReqEmitOptions { source_name: name.clone(), file_ns: ns });
    let _ = std::fs::create_dir_all(&out);
    let to = std::path::Path::new(&out).join(format!("{}.rs", name));
    if std::fs::write(&to, text).is_err() {
        eprintln!("dilc: cannot write {}", to.display());
        return 1;
    }
    // ...and the same requests as something a person can run by hand, with credentials
    // redacted unless --dump-secrets said otherwise
    for (ext, text) in [("http", &runnable.http), ("curl.sh", &runnable.curl)] {
        let _ = std::fs::write(std::path::Path::new(&out).join(format!("{name}.{ext}")), rdilc::loader::source_bytes(text));
    }
    0
}

/// `--requests api.req`: each .req through the same lex, parse and resolve that compiling
/// it does, its blocks kept by their id (dilc's load_requests()). Its warnings belong to
/// the run that compiles it.
fn load_requests(files: &[String], ns: &str, native: NativeLang) -> Option<rdilc::req::ast::ReqCatalog> {
    use rdilc::req::{ast::*, parser::req_parse, req_file_ns, sema::req_analyze};
    use std::rc::Rc;
    let mut out = ReqCatalog::default();
    for input in files {
        let Ok(bytes) = std::fs::read(input) else {
            eprintln!("dilc: cannot read {input}");
            return None;
        };
        let mut diags = Diags::new(input);
        let toks = lex(&source_text(&bytes), &mut diags, LexOptions { native, ..LexOptions::default() });
        let mut file = req_parse(&toks, &mut diags);
        let sopt = ReqSemaOptions { dir: parent_dir(input), file_ns: req_file_ns(input) };
        if !req_analyze(&mut file, &mut diags, &sopt) {
            report(&diags);
            return None;
        }
        let file = Rc::new(file);
        let stem = std::path::Path::new(input).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for (bi, b) in file.blocks.iter().enumerate() {
            if let Some(seen) = out.find(&b.id) {
                eprintln!("{input}: error: two requests have the id '{}'; the other is in {}", b.id, out.entries[seen].source);
                return None;
            }
            out.entries.push(ReqCatalogEntry { file: file.clone(), block: bi, header: format!("{stem}.req.h"), ns: ns.into(), source: input.replace('\\', "/") });
        }
    }
    Some(out)
}

/// `--queries app.qry`: each .qry through the parse, resolve and check that compiling it
/// does, each against the others' Databases, its runnable blocks kept by their id (dilc's
/// load_queries()).
fn load_queries(files: &[String], ns: &str, native: NativeLang) -> Option<rdilc::qry::ast::QryCatalog> {
    use rdilc::qry::{ast::*, check::qry_check, parser::qry_parse, sema::qry_analyze};
    use std::rc::Rc;
    let lex_opts = LexOptions { native, multiline_strings: true, ..LexOptions::default() };
    let parse = |path: &str| -> Option<QryFile> {
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("dilc: cannot read {path}");
            return None;
        };
        let mut d = Diags::new(path);
        let toks = lex(&source_text(&bytes), &mut d, lex_opts);
        let f = qry_parse(&toks, &mut d);
        if d.failed() {
            report(&d);
            return None;
        }
        Some(f)
    };
    let mut out = QryCatalog::default();
    for (i, input) in files.iter().enumerate() {
        let mut file = parse(input)?;
        let mut diags = Diags::new(input);
        let mut sopt = QrySemaOptions { file: input.replace('\\', "/"), dir: parent_dir(input), ..QrySemaOptions::default() };
        for (j, other) in files.iter().enumerate() {
            if j == i {
                continue;
            }
            sopt.context.push(Rc::new(parse(other)?));
            sopt.context_names.push(other.replace('\\', "/"));
            sopt.context_dirs.push(parent_dir(other));
        }
        if !qry_analyze(&mut file, &mut diags, &mut sopt) || !qry_check(&mut file, &mut diags, &sopt) {
            report(&diags);
            return None;
        }
        let file = Rc::new(file);
        let stem = std::path::Path::new(input).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for (qi, q) in file.queries.iter().enumerate() {
            if !q.has_query || q.db.is_none() {
                continue;
            }
            if let Some(seen) = out.find(&q.final_id) {
                eprintln!("{input}: error: two queries have the id '{}'; the other is in {}", q.final_id, out.entries[seen].source);
                return None;
            }
            out.entries.push(QryCatalogEntry { file: file.clone(), query: qi, header: format!("{stem}.qry.h"), ns: ns.into(), source: input.replace('\\', "/") });
        }
        out.files.push(file);
        // A block's Database may be another file's, which this run parsed as context.
        out.files.extend(sopt.context);
    }
    Some(out)
}

/// fs::path(p).generic_string() of the parent directory.
fn parent_dir(p: &str) -> String {
    std::path::Path::new(p).parent().map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_default()
}

/// `--dump-qry <file.qry> [--with <other.qry>]... [--sqlite bundled|android]`: the file's
/// blocks once `use` is resolved and every query checked (dilc's compile_qry() with dump
/// set; the emitter is R3's).
fn dump_qry(args: &[String], native: NativeLang) -> i32 {
    qry_file(args, native, None)
}

/// `<file.qry> -o <dir> [--with <other.qry>]... [--sqlite bundled|android]`: the file
/// compiled to `<dir>/qry_<file>.rs` (dilc's compile_qry(), which writes .qry.h/.cpp).
fn compile_qry(args: &[String], native: NativeLang) -> i32 {
    let out = args.iter().position(|a| a == "-o").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| ".".into());
    let rest: Vec<String> = args.iter().enumerate().filter(|(i, a)| *a != "-o" && !(*i > 0 && args[i - 1] == "-o")).map(|(_, a)| a.clone()).collect();
    qry_file(&rest, native, Some(&out))
}

fn qry_file(args: &[String], native: NativeLang, out: Option<&str>) -> i32 {
    use rdilc::qry::{ast::QrySemaOptions, check::qry_check, dump::qry_dump, parser::qry_parse, qry_use_sqlite, sema::qry_analyze};
    let mut input = String::new();
    let mut with: Vec<String> = Vec::new();
    let mut check_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--with" => with.push(it.next().cloned().unwrap_or_default()),
            "--sqlite" => {
                let engine = it.next().cloned().unwrap_or_default();
                if !qry_use_sqlite(&engine) {
                    eprintln!("dilc: --sqlite takes bundled or android, not {engine}");
                    return 2;
                }
            }
            "--check" => check_only = true,
            // (read before this, in run())
            "--overlay" => {
                it.next();
                it.next();
            }
            s if s.starts_with("--") => {}
            s => input = s.to_string(),
        }
    }
    let lex_opts = LexOptions { native, multiline_strings: true, ..LexOptions::default() };
    let Some(src) = rdilc::loader::read_file(std::path::Path::new(&input)) else {
        eprintln!("dilc: cannot read {input}");
        return 1;
    };
    let mut diags = Diags::new(&input);
    let toks = lex(&src, &mut diags, lex_opts);
    let mut file = qry_parse(&toks, &mut diags);
    if diags.failed() {
        return report(&diags);
    }
    let mut sopt = QrySemaOptions { file: input.replace('\\', "/"), dir: parent_dir(&input), ..QrySemaOptions::default() };
    let me = std::fs::canonicalize(&input).ok();
    let mut seen_with = std::collections::BTreeSet::new();
    for w in &with {
        // The app's list names every .qry, this one among them; one given twice is one file
        // (dilc review 2026-10-19 T-16).
        if let Ok(other) = std::fs::canonicalize(w)
            && (me.as_ref() == Some(&other) || !seen_with.insert(other))
        {
            continue;
        }
        let Some(text) = rdilc::loader::read_file(std::path::Path::new(w)) else {
            eprintln!("dilc: cannot read {w}");
            return 1;
        };
        let mut wd = Diags::new(w);
        let wt = lex(&text, &mut wd, lex_opts);
        let wf = qry_parse(&wt, &mut wd);
        if wd.failed() {
            return report(&wd);
        }
        sopt.context.push(std::rc::Rc::new(wf));
        sopt.context_names.push(w.replace('\\', "/"));
        sopt.context_dirs.push(parent_dir(w));
    }
    if !qry_analyze(&mut file, &mut diags, &mut sopt) {
        return report(&diags);
    }
    if !qry_check(&mut file, &mut diags, &sopt) {
        return report(&diags);
    }
    report_warnings(&diags);
    if file.queries.is_empty() && file.databases.is_empty() && file.enums.is_empty() {
        eprintln!("{input}: error: nothing declared");
        return 1;
    }
    if check_only {
        return 0;
    }
    if let Some(out) = out {
        let _ = std::fs::create_dir_all(out);
        let context_modules = sopt.context_names.iter().map(|n| rdilc::qry::qry_module(n)).collect();
        let name = std::path::Path::new(&input).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = rdilc::qry::emit::qry_emit_rust(&file, &rdilc::qry::emit::QryEmitOptions { source_name: name, context: sopt.context.clone(), context_modules, native_root: String::new() });
        let path = std::path::Path::new(out).join(format!("{}.rs", rdilc::qry::qry_module(&input)));
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("dilc: cannot write {}: {e}", path.display());
            return 1;
        }
        return 0;
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(&rdilc::loader::source_bytes(&qry_dump(&file, &sopt.context)));
    0
}

/// `--dump-load <file> [--controls dir] [--style s] [--module m]... [--accessibility]
/// [--no-tips]`: what the loader made of the file (dilc's `--dump-load`).
fn dump_load(args: &[String]) -> i32 {
    let mut s = rdilc::loader::Settings::default();
    let mut input = None;
    let mut stage = String::new();
    let mut sema = false;
    let mut emit_out: Option<String> = None;
    let mut dyn_out: Option<String> = None;
    let mut hooks = false;
    // `--dyn <Name>`: a component a document may name (DIL's dil_app DYNAMIC)
    let mut dyn_components: Vec<String> = Vec::new();
    let mut shaders = rdilc::sema::info::SemaOptions::default();
    let (mut request_files, mut query_files) = (Vec::new(), Vec::new());
    let (mut request_ns, mut query_ns) = (String::new(), String::new());
    // the routes a .dil is compiled against (dilc's --routes), the app's
    // LINKS (`--link myapp:`), and whether to say what serves each route
    let (mut route_files, mut links, mut nav_notes) = (Vec::new(), Vec::new(), false);
    // --check: analyse and report, write nothing; --lint: the linter's rules after the checks
    let (mut check, mut lint) = (false, false);
    // --debug-lines: the generated module's .dilmap beside it (R15)
    let mut debug_lines = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dump-load" => {}
            "--check" => check = true,
            "--lint" => lint = true,
            "--debug-lines" => debug_lines = true,
            // the file as the editor holds it, in a copy: read <copy> when <file> is asked for
            "--overlay" => {
                let real = it.next().cloned().unwrap_or_default();
                let copy = it.next().cloned().unwrap_or_default();
                let Ok(bytes) = std::fs::read(&copy) else {
                    eprintln!("dilc: --overlay cannot read {copy}");
                    return 2;
                };
                let mut text = source_text(&bytes);
                if text.starts_with('\u{FEFF}') {
                    text.remove(0);
                }
                rdilc::loader::set_overlay(std::path::Path::new(&real), text);
            }
            "--requests" => request_files.push(it.next().cloned().unwrap_or_default()),
            "--queries" => query_files.push(it.next().cloned().unwrap_or_default()),
            "--routes" => route_files.push(it.next().cloned().unwrap_or_default()),
            "--link" => links.push(it.next().cloned().unwrap_or_default()),
            "--nav-notes" => nav_notes = true,
            "--request-namespace" => request_ns = it.next().cloned().unwrap_or_default(),
            "--query-namespace" => query_ns = it.next().cloned().unwrap_or_default(),
            "--sqlite" => {
                let engine = it.next().cloned().unwrap_or_default();
                if !rdilc::qry::qry_use_sqlite(&engine) {
                    eprintln!("dilc: --sqlite takes bundled or android, not {engine}");
                    return 2;
                }
            }
            "--dump-sema" => sema = true,
            // the whole compile: the checked file as Rust, written to the path given
            "--emit-rust" => emit_out = it.next().cloned(),
            // the dyn primitives' property table (dilc --dyn-primitives), from a probe screen
            "--dyn-primitives" => dyn_out = it.next().cloned(),
            // ...with the reflection a test or the preview works through (dilc's DIL_HOOKS)
            "--hooks" => hooks = true,
            "--dyn" => dyn_components.extend(it.next().cloned()),
            "--dump-stage" => stage = it.next().cloned().unwrap_or_default(),
            // the shader translators: the same hook, translate where it is written
            "--hlsl-fxc" => (shaders.hlsl, shaders.hlsl_fxc) = (true, it.next().cloned().unwrap_or_default()),
            "--hlsl-dump" => (shaders.hlsl, shaders.hlsl_dump) = (true, it.next().cloned().unwrap_or_default()),
            "--spirv" => (shaders.hlsl, shaders.spirv_dir) = (true, it.next().cloned().unwrap_or_default()),
            "--spirv-embed" => (shaders.hlsl, shaders.spirv_embed) = (true, true),
            "--msl" => (shaders.hlsl, shaders.msl_dir) = (true, it.next().cloned().unwrap_or_default()),
            "--msl-embed" => (shaders.hlsl, shaders.msl_embed) = (true, true),
            // the app says REGEX: RegExp() may take a pattern made while running
            "--regex" => shaders.regex_runtime = true,
            "--argb-colors" => s.argb_colors = true,
            "--em-font-sizes" => s.em_font_sizes = true,
            "--max-layout-passes" => s.max_layout_passes = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--no-app-font" => s.no_app_font = true,
            "--native-cxx" => s.native = NativeLang::Cxx,
            "--controls" => s.controls = it.next().cloned().unwrap_or_default(),
            "--style" => s.style = it.next().cloned().unwrap_or_default(),
            "--module" => s.modules.push(it.next().cloned().unwrap_or_default()),
            "--accessibility" => s.accessibility = true,
            "--no-tips" => s.no_tips = true,
            _ => input = Some(a.clone()),
        }
    }
    if dyn_out.is_some() && input.is_none() {
        let probe = std::env::temp_dir().join(format!("rdilc-dyn-probe-{}.dil", std::process::id()));
        if std::fs::write(&probe, rdilc::emit::dyn_table::probe_source()).is_err() {
            eprintln!("rdilc: cannot write the probe at {}", probe.display());
            return 1;
        }
        input = Some(probe.to_string_lossy().into_owned());
    }
    let Some(input) = input else {
        eprintln!("usage: rdilc --dump-load|--dump-stage <pass> <file.dil> [--controls dir] [--style s]");
        return 2;
    };
    // --dump-sema alone: every pass, as dilc runs them all (refused below until all are ported)
    if (sema || emit_out.is_some() || dyn_out.is_some() || check || lint) && stage.is_empty() {
        stage = rdilc::sema::run::STAGES.last().map(|s| s.to_string()).unwrap_or_default();
    }
    if !stage.is_empty() && !rdilc::sema::run::sema_stage_known(&stage) {
        eprintln!("dilc: --dump-stage: no pass is called '{stage}'");
        return 2;
    }
    if !stage.is_empty() && !rdilc::sema::run::PORTED.contains(&stage.as_str()) {
        eprintln!("rdilc: --dump-stage: '{stage}' is not ported yet");
        return 2;
    }
    let (argb_colors, em_font_sizes, no_app_font, native, max_layout_passes) = (s.argb_colors, s.em_font_sizes, s.no_app_font, s.native, s.max_layout_passes);
    // The requests and queries a screen may name, loaded before anything else, as dilc's main
    // does.
    let requests = if request_files.is_empty() {
        rdilc::req::ast::ReqCatalog::default()
    } else {
        match load_requests(&request_files, if request_ns.is_empty() { "req" } else { &request_ns }, native) {
            Some(c) => c,
            None => return 1,
        }
    };
    let queries = if query_files.is_empty() {
        rdilc::qry::ast::QryCatalog::default()
    } else {
        match load_queries(&query_files, if query_ns.is_empty() { "qry" } else { &query_ns }, native) {
            Some(c) => c,
            None => return 1,
        }
    };
    // an app with routes has the Navigator (controls/nav); a .nav given as the input is
    // compiled as its lowered global (<stem>.nav.dil, an overlay)
    let navs = if route_files.is_empty() && !input.ends_with(".nav") {
        Vec::new()
    } else {
        if !s.modules.iter().any(|m| m == "nav") {
            s.modules.push("nav".into());
        }
        let mut all = route_files.clone();
        if input.ends_with(".nav") {
            all.push(input.clone());
        }
        match rdilc::build::load_routes(&all, &links) {
            Ok(n) => n,
            Err(said) => {
                eprint!("{said}");
                return 1;
            }
        }
    };
    let mut input = input;
    let nav_input = navs.iter().find(|nf| input.ends_with(".nav") && std::path::Path::new(&nf.source) == std::path::Path::new(&input.replace('\\', "/"))).cloned();
    if let Some(nf) = &nav_input {
        input = rdilc::nav::nav_virtual_path(nf);
    }
    rdilc::loader::set_settings(s);
    let (requests, queries) = (std::rc::Rc::new(requests), std::rc::Rc::new(queries));
    // Read once as written; and when a type is named like something the generated Rust
    // needs (D53), once more with it renamed.
    let mut renamed = false;
    let (mut diags, mut file, mut infos, analyzed);
    let kept_opt;
    loop {
    diags = Diags::new(&input);
    file = rdilc::ast::File::default();
    let mut stack = Vec::new();
    let path = std::path::Path::new(&input);
    if !rdilc::loader::load_file(path, &mut file, &mut diags, &mut stack, false) {
        return if diags.failed() { report(&diags) } else { 1 };
    }
    // the routes: the .nav's own global (only its table is the routes'), or a .dil compiled
    // against them (the controls name none)
    if let Some(nf) = &nav_input {
        for g in &mut file.globals {
            if g.name == nf.name {
                g.routes = true;
            }
        }
        let mut td = Diags::new(&nf.source);
        if !rdilc::nav::nav_check_types(nf, &file, &mut td) {
            return report(&td);
        }
    } else if !navs.is_empty() && !rdilc::loader::under_controls(path) && !rdilc::build::add_routes(&navs, path, &mut file, &mut diags, nav_notes) {
        return report(&diags);
    }
    use std::io::Write;
    if stage.is_empty() {
        report_warnings(&diags);
        let _ = std::io::stdout().write_all(&rdilc::dump_load::dump_load(&file));
        return 0;
    }
    // as dilc's main sets SemaOptions before analyze()
    let is_control = rdilc::loader::under_controls(path);
    let opt = rdilc::sema::info::SemaOptions {
        control_names: rdilc::loader::control_names(),
        argb_colors: argb_colors && !is_control && !no_app_font,
        dil_names: is_control || no_app_font,
        stop_after: stage.clone(),
        max_layout_passes: if max_layout_passes > 0 { max_layout_passes } else { 3 },
        requests: Some(requests.clone()),
        queries: Some(queries.clone()),
        hlsl: shaders.hlsl,
        hlsl_fxc: shaders.hlsl_fxc.clone(),
        hlsl_dump: shaders.hlsl_dump.clone(),
        spirv_dir: shaders.spirv_dir.clone(),
        spirv_embed: shaders.spirv_embed,
        msl_dir: shaders.msl_dir.clone(),
        msl_embed: shaders.msl_embed,
        regex_runtime: shaders.regex_runtime,
        ..Default::default()
    };
    rdilc::sema::tail::set_argb_colors(opt.argb_colors);
    infos = Vec::new();
    let ok = rdilc::sema::run::Sema::new(&mut diags, &opt).run(&mut file, &mut infos);
    if (emit_out.is_some() || dyn_out.is_some()) && !renamed && ok && !diags.failed() {
        let hiding = rdilc::emit::hiding_names(&file);
        if !hiding.is_empty() {
            rdilc::lexer::set_renamed(hiding);
            renamed = true;
            continue;
        }
    }
    analyzed = ok;
    kept_opt = Some(opt);
    break;
    }
    let is_control = rdilc::loader::under_controls(std::path::Path::new(&input));
    use std::io::Write;
    // --check / --lint: dilc's main after analyze(): the components nothing makes, the
    // errors, the warnings, the linter, and a file that declares nothing
    let mut reported = false;
    if (check || lint) && !sema {
        if let Some(opt) = &kept_opt {
            check_unused_components(&input, &file, &mut diags, opt);
        }
        if !analyzed || diags.failed() {
            return report(&diags);
        }
        report_warnings(&diags);
        reported = true;
        if lint && !is_control {
            let source = rdilc::loader::read_file(std::path::Path::new(&input)).unwrap_or_default();
            let cfg = rdilc::lint::lint_config_for(&input);
            for p in &cfg.problems {
                eprintln!("{input}: warning: .dillint: {p}");
            }
            let mut failed = false;
            for x in rdilc::lint::lint_file(&file, &input, &source, &cfg, native) {
                let err = x.level == rdilc::lint::LintLevel::Error;
                failed |= err;
                let place = if x.loc.file != 0 { rdilc::diag::loc_file_name(x.loc.file).unwrap_or_else(|| input.clone()) } else { input.clone() };
                eprintln!("{place}:{}:{}: {}: {} [{}]", x.loc.line, x.loc.col, if err { "error" } else { "warning" }, x.message, x.rule);
            }
            if failed {
                return 1;
            }
        }
        let any_own = file.components.iter().any(|c| !c.imported)
            || file.globals.iter().any(|g| !g.imported)
            || file.native_elements.iter().any(|n| !n.imported)
            || file.native_types.iter().any(|n| !n.imported);
        if !any_own {
            eprintln!("{input}: error: no component declared");
            return 1;
        }
        if emit_out.is_none() && dyn_out.is_none() {
            return 0;
        }
    }
    if let Some(out) = dyn_out {
        if !analyzed || diags.failed() {
            return report(&diags);
        }
        let _ = std::fs::remove_file(&input);
        return match rdilc::emit::dyn_table::dyn_primitives(&file, &infos) {
            Ok(text) => match std::fs::write(&out, text) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("rdilc: cannot write {out}: {e}");
                    1
                }
            },
            Err(missing) => {
                for m in missing {
                    eprintln!("rdilc --dyn-primitives: {m} is not emitted yet");
                }
                3
            }
        };
    }
    if let Some(out) = emit_out {
        if !analyzed || diags.failed() {
            return report(&diags);
        }
        if !reported {
            report_warnings(&diags);
        }
        let eopt = rdilc::emit::EmitOptions { dyn_components: dyn_components.clone(), source_name: input.replace('\\', "/"), app_file: !(is_control || no_app_font), hooks, requests: Some(requests.clone()), queries: Some(queries.clone()), debug_lines, em_font_sizes: em_font_sizes && !(is_control || no_app_font) };
        return match rdilc::emit::emit_debug(&file, &infos, &eopt) {
            Ok((text, map)) => match std::fs::write(&out, text) {
                Ok(()) => {
                    if debug_lines {
                        let abs = |p: &str| std::path::absolute(p).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| p.to_string());
                        if let Err(e) = std::fs::write(format!("{out}.dilmap"), map.json(&abs(&input), &abs(&out))) {
                            eprintln!("rdilc: cannot write {out}.dilmap: {e}");
                            return 1;
                        }
                    }
                    0
                }
                Err(e) => {
                    eprintln!("rdilc: cannot write {out}: {e}");
                    1
                }
            },
            Err(missing) => {
                for m in missing {
                    eprintln!("{input}: rdilc: {m} is not emitted yet");
                }
                3
            }
        };
    }
    let _ = std::io::stdout().write_all(&rdilc::dump_load::dump_load(&file));
    if sema {
        let _ = std::io::stdout().write_all(&rdilc::dump_load::dump_sema(&file, &infos));
    }
    if !analyzed || diags.failed() {
        return report(&diags);
    }
    report_warnings(&diags);
    0
}

fn main() {
    // everything rdilc does, on a stack with room for it (stack.rs)
    let rc = rdilc::stack::run_with_stack(rdilc::stack::COMPILER_STACK, run);
    std::process::exit(rc);
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let native = if args.iter().any(|a| a == "--native-cxx") { NativeLang::Cxx } else { NativeLang::Rust };
    // dilc --version: "rdilc <version>" (rdil-install checks an install with it)
    if args.first().is_some_and(|a| a == "--version") {
        println!("rdilc {}", rdilc::VERSION);
        return 0;
    }
    // dilc --subset-font: a GLYPHS font cut to what the sources write (font_subset.rs)
    if args.first().is_some_and(|a| a == "--subset-font") {
        return rdilc::font_subset::main(&args[1..]);
    }
    // R15's tools: the formatter, the linter's rule list, the language server.
    if args.first().is_some_and(|a| a == "--format") {
        return rdilc::format::format_main(&args[1..]);
    }
    // the language server for editors (zed), and --check with an app's own options
    if args.first().is_some_and(|a| a == "--lsp" || a == "--check-app") {
        let mut lo = rdilc::lsp::LspOptions {
            self_path: std::env::args().next().unwrap_or_default(),
            controls_dir: rdilc::build::default_controls(),
            default_style: "material".into(),
            lint: args[0] == "--lsp",
            child: String::new(),
        };
        if args[0] == "--check-app" {
            lo.lint = false;
            return rdilc::lsp::check_app_main(&lo, &args[1..]);
        }
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--no-lint" => lo.lint = false,
                "--controls" if i + 1 < args.len() => {
                    i += 1;
                    lo.controls_dir = args[i].clone();
                }
                "--style" if i + 1 < args.len() => {
                    i += 1;
                    lo.default_style = args[i].clone();
                }
                "--lsp-child" if i + 1 < args.len() => {
                    i += 1;
                    lo.child = args[i].clone();
                }
                _ => {}
            }
            i += 1;
        }
        return rdilc::lsp::lsp_main(&lo);
    }
    if args.len() == 1 && args[0] == "--lint-rules" {
        print!("{}", rdilc::lint::lint_rules_text());
        return 0;
    }
    // `<file> --check` / `--lint` (no -o): analyse and report, write nothing; several files
    // lint one a run. The editor's unsaved buffers come as `--overlay <file> <copy>`.
    if args.iter().any(|a| a == "--check" || a == "--lint")
        && !args.iter().any(|a| a == "-o" || a.starts_with("--dump") || a == "--emit-rust")
    {
        // the values of options that take one (and --overlay's two) are not inputs
        let mut vals = std::collections::BTreeSet::new();
        for (i, a) in args.iter().enumerate() {
            match a.as_str() {
                "--overlay" => {
                    vals.insert(i + 1);
                    vals.insert(i + 2);
                    if let (Some(real), Some(copy)) = (args.get(i + 1), args.get(i + 2)) {
                        let Ok(bytes) = std::fs::read(copy) else {
                            eprintln!("dilc: --overlay cannot read {copy}");
                            return 2;
                        };
                        let mut text = source_text(&bytes);
                        if text.starts_with('\u{FEFF}') {
                            text.remove(0);
                        }
                        rdilc::loader::set_overlay(std::path::Path::new(real), text);
                    }
                }
                "--controls" | "--style" | "--module" | "--requests" | "--queries" | "--routes" | "--link" | "--request-namespace"
                | "--query-namespace" | "--sqlite" | "--with" => {
                    vals.insert(i + 1);
                }
                _ => {}
            }
        }
        let inputs: Vec<String> = args.iter().enumerate().filter(|(i, a)| !a.starts_with("--") && !vals.contains(i)).map(|(_, a)| a.clone()).collect();
        let ext = |f: &str| std::path::Path::new(f).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if args.iter().any(|a| a == "--lint") && inputs.len() > 1 {
            return lint_each(&args, &inputs);
        }
        if inputs.len() == 1 {
            match ext(&inputs[0]).as_str() {
                "req" => return dump_req(&inputs[0], native, true),
                "qry" => return qry_file(&args, native, None),
                _ => return dump_load(&args),
            }
        }
    }
    // DIL's built-in shaders as SPIR-V (Vulkan) and as MSL (Metal): a C++ header for
    // `out.h`, as dilc writes it, or a Rust module for `out.rs` (DECISIONS.md D15).
    if args.len() == 2 && (args[0] == "--spirv-builtins" || args[0] == "--msl-builtins") {
        use rdilc::glsl::builtin_shaders::{write_builtin_header, write_msl_builtin_header};
        let r = if args[0] == "--spirv-builtins" { write_builtin_header(&args[1]) } else { write_msl_builtin_header(&args[1]) };
        if let Err(e) = r {
            eprintln!("dilc: {}: {e}", args[0]);
            return 1;
        }
        return 0;
    }
    // `--compile-catalog <lang.po>` and `--compile-icons <manifest>`, each with
    // `-o <outdir> [--emit-to <dir>] [--use-fuzzy]`
    if let Some(at) = args.iter().position(|a| a == "--compile-catalog" || a == "--compile-icons") {
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(std::path::Path::new);
        let (Some(input), Some(outdir)) = (args.get(at + 1), after("-o")) else {
            eprintln!("usage: rdilc {} <input> -o <outdir> [--emit-to <dir>]", args[at]);
            return 2;
        };
        let (input, emit_to) = (std::path::Path::new(input), after("--emit-to"));
        return if args[at] == "--compile-catalog" {
            rdilc::catalog::compile_catalog(input, outdir, emit_to, args.iter().any(|a| a == "--use-fuzzy"))
        } else {
            rdilc::icons_mode::compile_icons(input, outdir, emit_to)
        };
    }
    // dilc's own form, `<file.dil> -o <dir> [...]`: the module written to <dir>/<stem>.rs;
    // `<app.nav> -o <dir>`: its lowered global, written beside as <stem>.nav.dil (what a
    // message about it names), and compiled to <dir>/<stem>_nav.rs
    let routes_values: Vec<usize> = args.iter().enumerate().filter(|(_, a)| *a == "--routes").map(|(i, _)| i + 1).collect();
    if let Some(o) = args.iter().position(|a| a == "-o")
        && let Some(dil) = args.iter().enumerate().find(|(i, a)| a.ends_with(".dil") || (a.ends_with(".nav") && !routes_values.contains(i))).map(|(_, a)| a)
        && !args.iter().any(|a| a.starts_with("--dump") || a == "--emit-rust")
    {
        let dir = args.get(o + 1).cloned().unwrap_or_else(|| ".".into());
        let _ = std::fs::create_dir_all(&dir);
        let mut stem = std::path::Path::new(dil).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if dil.ends_with(".nav") {
            let links: Vec<String> = args.iter().enumerate().filter(|(i, _)| *i > 0 && args[i - 1] == "--link").map(|(_, a)| a.clone()).collect();
            match rdilc::nav::nav_load(dil) {
                Ok(nf) => {
                    let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{stem}.nav.dil")), rdilc::nav::nav_global_text(&nf, &links, None));
                }
                Err(said) => {
                    eprint!("{said}");
                    return 1;
                }
            }
            stem = format!("{stem}_nav");
        }
        let mut a: Vec<String> = args.iter().enumerate().filter(|(i, _)| *i != o && *i != o + 1).map(|(_, a)| a.clone()).collect();
        a.push("--emit-rust".into());
        a.push(std::path::Path::new(&dir).join(format!("{stem}.rs")).to_string_lossy().into_owned());
        return dump_load(&a);
    }
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if args.iter().any(|a| a == "--dump-load" || a == "--dump-stage" || a == "--dump-sema" || a == "--emit-rust" || a == "--dyn-primitives") {
        return dump_load(&args);
    }
    // `--dump-schema`: "Kind property" per line for every element kind
    if args.iter().any(|a| a == "--dump-schema") {
        let mut out = String::new();
        rdilc::sema::element_tables::dump_schema(&mut out);
        print!("{out}");
        return 0;
    }
    if args.iter().any(|a| a == "--dump-qry") {
        return dump_qry(&args, native);
    }
    if files.iter().any(|f| f.ends_with(".qry")) && !files.iter().any(|f| f.ends_with(".dil")) && !args.iter().any(|a| a == "--queries") {
        return compile_qry(&args, native);
    }
    if files.iter().any(|f| f.ends_with(".req")) && !files.iter().any(|f| f.ends_with(".dil")) && !args.iter().any(|a| a == "--requests" || a == "--dump-req") && args.iter().any(|a| a == "-o") {
        return compile_req(&args, native);
    }
    if args.iter().any(|a| a == "--dump-req") {
        if files.len() != 1 {
            eprintln!("dilc: --dump-req takes one .req file");
            return 2;
        }
        return dump_req(files[0], native, args.iter().any(|a| a == "--check"));
    }
    if args.iter().any(|a| a == "--parse") {
        let mut rc = 0;
        for f in files {
            rc = rc.max(parse_file(f, native));
        }
        return rc;
    }
    if args.iter().any(|a| a == "--tokens")
        && let Some(file) = files.first()
    {
        let Ok(bytes) = std::fs::read(file) else {
            eprintln!("dilc: cannot read {file}");
            return 1;
        };
        let src = source_text(&bytes);
        let mut d = Diags::new(file);
        for t in lex(&src, &mut d, LexOptions { native, ..LexOptions::default() }) {
            println!("{}:{} {:?} {:?}", t.loc.line, t.loc.col, t.kind, t.text);
        }
        return if d.failed() { report(&d) } else { 0 };
    }
    eprintln!("usage: rdilc --parse <file.dil>... [--native-cxx]\n       rdilc --tokens <file.dil> [--native-cxx]");
    2
}
