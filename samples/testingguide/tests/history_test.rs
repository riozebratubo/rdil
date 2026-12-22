//! Step 4 of docs/TESTING.md: the database (DIL's history_test.cpp). bills.qry's
//! statements were already checked by rdilc at build time (columns, types, the SQL
//! itself); what is left to test is behaviour -- the requires, the numbers that come back
//! -- and that runs on a fresh ":memory:" database per test, so no test sees another's
//! rows and nothing is left on disk.

use rdil_sql::qry::Failure;
use rdil_test::{Fixture, compare, rdil_test, rdil_test_f, rdil_test_main, verify, verify2};
use testingguide_tests::app;
use testingguide_tests::qry;

/// The app's own layer (app.rs), opened on ":memory:" before every test.
#[derive(Default)]
struct Bills;

impl Fixture for Bills {
    fn init(&mut self) {
        // verify! stops a test; in a fixture's init() a failure is reported the same way
        // and the test body does not run.
        verify2!(app::open(":memory:"), app::last_error());
    }
    fn cleanup(&mut self) {
        app::close();
    }
}

rdil_test_f!(Bills, starts_empty, |f| {
    compare!(app::bill_count(), 0);
    compare!(app::total_cents(), 0);
});

rdil_test_f!(Bills, saving_counts_and_sums, |f| {
    compare!(app::save_bill("12.50", 2, 10), 1);
    compare!(app::save_bill("7", 1, 0), 2);
    compare!(app::bill_count(), 2);
    compare!(app::total_cents(), 1950);
});

rdil_test_f!(Bills, a_bad_amount_is_refused_before_sql, |f| {
    compare!(app::save_bill("twelve", 2, 10), -1);
    compare!(app::last_error(), "not an amount: \"twelve\"".to_string());
    compare!(app::bill_count(), 0);
});

rdil_test_f!(Bills, the_qry_require_is_what_refuses_zero, |f| {
    // "0" parses, so this reaches bills.qry, whose `require cents > 0` says no.
    compare!(app::save_bill("0", 2, 10), -1);
    compare!(app::last_error(), "require: a bill needs an amount".to_string());
});

// The generated classes can be driven directly too, against a Database the test owns --
// what a test of a .qry on its own looks like.
rdil_test!(BillsQry, generated_statements_on_their_own, {
    let mut db = rdil_sql::Database::default();
    verify2!(db.open(":memory:", rdil_sql::Options::default()), db.error().to_string());
    let migrated = qry::bills::migrate(&mut db);
    verify2!(migrated.success, migrated.summary());

    let added = qry::Bills::AddBill::new().set_cents(300).set_people(3).run(&mut db); // tip defaults to 0
    verify2!(added.success, added.summary());
    compare!(added.last_rowid, 1);

    let refused = qry::Bills::AddBill::new().set_cents(300).set_people(0).run(&mut db);
    verify!(!refused.success);
    verify!(refused.failure == Failure::Require);
    compare!(refused.message, "a bill needs someone to pay it".to_string());

    let missing = qry::Bills::AddBill::new().set_people(2).run(&mut db); // no cents at all
    verify!(missing.failure == Failure::MissingField);

    let count = qry::Bills::CountBills::new().run(&mut db);
    verify!(count.scalar.is_some());
    compare!(count.scalar, Some(1));
});

rdil_test_main!();
