//! req_test.req, compiled by rdilc into the classes the suite drives.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&[], &rdilc::build::Options { requests: vec!["req_test.req".to_string()], ..Default::default() });
}
