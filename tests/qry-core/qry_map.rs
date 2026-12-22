//! DIL's tests/qry-core/qry_map_dtest.cpp: rows into the app's types, against qry_map.qry
//! and lib.rs's `map::app` (DIL's qry_entities.h).
//!
//! An in-memory database per test, seeded by hand. Covers the four payload shapes (list,
//! one, exists, changes); a struct rdilc writes (its member types checked at compile time);
//! the app's structs; `map natural`, `natural camel`, explicit lines, `on null`, `via`, a
//! quoted column; an integer and a by-name enum, a bool and a blob; a query mapped by name
//! (unchecked, or with a `*` over a table with more columns than described); and the
//! statement cache -- reused, bounded, released with the connection.
//!
//! Not ported: DIL's a_nested_run_of_the_same_query_gets_a_statement_of_its_own. A codec
//! there runs the same query on the same Database while the outer run is mid-row; in Rust
//! `run(&mut db)` holds the only `&mut Database`, so no nested run can reach it (the
//! runtime also takes a running statement out of the cache, which is what DIL's test
//! guards).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-core/qry_map

use rdil_sql::qry::{self as q, Failure};
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_core::map::app;
use rdil_test_qry_core::map::qry;

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_core::map::dil_register_queries);
}

fn open_db(db: &mut Database) -> bool {
    registered();
    db.open(":memory:", Options { wal: false, ..Default::default() }) && qry::shop::migrate(db).success
}

/// Three items, two owners: the second item has NULL for everything that may be.
fn seed(db: &mut Database) -> bool {
    db.exec("INSERT INTO owners VALUES (1, 'Ann'), (2, 'Bob')")
        && db.exec(
            "INSERT INTO items (id, title, user_id, level, kind, price, tags, done, note, data) VALUES \
             (1, 'Alpha', 1, 5, 'Film', 9.5, 'x,y', 1, 'note a', X'0102'), \
             (2, 'Beta', NULL, 0, 'Book', NULL, NULL, 0, NULL, NULL), \
             (3, 'Gamma', 2, 9, 'Film', 3.25, 'z', 0, '', NULL)",
        )
}

fn make_legacy(db: &mut Database) -> bool {
    // One column more than qry_map.qry describes, and it is in the middle of `*`.
    db.exec("CREATE TABLE legacy_log(id INTEGER PRIMARY KEY, extra TEXT, line TEXT NOT NULL, n)") && db.exec("INSERT INTO legacy_log VALUES (1, 'e1', 'first', 10), (2, 'e2', 'second', NULL)")
}

fn ready() -> Option<Database> {
    let mut db = Database::new();
    (open_db(&mut db) && seed(&mut db)).then_some(db)
}

/// A compile-time check that a field has the type the schema says.
fn is<T>(_: &T) {}

//-----------------------------------------------------------------------------
// The shapes, over a struct rdilc writes
//-----------------------------------------------------------------------------

rdil_test!(QryMap, generated_struct_types_come_from_the_schema, {
    // id: a primary key, so never NULL. title: NOT NULL. user_id and price may be.
    let row = qry::Items::ListGeneratedRow::default();
    is::<i64>(&row.id);
    is::<String>(&row.title);
    is::<Option<i64>>(&row.user_id);
    is::<Option<f64>>(&row.price);

    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListGenerated::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].title, "Alpha");
    compare!(r.rows[0].user_id, Some(1));
    compare!(r.rows[0].price, Some(9.5));
    expect!(r.rows[1].user_id.is_none()); // NULL is not 0
    expect!(r.rows[1].price.is_none());
    compare!(r.rows[2].title, "Gamma");
    compare!(r.rows[2].price, Some(3.25));
});

rdil_test!(QryMap, one_gives_a_row_or_none, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Items::OneGenerated::new();
    q.set_itemId(2);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.row.is_some());
    compare!(r.row.as_ref().map(|x| x.id), Some(2));
    compare!(r.row.as_ref().map(|x| x.title.clone()).unwrap_or_default(), "Beta");

    q.set_itemId(99);
    let r = q.run(&mut db);
    expect2!(r.success, r.summary()); // no row is not a failure
    expect!(r.row.is_none());
});

rdil_test!(QryMap, exists_and_changes, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut h = qry::Items::HasItem::new();
    h.set_itemId(1);
    expect!(h.run(&mut db).exists);
    h.set_itemId(42);
    let none = h.run(&mut db);
    expect2!(none.success, none.summary());
    expect!(!none.exists);
    h.set_itemId(3);
    expect!(h.run(&mut db).exists); // bound again: not last run's value

    let mut rn = qry::Items::Rename::new();
    rn.set_itemId(2).set_title("Beta 2");
    let c = rn.run(&mut db);
    verify2!(c.success, c.summary());
    compare!(c.changes, 1);
    let mut one = qry::Items::OneGenerated::new();
    one.set_itemId(2);
    compare!(one.run(&mut db).row.map(|x| x.title).unwrap_or_default(), "Beta 2");

    rn.set_itemId(77);
    compare!(rn.run(&mut db).changes, 0); // matched nothing
});

