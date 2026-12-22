//! The steps of a TestCase beyond a tap (steps.test.dil): touch sequences, keys, an expected
//! warning, benchmarks.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/steps_test

// the suite's file imports counter.dil, its sibling module
use rdil_test_proof::counter;

// generated code is not held to the workspace's lints
#[allow(warnings, clippy::all)]
mod steps_test {
    include!(concat!(env!("OUT_DIR"), "/steps.test.rs"));
}

fn main() {
    rdil_test_proof::install_font();
    std::process::exit(rdil_test::main());
}
