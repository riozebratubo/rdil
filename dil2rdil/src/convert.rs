//! The order of work: read the DIL app, generate its C++ with dilc, read that and the
//! app's own sources with libclang, build the model, translate, write the rdil app and the
//! report.

use crate::ast::{NodeId, Tree, k};
use crate::index::Index;
use crate::project::{self, App};
use crate::report::Report;
use crate::write::{self, Out};
use crate::xlate::items::{self, AppSrc, Items, module_of, module_path};
use crate::xlate::types::{CxxTypes, T};
use crate::xlate::{SourceCache, Xl};
use crate::{clang, dilc, dilfile};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub struct Options {
    pub app_dir: PathBuf,
    pub out_dir: PathBuf,
    /// rdil's repository (its crates, the controls, libclang)
    pub rust: PathBuf,
    pub dilc: Option<PathBuf>,
    pub dil_root: Option<PathBuf>,
    pub libclang: Option<PathBuf>,
    /// keep the generated C++ in <out>/.dil2rdil-gen
    pub keep_gen: bool,
    /// say what is being done
    pub verbose: bool,
}

fn norm(p: &Path) -> String {
    clang::norm(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy()).replace("/./", "/")
}

/// The keywords of dil_app() as the facade's features; the rest (unknown to rdil).
fn features(app: &App, facade: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let mut want: Vec<String> = app.flags.iter().map(|f| f.to_ascii_lowercase()).collect();
    for t in app.list("TEXT") {
        want.push(format!("text_{}", t.to_ascii_lowercase()));
    }
    for h in app.list("HYPHENATION") {
        want.push("hyphenation".into());
        want.push(format!("hyph_{}", h.to_ascii_lowercase().replace('-', "_")));
    }
    if app.lists.contains_key("HYPHENATION") {
        want.push("hyphenation".into());
    }
    if app.lists.contains_key("AUDIO") {
        want.push("audio".into());
        for a in app.list("AUDIO") {
            want.push(format!("audio_{}", a.to_ascii_lowercase()));
        }
    }
    if !app.list("LINKS").is_empty() {
        want.push("links".into());
    }
    // GLYPH_SMOOTHING UNHINTED|GASP: the host's feature of that name
    if let Some(v) = app.one.get("GLYPH_SMOOTHING") {
        want.push(format!("glyph_smoothing_{}", v.to_ascii_lowercase()));
    }
    if app.lists.contains_key("LOCALES") {
        want.push("locales".into());
    }
    if app.lists.contains_key("TRANSLATIONS") {
        want.push("translations".into());
    }
    if !app.list("QUERIES").is_empty() {
        want.push("sql".into());
    }
    if app.one.get("SQLITE").is_some_and(|s| s.eq_ignore_ascii_case("system")) {
        want.push("sqlite_system".into());
    }
    if app.has("SQL") && !want.iter().any(|w| w == "sql") {
        want.push("sql".into());
    }
    want.sort();
    want.dedup();
    let (ok, bad): (Vec<String>, Vec<String>) = want.into_iter().partition(|f| facade.contains(f));
    (ok, bad)
}

