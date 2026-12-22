//! DIL's tests/qry-entities/qry_entities_dtest.cpp: rows straight into the app's own types,
//! against qry_entities.qry and lib.rs's `ents`.
//!
//! What changes in Rust (D74): DIL's accessor ladders (setUserId() found from user_id,
//! getTitle(), lowerCamel getters) are fields named as the columns, so E1's cases read
//! and write fields; a "setter" with behaviour is the type's own Entity::put. Not ported:
//! a_null_boxed_row_fails_before_anything_is_written's null half -- a Box is never null
//! (its `require` half is kept).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-entities/qry_entities

use rdil_core::PostHost;
use rdil_sql::qry::{self as q, Failure};
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_entities::ents;
use rdil_test_qry_entities::qry;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_entities::dil_register_queries);
}

fn db() -> Database {
    registered();
    let mut d = Database::new();
    d.open(":memory:", Options { wal: false, ..Default::default() });
    qry::ent::migrate(&mut d);
    d
}

fn seed(d: &mut Database) {
    d.exec("INSERT INTO people(id, title, user_id, is_done, note) VALUES (1, 'Ann', 7, 1, 'first'), (2, 'Bob', NULL, 0, 'second')");
}

fn styled(title: &str, user: Option<i64>) -> ents::CamelStyle {
    ents::CamelStyle { title: title.into(), user_id: user, ..Default::default() }
}

fn cx() -> Cx {
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    cx
}

fn pump_until(cx: &mut Cx, done: &Rc<RefCell<bool>>) -> bool {
    let until = Instant::now() + Duration::from_millis(5000);
    while !*done.borrow() && Instant::now() < until {
        q::pump(cx);
        std::thread::sleep(Duration::from_millis(2));
    }
    *done.borrow()
}

fn file_db(name: &str) -> (String, Database) {
    registered();
    let dir = std::env::temp_dir().join("rdil-qry-entities-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name).to_string_lossy().replace('\\', "/");
    q::release_connections(Some(&path));
    let _ = std::fs::remove_file(&path);
    let mut d = Database::new();
    d.open(&path, Options::default());
    qry::ent::migrate(&mut d);
    (path, d)
}

fn drop_file(path: &str, mut d: Database) {
    d.close();
    q::release_connections(Some(path));
    for s in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{path}{s}"));
    }
}

//---- E1: fields -----------------------------------------------------------------

rdil_test!(QryEntities, columns_are_read_into_the_fields_of_their_names, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Accessors::ReadSetterOnly::new().run(&mut t);
    verify2!(r.success, r.summary());
    compare!(r.rows.len(), 2);
    compare!(r.rows[0].id, 1);
    compare!(r.rows[0].title, "Ann");
    compare!(r.rows[0].user_id, 7);
    compare!(r.rows[0].is_done, true);
    compare!(r.rows[1].user_id, 0); // NULL into a plain int: its zero
    compare!(r.rows[1].is_done, false);
});

rdil_test!(QryEntities, columns_are_found_by_name_too, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Accessors::ReadSetterOnlyStar::new().run(&mut t);
    verify2!(r.success, r.summary());
    compare!(r.rows.len(), 2);
    compare!(r.rows[0].user_id, 7);
    compare!(r.rows[0].is_done, true);
    compare!(r.rows[1].title, "Bob");
});

rdil_test!(QryEntities, an_explicit_line_reaches_its_field, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Accessors::ReadNoteAsTitle::new().run(&mut t);
    verify2!(r.success, r.summary());
    compare!(r.rows[0].title, "first");
    compare!(r.rows[1].title, "second");
});

