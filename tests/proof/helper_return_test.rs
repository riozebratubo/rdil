//! A TestCase with a helper that answers a value and a test per data row
//! (helper_return.test.dil).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/helper_return_test

// generated code is not held to the workspace's lints
#[allow(warnings, clippy::all)]
mod helper_return_test {
    include!(concat!(env!("OUT_DIR"), "/helper_return.test.rs"));
}

fn main() {
    rdil_test_proof::install_font();
    std::process::exit(rdil_test::main());
}
