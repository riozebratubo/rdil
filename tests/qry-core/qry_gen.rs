//! DIL's tests/qry-core/qry_gen_dtest.cpp: statements rdilc writes, against qry_gen.qry and
//! lib.rs's `generate::app` (DIL's qry_gen_entities.h).
//!
//! An in-memory database per test, seeded by hand. Covers a generated select (where lines
//! with and without `when`, an order with a hole, a limit and an offset that are literals
//! or properties, the LIMIT 1 of `returns: one`); the column statements -- insert, upsert,
//! update, delete -- from an instance and from the block's own properties; the key left
//! out while it holds its default and the new rowid written back; a `default` column left
//! to the database; batches (all or nothing, a row's failure named); the fragment
//! statements; a composite key; a described table's key and default; and the string-keyed
//! registry, which cannot pass an instance. An instance a statement writes back into is
//! passed `&mut`, one it only reads `&` (DIL's const).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-core/qry_gen

use rdil_sql::qry::{self as q, Failure};
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_core::generate::app;
use rdil_test_qry_core::generate::qry;

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_core::generate::dil_register_queries);
}

fn open_db(db: &mut Database) -> bool {
    registered();
    // notes is described in the .qry, so it is the test's to create
    db.open(":memory:", Options { wal: false, ..Default::default() }) && qry::shop::migrate(db).success && db.exec("CREATE TABLE notes(id INTEGER PRIMARY KEY, body TEXT, stars INTEGER DEFAULT 3)")
}

fn scalar(db: &mut Database, sql: &str) -> i64 {
    let mut st = db.prepare(sql);
    if st.ok() && st.step() { st.int64(0) } else { -1 }
}

fn text_of(db: &mut Database, sql: &str) -> String {
    let mut st = db.prepare(sql);
    if !st.ok() || !st.step() || st.is_null(0) { "<null>".into() } else { st.string(0) }
}

fn is_null(db: &mut Database, sql: &str) -> bool {
    let mut st = db.prepare(sql);
    st.ok() && st.step() && st.is_null(0)
}

/// Five posts: users 1 (ids 1-3) and 2 (ids 4-5).
fn seed(db: &mut Database) -> bool {
    db.exec(
        "INSERT INTO posts (id, text, user_id, score) VALUES \
         (1, 'alpha', 1, 1.5), (2, 'beta', 1, NULL), (3, 'gamma', 1, 3.0), \
         (4, 'delta', 2, 4.0), (5, 'alpha two', 2, NULL)",
    )
}

fn ready() -> Option<Database> {
    let mut db = Database::new();
    (open_db(&mut db) && seed(&mut db)).then_some(db)
}

fn fresh() -> Option<Database> {
    let mut db = Database::new();
    open_db(&mut db).then_some(db)
}

fn post(text: &str) -> app::Post {
    app::Post { text: text.into(), ..Default::default() }
}

fn is<T>(_: &T) {}

//-----------------------------------------------------------------------------
// select
//-----------------------------------------------------------------------------

rdil_test!(QryGen, select_reads_every_column_into_the_entity, {
    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Posts::AllPosts::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 5);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].text, "alpha");
    compare!(r.rows[0].kind, "Post"); // the column's default, read back
    compare!(r.rows[0].score, Some(1.5));
    expect!(r.rows[1].score.is_none());
    compare!(r.rows[4].text, "alpha two");
});

rdil_test!(QryGen, select_where_binds_a_property, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Posts::PostsOfUser::new();
    q.set_userId(2);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].text, "delta");

    q.set_userId(99);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    expect!(r.rows.is_empty());
});

rdil_test!(QryGen, returns_one_and_exists, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut g = qry::Posts::GetPost::new();
    g.set_postId(3);
    let one = g.run(&mut db);
    verify2!(one.success, one.summary());
    compare!(one.row.map(|x| x.text).unwrap_or_default(), "gamma");
    g.set_postId(77);
    let one = g.run(&mut db);
    expect2!(one.success, one.summary());
    expect!(one.row.is_none());

    let mut e = qry::Posts::PostExists::new();
    e.set_userId(1);
    expect!(e.run(&mut db).exists);
    e.set_userId(5);
    expect!(!e.run(&mut db).exists);
});

