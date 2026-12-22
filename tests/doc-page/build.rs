//! doc_page.dil, compiled by rdilc.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["doc_page.dil"], &rdilc::build::Options::default());
}
