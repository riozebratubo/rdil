//! dilc's .qry front end (dil_qry_*.cpp): queries, databases and SQL, parsed, resolved and
//! checked against the schema in SQLite, and written as Rust ([`emit`]).

pub mod ast;
pub mod check;
pub mod catalog;
pub mod check_query;
pub mod dump;
pub mod emit;
pub mod expr;
pub mod map;
pub mod parser;
pub mod sema;
pub mod sql_text;

use rdil_sqlite::Engine;
use std::cell::Cell;

thread_local! {
    /// --sqlite android: the check prepares against 3.22.0 (dilc's g_sqlite). Set once,
    /// from the command line, before anything is checked.
    static ANDROID: Cell<bool> = const { Cell::new(false) };
}

/// Which SQLite the check prepares against: "bundled" (the default) or "android". False
/// for any other name.
pub fn qry_use_sqlite(engine: &str) -> bool {
    match engine {
        "bundled" => ANDROID.with(|a| a.set(false)),
        "android" => ANDROID.with(|a| a.set(true)),
        _ => return false,
    }
    true
}

pub fn qry_sqlite_is_android() -> bool {
    ANDROID.with(|a| a.get())
}

/// The engine the check prepares against.
pub fn engine() -> &'static Engine {
    if qry_sqlite_is_android() { &rdil_sqlite::ANDROID } else { &rdil_sqlite::BUNDLED }
}

/// "3.51.2"
pub fn qry_sqlite_version() -> String {
    engine().version()
}


/// The module a .qry compiles to: `qry_<file>`.
pub fn qry_module(input: &str) -> String {
    format!("qry_{}", crate::req::req_file_ns(input))
}

/// Each .qry through the parse, resolve and check that compiling it does, each against the
/// others' Databases (dilc's load_queries()); with `out`, its Rust written there as
/// `qry_<file>.rs`. Returns the modules and the catalog of runnable blocks, or the
/// diagnostics as text.
pub fn load_queries(files: &[String], ns: &str, native: crate::lexer::NativeLang, out: Option<(&std::path::Path, &str)>) -> Result<(Vec<String>, ast::QryCatalog), String> {
    use ast::*;
    use std::rc::Rc;
    let lex_opts = crate::lexer::LexOptions { native, multiline_strings: true, ..Default::default() };
    let said = |d: &crate::diag::Diags| {
        let mut text = String::new();
        for e in d.items() {
            let file = crate::diag::loc_file_name(e.loc.file).unwrap_or_else(|| d.file().to_string());
            text.push_str(&format!("{file}:{}:{}: error: {}\n", e.loc.line, e.loc.col, e.msg));
        }
        text
    };
    let parse = |path: &str| -> Result<QryFile, String> {
        let bytes = std::fs::read(path).map_err(|_| format!("rdilc: cannot read {path}\n"))?;
        let mut d = crate::diag::Diags::new(path);
        let toks = crate::lexer::lex(&crate::loader::source_text(&bytes), &mut d, lex_opts);
        let f = parser::qry_parse(&toks, &mut d);
        if d.failed() {
            return Err(said(&d));
        }
        Ok(f)
    };
    let parent = |p: &str| std::path::Path::new(p).parent().map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let mut cat = QryCatalog::default();
    let mut modules = Vec::new();
    for (i, input) in files.iter().enumerate() {
        if out.is_some() {
            println!("cargo:rerun-if-changed={input}");
        }
        let mut file = parse(input)?;
        let mut diags = crate::diag::Diags::new(input);
        let mut sopt = QrySemaOptions { file: input.replace('\\', "/"), dir: parent(input), ..Default::default() };
        let mut context_modules = Vec::new();
        for (j, other) in files.iter().enumerate() {
            if j == i {
                continue;
            }
            sopt.context.push(Rc::new(parse(other)?));
            sopt.context_names.push(other.replace('\\', "/"));
            sopt.context_dirs.push(parent(other));
            context_modules.push(qry_module(other));
        }
        if !sema::qry_analyze(&mut file, &mut diags, &mut sopt) || !check::qry_check(&mut file, &mut diags, &sopt) {
            return Err(said(&diags));
        }
        let module = qry_module(input);
        if let Some((out, native_root)) = out {
            let name = std::path::Path::new(input).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let text = emit::qry_emit_rust(&file, &emit::QryEmitOptions { source_name: name, context: sopt.context.clone(), context_modules, native_root: native_root.to_string() });
            let path = out.join(format!("{module}.rs"));
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                std::fs::write(&path, &text).map_err(|e| format!("rdilc: cannot write {}: {e}\n", path.display()))?;
            }
        }
        let file = Rc::new(file);
        for (qi, q) in file.queries.iter().enumerate() {
            if !q.has_query || q.db.is_none() {
                continue;
            }
            if let Some(seen) = cat.find(&q.final_id) {
                return Err(format!("{input}: error: two queries have the id '{}'; the other is in {}\n", q.final_id, cat.entries[seen].source));
            }
            cat.entries.push(QryCatalogEntry { file: file.clone(), query: qi, header: format!("{module}.rs"), ns: ns.into(), source: input.replace('\\', "/") });
        }
        modules.push(module);
        cat.files.push(file);
        cat.files.extend(sopt.context);
    }
    Ok((modules, cat))
}
