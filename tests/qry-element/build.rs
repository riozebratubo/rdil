//! qry_element.dil, with the queries qry_element.qry declares.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["qry_element.dil"], &rdilc::build::Options { queries: vec!["qry_element.qry".to_string()], hooks: true, ..Default::default() });
}
