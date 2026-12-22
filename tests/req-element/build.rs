//! req_element.dil, with the requests req_element.req declares.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["req_element.dil"], &rdilc::build::Options { requests: vec!["req_element.req".to_string()], hooks: true, ..Default::default() });
}
