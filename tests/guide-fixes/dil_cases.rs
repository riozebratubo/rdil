//! DIL's guide-fixes TestCases, run: c12_testcase_inner_id.dil, a TestCase reading
//! elements inside an instance it holds (`c.inc.text`, `c.inc.enabled`; DIL only compiled
//! it, and rdilc had no Rust for these reads until R18, Ref::Inner), and
//! runtime/delegate_tap.test.dil (a CheckBox in a delegate's contentItem takes its tap).
//!
//!   cargo test -p rdil-test-guide-fixes --test dil_cases

// generated code is not held to the workspace's lints
#[allow(warnings, clippy::all)]
mod tc {
    include!(concat!(env!("OUT_DIR"), "/tc/dil_app.rs"));
}

fn main() {
    std::process::exit(rdil_test::main());
}
