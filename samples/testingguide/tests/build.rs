//! The app's screen, with reflection (`hooks`) so a test finds elements and spies on
//! signals, and bills.qry as the app compiles it: the library. The TestCase beside it
//! (splitter.test.dil) goes into splitter_dil_test alone, as DIL's tests/CMakeLists.txt
//! makes it a test program of its own: a second compile, under tc/.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let opt = rdilc::build::Options { queries: vec!["../bills.qry".to_string()], hooks: true, ..Default::default() };
    rdilc::build::app(&["../splitter.dil"], &opt);
    rdilc::build::app(&["../splitter.dil", "splitter.test.dil"], &rdilc::build::Options { out_sub: "tc".to_string(), ..opt });
}
