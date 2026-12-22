# 11. Data, files and devices

These are all **opt-in Rust crates**, each behind a feature of the `rdil` crate. Like
`rdil_net`, an app that names none of them links none of them.

| Qt | rdil | opt in |
| --- | --- | --- |
| `QSqlDatabase`, `QSqlQuery` | `rdil_sql` (SQLite) | the `sql` feature |
| — (ORM-ish) | `.qry` files (declarative SQL) | `queries` in `build.rs` |
| `QZipReader` / `QuaZip` | `rdil_zip` (read), `rdil_zip::Writer` | the `zip` feature |
| `QXmlStreamReader` | `rdil_xml::Reader` | the `xml` feature |
| `QtPdf` | PDFium (`PdfDocument`-style rendering, `sizedimage` provider) | the `pdfium` feature |
| `QFileDialog`, `QtQuick.Dialogs.FileDialog` | `FileDialog`, `rdil_ui::pick::open_file/save_file` | the `result_activity` feature |
| `QtBluetooth` | `rdil_bt` (BLE central, Classic RFCOMM) | the `bluetooth` feature (its own dex on Android); BLE also on Windows, Linux, macOS |
| `QMediaPlayer`, QML `MediaPlayer`/`Audio` | `MediaPlayer` (Qt's names) or `Audio`; `rdil_audio::Player` | the `audio` feature (+ `audio_mp3`/`audio_ogg`/`audio_flac`) |
| `QSoundEffect`, QML `SoundEffect` | `SoundEffect`; `rdil_audio::Clip` | `audio` |
| `QAudioSink`, `QAudioSource` | `rdil_audio::Out` / `In` (callback, float) | `audio` (`audio_record` for input) |
| `QMediaRecorder` + `QMediaCaptureSession` | `AudioRecorder` (WAV) | `audio_record` |
| `QStandardPaths` | `StandardPaths` | nothing |

## SQLite: `rdil_sql`

SQLite in a small Rust wrapper: a connection, prepared statements, transactions,
and errors as values (nothing throws).

```rust
use rdil_sql::{Database, Options};

fn save(path: &str, id: i64, title: &str) -> bool {
    let mut db = Database::default();
    if !db.open(path, Options::default()) {
        return false;                                   // db.error() says why
    }
    db.exec("CREATE TABLE IF NOT EXISTS book(id INTEGER PRIMARY KEY, title TEXT NOT NULL)");

    let mut put = db.prepare(
        "INSERT INTO book(id, title) VALUES(?1, ?2) \
         ON CONFLICT(id) DO UPDATE SET title = excluded.title");
    put.bind_int(1, id);
    put.bind_text(2, title);
    if !put.exec() {
        return false;
    }

    let mut all = db.prepare("SELECT id, title FROM book WHERE id > :min");
    all.bind_int_named(":min", 0);
    while all.step() {
        let _ = (all.int64(0), all.string(1));
    }
    true
}
```

| `QSql*` | `rdil_sql` |
| --- | --- |
| `QSqlDatabase::addDatabase("QSQLITE")` + `open()` | `Database::open(path[, Options])` |
| `QSqlQuery::prepare/bindValue/exec/next/value` | `Statement`: `bind_int/bind_text/...`, `exec()`, `step()`, `int64(col)`, `string(col)` |
| `transaction()/commit()/rollback()` | `Transaction` — rolls back unless `commit()` was reached; `begin()` inside one is a savepoint |
| `PRAGMA user_version` by hand | `user_version()`, committed with the transaction that sets it |
| `QSqlError` | `db.error()`, `stmt.failed()` |
| `QSqlTableModel` | none — fill a row model (chapter 6) |

Points to know:

- **A `Statement` that did not prepare is inert**: every call fails and reads
  give zeros, so a chain of calls can check once at the end.
- `open()` turns on what an app wants: **WAL** with `synchronous=NORMAL`,
  **foreign keys**, a **5 s busy timeout**. `Options` changes any of them.
- **A connection per thread**, opened on the thread that uses it. A `Database`
  is not to be shared without your own lock.
- Text/blob results are copied out (`string(col)`, `blob(col)`).
- `backup_to(dest)` copies through SQLite's online backup API (correct with WAL);
  `is_sqlite_file(path)` checks the header cheaply — use it before restoring a
  picked file, then check for a table only your schema has.
- **Cost:** opt-in with the `sql` feature — about 470 KB of arm64 code. Without
  it there are zero SQLite symbols. The SQLite 3.51.2 amalgamation is vendored in
  `third_party`. Built small with UTF-16, extension loading, shared cache, tracing,
  `EXPLAIN`, incremental blobs and SQL's `json_*()` functions **omitted**
  (`crates/rdil-sqlite/sqlite_defines.txt` lists them, one `-D` per line; delete a line to
  put a feature back). *A query using `json_extract` will fail on the phone.*
- Ported code that used `QSqlDatabase::database()` connection names has no
  equivalent; hold your `Database` in your own object.

## Declarative SQL: `.qry`

> The full language reference
> is [`docs/qry/`](../../../docs/qry/README.md), with a one-page
> [quick reference](../../../docs/qry/QUICK_REFERENCE.md). This section is the short version, for
> someone coming from `QSqlDatabase`.

`.qry` is the third of rdil's declarative front ends, alongside `.dil` and `.req`.
It's *close to an ORM in what it does for you* (rows in and out of your own
classes) but it is declarative wherever it can be and **never a query builder at
run time**. `rdilc` links a host build of the same pinned SQLite, builds your
schema in memory at compile time, and **prepares every statement against it**: a
misspelled column, a wrong table, a syntax error or a wrong parameter count is a
compile error with file and line.

