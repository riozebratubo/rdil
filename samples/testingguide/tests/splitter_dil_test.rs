//! Step 7 of docs/TESTING.md: the same screen tested from DIL, as a TestCase
//! (splitter.test.dil, DIL's splitter_dil_test). rdilc writes the suite's registration with
//! the component, so this program only has to hold it and run. It is a program of its own
//! (build.rs's tc/ compile), so the TestCase is in no other suite.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/tc/dil_app.rs"));

#[path = "../app.rs"]
mod app;
#[path = "../split.rs"]
mod split;

fn main() {
    std::process::exit(rdil_test::main());
}
