//! req_live.req, compiled by rdilc into the structs the suite sends.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&[], &rdilc::build::Options { requests: vec!["req_live.req".to_string()], ..Default::default() });
}