pub fn convert(o: &Options) -> Result<Report, String> {
    let say = |m: &str| {
        if o.verbose {
            eprintln!("dil2rdil: {m}");
        }
    };
    let repo = o.rust.parent().map(|p| p.join("dil")).unwrap_or_default(); // the sibling DIL checkout (dils/dil)
    let app = project::read(&o.app_dir)?;
    let dil_root = o.dil_root.clone().unwrap_or_else(|| repo.join("dil"));
    let dilc_exe = o.dilc.clone().or_else(|| dilc::find_dilc(&repo)).ok_or("no dilc: pass --dilc or set DILC (build DIL's compiler first)")?;
    let pkg = write::package_name(&app);
    let gen_dir = if o.keep_gen { o.out_dir.join(".dil2rdil-gen") } else { std::env::temp_dir().join("dil2rdil").join(&pkg) };
    say("dilc over the app's .dil files and the controls they reach");
    let g = dilc::generate(&app, &dilc_exe, &dil_root, &gen_dir)?;
    let mut rep = Report { app: app.dir.to_string_lossy().into_owned(), out: o.out_dir.to_string_lossy().into_owned(), ..Report::default() };
    rep.notes.extend(g.warnings.iter().map(|w| format!("dilc: {w}")));
    let lib = o.libclang.clone().or_else(|| clang::find(&o.rust)).ok_or("no libclang: run dil2rdil/fetch-libclang.ps1 or set RDIL_LIBCLANG")?;
    let cl = clang::Clang::load(&lib)?;

    // what libclang reads
    let app_dir = norm(&app.dir);
    let gen_n = norm(&gen_dir);
    let dils: Vec<(String, String)> = g.units.iter().map(|(d, _)| (norm(d), d.file_name().map(|s| s.to_string_lossy().trim_end_matches(".dil").to_string()).unwrap_or_default())).collect();
    let src = AppSrc { dir: app_dir.clone(), gen_dir: gen_n.clone(), dils: dils.clone() };
    let mut args: Vec<String> = vec!["-x".into(), "c++".into(), "-std=c++20".into(), "-Wno-everything".into(), format!("-I{}", norm(&repo)), format!("-I{gen_n}"), format!("-I{app_dir}")];
    for i in app.list("INCLUDES") {
        args.push(format!("-I{}", norm(&app.path(&app.rel(i)))));
    }
    for d in app.list("DEFINES") {
        args.push(format!("-D{d}"));
    }
    let mut tree = Tree::default();
    let mut units: Vec<PathBuf> = g.units.iter().map(|(_, c)| c.clone()).collect();
    for s in app.list("SOURCES") {
        let p = app.path(&app.rel(s));
        if p.extension().is_some_and(|e| e == "cpp" || e == "cc" || e == "cxx") {
            units.push(p);
        } else if p.extension().is_some_and(|e| e == "mm" || e == "m" || e == "java" || e == "kt") {
            rep.cmake.push(format!("SOURCES {s}: not C++ (left for the person)"));
        }
    }
    for u in &units {
        say(&format!("libclang: {}", u.display()));
        let un = norm(u);
        let keep = |f: &str| f == un || dils.iter().any(|(d, _)| d == f) || src.is_app_file(f) || src.gen_stem(f).is_some();
        let errs = cl.parse(u, &args, &mut tree, &keep)?;
        rep.parse_errors.extend(errs.into_iter().filter(|e| !e.contains("dil2rdil-ignore")));
    }

    say("the model");
    let ui_ns = app.one.get("NAMESPACE").cloned().unwrap_or_else(|| "ui".into());
    items::set_dil_modules(dils.iter().map(|(_, s)| module_of(s)).collect());
    let (ui_types, mut app_types) = items::type_names(&tree, &src, &ui_ns);
    let index = Index::build(&o.rust);
    // the app's types Rust will have: a struct with a field of a type dil2rdil has no Rust
    // for is not written, so nothing may name it (until nothing more drops out)
    let mut model;
    loop {
        let types = CxxTypes { index: &index, ui_ns: ui_ns.clone(), ui_types: ui_types.clone(), app_types: app_types.clone() };
        model = items::build_model(&tree, &types, &src, &ui_ns);
        let keep: Vec<(String, String)> = app_types.iter().filter(|(_, p)| model.structs.values().any(|(sp, _)| sp == p) || model.enums.values().any(|e| e == p)).cloned().collect();
        if keep.len() == app_types.len() {
            break;
        }
        app_types = keep;
    }
    let types = CxxTypes { index: &index, ui_ns: ui_ns.clone(), ui_types, app_types };
    let sources = SourceCache::default();

    // the app's own modules: namespaces of its files that define something
    let mut modules: BTreeSet<String> = BTreeSet::new();
    for (ns, id) in items::decls(&tree) {
        let n = tree.n(id);
        let defines = match n.kind {
            k::FUNCTION | k::FUNCTION_TEMPLATE | k::STRUCT | k::CLASS | k::METHOD => n.is_def,
            k::VAR => !(n.storage == 2 && !n.is_def),
            k::ENUM => true,
            _ => false,
        };
        if src.is_app_file(&n.file) && n.name != "dil_main" && defines {
            modules.insert(module_path(&ns));
        }
    }
    let dil_modules: BTreeSet<String> = dils.iter().map(|(_, s)| module_of(s)).collect();

    // the native bodies: methods of the generated classes whose .dil statements are in a
    // `native { }` block (dilc's own handlers carry .dil lines too)
    let dil_blocks: BTreeMap<String, Vec<dilfile::Block>> = dils.iter().map(|(d, _)| (d.clone(), dilfile::blocks(&std::fs::read_to_string(d).unwrap_or_default()))).collect();
    let mut natives: Vec<(NodeId, String, String, bool)> = Vec::new(); // (method, comp, dil file, handler)
    for (i, n) in tree.nodes.iter().enumerate() {
        if n.kind != k::METHOD || !n.is_def || !n.file.starts_with(&gen_n) {
            continue;
        }
        let Some(body) = n.kids.iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND) else { continue };
        let Some(first) = tree.kids(body).iter().copied().find(|&s| dils.iter().any(|(d, _)| *d == tree.n(s).pfile)) else { continue };
        let dil = tree.n(first).pfile.clone();
        let line = tree.n(first).pline;
        let in_block = dil_blocks.get(&dil).is_some_and(|bs| bs.iter().any(|b| !b.file_level && line >= b.open_line && line <= b.close_line));
        if !in_block {
            continue;
        }
        let parts: Vec<&str> = n.qual.trim_start_matches("::").split("::").collect();
        if parts.len() < 3 {
            continue;
        }
        let comp = parts[parts.len() - 2].to_string();
        natives.push((i, comp, dil, !n.name.starts_with("fn_")));
    }

    // translated in passes: a function that turns out to want the context is given a `cx`
    // parameter, and everything is translated again with it
    say("translating");
    let mut pass;
    let mut n_pass = 0;
    loop {
        n_pass += 1;
        let it = Items { tree: &tree, index: &index, types: &types, model: &model, sources: &sources, src: &src };
        pass = Pass::default();
        for m in &modules {
            let w = it.module(m, None);
            pass.absorb_module(m, w);
        }
        for (dil, _) in &dils {
            let w = it.module("", Some(dil));
            pass.file_level.insert(dil.clone(), w.text.clone());
            pass.absorb(w);
        }
        for (m, comp, _, handler) in &natives {
            let mn = tree.n(*m);
            let ret = types.of(&mn.ret, &mn.ret_c);
            let ret = match ret {
                T::Ref(x) if *x == T::String => T::String,
                r => r,
            };
            let (text, fails, me) = items::native_body(&it, *m, comp, &ret, *handler);
            pass.asked_me.extend(me);
            pass.all_rust.push_str(&text);
            pass.natives.push((format!("{comp}.{}", mn.name.trim_start_matches("fn_")), fails.clone()));
            pass.native_text.insert(*m, (text, fails));
        }
        let mut changed = false;
        for key in pass.needs_cx.clone() {
            changed |= model.give_cx(&key);
        }
        if !changed || n_pass >= 5 {
            break;
        }
        say("again: functions that want the context take it");
    }
    let it = Items { tree: &tree, index: &index, types: &types, model: &model, sources: &sources, src: &src };
    let mut asked_me = pass.asked_me.clone();
    let mut all_rust = pass.all_rust.clone();
    rep.done.extend(pass.done.clone());
    rep.partial.extend(pass.partial.clone());
    rep.left_out.extend(pass.left_out.clone());
    rep.natives.extend(pass.natives.clone());
    let native_text = pass.native_text.clone();

    let mut mod_names = Vec::new();
    for (top, text) in &pass.tops {
        if dil_modules.contains(top) {
            rep.notes.push(format!("the C++ namespace `{top}` has the name of a .dil's module: rename one of them"));
        }
        let file = format!("{top}.rs");
        let header = format!("//! The C++ namespace `{top}` of {}, converted by dil2rdil (D77): what it could not\n//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.\n\n#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]\n", app.name);
        let o2 = Out { app: &app, dir: o.out_dir.clone(), rust: o.rust.clone() };
        o2.write(&file, &format!("{header}{text}"))?;
        mod_names.push(top.trim_start_matches("r#").to_string());
    }

    // the .dil files, their native blocks replaced
    say("the .dil files");
    let mut dil_rel = Vec::new();
    for (dil, _) in &dils {
        let text = std::fs::read_to_string(dil).map_err(|e| format!("{dil}: {e}"))?;
        let bl = dil_blocks.get(dil).cloned().unwrap_or_default();
        let mut with = Vec::new();
        let mut file_level_done = false;
        let mut me_said: BTreeSet<String> = BTreeSet::new();
        for (bi, b) in bl.iter().enumerate() {
            let inner = format!("{}    ", b.indent);
            if b.file_level {
                let body = if file_level_done {
                    format!("\n{}// (C++ includes: what they named is reached by its path in Rust)\n", b.indent)
                } else {
                    file_level_done = true;
                    let items_text = pass.file_level.get(dil).cloned().unwrap_or_default();
                    let cxx: Vec<String> = text[b.start..b.end].lines().map(|l| format!("// C++: {}", l.trim_end())).filter(|l| l.trim() != "// C++:").collect();
                    format!("\n// (dil2rdil: this block's C++ was)\n{}\n{}\n", cxx.join("\n"), items_text.trim_end())
                };
                with.push((bi, body));
                continue;
            }
            // the native method whose .dil statements are in this block
            let found = natives.iter().find(|(m, _, d, _)| {
                d == dil && {
                    let body = tree.kids(*m).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND);
                    body.is_some_and(|bd| tree.kids(bd).iter().any(|&s| tree.n(s).pfile == *dil && tree.n(s).pline >= b.open_line && tree.n(s).pline <= b.close_line))
                }
            });
            let body = match found {
                Some((m, comp, _, _)) => {
                    let (t, _) = native_text.get(m).cloned().unwrap_or_default();
                    let mut lines: String = t.lines().map(|l| format!("{inner}{}\n", l.strip_prefix("        ").unwrap_or(l))).collect();
                    if asked_me.contains(comp) && me_said.insert(comp.clone()) && !lines.contains("me()") {
                        lines.insert_str(0, &format!("{inner}// ({comp} is written later through self.me(), D77)\n"));
                    }
                    format!("\n{lines}{}", b.indent)
                }
                None => {
                    let c = text[b.start..b.end].trim();
                    if c.is_empty() {
                        continue;
                    }
                    let lines: String = c.lines().map(|l| format!("{inner}// C++: {}\n", l.trim_end())).collect();
                    let place = format!("{}:{}", dil.rsplit('/').next().unwrap_or(""), b.open_line);
                    rep.natives.push((place.clone(), vec![format!("{place}: a native block dil2rdil found no C++ method for")]));
                    format!("\n{lines}{inner}rdil::todo_cxx!(\"{place}: not translated\");\n{}", b.indent)
                }
            };
            with.push((bi, body));
        }
        let mut ranges: Vec<(usize, usize, String)> = with.into_iter().map(|(bi, body)| (bl[bi].start, bl[bi].end, body)).collect();
        ranges.extend(bind_texts(&it, &text, dil, &gen_n, &mut rep));
        ranges.extend(native_struct_paths(&text, &types));
        let new = dilfile::splice(&text, &ranges);
        // (a .dil from outside the app's folder -- another sample's -- comes in beside it)
        let rel = match dil.strip_prefix(&format!("{app_dir}/")) {
            Some(r) => r.to_string(),
            None => {
                let name = dil.rsplit('/').next().unwrap_or(dil).to_string();
                rep.notes.push(format!("{dil} is outside the app's folder: copied in as {name}"));
                name
            }
        };
        let o2 = Out { app: &app, dir: o.out_dir.clone(), rust: o.rust.clone() };
        o2.write(&rel, &new)?;
        dil_rel.push(rel);
    }
    let _ = &mut asked_me;
    let _ = &mut all_rust;
    // other .dil files of the folder (imported ones), copied
    for f in write::walk(&app.dir) {
        if f.extension().is_some_and(|e| e == "dil") {
            let fname = norm(&f);
            if !dils.iter().any(|(d, _)| *d == fname) {
                let rel = fname.strip_prefix(&format!("{app_dir}/")).unwrap_or(&fname).to_string();
                if std::fs::read_to_string(&f).is_ok_and(|t| !dilfile::blocks(&t).is_empty()) {
                    rep.notes.push(format!("{rel}: a .dil dil_app() does not name holds native code; copied unchanged"));
                }
                let to = o.out_dir.join(&rel);
                if let Some(d) = to.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                std::fs::copy(&f, &to).map_err(|e| e.to_string())?;
                rep.copied.push(rel);
            }
        }
    }

    // main.rs: dil_main()
    say("main");
    let main_body = main_rs_body(&it, &tree, &src, &model, &mut rep);
    all_rust.push_str(&main_body);
    let out = Out { app: &app, dir: o.out_dir.clone(), rust: o.rust.clone() };
    out.main_rs(&mod_names, &main_body)?;
    let facade = write::facade_features(&o.rust);
    let (feats, unknown) = features(&app, &facade);
    for u in &unknown {
        rep.cmake.push(format!("dil_app() {}: rdil has no feature by that name", u.to_ascii_uppercase()));
    }
    // the crates the generated code names: what the translated Rust names, and what
    // rdilc's code for the app's elements and files names (D74: an app depends on them)
    let mut crates = write::crates_named(&all_rust);
    let mut dil_text = String::new();
    for f in write::walk(&app.dir) {
        if f.extension().is_some_and(|e| e == "dil") {
            dil_text.push_str(&std::fs::read_to_string(&f).unwrap_or_default());
        }
    }
    let has = |kind: &str| dil_text.contains(&format!("{kind} {{")) || dil_text.contains(&format!("{kind}{{"));
    if !app.list("REQUESTS").is_empty() || has("Request") || has("WebSocket") {
        crates.insert("rdil-net".into());
    }
    if !app.list("QUERIES").is_empty() || has("Query") {
        crates.insert("rdil-sql".into());
    }
    if has("DocumentPage") {
        crates.insert("rdil-doc".into());
    }
    if has("Video") {
        crates.insert("rdil-video".into());
    }
    // what rdilc's code for an opt-in module names
    for (flag, krate) in [("DYNAMIC", "rdil-dyn"), ("AUDIO", "rdil-audio"), ("VIDEO", "rdil-video"), ("BLUETOOTH", "rdil-bt"), ("NOTIFICATIONS", "rdil-notify"), ("BACKGROUND_WORK", "rdil-work"), ("SQL", "rdil-sql"), ("PDFIUM", "rdil-pdfium"), ("PROCESS", "rdil-process"), ("SYSTEM_TRAY", "rdil-tray"), ("MEDIA_LIBRARY", "rdil-media"), ("OCR", "rdil-ocr")] {
        if app.has(flag) || app.lists.contains_key(flag) {
            crates.insert(krate.into());
        }
    }
    out.cargo_toml(&feats, &crates, &unknown)?;
    out.build_rs(&dil_rel)?;
    rep.copied.extend(out.copy_files()?);
    // a .req's or .qry's `native { }` block includes the C++ its `native "app::T"` types
    // are in; in rdil those are paths of the crate (crate::app::T), reached without one
    for f in app.list("REQUESTS").iter().chain(app.list("QUERIES")).chain(app.list("ROUTES")) {
        let rel = app.rel(f);
        let from = app.path(&rel);
        let Ok(text) = std::fs::read_to_string(&from) else { continue };
        let bl = dilfile::blocks(&text);
        if bl.is_empty() {
            continue;
        }
        let ranges: Vec<(usize, usize, String)> = bl
            .iter()
            .map(|b| {
                let cxx: String = text[b.start..b.end].lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{}// C++: {}\n", b.indent, l.trim_end())).collect();
                (b.start, b.end, format!("\n{}// (dil2rdil: the types this file names are the crate's own Rust; the C++ was)\n{cxx}{}", b.indent, b.indent))
            })
            .collect();
        out.write(&rel, &dilfile::splice(&text, &ranges))?;
    }
    for w in ["LIBS", "SHARED_LIBS", "EXTERNAL_SUBDIRS", "PREVIEW_HARNESS"] {
        for v in app.list(w) {
            rep.cmake.push(format!("{w} {v}"));
        }
    }
    for w in ["REQUEST_NAMESPACE", "QUERY_NAMESPACE", "PUSH_CONFIG", "TARGET_SDK"] {
        if let Some(v) = app.one.get(w) {
            rep.cmake.push(format!("{w} {v}"));
        }
    }
    for u in &app.unknown {
        rep.cmake.push(format!("dil_app() word `{u}`"));
    }
    for l in &app.other_cmake {
        rep.cmake.push(format!("`{}`", l.chars().take(160).collect::<String>()));
    }
    for f in write::walk(&app.dir) {
        let n = f.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if n.contains(".preview.") {
            rep.notes.push(format!("{n}: the preview's stand-ins (rdil's preview builds the app's own code); not converted"));
        }
    }
    std::fs::write(o.out_dir.join("dil2rdil-report.md"), rep.markdown()).map_err(|e| e.to_string())?;
    Ok(rep)
}

