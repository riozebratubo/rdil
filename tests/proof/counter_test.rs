//! A TestCase written in DIL (counter.test.dil): rdilc writes the suite's registration
//! with the component, so this program only has to hold it and run.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/counter_test

// generated code is not held to the workspace's lints
#[allow(warnings, clippy::all)]
mod counter_test {
    include!(concat!(env!("OUT_DIR"), "/counter.test.rs"));
}

fn main() {
    rdil_test_proof::install_font();
    std::process::exit(rdil_test::main());
}
