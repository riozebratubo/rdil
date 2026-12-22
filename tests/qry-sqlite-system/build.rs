//! sqlsys_upsert.qry, compiled for the engine the build runs on: SQLite 3.22 (its upserts
//! rewritten) with the feature e322 or for the phone (tests/android-device), else as written.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RDIL_SQLSYS_322");
    let s322 = std::env::var_os("CARGO_FEATURE_E322").is_some() || std::env::var_os("RDIL_SQLSYS_322").is_some() || std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android");
    rdilc::build::queries(&rdilc::build::Options { queries: vec!["sqlsys_upsert.qry".to_string()], sqlite_android: s322, ..Default::default() });
}
