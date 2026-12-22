//! Each DIL suite's .qry files, in a folder (and module) of their own: the suites' app
//! types share names.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let suite = |sub: &str, files: &[&str]| {
        rdilc::build::queries(&rdilc::build::Options { queries: files.iter().map(|f| f.to_string()).collect(), out_sub: sub.into(), qry_native_root: format!("crate::{sub}"), ..Default::default() });
    };
    // qry_unit: compiled together, as `--with` each other
    suite("unit", &["qry_test.qry", "qry_fk.qry"]);
    // qry_map: rows into the app's types (map::app)
    suite("map", &["qry_map.qry"]);
    // qry_gen: statements rdilc writes (generate::app)
    suite("generate", &["qry_gen.qry"]);
    // qry_g2: an instance beside where/set/limit, into a model, returning (g2::app)
    suite("g2", &["qry_g2.qry"]);
    // qry_async: threads and models (asynch::app; `async` is Rust's)
    suite("asynch", &["qry_async.qry"]);
}