rdil_test!(QryEntities, writes_read_the_fields_and_the_key_comes_back, {
    let mut t = db();
    let mut g = ents::GetterOnly { title: "Cy".into(), user_id: 9, is_done: true, ..Default::default() };
    let w = qry::Accessors::AddFromGetters::new().run(&mut t, &mut g);
    verify2!(w.success, w.summary());
    verify!(g.id != 0); // the new key, back into the field
    let r = qry::Styled::ReadCamel::new().run(&mut t);
    compare!(r.rows.len(), 1);
    compare!(r.rows[0].id, g.id);
    compare!(r.rows[0].title, "Cy");
    compare!(r.rows[0].user_id, Some(9));
    compare!(r.rows[0].is_done, true);
});

rdil_test!(QryEntities, a_struct_reads_and_writes_every_kind, {
    let mut t = db();
    let mut p = ents::CamelStyle { title: "Dee".into(), user_id: Some(3), note: "n1".into(), ..Default::default() };
    let w = qry::Styled::AddCamel::new().run(&mut t, &mut p);
    verify2!(w.success, w.summary());
    verify!(p.id != 0); // the new key
    let one = qry::Styled::ReadCamelOne::new().set_id(p.id).run(&mut t);
    let Some(row) = one.row else { fail!("a row") };
    compare!(row.title, "Dee");
    compare!(row.note, "n1");
    compare!(row.user_id, Some(3));

    p.title = "Dee2".into();
    p.is_done = true;
    let u = qry::Styled::UpdateCamel::new().run(&mut t, &p);
    verify2!(u.success && u.changes == 1, u.summary());
    let row = qry::Styled::ReadCamelOne::new().set_id(p.id).run(&mut t).row.unwrap_or_default();
    compare!(row.title, "Dee2");
    compare!(row.is_done, true);

    p.note = "n2".into();
    let up = qry::Styled::UpsertCamel::new().run(&mut t, &mut p);
    verify2!(up.success, up.summary());
    compare!(qry::Styled::ReadCamelOne::new().set_id(p.id).run(&mut t).row.unwrap_or_default().note, "n2");

    let d = qry::Styled::DeleteCamel::new().run(&mut t, &p);
    verify2!(d.success && d.changes == 1, d.summary());
    compare!(qry::Styled::ReadCamel::new().run(&mut t).rows.len(), 0);
});

rdil_test!(QryEntities, require_reads_the_field, {
    let mut t = db();
    let mut p = ents::CamelStyle::default(); // no title
    let w = qry::Styled::AddCamel::new().run(&mut t, &mut p);
    verify!(!w.success);
    compare!(w.failure, Failure::Require);

    let mut many = vec![styled("a", Some(1)), styled("b", None)]; // no user: None
    let m = qry::Styled::AddCamelMany::new().run(&mut t, &mut many);
    verify!(!m.success);
    compare!(m.failure, Failure::Require);
    many[1].user_id = Some(2);
    let m = qry::Styled::AddCamelMany::new().run(&mut t, &mut many);
    verify2!(m.success && m.changes == 2, m.summary());
});

rdil_test!(QryEntities, a_member_bind_reads_the_field, {
    let mut t = db();
    seed(&mut t);
    let p = ents::CamelStyle { user_id: Some(7), is_done: false, ..Default::default() };
    let u = qry::Styled::MarkSameUser::new().run(&mut t, &p);
    verify2!(u.success && u.changes == 1, u.summary());
    compare!(qry::Styled::ReadCamel::new().run(&mut t).rows[0].is_done, false);
});

//---- E2: the set order ----------------------------------------------------------

