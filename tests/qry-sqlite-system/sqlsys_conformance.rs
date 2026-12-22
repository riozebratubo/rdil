//! DIL's sqlsys_conformance_dtest.cpp on the desktop: the bundled engine (3.51), or with
//! `--features e322` SQLite 3.22.0 (an SQLITE system app's preview).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-sqlite-system/sqlsys_conformance

include!("conformance.rs");

rdil_test_main!();