rdil_test!(QryMap, the_alias_says_the_type_of_an_expression, {
    let row = qry::Items::SummaryRow::default();
    is::<i64>(&row.n);
    is::<Option<f64>>(&row.top);
    is::<Option<String>>(&row.first);

    let Some(mut db) = ready() else { fail!("open") };
    let q = qry::Items::Summary::new();
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    let Some(row) = r.row else { fail!("a row") };
    compare!(row.n, 3);
    compare!(row.top, Some(9.5));
    compare!(row.first, Some("Alpha".to_string()));

    // No rows to aggregate: max() is NULL, the Option is None, count is 0.
    let mut empty = Database::new();
    verify!(open_db(&mut empty));
    let e = q.run(&mut empty);
    verify2!(e.success, e.summary());
    let Some(row) = e.row else { fail!("a row") };
    compare!(row.n, 0);
    expect!(row.top.is_none());
    expect!(row.first.is_none());
});

rdil_test!(QryMap, a_left_join_makes_every_column_optional, {
    let row = qry::Items::JoinedRow::default();
    is::<Option<i64>>(&row.id);
    is::<Option<String>>(&row.name);

    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::Joined::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].name, Some("Ann".to_string()));
    expect!(r.rows[1].name.is_none()); // no owner
    compare!(r.rows[2].name, Some("Bob".to_string()));
});

//-----------------------------------------------------------------------------
// The app's own types
//-----------------------------------------------------------------------------

rdil_test!(QryMap, natural_mapping_reads_by_the_members_types, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListNative::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);

    let a: &app::Item = &r.rows[0];
    compare!(a.id, 1);
    compare!(a.title, "Alpha");
    compare!(a.user_id, Some(1));
    expect!(a.level == app::Rank::Mid); // an integer column into an enum
    expect!(a.kind == app::Kind::Film); // a TEXT column into an enum, by name
    compare!(a.price, Some(9.5));
    expect!(a.done); // an integer into a bool
    compare!(a.note, "note a");

    let b = &r.rows[1];
    expect!(b.user_id.is_none());
    expect!(b.level == app::Rank::Low);
    expect!(b.kind == app::Kind::Book);
    expect!(b.price.is_none());
    expect!(!b.done);
    compare!(b.note, ""); // NULL into a String

    expect!(r.rows[2].level == app::Rank::High);
});

rdil_test!(QryMap, an_enum_property_binds_in_a_query_that_returns_rows, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Items::WithLevel::new();
    q.set_level(qry::Level::High);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.row.map(|x| x.id), Some(3));
});

rdil_test!(QryMap, natural_camel_matches_the_camel_case_name, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListCamel::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].userId, Some(1)); // user_id -> userId
    expect!(r.rows[1].userId.is_none());
    expect!(r.rows[0].done);
});

rdil_test!(QryMap, explicit_lines_rename_default_and_convert, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListMapped::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);

    compare!(r.rows[0].id, 1); // `map natural` still did this one
    compare!(r.rows[0].heading, "Alpha"); // title -> heading
    compare!(r.rows[0].owner, 1);
    compare!(r.rows[0].note, "note a");
    compare!(r.rows[0].tags, vec!["x".to_string(), "y".to_string()]); // via app::TagsCodec

    compare!(r.rows[1].owner, -1); // user_id NULL, `on null -1`
    compare!(r.rows[1].note, "none"); // note NULL, `on null "none"`
    expect!(r.rows[1].tags.is_empty()); // NULL -> "" -> no tags

    compare!(r.rows[2].note, ""); // an empty string is not NULL
    compare!(r.rows[2].tags, vec!["z".to_string()]);
});

rdil_test!(QryMap, a_used_block_brings_its_entity_and_lines, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::UsesHeading::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[1].id, 2);
    compare!(r.rows[1].heading, "Beta");
});

rdil_test!(QryMap, a_quoted_column_name_is_mapped, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::QuotedColumn::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[2].heading, "Gamma");
    compare!(r.rows[2].id, 3);
});

rdil_test!(QryMap, a_blob_column_reads_into_bytes, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListBlobs::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 1);
    compare!(r.rows[0].data, vec![1u8, 2]);
});

rdil_test!(QryMap, a_struct_of_the_group_is_filled, {
    let Some(mut db) = ready() else { fail!("open") };
    let q = qry::Owners::ListOwners::new(); // the group's entity
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].name, "Ann");
    compare!(r.rows[1].name, "Bob");

    // The group's entity is a default: a query of the group that returns no rows ignores
    // it.
    let mut ins = qry::Owners::InsertOwner::new();
    ins.set_name("Cy");
    let c = ins.run(&mut db);
    verify2!(c.success, c.summary());
    compare!(c.changes, 1);
    compare!(q.run(&mut db).rows.len(), 3);
});