The problem it targets is the copy every ported app has: a 29-column
`from_current_row()` reading by index, the column list kept in a string beside
it, an `ON CONFLICT … DO UPDATE` per table, a `migrate()` with `PRAGMA
user_version` by hand.

```
// notes.qry -- the entity is the app's own Rust struct, in app.rs:
//   rdil_sql::entity! {
//       #[derive(Clone, Default, Debug, PartialEq)]
//       pub struct Note { pub id: i64, pub body: String, pub pinned: i64, pub tag: Option<String> }
//   }

enum Sort { Newest, Oldest }

Database {
    id: notes
    Migration { version: 1
        sql: "CREATE TABLE note(id INTEGER PRIMARY KEY, body TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0)" }
    Migration { version: 2; sql: "ALTER TABLE note ADD COLUMN tag TEXT" }
}

Notes {                                        // a group: becomes the module qry::Notes
    table: "note"

    Add {
        property string body                   // required (no default)
        property string tag: null              // optional
        require body != "" "a note needs some text"
        query: "INSERT INTO {{table}} (body, tag) VALUES ({body}, {tag}) RETURNING id"
        returns: scalar int
    }

    Count {
        property string tag: null
        query: "SELECT count(*) FROM {{table}} {{ tag != null ? 'WHERE tag = {tag}' : '' }}"
        returns: scalar int
    }

    Listed {
        query: "SELECT id, body, tag FROM {{table}} ORDER BY id"
        returns: list                          // a Vec of a struct rdilc writes
    }

    // ---- statements rdilc writes ----
    Save    { kind: insert;  entity: native "crate::app::Note"; instance: n
              require n.body != "" "a note needs some text" }
    Recent  { kind: select;  entity: native "crate::app::Note"
              property string tag: null
              where "tag = {tag}" when tag != null
              order: "id DESC"
              limit: 2 }
    Pin     { kind: update; property int id; property int pinned }
    DropTagged { kind: delete; property string tag; where "tag = {tag}"; limit: 1 }
}
```

Build it in:

```rust
// build.rs: implies the sql feature's SQLite; the preview gets them too
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    queries: vec!["notes.qry".to_string()],
    ..Default::default()
});
```

Use the generated types from Rust:

```rust
use crate::qry;

fn notes(path: &str) {
    let mut db = rdil_sql::Database::default();
    db.open(path, rdil_sql::Options::default());
    let m = qry::notes::migrate(&mut db);             // foreign-key-safe, versioned
    if !m.success {
        rdil_core::log::warning("notes", &m.summary());
    }

    let a = qry::Notes::Add::new().set_body("hello").set_tag("first").run(&mut db); // Outcome: success, failure, changes, last_rowid, scalar...

    let n = qry::Notes::Count::new().set_tag("first").run(&mut db).scalar.unwrap_or(-1); // Option<T> scalar

    let mut note = crate::app::Note { body: "second".into(), ..Default::default() };
    qry::Notes::Save::new().run(&mut db, &mut note); // note.id now holds the new rowid
}
```

