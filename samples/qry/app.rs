//! The C++ namespace `app` of qry, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `app::::default_dir` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn default_dir() -> String {
    // (an unset or empty variable is no answer)
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    var("TEMP").or_else(|| var("TMPDIR")).unwrap_or_else(|| ".".to_string())
}

// C++: the global `app::dir` (dil2rdil). Borrowed for one expression at a time:
// `crate::app::DIR.with_borrow_mut(|dir| ..)`.
thread_local! {
    pub static DIR: std::cell::RefCell<String> = std::cell::RefCell::new(crate::app::default_dir());
}

/// C++: `app::open_notes` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn open_notes() -> String {
    let path = crate::app::DIR.with_borrow(|dir| format!("{dir}/qry-sample.db"));
    let opened = crate::qry::notes::open(&path, rdil_sql::Options::default());
    if !opened.success {
        return opened.summary();
    }
    // (DIL's migrate() on the layer's own connection: rdil's migrate_here)
    let migrated = crate::qry::notes::migrate_here();
    if migrated.success { String::new() } else { migrated.summary() }
}