fn calls() -> Vec<String> {
    ents::CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

rdil_test!(QryEntities, natural_by_column_then_explicit_as_written_by_position, {
    let mut t = db();
    seed(&mut t);
    calls();
    let r = qry::Order::ByPosition::new().run(&mut t);
    verify2!(r.success, r.summary());
    let c = calls();
    verify!(c.len() >= 5);
    compare!(c[..5].join(","), "id,user_id,note,is_done,title");
});

rdil_test!(QryEntities, natural_by_column_then_explicit_as_written_by_name, {
    let mut t = db();
    seed(&mut t);
    calls();
    let r = qry::Order::ByName::new().run(&mut t);
    verify2!(r.success, r.summary());
    let c = calls();
    verify!(c.len() == 10);
    compare!(c[..5].join(","), "id,user_id,note,is_done,title");
    // The plan is kept with the statement: the second run is in the same order.
    qry::Order::ByName::new().run(&mut t);
    compare!(calls()[5..].join(","), "id,user_id,note,is_done,title");
});

rdil_test!(QryEntities, a_member_that_resets_others_is_set_first, {
    let mut t = db();
    t.exec("INSERT INTO profiles(id, time_stop, energy, profile) VALUES (1, 540, 12.5, 'T0;F0')");
    let a = qry::Order::ProfileFirst::new().run(&mut t);
    verify2!(a.success, a.summary());
    compare!(a.rows[0].profile, "T0;F0");
    compare!(a.rows[0].time_stop, 540);
    compare!(a.rows[0].energy, 12.5);
    let b = qry::Order::ProfileFirstByName::new().run(&mut t);
    verify2!(b.success, b.summary());
    compare!(b.rows[0].time_stop, 540);
    compare!(b.rows[0].energy, 12.5);
});

rdil_test!(QryEntities, a_put_of_the_type_beside_its_field_wins, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Accessors::ReadSetterAndField::new().run(&mut t);
    verify2!(r.success, r.summary());
    compare!(r.rows[0].title, "[Ann]");
    compare!(r.rows[0].title_calls, 1);
    compare!(r.rows[0].id, 1);
});

//---- E3: boxed ------------------------------------------------------------------

rdil_test!(QryEntities, boxed_rows_are_boxes_by_position_and_by_name, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Boxed::ListBoxed::new().run(&mut t);
    verify2!(r.success, r.summary());
    let _: &Vec<Box<ents::CamelStyle>> = &r.rows; // rows are boxed
    compare!(r.rows.len(), 2);
    compare!(r.rows[0].title, "Ann");
    compare!(r.row_count, 2);
    let n = qry::Boxed::ListBoxedByName::new().run(&mut t);
    verify2!(n.success, n.summary());
    compare!(n.rows[1].note, "second");
    let s = qry::Boxed::SelectBoxed::new().run(&mut t);
    verify2!(s.success && s.rows.len() == 2, s.summary());
    compare!(s.rows[0].user_id, Some(7));
});

rdil_test!(QryEntities, boxed_one_is_a_box_none_for_no_row, {
    let mut t = db();
    seed(&mut t);
    let r = qry::Boxed::OneBoxed::new().set_id(2).run(&mut t);
    let _: &Option<Box<ents::CamelStyle>> = &r.row;
    verify2!(r.success && r.row.is_some(), r.summary());
    compare!(r.row.as_ref().map(|x| x.title.clone()).unwrap_or_default(), "Bob");
    compare!(r.row_count, 1);
    let none = qry::Boxed::OneBoxed::new().set_id(99).run(&mut t);
    verify!(none.success);
    verify!(none.row.is_none());
    compare!(none.row_count, 0);
});

rdil_test!(QryEntities, boxed_instances_of_every_kind, {
    let mut t = db();
    let mut one = Box::new(styled("solo", Some(1)));
    let w = qry::Boxed::AddOne::new().run(&mut t, &mut one); // `instance:` is still a &mut T
    verify2!(w.success, w.summary());
    verify!(one.id != 0);

    let mut many = vec![Box::new(styled("a", Some(2))), Box::new(styled("b", Some(3)))];
    let m = qry::Boxed::AddMany::new().run(&mut t, &mut many);
    verify2!(m.success && m.changes == 2, m.summary());
    verify!(many[0].id != 0 && many[1].id != 0); // new keys, into the boxed rows
    many[0].title = "a2".into();
    many[1].title = "b2".into();
    let u = qry::Boxed::UpdateMany::new().run(&mut t, &many);
    verify2!(u.success && u.changes == 2, u.summary());
    many[0].note = "up".into();
    let up = qry::Boxed::UpsertMany::new().run(&mut t, &mut many);
    verify2!(up.success, up.summary());
    let mk = qry::Boxed::MarkMany::new().run(&mut t, &many);
    verify2!(mk.success && mk.changes == 2, mk.summary());

    let all = qry::Boxed::ListBoxed::new().run(&mut t);
    compare!(all.rows.len(), 3);
    compare!(all.rows[1].title, "a2");
    compare!(all.rows[1].note, "up");
    compare!(all.rows[1].is_done, true);
    compare!(all.rows[0].is_done, false);
    let d = qry::Boxed::DeleteMany::new().run(&mut t, &many);
    verify2!(d.success && d.changes == 2, d.summary());
    compare!(qry::Boxed::ListBoxed::new().run(&mut t).rows.len(), 1);
});