### Core rules (built)

1. **`{x}` binds, `{{x}}` substitutes text.** `{userId}` becomes a bound `?N`
   parameter; `{{table}}` or `{{order}}` are written into the statement text.
   **This is the reverse of `.dil` strings**, where `{x}` writes text. The
   docs and the plan flag it loudly.
2. **A `{{ }}` holds any expression over the properties** and the text it yields
   may carry `{ }` binds, so a statement is assembled conditionally and a branch
   brings its own binds: `{{ userId != null ? 'AND user_id = {userId}' : '' }}`.
3. **The schema is known at build time** from the file: a table's creation via
   `Migration { version; sql }`, **or** a description of an existing table
   (`table users { column int id key; column string bio null }`) optionally
   compared with a `.db` or `.sql` `source:`. A mismatch fails the build unless
   the table says `force`. A query naming a table with neither is a compile
   error.
4. **Every property is typed; no default = required; `: null` = optional.**
   Unset optional binds NULL. `bytes` is a column type, not yet a property type.
5. **`require <condition> "<message>"`** and `map` are keyword lines — they can
   repeat; a setting that appears once is `name: value`. Conditions accept
   `not/and/or` (reserved in `.qry` only).
6. **Checked vs unchecked.** A hole is *checkable* when every text it can write is
   known at build time (a literal, an enum's names, `table`); every combination is
   prepared, capped at **64 variants**. A hole with free text makes the query
   *unchecked*: mapped by column name at run time, with a build **warning** that
   an `unchecked` line silences. `force` downgrades errors to warnings; `unchecked`
   silences warnings.
7. **Enums bind by the column's type**: the integer for an INTEGER column, the
   name for a TEXT one; `{x:int}` / `{x:text}` override where rdilc can't tell.
8. **The `Database` block owns migrations and table descriptions**; every `.qry`
   in an app sees every `Database`; `database:` picks one. A table can't be both
   migrated and described. Migrations run with foreign keys off, in a
   transaction, with a `foreign_key_check` that fails only on violations the
   migration *added*. `VACUUM` / `PRAGMA journal_mode` in a migration is a
   compile error. Versions live in `PRAGMA user_version`, or
   `versions: table "dil_schema"` for a shared database.
9. **Ids** are optional and inferred from the block name (`GetPosts` →
   `getPosts`, `URLCache` → `urlCache`); unique across every `.qry` in the app;
   an explicit `id:` overrides. A string-keyed registry (`qry::run("getPosts",
   {...})`) exists, with `Failure::UnknownField` / `BadField`.
10. **`use <Block>`** takes another block's settings, properties, `require` and
    `map` lines; precedence: group defaults → each `use` in order → the block's
    own lines; chains capped at 8, cycles are errors.

### Rows into your classes (stage 2, built)

- `entity: native "app::Post"` — your own class — or none, and rdilc writes a
  struct from the columns (needs a checked query; a column with no declared type
  needs an alias: `count(*) AS "n:int"`, `"top:real?"` for nullable).
- `map natural` (exact names, the default), `map natural camel` (`user_id` →
  `userId`), `map col -> member`, `map user_id -> userId on null 0`,
  `via "crate::app::JsonList"` (a codec type with `from_db` / `to_db`).
- `returns:` — `list` (default for rows), `one` (`Option<Row>`), `exists`,
  `scalar int|real|string|bool`, `changes`, `none`; and, instead of a row type for
  what was a `QVariantMap` / `QStringList` read loop, `map string -> string` (a
  settings table: a map, the first two columns) or `list string` (the first
  column of each row).
- A native entity is a Rust struct with public fields, declared through
  `rdil_sql::entity! { .. }` (which gives the generated code its fields by name); an
  `Option` is a column that may be NULL, and `rdil_sql::sql_enum!` an enum stored as an
  integer. Where DIL's C++ class has `setUserId()` / `getUserId()`, the Rust struct has
  the field. With `map natural` a column with no field is skipped without a word; with
  an explicit `map` line it's a Rust error.
- Members are set in a fixed order: the natural pairings by column, then the
  explicit `map` lines as written. A Qt setter that resets other members
  (`setProfile()` clearing the time) goes first by making the others explicit lines.
- `entity: native "crate::app::Profile" boxed` makes the rows `Box<Profile>`, for a
  Qt interface that handed out owned pointers (`QList<Profile*>`): `rows` moves
  straight into a `Vec<Box<Profile>>`.
- Mapping is **by position** for a prepared, star-free, uniform query
  (straight-line code, no lookup) and **by name** otherwise (a `*` maps by name at
  run time, so a described table whose real database has more columns still
  reads right).
- A **statement cache** per connection: a checked query's forms are pinned;
  an unchecked query's go through an LRU of 32.
- `LEFT/RIGHT/FULL JOIN` makes every column of a generated struct optional.

### Generated statements (stage 3, built)

`kind: select | insert | update | upsert | delete` with no `query:`:

- `where "…" [when cond]` lines (AND-joined, each parenthesised), `where all`,
  `set "…"`, `order: "…"`, `limit:` / `offset:` (a number or an int property),
  `conflict: "a, b"` (defaults to the key; checked at build time against a
  unique index).
- `instance: n` / `instances: rows` — insert/upsert/update/delete from *your
  object's* members. An insert leaves out a column the database fills (a
  `default` column or the single INTEGER PRIMARY KEY) while the member holds its
  default, and writes the new rowid back. `instances:` runs the statement per row
  in one transaction (a savepoint if already in one): all or nothing, `changes`
  summed.