/// main.rs's closure: dil_main()'s statements, the context lent by `app.with_cx` where one
/// wants it, and `return app.run<ui::X>(...)` as `app.run::<x::X>()` / `run_with`.
fn main_rs_body(it: &Items<'_>, tree: &Tree, src: &AppSrc, model: &crate::xlate::Model, rep: &mut Report) -> String {
    let pad = "        ";
    let first_comp = model.comps.iter().find(|(_, c)| src.dils.first().is_some_and(|(_, s)| module_of(s) == c.module)).map(|(n, c)| (n.clone(), c.module.clone()));
    let dm = items::decls(tree).into_iter().map(|(_, id)| id).find(|&id| tree.n(id).name == "dil_main" && tree.n(id).is_def && src.is_app_file(&tree.n(id).file));
    let fallback = |rep: &mut Report, why: &str| -> String {
        let (c, m) = first_comp.clone().unwrap_or_else(|| ("Main".into(), "main".into()));
        rep.notes.push(format!("main.rs: {why}; it runs `{m}::{c}`"));
        format!("{pad}app.run::<{m}::{c}>()\n")
    };
    let Some(dm) = dm else { return fallback(rep, "no dil_main() found") };
    let Some(body) = tree.kids(dm).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND) else { return fallback(rep, "dil_main() has no body") };
    let mut out = String::new();
    let mut ran = false;
    let mut x = Xl::new(tree, it.index, it.types, it.model, it.sources);
    x.indent = 2;
    for &s in tree.kids(body) {
        let text = x.cxx_text(s).join(" ");
        if tree.n(s).kind == k::RETURN && text.contains(".run") {
            // `return app.run<ui::X>(...)`
            let comp = text.split("run<").nth(1).and_then(|r| r.split('>').next()).map(|t| t.rsplit("::").next().unwrap_or(t).trim().to_string());
            let (c, m) = match comp.and_then(|c| model.comps.get(&c).map(|k| (c.clone(), k.module.clone()))) {
                Some(cm) => cm,
                None => first_comp.clone().unwrap_or_else(|| ("Main".into(), "main".into())),
            };
            let mut lam = None;
            tree.walk(s, &mut |n| {
                if lam.is_none() && tree.n(n).kind == k::LAMBDA {
                    lam = Some(n);
                }
            });
            match lam {
                Some(l) => {
                    let lb = tree.kids(l).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND);
                    x.push_cx("cx");
                    x.indent = 3;
                    let b = lb.map(|lb| x.block_body(lb, &T::Unit)).unwrap_or_default();
                    x.indent = 2;
                    x.pop_cx();
                    out.push_str(&format!("{pad}app.run_with::<{m}::{c}>(move |cx: &mut rdil_ui::Cx| {{\n{b}{pad}}})\n"));
                }
                None => out.push_str(&format!("{pad}app.run::<{m}::{c}>()\n")),
            }
            ran = true;
            break;
        }
        x.push_cx("cx");
        let mut one = String::new();
        x.indent = 3;
        x.stmt(s, &T::I32, &mut one);
        x.indent = 2;
        x.pop_cx();
        let uses_cx = one.contains("(cx") || one.contains(" cx,") || one.contains(" cx)") || one.contains("cx.");
        if uses_cx {
            out.push_str(&format!("{pad}app.with_cx(|cx| {{\n{one}{pad}}});\n"));
        } else {
            out.push_str(&one.lines().map(|l| format!("{}\n", l.strip_prefix("    ").unwrap_or(l))).collect::<String>());
        }
    }
    if !x.fails.is_empty() {
        rep.partial.push(("dil_main".into(), x.fails.clone()));
    } else {
        rep.done.push("dil_main".into());
    }
    if !ran {
        out.push_str(&fallback(rep, "dil_main() does not end in `return app.run<..>()`"));
    }
    out
}