rdil_test!(QryEntities, require_names_the_row_of_a_boxed_batch, {
    let mut t = db();
    let mut many = vec![Box::new(styled("a", Some(2))), Box::new(styled("", Some(3)))];
    let m = qry::Boxed::AddMany::new().run(&mut t, &mut many);
    compare!(m.failure, Failure::Require);
    expect2!(m.message.contains("row 1"), m.message);
    compare!(qry::Boxed::ListBoxed::new().run(&mut t).rows.len(), 0);
});

rdil_test!(QryEntities, returning_on_a_boxed_entity_gives_a_boxed_row, {
    let mut t = db();
    let mut p = styled("ret", None);
    let r = qry::Boxed::AddReturning::new().run(&mut t, &mut p);
    let _: &Option<Box<ents::CamelStyle>> = &r.row;
    let Some(row) = r.row else { fail!("a row") };
    compare!(row.title, "ret");
    verify!(row.id != 0);
});

rdil_test!(QryEntities, run_async_hands_the_boxed_rows_over, {
    let (path, mut d) = file_db("async.db");
    let mut cx = cx();
    d.exec("INSERT INTO people(id, title) VALUES (1, 'x'), (2, 'y')");

    let taken: Rc<RefCell<Vec<Box<ents::CamelStyle>>>> = Default::default();
    let done = Rc::new(RefCell::new(false));
    let (t2, d2) = (taken.clone(), done.clone());
    qry::Boxed::ListBoxed::new().run_async(&mut cx, &d, move |_, r| {
        *t2.borrow_mut() = std::mem::take(&mut r.rows); // ownership taken on the frame thread
        *d2.borrow_mut() = true;
    });
    verify!(pump_until(&mut cx, &done));
    compare!(taken.borrow().len(), 2);
    compare!(taken.borrow()[1].title, "y");

    // Boxed rows moved into a write on the worker.
    let wrote = Rc::new(RefCell::new(false));
    let w2 = wrote.clone();
    qry::Boxed::AddMany::new().run_async(&mut cx, &d, vec![Box::new(styled("z", Some(1)))], move |_, r| *w2.borrow_mut() = r.success && r.changes == 1);
    verify!(pump_until(&mut cx, &wrote));
    drop_file(&path, d);
});

//---- E4: list T and map K -> V ------------------------------------------------------

rdil_test!(QryEntities, list_t_reads_the_first_column, {
    let mut t = db();
    seed(&mut t);
    let ids = qry::Values::Ids::new().run(&mut t);
    verify2!(ids.success, ids.summary());
    let _: &Vec<i64> = &ids.values;
    compare!(ids.values, vec![1i64, 2]);
    compare!(ids.row_count, 2);

    let users = qry::Values::Users::new().run(&mut t);
    let _: &Vec<Option<i64>> = &users.values;
    compare!(users.values, vec![Some(7i64), None]); // NULL: None
    compare!(qry::Values::UsersZero::new().run(&mut t).values[1], 0); // NULL: the type's zero

    let titles = qry::Values::Titles::new().run(&mut t);
    let _: &Vec<String> = &titles.values;
    compare!(titles.values[0], "Ann");
    let dones = qry::Values::Dones::new().run(&mut t);
    let _: &Vec<bool> = &dones.values;
    compare!(dones.values, vec![true, false]);

    t.exec("INSERT INTO profiles(id, energy) VALUES (1, 2.5), (2, NULL)");
    let en = qry::Values::Energies::new().run(&mut t);
    let _: &Vec<f64> = &en.values;
    compare!(en.values, vec![2.5, 0.0]);
    let blobs = qry::Values::Blobs::new().run(&mut t);
    let _: &Vec<Vec<u8>> = &blobs.values;
    compare!(blobs.values, vec![vec![1u8, 2], vec![3u8]]);
});