- Column-statement text lives in **one shared header**
  (DIL's `dil/sql/dil_sql_gen.h`), so the form rdilc prepared at build time is exactly
  the text the phone runs.
- `limit:` on a delete/update uses `WHERE rowid IN (SELECT rowid … LIMIT ?)`.
- An instance can sit beside `where` / `set` / `order:` / `limit:`, whose SQL reads
  its members as `{row.member}`. An update or delete with an instance and no `where`
  finds its row by the key. `instances: notes as note` names the row, and
  `returning "id, created"` hands back what a write wrote. rdilc warns when an insert
  leaves out a NOT NULL column with no default. ([chapter 7](../../../docs/qry/07-generated-statements.md))

### Threads, models and the `Query` element (built)

- `run_async()` runs a query on a worker, one per database file, with its own
  connection, and calls `done` on the frame thread. `connection: per_thread` gives
  each thread its own connection, after one `qry::<db>::open(path, options)`.
  `into model "crate::app::recent_posts(cx)" key "id"` merges the rows into a model.
  ([chapter 9](../../../docs/qry/09-threads-and-models.md))
- The **`Query` element in `.dil`**, mirroring `Request`: `queries` in `build.rs`,
  polled properties, `run()` / `cancel()`, a `QryFailure` enum. It runs on a
  `per_thread` Database, or on the app's own connection handed in with
  `qry::<db>::use(db)`. ([chapter 10](../../../docs/qry/10-query-element.md))
- Ported: an app's `deck.qry`, another app, a third app, the Qt6 skeleton and
  an app. `samples/qry` is the sample.
- Deferred: relations (nested entities, joins into object graphs), a
  declarative `Transaction` block, queries that re-run on change, generating a
  `.qry` from an existing database.

Worked examples: `tests/qry-core/qry_test.qry`, `qry_map.qry` + `qry_entities.h`,
`qry_gen.qry` + `qry_gen_entities.h`, `qry_g2.qry`, `samples/qry`, and the
`qryapp`. Check `--dump-qry` for a block's resolved form.

## ZIP

`rdil_zip::Archive` is a read-only reader: opening reads the central directory;
a member is read and inflated only when asked for (with CRC-32 checked). Stored
and deflated members; ZIP64 and prepended data understood. Encrypted members and
bzip2/LZMA/deflate64 are refused by name. `rdil_zip::Writer` writes archives.

```rust
fn total(path: &str) -> u64 {
    let mut zip = rdil_zip::Archive::default();
    if !zip.open(path) {
        return 0;                                     // zip.error()
    }
    let mut container = Vec::new();
    if let Some(i) = zip.find("META-INF/container.xml") {
        zip.read(i, &mut container, 1 << 20);
    }
    zip.entries().iter().filter(|e| !e.is_dir).map(|e| e.size).sum()
}
```

## XML

`rdil_xml::Reader` has `QXmlStreamReader`'s shape, so code ports across
line-for-line:

```rust
fn rootfile(container_xml: &[u8]) -> Option<String> {
    let mut xml = rdil_xml::Reader::new(container_xml);
    while !xml.at_end() {
        if xml.read_next() != rdil_xml::Token::StartElement {
            continue;
        }
        if xml.name() == "rootfile" {
            return Some(xml.attribute("full-path").to_string());
        }
    }
    None
}
```

Non-validating; elements, attributes, text, CDATA, comments, PIs; predefined and
DOCTYPE-internal entities; namespaces (`name()` is the local name, `prefix()`,
`namespace_uri()`); UTF-8/16 and declared ISO-8859-1 / windows-1252 all
delivered as UTF-8. Malformed input yields token `Invalid` with line/column, and
everything before stays valid. Views point into the (borrowed) input until the
next `read_next()`. Nesting is capped at 1024, entity expansion at 8 MB per
token. **No writer, no DOM (`QDomDocument`).**

## PDF and documents

The `pdfium` feature links PDFium (fetched, with its licences) for page rendering
in place of `QtPdf`. An app's port renders PDF pages through a *sized image
provider*, so a page is rasterised at the size it will be drawn (see
the reference for the wiring — it doesn't document a
`PdfDocument` element). `DocumentPage` / `rdil_doc` lay out reflowable book text
(EPUB/MOBI pages) with pictures through the image cache; see the reference's
"dil::doc and DocumentPage".

## Files and permissions

- `StandardPaths.standardLocations(...)`, `Qt.openUrlExternally`, `FileDialog`
  and `rdil_ui::pick::open_file / save_file / capture_photo` — chapter 9.
- Sharing / opening files with other apps needs the `file_provider` dex and a
  manifest `<provider>`; `samples/pickprobe` is the device check.
- Runtime permissions: `Platform.requestPermission("android.permission.CAMERA")`,
  answered by `Platform.hasPermission(...)` changing.
- There is no `QFile`/`QDir`/`QFileInfo`: use `std::fs` and `std::path` in your
  Rust (Android app-private storage is the app's internal path,
  `rdil_ui::screen::platform::files_dir(cx)`).

## Bluetooth: `rdil_bt`

BLE central — scanning and a GATT client — on Android, Windows (WinRT), Linux
(BlueZ) and macOS (CoreBluetooth); Classic RFCOMM (an HC-05 serial link) on
Android only. The preview uses the desktop's own radio. The full guide is [`docs/BLUETOOTH.md`](../../../docs/BLUETOOTH.md). An app that names none of it links none of it, its Java
included (`DilBluetooth.java` is a dex the build packs). Turn on the
`bluetooth` feature: that Java is packed only then.

```rust
use rdil_bt::*;

fn radio(cx: &mut rdil_ui::Cx, address: &str) {
    request_access(cx, Box::new(|_cx, granted| { /* .. */ })); // BLUETOOTH_SCAN + _CONNECT (12+), location before
    on_power_changed(cx, Some(Box::new(|_cx, p| { /* .. */ })));
    request_power_on(cx);

    let so = ScanOptions { services: vec!["180d".into()], ..Default::default() }; // short UUIDs are the base UUID's
    let scan = start_scan(cx, so,
        Box::new(|_cx, a| { /* address, name, rssi, services, manufacturer data */ }),
        Box::new(|_cx, why| { /* "" when duration_ms ran out */ }));

    let go = GattOptions { mtu: 247, ..Default::default() };
    let ev = GattEvents {
        on_ready: Some(Box::new(|_cx| { /* connected, services() discovered */ })),
        on_notify: Some(Box::new(|_cx, svc, chr, value| { /* .. */ })),
        on_closed: Some(Box::new(|_cx, why| { /* "" for the device disconnecting */ })),
    };
    let dev = connect_gatt(cx, address, go, ev);
    dev.subscribe(cx, "180d", "2a37", true, Box::new(|_cx, r| {}));
    dev.read(cx, "180a", "2a29", Box::new(|_cx, r| { /* r.value */ }));
    dev.write(cx, "180d", "2a39", &[1], WriteType::Default, Box::new(|_cx, r| {}));

    let se = StreamEvents { on_data: Some(Box::new(|_cx, bytes| { /* .. */ })), ..Default::default() };
    let link = connect_rfcomm(cx, address, RfcommOptions::default(), se); // SPP by default; `secure` pairs first
    link.send(b"AT\r\n");
}
```

| Qt Bluetooth | `rdil_bt` |
| --- | --- |
| `QBluetoothDeviceDiscoveryAgent` | `Scan::start` |
| `QLowEnergyController`, `QLowEnergyService`, `QLowEnergyCharacteristic` | `Gatt::connect` → a device with `read/write/subscribe` by service+characteristic UUID |
| `QBluetoothSocket` (RFCOMM) | `Rfcomm::connect` |
| `QBluetoothLocalDevice` | `on_power_changed`, `request_power_on`, `paired()` |

Rules: every callback runs on the frame thread, never inside the call that caused
it. The `shared_ptr` a start/connect returns keeps it alive — **dropping it closes
it**, and after `close()` no callback of it runs. GATT operations queue (Android
runs one at a time and silently drops the rest) and each `done` fires exactly
once: with the answer, `timed out`, or `disconnected`. Android's status 133 on
connect is retried; failures carry Android's status text. Before Android 12 a
scan needs location on (`scan_needs_location_on()` tells you). The manifest is the
app's (`samples/btprobe/AndroidManifest.xml` has the permission set by Android
version).