/// A .dil's `bind "<C++>"` strings as Rust: dilc writes each into its component's
/// `dil_bind_sync_` as `const T dil_v_ = (expr);`, in the order the properties are
/// written; rdilc pastes the string into the component's `bind_sync`, where `cx` is the
/// context and the value must be the property's type.
fn bind_texts(it: &Items<'_>, text: &str, dil: &str, gen_dir: &str, rep: &mut Report) -> Vec<(usize, usize, String)> {
    let tree = it.tree;
    let binds = dilfile::binds(text);
    let mut out = Vec::new();
    let comps: BTreeSet<String> = binds.iter().map(|b| b.comp.clone()).collect();
    for comp in comps {
        let mine: Vec<&dilfile::Bind> = binds.iter().filter(|b| b.comp == comp).collect();
        let method = tree.nodes.iter().position(|n| n.kind == k::METHOD && n.is_def && n.name == "dil_bind_sync_" && n.file.starts_with(gen_dir) && { let ps: Vec<&str> = n.qual.trim_start_matches("::").split("::").collect(); ps.len() >= 2 && ps[ps.len() - 2] == comp });
        // property -> its `dil_v_` (each bind block's `if` calls `set_<property>`)
        let mut vars: BTreeMap<String, NodeId> = BTreeMap::new();
        if let Some(m) = method {
            let body = tree.kids(m).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND);
            for &blk in body.map(|b| tree.kids(b)).unwrap_or(&[]) {
                if tree.n(blk).kind != k::COMPOUND {
                    continue;
                }
                let mut v = None;
                let mut setter = None;
                for &st in tree.kids(blk) {
                    for &x in tree.kids(st) {
                        if tree.n(st).kind == k::DECL_STMT && tree.n(x).kind == k::VAR && tree.n(x).name == "dil_v_" {
                            v = Some(x);
                        }
                    }
                    if tree.n(st).kind == k::IF {
                        tree.walk(st, &mut |y| {
                            let n = tree.n(y);
                            if n.kind == k::CALL && n.name.starts_with("set_") && setter.is_none() {
                                setter = Some(n.name.trim_start_matches("set_").to_string());
                            }
                        });
                    }
                }
                if let (Some(v), Some(p)) = (v, setter) {
                    vars.entry(p).or_insert(v);
                }
            }
        }
        for b in mine.iter() {
            let place = format!("{}:{}", dil.rsplit('/').next().unwrap_or(""), b.line);
            let prop = dilfile::bind_property(text, b.start);
            let result = match prop.as_ref().and_then(|p| vars.get(p)) {
                Some(&v) => {
                    let mut x = Xl::new(tree, it.index, it.types, it.model, it.sources);
                    x.push_cx("cx");
                    let t = x.ty_of(v);
                    match tree.real_kids(v).last().copied() {
                        Some(init) if t.known() => x.full(|me| me.wanted(init, &t), |c| c.clone()).map(|(_, s)| s),
                        _ => Err(format!("a bind of the C++ type `{}`", tree.n(v).cty)),
                    }
                }
                None => Err(format!("dilc's bind of `{}` not found", prop.unwrap_or_default())),
            };
            let rust = match result {
                Ok(r) => {
                    rep.done.push(format!("bind at {place}"));
                    r
                }
                Err(e) => {
                    rep.partial.push((format!("bind at {place}"), vec![format!("{place}: {e}")]));
                    format!("rdil::todo_cxx!(\"{place}: {}\")", crate::xlate::stmt::lit_escape(&e))
                }
            };
            out.push((b.start, b.end, rust.replace('\\', "\\\\").replace('"', "\\\"")));
        }
    }
    out
}

