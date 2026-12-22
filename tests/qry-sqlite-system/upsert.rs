// DIL's tests/qry-sqlite-system/sqlsys_upsert_dtest.cpp: sqlsys_upsert.qry's
// hand-written upserts, built three ways -- bundled (as written), SQLite 3.22 on the
// desktop and Android's own engine on the phone (both rewritten by rdilc's --sqlite
// android) -- each giving these answers. Included by sqlsys_upsert.rs and by
// tests/android-device, which name the crate `sqlsys_crate`.

use rdil_test::*;
use sqlsys_crate::qry;

fn up_db() -> Option<rdil_sql::Database> {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(sqlsys_crate::dil_register_queries);
    let mut db = rdil_sql::Database::new();
    (db.open(":memory:", rdil_sql::Options { wal: false, ..Default::default() }) && qry::up::migrate(&mut db).success).then_some(db)
}

fn row(db: &mut rdil_sql::Database, sql: &str) -> String {
    let mut st = db.prepare(sql);
    if !st.ok() || !st.step() {
        return "<none>".into();
    }
    (0..st.column_count()).map(|i| if st.is_null(i) { "NULL".to_string() } else { st.string(i) }).collect::<Vec<_>>().join("|")
}

rdil_test!(SqlSysUpsert, do_update_inserts_then_updates_and_keeps_what_it_does_not_set, {
    let Some(mut db) = up_db() else { fail!("open") };
    let mut put = qry::Kv::Put::new();
    let r = put.set_k("a").set_v("1").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(row(&mut db, "SELECT v, n, born FROM kv WHERE k = 'a'"), "1|0|first");
    let r = put.set_k("a").set_v("2").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(row(&mut db, "SELECT v, n, born FROM kv WHERE k = 'a'"), "2|1|first");
    compare!(row(&mut db, "SELECT count(*) FROM kv"), "1");
});

rdil_test!(SqlSysUpsert, do_nothing_inserts_once, {
    let Some(mut db) = up_db() else { fail!("open") };
    let mut keep = qry::Kv::Keep::new();
    let r = keep.set_k("a").set_v("1").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    let r = keep.set_k("a").set_v("2").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 0);
    compare!(row(&mut db, "SELECT v FROM kv WHERE k = 'a'"), "1");
});

rdil_test!(SqlSysUpsert, a_two_column_target_and_excluded_in_an_expression, {
    let Some(mut db) = up_db() else { fail!("open") };
    let mut p = qry::Kv::PutPair::new();
    let r = p.set_a(1).set_b(2).set_c("x").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(row(&mut db, "SELECT id, c FROM pair"), "1|x/x");
    let r = p.set_a(1).set_b(2).set_c("y").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(row(&mut db, "SELECT id, c FROM pair"), "1|y/y!"); // excluded.c is the inserted value
    let r = p.set_a(1).set_b(3).set_c("z").run(&mut db);
    verify2!(r.success, r.summary());
    compare!(row(&mut db, "SELECT count(*) FROM pair"), "2");
});

rdil_test!(SqlSysUpsert, a_batch_of_upserts_in_a_transaction, {
    let Some(mut db) = up_db() else { fail!("open") };
    verify!(db.begin());
    let mut put = qry::Kv::Put::new();
    for i in 0..50 {
        verify!(put.set_k(format!("k{}", i % 10)).set_v(i.to_string()).run(&mut db).success);
    }
    verify!(db.commit());
    compare!(row(&mut db, "SELECT count(*), sum(n) FROM kv"), "10|40");
    compare!(row(&mut db, "SELECT v FROM kv WHERE k = 'k3'"), "43");
});

// Lists longer than SQLite 3.22's 999 marks: the 3.22 build writes them as literals past
// 64 values, and every value has to read back as the bound one would.
rdil_test!(SqlSysLists, a_list_past_999_values, {
    let Some(mut db) = up_db() else { fail!("open") };
    let key = |i: i32| format!("{}{i}", if i % 3 == 0 { "it's " } else { "k" });
    verify!(db.begin());
    for i in 0..2000 {
        let mut st = db.prepare("INSERT INTO kv (k, v) VALUES (?1, 'v')");
        verify!(st.ok() && st.bind_text(1, &key(i)));
        st.step();
        verify!(!st.failed());
    }
    verify!(db.exec("INSERT INTO pair (a, b) VALUES (-9223372036854775807 - 1, 0), (9223372036854775807, 0)"));
    for i in 0..1500 {
        verify!(db.exec(&format!("INSERT INTO pair (a, b) VALUES ({i}, 1)")));
    }
    verify!(db.commit());
    let mut keys: Vec<String> = (0..1500).map(key).collect();
    keys.extend(["not there".to_string(), "'".to_string(), String::new()]);
    let r = qry::Lists::KeysIn::new().set_keys(keys).run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.scalar, Some(1500));
    let mut ids = vec![i64::MIN, i64::MAX, -1];
    ids.extend(0..1200);
    let mut p = qry::Lists::PairsIn::new();
    let rp = p.set_ids(ids).run(&mut db);
    verify2!(rp.success, rp.summary());
    compare!(rp.scalar, Some(1202));
    let mut xs = vec![f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    xs.extend((0..1100).map(|i| i as f64 + 0.5));
    let rh = qry::Lists::HalvesIn::new().set_xs(xs).run(&mut db);
    verify2!(rh.success, rh.summary());
    compare!(rh.scalar, Some(1100));
    // A short list is still marks, and still right.
    let rs = p.set_ids(vec![1, 2, 3]).run(&mut db);
    verify2!(rs.success, rs.summary());
    compare!(rs.scalar, Some(3));
});

// check_schema() on either engine: SQLite 3.22 has no table_xinfo.
rdil_test!(SqlSysUpsert, check_schema_reads_the_columns_on_either_engine, {
    let Some(mut db) = up_db() else { fail!("open") };
    let c = qry::up::check_schema(&mut db);
    expect!(!c.success);
    compare!(c.message, "table ext is missing");
    verify!(db.exec("CREATE TABLE ext (k TEXT PRIMARY KEY, v TEXT NOT NULL, n INTEGER)"));
    let c = qry::up::check_schema(&mut db);
    verify2!(c.success, c.message);
    verify!(db.exec("DROP TABLE ext"));
    verify!(db.exec("CREATE TABLE ext (k TEXT PRIMARY KEY, n TEXT)"));
    let c = qry::up::check_schema(&mut db);
    expect!(!c.success);
    expect!(c.problems.iter().any(|p| p.contains("ext.n is TEXT")));
    expect!(c.problems.iter().any(|p| p.contains("table ext has no column v")));
});