rdil_test!(QryGen, conditional_where_lines_and_a_hole_in_the_order, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Posts::Search::new();
    let r = q.run(&mut db); // nothing set: every post
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 5);
    compare!(r.rows[0].id, 1);

    q.set_dir(qry::Dir::DESC);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.rows[0].id, 5);

    q.set_userId(1); // a `when` line that is taken
    let r = q.run(&mut db);
    verify!(r.rows.len() == 3);
    compare!(r.rows[0].id, 3);

    q.set_pattern("%alpha%"); // two of them
    let r = q.run(&mut db);
    verify!(r.rows.len() == 1);
    compare!(r.rows[0].text, "alpha");

    q.unset_userId(); // just the pattern
    let r = q.run(&mut db);
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].text, "alpha two");
});

rdil_test!(QryGen, limit_and_offset_are_properties_or_literals, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Posts::Search::new();
    q.set_count(2);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[1].id, 2);

    q.set_skip(3); // the optional offset, set
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].id, 4);

    q.unset_skip(); // ...and left out again
    compare!(q.run(&mut db).rows[0].id, 1);

    let nr = qry::Posts::Newest::new().run(&mut db); // `limit: 2`, `order: "id DESC"`
    verify2!(nr.success, nr.summary());
    verify!(nr.rows.len() == 2);
    compare!(nr.rows[0].id, 5);

    let mut s = qry::Posts::SkipFirst::new(); // an offset with no limit
    s.set_skip(4);
    let sr = s.run(&mut db);
    verify2!(sr.success, sr.summary());
    verify!(sr.rows.len() == 1);
    compare!(sr.rows[0].id, 5);
});

rdil_test!(QryGen, a_used_block_brings_its_where_and_order, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut q = qry::Posts::UsesShared::new();
    q.set_userId(1);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[2].id, 3);
});

rdil_test!(QryGen, a_select_with_no_entity_gets_a_struct_from_the_table, {
    let row = qry::Plain::PostSummariesRow::default();
    is::<i64>(&row.id);
    is::<String>(&row.text);
    is::<Option<i64>>(&row.user_id);
    is::<i64>(&row.level);

    let Some(mut db) = ready() else { fail!("open") };
    let r = qry::Plain::PostSummaries::new().run(&mut db);
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 5);
    compare!(r.rows[3].text, "delta");
});

//-----------------------------------------------------------------------------
// insert
//-----------------------------------------------------------------------------

rdil_test!(QryGen, insert_leaves_a_default_key_out_and_writes_the_new_one_back, {
    let Some(mut db) = fresh() else { fail!("open") };
    let q = qry::Posts::AddPost::new();

    let mut first = post("first");
    let r = q.run(&mut db, &mut first);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(first.id, 1); // the new rowid went back
    compare!(r.last_rowid, 1);
    // kind is "" and a `default` column: the database's default stands. So does created,
    // which the entity has no member for.
    compare!(text_of(&mut db, "SELECT kind FROM posts WHERE id = 1"), "Post");
    compare!(text_of(&mut db, "SELECT created FROM posts WHERE id = 1"), "never");
    compare!(scalar(&mut db, "SELECT level FROM posts WHERE id = 1"), 0);
    expect!(is_null(&mut db, "SELECT user_id FROM posts WHERE id = 1"));

    let mut second = app::Post { text: "second".into(), kind: "Note".into(), user_id: Some(9), level: app::Rank::High, data: vec![1, 2, 3], score: Some(2.5), ..Default::default() };
    let r = q.run(&mut db, &mut second);
    verify2!(r.success, r.summary());
    compare!(second.id, 2);
    compare!(text_of(&mut db, "SELECT kind FROM posts WHERE id = 2"), "Note"); // not the default: written
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 2"), 9);
    compare!(scalar(&mut db, "SELECT level FROM posts WHERE id = 2"), 9); // an enum column that is an integer
    compare!(scalar(&mut db, "SELECT length(data) FROM posts WHERE id = 2"), 3);
    compare!(text_of(&mut db, "SELECT score FROM posts WHERE id = 2"), "2.5");

    let mut keyed = app::Post { id: 50, text: "keyed".into(), ..Default::default() }; // a key it holds: written as it is
    let r = q.run(&mut db, &mut keyed);
    verify2!(r.success, r.summary());
    compare!(keyed.id, 50);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts WHERE id = 50"), 1);
});

