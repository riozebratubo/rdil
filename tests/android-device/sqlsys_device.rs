// rdil-sql on the phone's own SQLite (R14b; DIL's tests/qry-sqlite-system/devtest): the
// `system` backend (src/system.rs over java/dil/DilSql.java), running the suites the
// desktop runs on the bundled engine and on 3.22 -- the same answers, or a difference
// between the backends. sqlsys_upsert.qry is compiled for Android (--sqlite android).
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs SqlSys
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs SqlSysUpsert,SqlSysLists

#[allow(dead_code)]
mod conformance {
    include!("../qry-sqlite-system/conformance.rs");

    rdil_test!(SqlSys, the_engine_is_the_phones, {
        verify!(rdil_sql::SYSTEM);
        let v = rdil_sql::version();
        verify2!(v.starts_with("3."), v);
    });
}

#[allow(dead_code)]
mod upsert {
    use rdil_test_qry_sqlite_system as sqlsys_crate;
    include!("../qry-sqlite-system/upsert.rs");
}
