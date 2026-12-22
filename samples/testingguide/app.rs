//! The C++ namespace `app` of testingguide, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

// C++: `app::::db`, which hands out a static of its own (dil2rdil): a thread-local, borrowed
// for one expression at a time: `crate::app::DB.with_borrow_mut(|db| ..)`.
thread_local! {
    pub static DB: std::cell::RefCell<rdil_sql::Database> = std::cell::RefCell::new(rdil_sql::Database::default());
}

// C++: `app::::error_text`, which hands out a static of its own (dil2rdil): a thread-local, borrowed
// for one expression at a time: `crate::app::ERROR_TEXT.with_borrow_mut(|error_text| ..)`.
thread_local! {
    pub static ERROR_TEXT: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
}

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

/// C++: `app::open` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn open(path: &str) -> bool {
    crate::app::close();
    // (each step borrows the database alone: what it calls touches no other global)
    let opened = crate::app::DB.with_borrow_mut(|db| if db.open(path, rdil_sql::Options::default()) { Ok(()) } else { Err(db.error().to_string()) });
    if let Err(e) = opened {
        crate::app::ERROR_TEXT.with_borrow_mut(|t| *t = e);
        return false;
    }
    let migrated = crate::app::DB.with_borrow_mut(|db| crate::qry::bills::migrate(db));
    if !migrated.success {
        crate::app::ERROR_TEXT.with_borrow_mut(|t| *t = migrated.summary());
        crate::app::DB.with_borrow_mut(|db| db.close());
        return false;
    }
    crate::app::ERROR_TEXT.with_borrow_mut(|error_text| error_text.clear());
    return true;
}

/// C++: `app::ensure_open` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn ensure_open() -> bool {
    // (read first, then opened: open() borrows the database itself)
    if crate::app::DB.with_borrow(|db| db.is_open()) {
        return true;
    }
    let path = crate::app::DIR.with_borrow(|dir| format!("{dir}/splitter.db"));
    crate::app::open(&path)
}

/// C++: `app::close` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn close() {
    if crate::app::DB.with_borrow_mut(|db| db.is_open()) {
        crate::app::DB.with_borrow_mut(|db| db.close());
    }
}

/// C++: `app::save_bill` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn save_bill(mut amount: &str, mut people: i32, mut tip_percent: i32) -> i32 {
    let mut cents: i64 = 0;
    if !(crate::split::parse_amount(amount, &mut cents)) {
        crate::app::ERROR_TEXT.with_borrow_mut(|error_text| *error_text = format!("not an amount: \"{}\"", amount));
        return -1;
    }
    let r = crate::app::DB.with_borrow_mut(|db| crate::qry::Bills::AddBill::new().set_cents(cents).set_people(people as i64).set_tip(tip_percent as i64).run(db));
    if !r.success {
        crate::app::ERROR_TEXT.with_borrow_mut(|t| *t = r.summary());
        return -1;
    }
    crate::app::ERROR_TEXT.with_borrow_mut(|error_text| error_text.clear());
    return crate::app::bill_count();
}

/// C++: `app::bill_count` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn bill_count() -> i32 {
    let r = crate::app::DB.with_borrow_mut(|db| crate::qry::Bills::CountBills::new().run(db));
    match (r.success, r.scalar) {
        (true, Some(n)) => n as i32,
        _ => -1,
    }
}

/// C++: `app::total_cents` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn total_cents() -> i64 {
    let r = crate::app::DB.with_borrow_mut(|db| crate::qry::Bills::TotalCents::new().run(db));
    if r.success { r.scalar.unwrap_or(0) } else { 0 }
}

/// C++: `app::last_error` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn last_error() -> String {
    return crate::app::ERROR_TEXT.with_borrow_mut(|error_text| error_text.clone());
}
