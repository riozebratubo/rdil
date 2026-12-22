//! DIL's sqlsys_upsert_dtest.cpp on the desktop: as written on the bundled engine, or with
//! `--features e322` rewritten for SQLite 3.22.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-sqlite-system/sqlsys_upsert

use rdil_test_qry_sqlite_system as sqlsys_crate;

include!("upsert.rs");

rdil_test_main!();