rdil_test!(QryGen, insert_require_reads_the_instance, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut p = app::Post::default(); // no text
    let r = qry::Posts::AddPost::new().run(&mut db, &mut p);
    expect!(!r.success);
    compare!(r.failure, Failure::Require);
    compare!(r.message, "a post needs text");
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 0);
});

rdil_test!(QryGen, a_constraint_is_a_failure_and_the_key_stays_unset, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut dup = post("alpha"); // posts_text is unique
    let r = qry::Posts::AddPost::new().run(&mut db, &mut dup);
    expect!(!r.success);
    compare!(r.failure, Failure::Constraint);
    compare!(dup.id, 0);
});

rdil_test!(QryGen, an_entity_with_one_member_leaves_the_rest_to_the_database, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut t = app::TextOnly { text: "only".into() };
    let r = qry::Posts::AddTextOnly::new().run(&mut db, &mut t);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(text_of(&mut db, "SELECT text FROM posts"), "only");
    compare!(text_of(&mut db, "SELECT kind FROM posts"), "Post");
    expect!(is_null(&mut db, "SELECT user_id FROM posts"));
});

rdil_test!(QryGen, a_struct_with_camel_case_members, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut c = app::PostCls { text: "cls".into(), userId: Some(4), ..Default::default() };
    let r = qry::Posts::AddCamel::new().run(&mut db, &mut c);
    verify2!(r.success, r.summary());
    compare!(c.id, 1); // written back
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 1"), 4);
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 1"), "cls");
});

rdil_test!(QryGen, map_lines_pair_other_names_write_on_null_back_and_use_a_codec, {
    let Some(mut db) = fresh() else { fail!("open") };
    let q = qry::Posts::AddMapped::new();
    // `on null 0`: an owner of 0 is written as NULL; to_db(): "a,b"
    let mut m = app::PostMapped { body: "mapped".into(), owner: 0, tags: vec!["a".into(), "b".into()], ..Default::default() };
    let r = q.run(&mut db, &mut m);
    verify2!(r.success, r.summary());
    compare!(m.key, 1);
    expect!(is_null(&mut db, "SELECT user_id FROM posts WHERE id = 1"));
    compare!(text_of(&mut db, "SELECT tags FROM posts WHERE id = 1"), "a,b");
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 1"), "mapped");

    let mut n = app::PostMapped { body: "owned".into(), owner: 7, ..Default::default() };
    let r = q.run(&mut db, &mut n);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 2"), 7);
});

rdil_test!(QryGen, an_insert_from_properties, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut q = qry::Posts::AddPostProps::new();
    q.set_text("prop"); // the rest: unset or the default
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.last_rowid, 1);
    compare!(text_of(&mut db, "SELECT kind FROM posts WHERE id = 1"), "Post"); // kind "" -> the default
    compare!(scalar(&mut db, "SELECT level FROM posts WHERE id = 1"), 0);
    expect!(is_null(&mut db, "SELECT user_id FROM posts WHERE id = 1")); // an unset optional is NULL
    expect!(is_null(&mut db, "SELECT score FROM posts WHERE id = 1"));

    q.set_text("prop2").set_userId(3).set_kind("Memo").set_level(qry::Level::Mid).set_score(0.5);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 2"), 3);
    compare!(text_of(&mut db, "SELECT kind FROM posts WHERE id = 2"), "Memo");
    compare!(scalar(&mut db, "SELECT level FROM posts WHERE id = 2"), 5); // the enum, as its integer
    compare!(text_of(&mut db, "SELECT score FROM posts WHERE id = 2"), "0.5");

    compare!(qry::Posts::AddPostProps::new().run(&mut db).failure, Failure::MissingField); // `text` never set
});

