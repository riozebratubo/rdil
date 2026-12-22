# 10. SQL databases: rdil_sql and `.qry` files

**Module:** `rdil-sql` — SQLite, the small database that lives in one file on
the device, with a Rust wrapper and declared queries. **Switch it on:** the `sql`
feature, and `rdil-sql = "1"` in the app's `[dependencies]`.

An app that keeps more than a few settings — notes, a shopping history, a
music library — wants a database. SQLite stores tables in a single file inside
the app's own folder; you talk to it in SQL.

## Switch it on

```toml
# Cargo.toml
[features]
default = ["sql"]
sql = ["rdil/sql"]

[dependencies]
rdil-sql = "1"
```

The first build downloads SQLite (once). An app without `SQL` carries none of
it — SQLite adds about 470 KB, so it is not included by default.

## Way 1: SQL in Rust

Open a file, run statements, read rows:

```rust
fn notes_demo(path: &str) -> bool {
    let mut db = rdil_sql::Database::default();
    if !db.open(path, rdil_sql::Options::default()) {   // made if it is not there
        println!("cannot open: {}", db.error());
        return false;
    }

    db.exec("CREATE TABLE IF NOT EXISTS note(\
               id    INTEGER PRIMARY KEY,\
               title TEXT NOT NULL,\
               stars INTEGER NOT NULL DEFAULT 0)");

    // Adding a row. ?1 and ?2 are filled in by bind_*: never glue values into SQL.
    let mut add = db.prepare("INSERT INTO note(title, stars) VALUES(?1, ?2)");
    add.bind_text(1, "Buy milk");
    add.bind_int(2, 3);
    if !add.exec() {
        return false;
    }

    // Reading rows.
    let mut all = db.prepare("SELECT id, title FROM note WHERE stars >= ?1");
    all.bind_int(1, 1);
    while all.step() {
        println!("{} {}", all.int64(0), all.string(1));
    }
    !all.failed()
}
```

Things to know:

- **Nothing panics.** `open()`, `exec()` and `step()` return false on failure,
  and `error()` says why.
- **Always bind values** with `?1`, `?2` (or `:name`) and `bind_*`. Building
  SQL by gluing user text into it is how databases get broken.
- **Where is the file?** Put it in the app's own folder:
  `format!("{}/notes.db", rdil_ui::screen::platform::files_dir(cx))`.
- **Many changes at once:** wrap them in an `rdil_sql::Transaction`; 10 000
  inserts take well under a second that way.
- **Threads:** one `Database` per thread. Do not share one between threads.

## Way 2: declared queries (`.qry`)

Like `.req` files for the network, a `.qry` file **declares** your tables and
queries, and rdilc checks every query against the tables **at build time** — a
misspelt column is a build error, not a crash in front of a user — and writes
a typed Rust struct for each.

`notes.qry`:

```qry
Database {
    id: notes
    Migration { version: 1; sql: "CREATE TABLE IF NOT EXISTS note(id INTEGER PRIMARY KEY, title TEXT NOT NULL, stars INTEGER NOT NULL DEFAULT 0)" }
}

Notes {
    table: "note"

    AddNote {
        property string title
        property int stars: 0
        require title != "" "a note needs a title"
        query: "INSERT INTO {{table}}(title, stars) VALUES ({title}, {stars})"
    }

    AllNotes {
        query: "SELECT id, title, stars FROM {{table}} ORDER BY id DESC"
        returns: list
    }
}
```

- `Migration` blocks create and later change the tables, numbered in order;
  the app runs the ones the file has not had yet.
- `{title}` is a value, bound safely. `{{table}}` is text written into the SQL.
- `require` checks a value before anything reaches the database.

The build:

```rust
// build.rs
rdilc::build::app(&["notes.dil"], &rdilc::build::Options {
    queries: vec!["notes.qry".to_string()],
    ..Default::default()
});
```

and the Rust it gives you:

```rust
let mut db = rdil_sql::Database::default();
db.open(&path, rdil_sql::Options::default());
crate::qry::notes::migrate(&mut db);                 // creates or updates the tables

let added = crate::qry::Notes::AddNote::new().set_title("Buy milk").set_stars(3).run(&mut db);
if !added.success {
    println!("{}", added.summary());                 // e.g. "Require: a note needs a title"
}

for row in &crate::qry::Notes::AllNotes::new().run(&mut db).rows {
    println!("{} ({} stars)", row.title, row.stars);
}
```

A screen can also run a declared query with no Rust at all, through a `Query`
element:

```dil fragment
Query {
    id: add
    query: "addNote"              // the query's id: its name with a small first letter
    title: app.title
    onFinished: { app.notice = "added note {lastRowid}" }
    onFailed:   { app.notice = "not added: {message}" }
}
Button { text: "Add"; enabled: !add.busy; onClicked: { add.run() } }
```

It runs on a worker thread, so the screen never waits for the database.

## Going further

- [`.qry` — SQL in rdil](../qry/README.md) — thirteen chapters and a
  [one-page quick reference](../qry/QUICK_REFERENCE.md)
- `samples/sql` and `samples/qry` — the worked examples
- [Creating an app, step 4](../CREATING_AN_APP.md#5-step-4--keeping-it-sqlite-through-a-qry)
  — a `.qry` in a real app

## Next

[11. Files: ZIP and XML](11-zip-and-xml.md)