`rdil_bt::Link` sits above these for "one particular kind of gadget behind a
remembered address" (used by the roaster and synth ports), and `rdil_bt::fake`
is a fake peripheral for tests. `samples/btprobe` exercises the whole API, and
`samples/btguide` builds a heart-rate link on it.

## Audio

`rdil_audio` (the reference's "Audio" section) is opt-in: the `audio` feature,
with `audio_mp3`, `audio_ogg`, `audio_flac` and `audio_record` for what the app uses. WAV is
always read. The QtMultimedia mapping:

| Qt | rdil | notes |
| --- | --- | --- |
| `MediaPlayer { source; onPlaybackStateChanged }` | the same, `MediaPlayer { }` | Qt 6's names and numbers: `playbackState`, `mediaStatus`, `error`, `setPosition()` |
| `audioOutput: AudioOutput { volume: v; muted: m }` | `volume: v; muted: m` on the player | DIL's qt2dil folds the `AudioOutput` in |
| `MediaPlayer.loops: MediaPlayer.Infinite` | the same | |
| `SoundEffect { source; play() }` | the same | each `play()` overlaps the last, as QSoundEffect's do |
| `QMediaPlayer::setSource(QUrl)` | `rdil_audio::Player::open(path)` | a file or an asset; no network sources |
| `QAudioSink::start(QIODevice*)` (push) | `rdil_audio::Out::open(options, render)` (pull) | the callback fills float frames on the audio thread |
| `QAudioSource` | `rdil_audio::In::open(options, capture)` | needs `audio_record` and the microphone permission |
| `QMediaCaptureSession` + `QMediaRecorder` | `AudioRecorder { outputLocation; record() }` | WAV only |
| `QAudioDevice`, device lists | none | the default device, followed when it changes |
| `QVideoSink`, `VideoOutput` | `Video` (the `video` feature) | desktop, through FFmpeg's libraries beside the program |

Android's audio focus is asked for on `play()`; `onFocusLost(transient,
canDuck)` and `onFocusGained` say what the system decided, and nothing pauses by
itself. An app's engine plays through DIL's `dil::audio::Out` (its
`src/sink_dil_audio.cpp`); `rdil_audio::Out` is the same pull callback, the model for
porting an engine written against a blocking-write sink.