rdil_test!(QryGen, a_batch_is_one_transaction_and_writes_every_key_back, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut posts = vec![post("one"), post("two"), app::Post { id: 30, text: "three".into(), ..Default::default() }];
    let q = qry::Posts::AddPosts::new();
    let r = q.run(&mut db, &mut posts);
    verify2!(r.success, r.summary());
    compare!(r.changes, 3);
    compare!(posts[0].id, 1);
    compare!(posts[1].id, 2);
    compare!(posts[2].id, 30);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 3);
    expect!(!db.in_transaction());

    expect!(q.run(&mut db, &mut Vec::new()).success);
});

rdil_test!(QryGen, a_failing_row_rolls_the_whole_batch_back_and_is_named, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut posts = vec![post("fresh"), post("fresher"), post("fresh")]; // the unique index: the third row fails
    let r = qry::Posts::AddPosts::new().run(&mut db, &mut posts);
    expect!(!r.success);
    compare!(r.failure, Failure::Constraint);
    expect2!(r.message.contains("row 2"), r.message);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 0);
    compare!(posts[0].id, 0); // nothing written back either
    expect!(!db.in_transaction());
});

rdil_test!(QryGen, every_row_is_required_before_anything_is_written, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut posts = vec![post("a"), post("b"), app::Post::default()]; // the third has none
    let r = qry::Posts::AddPosts::new().run(&mut db, &mut posts);
    expect!(!r.success);
    compare!(r.failure, Failure::Require);
    expect2!(r.message.contains("row 2"), r.message);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 0);
});

rdil_test!(QryGen, a_batch_inside_the_callers_transaction_nests, {
    let Some(mut db) = fresh() else { fail!("open") };
    verify!(db.begin());
    let mut posts = vec![post("n1"), post("n2")];
    expect!(qry::Posts::AddPosts::new().run(&mut db, &mut posts).success);
    expect!(db.in_transaction()); // still the caller's
    verify!(db.rollback());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 0);
});

//-----------------------------------------------------------------------------
// upsert
//-----------------------------------------------------------------------------

rdil_test!(QryGen, an_upsert_on_the_key_inserts_or_updates, {
    let Some(mut db) = ready() else { fail!("open") };
    let q = qry::Posts::SavePostById::new();

    let mut existing = app::Post { id: 2, text: "beta renamed".into(), user_id: Some(8), ..Default::default() }; // id 2 exists: updated
    let r = q.run(&mut db, &mut existing);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 5);
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 2"), "beta renamed");
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 2"), 8);

    let mut new_one = post("brand new"); // id 0: left out, so a new row
    let r = q.run(&mut db, &mut new_one);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 6);
    compare!(new_one.id, 6);

    let mut far = app::Post { id: 40, text: "far".into(), ..Default::default() }; // an id nobody has
    let r = q.run(&mut db, &mut far);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts WHERE id = 40"), 1);
});

rdil_test!(QryGen, an_upsert_on_another_index_keeps_the_key_the_row_has, {
    let Some(mut db) = ready() else { fail!("open") };
    // 'alpha' is post 1, by the unique text; the key of a row found by its text is not
    // overwritten
    let mut again = app::Post { id: 900, text: "alpha".into(), user_id: Some(42), ..Default::default() };
    let r = qry::Posts::SavePost::new().run(&mut db, &mut again);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 5);
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE text = 'alpha'"), 42);
    compare!(scalar(&mut db, "SELECT id FROM posts WHERE text = 'alpha'"), 1);
});