/// `native struct User class "app::User"`: the class is the converted Rust type's path
/// (`crate::app::User`), when dil2rdil wrote it.
fn native_struct_paths(text: &str, types: &CxxTypes<'_>) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(p) = text[at..].find("native struct ") {
        let s = at + p;
        let line_end = text[s..].find('\n').map_or(text.len(), |e| s + e);
        if let Some(c) = text[s..line_end].find("class \"") {
            let q0 = s + c + "class \"".len();
            if let Some(q1) = text[q0..line_end].find('"').map(|e| q0 + e) {
                let cxx = text[q0..q1].trim_start_matches("::");
                if let Some((_, path)) = types.app_types.iter().find(|(q, _)| q == cxx) {
                    out.push((q0, q1, path.clone()));
                }
            }
        }
        at = line_end;
    }
    out
}

/// One translation pass's output.
#[derive(Default, Clone)]
struct Pass {
    /// top module -> its text (nested namespaces inside)
    tops: BTreeMap<String, String>,
    /// .dil -> the items its `native { }` block declares
    file_level: BTreeMap<String, String>,
    native_text: BTreeMap<NodeId, (String, Vec<String>)>,
    natives: Vec<(String, Vec<String>)>,
    done: Vec<String>,
    partial: Vec<(String, Vec<String>)>,
    left_out: Vec<(String, String)>,
    asked_me: BTreeSet<String>,
    needs_cx: BTreeSet<String>,
    all_rust: String,
}

impl Pass {
    fn absorb(&mut self, w: items::Written) {
        self.done.extend(w.done);
        self.partial.extend(w.partial);
        self.left_out.extend(w.left_out);
        self.asked_me.extend(w.asked_me);
        self.needs_cx.extend(w.needs_cx);
        self.all_rust.push_str(&w.text);
    }

    fn absorb_module(&mut self, m: &str, w: items::Written) {
        let top = m.split("::").next().unwrap_or(m).to_string();
        let depth = m.matches("::").count();
        let text = w.text.clone();
        self.absorb(w);
        let entry = self.tops.entry(top).or_default();
        if depth == 0 {
            entry.insert_str(0, &text);
        } else {
            // a nested namespace: a module inside its parent's file
            let inner: Vec<&str> = m.split("::").skip(1).collect();
            let mut t = text;
            for seg in inner.iter().rev() {
                t = format!("\npub mod {seg} {{\n{}}}\n", t.lines().map(|l| if l.is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect::<String>());
            }
            entry.push_str(&t);
        }
    }
}