//-----------------------------------------------------------------------------
// Mapped by name
//-----------------------------------------------------------------------------

rdil_test!(QryMap, an_unchecked_query_maps_the_columns_it_returns, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Items::ListFree::new();
    q.set_clause("price IS NOT NULL");
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].title, "Alpha");
    compare!(r.rows[0].price, Some(9.5));
    expect!(r.rows[0].level == app::Rank::Low); // not a column of this query: left as it was
    compare!(r.rows[1].id, 3);

    q.set_clause("id = 2");
    let r = q.run(&mut db);
    verify!(r.rows.len() == 1);
    expect!(r.rows[0].price.is_none());
});

rdil_test!(QryMap, a_hole_that_picks_the_columns_is_mapped_by_name_each_time, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Items::ListPicked::new();
    q.set_columns("id, title");
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].title, "Alpha");
    expect!(r.rows[0].price.is_none());

    q.set_columns("title, price, id"); // another order: another statement, another plan
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.rows[2].id, 3);
    compare!(r.rows[2].title, "Gamma");
    compare!(r.rows[2].price, Some(3.25));

    q.set_columns("id AS ID, title AS Title"); // column names are not case-sensitive
    compare!(q.run(&mut db).rows[1].title, "Beta");

    q.set_columns("id, nothing_here"); // the statement fails, and says so
    let r = q.run(&mut db);
    expect!(!r.success);
    compare!(r.failure, Failure::Sql);
    expect!(r.rows.is_empty());
});

rdil_test!(QryMap, a_rename_holds_when_the_order_changes, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::ListReordered::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].heading, "Alpha");
    compare!(r.rows[0].id, 1);
});

rdil_test!(QryMap, the_later_map_line_wins_a_member, {
    let Some(mut db) = ready() else { fail!("open") };
    // `title -> heading` then `note -> heading`: the note wins, though the title column is
    // the one that comes later in the row.
    let a = qry::Items::LaterWins::new().run(&mut db);
    verify2!(a.success, a.summary());
    verify!(a.rows.len() == 3);
    compare!(a.rows[0].heading, "note a");
    compare!(a.rows[1].heading, ""); // note is NULL: still the note's, not the title's

    let b = qry::Items::LaterWinsByName::new().run(&mut db);
    verify2!(b.success, b.summary());
    verify!(b.rows.len() == 3);
    compare!(b.rows[0].heading, "note a");
    compare!(b.rows[1].heading, "");
});

rdil_test!(QryMap, an_alias_a_map_line_names_is_mapped_in_an_unchecked_query, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::Aliased::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[2].heading, "Gamma");
});

rdil_test!(QryMap, a_codec_reads_every_row, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Items::Reentrant::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].title, "Alpha!");
    compare!(r.rows[2].title, "Gamma!");
});

rdil_test!(QryMap, a_star_over_a_table_with_more_columns_than_described, {
    // qry_map.qry describes legacy_log as (id, line); this one also has `extra` between
    // them, and `n`. A position-based mapping would read `extra` as the line.
    let row = qry::Legacy::LegacyGeneratedRow::default();
    is::<i64>(&row.id);
    is::<String>(&row.line);

    let mut db = Database::new();
    verify!(open_db(&mut db));
    verify!(make_legacy(&mut db));

    let a = qry::Legacy::LegacyNative::new().run(&mut db);
    verify2!(a.success, a.summary());
    verify!(a.rows.len() == 2);
    compare!(a.rows[0].line, "first");
    compare!(a.rows[1].line, "second");

    let g = qry::Legacy::LegacyGenerated::new().run(&mut db);
    verify2!(g.success, g.summary());
    verify!(g.rows.len() == 2);
    compare!(g.rows[0].id, 1);
    compare!(g.rows[1].line, "second");

    let f = qry::Legacy::LegacyFixed::new().run(&mut db); // named columns: by position, and right
    verify2!(f.success, f.summary());
    compare!(f.rows[0].line, "first");
});

rdil_test!(QryMap, a_column_count_that_is_not_the_built_one_is_a_failure, {
    let mut db = Database::new();
    verify!(open_db(&mut db));

    let mut a = q::Assembly::new();
    a.text("SELECT 1, 2");
    let mut o = q::Outcome::default();
    let clk = q::Clock::new();
    let mut run = q::Run::new(&mut db, &a, &mut o, &clk, false, 0);
    verify!(run.ok());
    expect!(run.expect_columns(&mut db, &mut o, 2));
    expect!(!run.expect_columns(&mut db, &mut o, 3));
    compare!(o.failure, Failure::BadColumn);
    expect!(o.message.contains("returns 2 column(s)"));
    expect!(!run.step()); // and it is over
    run.finish(&mut db, &mut o);
});