rdil_test!(QryGen, a_batch_of_upserts, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut posts = vec![app::Post { text: "beta".into(), user_id: Some(5), ..Default::default() }, post("epsilon")];
    let r = qry::Posts::SavePosts::new().run(&mut db, &mut posts);
    verify2!(r.success, r.summary());
    compare!(r.changes, 2);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 6);
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE text = 'beta'"), 5);
});

rdil_test!(QryGen, an_upsert_into_a_table_with_no_rowid, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut q = qry::Pairs::SaveKv::new();
    q.set_k("a").set_v("1");
    expect!(q.run(&mut db).success);
    q.set_v("2");
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM kv"), 1);
    compare!(text_of(&mut db, "SELECT v FROM kv WHERE k = 'a'"), "2");
});

//-----------------------------------------------------------------------------
// update and delete
//-----------------------------------------------------------------------------

rdil_test!(QryGen, an_update_from_an_instance_sets_every_column_by_the_key, {
    let Some(mut db) = ready() else { fail!("open") };
    let p = app::Post { id: 3, text: "gamma updated".into(), user_id: Some(6), kind: "Note".into(), level: app::Rank::Mid, ..Default::default() };
    let r = qry::Posts::UpdatePost::new().run(&mut db, &p); // an update only reads it
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 3"), "gamma updated");
    compare!(scalar(&mut db, "SELECT user_id FROM posts WHERE id = 3"), 6);
    compare!(text_of(&mut db, "SELECT kind FROM posts WHERE id = 3"), "Note");
    compare!(scalar(&mut db, "SELECT level FROM posts WHERE id = 3"), 5);
    expect!(is_null(&mut db, "SELECT score FROM posts WHERE id = 3")); // it says none
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 2"), "beta"); // the others untouched
});

rdil_test!(QryGen, an_update_from_properties_and_by_lines, {
    let Some(mut db) = ready() else { fail!("open") };
    let mut a = qry::Posts::RenamePost::new();
    a.set_id(4).set_text("delta renamed");
    let r = a.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 4"), "delta renamed");

    let mut b = qry::Posts::UpdateText::new();
    b.set_postId(5).set_text("five");
    let r = b.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 5"), "five");

    let mut c = qry::Posts::BumpScores::new(); // `where all`
    c.set_by(10.0);
    let r = c.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 5);
    compare!(text_of(&mut db, "SELECT score FROM posts WHERE id = 1"), "11.5");
    compare!(text_of(&mut db, "SELECT score FROM posts WHERE id = 2"), "10.0");
});

rdil_test!(QryGen, deletes_by_instance_key_property_where_and_limit, {
    let Some(mut db) = ready() else { fail!("open") };
    let p = app::Post { id: 1, ..Default::default() };
    let r = qry::Posts::DeletePost::new().run(&mut db, &p);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);

    let mut b = qry::Posts::DeleteById::new();
    b.set_id(2);
    expect!(b.run(&mut db).success);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 3);

    let mut c = qry::Posts::RemoveUser::new();
    c.set_userId(2);
    let r = c.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 2);
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 1);

    verify!(db.exec("INSERT INTO posts (id, text, user_id) VALUES (10, 'u3-a', 3), (11, 'u3-b', 3), (12, 'u3-c', 3), (13, 'u3-d', 3)"));
    let mut d = qry::Posts::TrimOld::new(); // the two oldest of user 3
    d.set_userId(3);
    let r = d.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 2);
    compare!(scalar(&mut db, "SELECT min(id) FROM posts WHERE user_id = 3"), 12);

    d.set_count(10);
    compare!(d.run(&mut db).changes, 2);

    let r = qry::Posts::DeleteAll::new().run(&mut db);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT count(*) FROM posts"), 0);
});