rdil_test!(QryEntities, map_k_v_reads_the_first_two_columns, {
    let mut t = db();
    seed(&mut t);
    t.exec("INSERT INTO settings(key, value) VALUES ('theme', 'dark'), ('lang', NULL)");
    let s = qry::Values::Settings::new().run(&mut t);
    verify2!(s.success, s.summary());
    let _: &std::collections::BTreeMap<String, String> = &s.values;
    compare!(s.values.len(), 2);
    compare!(s.values["theme"], "dark");
    compare!(s.values["lang"], "");
    compare!(s.row_count, 2);
    let o = qry::Values::SettingsOpt::new().run(&mut t);
    let _: &std::collections::BTreeMap<String, Option<String>> = &o.values;
    expect!(o.values["lang"].is_none());
    compare!(o.values["theme"], Some("dark".to_string()));
    let b = qry::Values::IdToDone::new().set_above(1).run(&mut t);
    let _: &std::collections::BTreeMap<i64, bool> = &b.values;
    compare!(b.values.len(), 1);
    compare!(b.values[&2], false);
});

rdil_test!(QryEntities, a_key_twice_keeps_the_last_rows_value, {
    let mut t = db();
    t.exec("INSERT INTO people(id, title) VALUES (1, 'dup'), (2, 'other'), (3, 'dup')");
    let m = qry::Values::TitleToId::new().run(&mut t);
    verify2!(m.success, m.summary());
    compare!(m.values.len(), 2);
    compare!(m.values["dup"], 3);
    compare!(m.row_count, 3); // rows, not keys
});

rdil_test!(QryEntities, unchecked_values_count_the_columns_when_run, {
    let mut t = db();
    seed(&mut t);
    let ids = qry::Values::FreeIds::new().run(&mut t);
    verify2!(ids.success && ids.values.len() == 2, ids.summary());
    let narrow = qry::Values::FreeMapTooNarrow::new().run(&mut t);
    verify!(!narrow.success);
    compare!(narrow.failure, Failure::BadColumn);
    verify!(narrow.values.is_empty());
});

rdil_test!(QryEntities, the_registry_gives_facts_only_for_values, {
    let mut t = db();
    seed(&mut t);
    let r = q::run(&mut t, "ids", &Vec::new());
    verify2!(r.success, r.summary());
    compare!(r.row_count, 2);
    verify!(!r.has_text);
    let m = q::run(&mut t, "settings", &Vec::new());
    verify2!(m.success, m.summary());
});

rdil_test!(QryEntities, run_async_delivers_values, {
    let (path, mut d) = file_db("async-values.db");
    let mut cx = cx();
    d.exec("INSERT INTO settings(key, value) VALUES ('a', '1'), ('b', '2')");
    let got: Rc<RefCell<std::collections::BTreeMap<String, String>>> = Default::default();
    let done = Rc::new(RefCell::new(false));
    let (g2, d2) = (got.clone(), done.clone());
    qry::Values::Settings::new().run_async(&mut cx, &d, move |_, r| {
        *g2.borrow_mut() = r.values.clone();
        *d2.borrow_mut() = r.success;
    });
    verify!(pump_until(&mut cx, &done));
    compare!(got.borrow()["b"], "2");
    drop_file(&path, d);
});

rdil_test_main!();