//-----------------------------------------------------------------------------
// The statement cache
//-----------------------------------------------------------------------------

rdil_test!(QryMap, a_checked_statement_is_prepared_once, {
    let Some(mut db) = ready() else { fail!("open") };
    compare!(db.live_statements(), 0);

    let mut q = qry::Items::OneGenerated::new();
    q.set_itemId(1);
    verify!(q.run(&mut db).success);
    compare!(db.live_statements(), 1); // kept
    q.set_itemId(2);
    compare!(q.run(&mut db).row.map(|x| x.title).unwrap_or_default(), "Beta"); // reused, the new value bound
    q.set_itemId(3);
    compare!(q.run(&mut db).row.map(|x| x.title).unwrap_or_default(), "Gamma");
    compare!(db.live_statements(), 1); // not one a run
});

rdil_test!(QryMap, a_release_leaves_no_lock_and_no_stale_binding, {
    let Some(mut db) = ready() else { fail!("open") };
    // `one` stops at the first row, leaving the statement mid-way: the next writer must
    // not be blocked by it.
    let all = qry::Items::ListGenerated::new();
    let mut one = qry::Items::OneGenerated::new();
    one.set_itemId(1);
    verify!(one.run(&mut db).success);
    verify!(all.run(&mut db).success);
    verify!(db.exec("DELETE FROM items WHERE id = 3"));
    compare!(all.run(&mut db).rows.len(), 2);

    // An optional left unset binds NULL, not what the run before it bound.
    let mut w = qry::Items::WithLevel::new();
    w.set_level(qry::Level::Mid);
    compare!(w.run(&mut db).row.map(|x| x.id), Some(1));
});

rdil_test!(QryMap, unchecked_statements_are_kept_up_to_a_cap, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Items::ListFree::new();
    for i in 0..100 {
        q.set_clause(format!("id = {} AND {i} = {i}", i % 4));
        let r = q.run(&mut db);
        verify2!(r.success, r.summary());
    }
    let live = db.live_statements();
    expect2!((1..=32).contains(&live), format!("live statements: {live}"));

    // The most recent are still there: running the last text again adds none.
    let before = db.live_statements();
    q.run(&mut db);
    compare!(db.live_statements(), before);
});

rdil_test!(QryMap, the_cache_goes_with_the_connection, {
    let Some(db) = ready() else { fail!("open") };
    let q = qry::Items::ListNative::new();

    // A moved Database keeps its statements and uses them.
    let mut moved = db;
    verify!(q.run(&mut moved).success);
    compare!(moved.live_statements(), 1);
    verify!(q.run(&mut moved).success);
    compare!(moved.live_statements(), 1);

    moved.close(); // finalizes them first: no crash, no leak
    expect!(!q.run(&mut moved).success); // not open is a failure, not a crash

    // And a connection opened afterwards starts clean.
    verify!(moved.open(":memory:", Options::default()));
    verify!(qry::shop::migrate(&mut moved).success);
    compare!(moved.live_statements(), 0);
    verify!(seed(&mut moved));
    verify!(q.run(&mut moved).success);
});

//-----------------------------------------------------------------------------
// The registry
//-----------------------------------------------------------------------------

rdil_test!(QryMap, the_registry_reports_rows, {
    let Some(mut db) = ready() else { fail!("open") };
    let f = |kv: &[(&str, &str)]| kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<q::Fields>();

    let t = q::run(&mut db, "listGenerated", &f(&[]));
    verify2!(t.success, t.summary());
    compare!(t.row_count, 3);

    let t = q::run(&mut db, "oneGenerated", &f(&[("itemId", "2")]));
    verify2!(t.success, t.summary());
    compare!(t.row_count, 1);
    compare!(q::run(&mut db, "oneGenerated", &f(&[("itemId", "200")])).row_count, 0);

    expect!(q::run(&mut db, "hasItem", &f(&[("itemId", "1")])).exists);
    expect!(!q::run(&mut db, "hasItem", &f(&[("itemId", "100")])).exists);

    let t = q::run(&mut db, "rename", &f(&[("itemId", "1"), ("title", "Renamed")]));
    verify2!(t.success, t.summary());
    compare!(t.changes, 1);
});

rdil_test!(QryMap, descriptors_say_whether_a_query_was_checked, {
    expect!(qry::Items::ListGenerated::desc().checked);
    expect!(qry::Items::ListNative::desc().checked);
    expect!(qry::Legacy::LegacyNative::desc().checked); // prepared, though mapped by name
    expect!(!qry::Items::ListFree::desc().checked);
    expect!(!qry::Items::ListPicked::desc().checked);
});

rdil_test_main!();