rdil_test!(QryGen, a_limit_on_a_delete_of_a_table_with_no_rowid_picks_by_its_key, {
    let Some(mut db) = fresh() else { fail!("open") };
    verify!(db.exec("INSERT INTO kv VALUES ('tmp.a', '1'), ('tmp.b', '2'), ('keep', '3')"));
    let mut q = qry::Pairs::TrimKv::new();
    q.set_prefix("tmp.%");
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1); // `limit: 1`
    compare!(scalar(&mut db, "SELECT count(*) FROM kv"), 2);
});

rdil_test!(QryGen, a_key_of_two_columns_finds_and_writes_the_row, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut a = qry::Tags::AddTag::new();
    a.set_postId(1).set_name("x"); // weight unset: NULL
    expect!(a.run(&mut db).success);
    a.set_name("y").set_weight(2);
    expect!(a.run(&mut db).success);
    compare!(scalar(&mut db, "SELECT count(*) FROM tags"), 2);
    expect!(is_null(&mut db, "SELECT weight FROM tags WHERE name = 'x'"));

    let mut b = qry::Tags::SetWeight::new();
    b.set_postId(1).set_name("x").set_weight(9);
    let r = b.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(scalar(&mut db, "SELECT weight FROM tags WHERE name = 'x'"), 9);
    compare!(scalar(&mut db, "SELECT weight FROM tags WHERE name = 'y'"), 2);

    let mut c = qry::Tags::DeleteTag::new();
    c.set_postId(1).set_name("y");
    let r = c.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    compare!(scalar(&mut db, "SELECT count(*) FROM tags"), 1);
});

//-----------------------------------------------------------------------------
// a described table, the registry
//-----------------------------------------------------------------------------

rdil_test!(QryGen, a_described_tables_key_and_default_are_known, {
    let Some(mut db) = fresh() else { fail!("open") };
    let mut q = qry::Notes::AddNote::new();
    q.set_body("first"); // stars unset: a `default` column, left out
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT stars FROM notes WHERE id = 1"), 3); // the database's default

    q.set_body("second").set_stars(5);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(scalar(&mut db, "SELECT stars FROM notes WHERE id = 2"), 5);

    let nr = qry::Notes::NoteRows::new().run(&mut db);
    verify2!(nr.success, nr.summary());
    verify!(nr.rows.len() == 2);
    compare!(nr.rows[1].body, "second");
    compare!(nr.rows[1].stars, Some(5));
});

rdil_test!(QryGen, the_registry_runs_property_statements_and_cannot_pass_an_instance, {
    let Some(mut db) = ready() else { fail!("open") };
    let f = |kv: &[(&str, &str)]| kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<q::Fields>();
    let ok = q::run(&mut db, "renamePost", &f(&[("id", "1"), ("text", "alpha!")]));
    verify2!(ok.success, ok.summary());
    compare!(text_of(&mut db, "SELECT text FROM posts WHERE id = 1"), "alpha!");

    let rows = q::run(&mut db, "postsOfUser", &f(&[("userId", "2")]));
    verify2!(rows.success, rows.summary());
    compare!(rows.row_count, 2);

    let inst = q::run(&mut db, "addPost", &f(&[]));
    expect!(!inst.success);
    compare!(inst.failure, Failure::Instance);
});

rdil_test!(QryGen, generated_statements_are_cached_per_form, {
    let Some(mut db) = fresh() else { fail!("open") };
    // Two forms of AddPost (the key left out, and given) are two statements; a hundred
    // rows do not make a hundred.
    let q = qry::Posts::AddPost::new();
    for i in 0..100 {
        let mut p = post(&format!("row {i}"));
        verify!(q.run(&mut db, &mut p).success);
    }
    let mut keyed = app::Post { id: 1000, text: "keyed".into(), ..Default::default() };
    verify!(q.run(&mut db, &mut keyed).success);
    let live = db.live_statements();
    expect2!(live <= 2, format!("live statements: {live}"));
});

rdil_test_main!();
