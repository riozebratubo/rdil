//! qry_entities.qry.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::queries(&rdilc::build::Options { queries: vec!["qry_entities.qry".to_string()], ..Default::default() });
}
