# 10. The `Query` element in `.dil`

A screen runs a declared query with a `Query` element. It works like `Request` does for a
`.req`: it names the query by its id, sets the query's properties from the screen, runs it
on the database worker so the frame never waits for SQLite, and reports what came back as
properties a binding can follow.

```dil fragment
Query {
    id: add
    query: "addNote"              // the id of a block in a .qry the app compiles
    title: app.title              // the query's properties, by name
    stars: app.stars
    onFinished: { app.notice = "added note {lastRowid}"; count.run() }
    onFailed:   { app.notice = "not added: {message}" }
}

Button { text: dTr("Add"); enabled: !add.busy; onClicked: { add.run() } }
```

## Setting it up

- **Build**: the `.qry` files go in `QUERIES` on the app (`dil_app`, `dil_android_app`,
  `dil_add_ui`, and the preview). rdilc compiles each `.dil` with `--queries <file.qry>`,
  so it can check, where the `Query` is written, that the id exists and the properties
  belong to that query.
- **A connection the element can reach.** The query's Database must either say
  `connection: per_thread` (and the app calls `qry::<db>::open(path)` once), or have the
  app's connection handed in with `qry::<db>::use(db)` (chapter
  [9](09-threads-and-models.md)). With neither, a run fails with `NotOpen` and a message
  that names the `use()` call to make.
- The element **runs on the worker** either way, so an in-memory database can't serve it.

## What it takes

| Property | |
|---|---|
| `query` | the query's id, as a string literal (`"addNote"`). A wrong id is a build error with a "did you mean" |
| `<property>` | each property of the query, by its `.qry` name, as a binding. `int`, `real`, `bool`, `string`, an enum (written by its value's name) and `list<int\|real\|string>` |
| `onFinished` | runs on the frame thread when the query succeeded |
| `onFailed` | runs when it failed (a `require`, a constraint, `NotOpen` ...) |

Property bindings are read when `run()` is called.

**What it can't run:** a query that takes an object (`instance:` / `instances:`). That is
a build error, so run those from Rust.

## Methods

- `run()`: starts the query. It is always explicit: a `Query` never runs by itself. A
  second `run()` while one is in flight cancels the first.
- `cancel()`: drops the answer and interrupts a running statement (chapter
  [9](09-threads-and-models.md) has what that means for a write). Nothing is reported for
  what it stops. Destroying the element cancels too.

A completion that comes back for a run that was cancelled or superseded is dropped, so a
cancelled query never fires `onFailed`, and a screen that is gone is never written to.

## What it reports

Polled once a frame, so bindings follow them:

| Property | Type | |
|---|---|---|
| `busy` | bool | a run is in flight |
| `success` | bool | |
| `failure` | `QryFailure` | `QryFailure.None`, `Require`, `Constraint`, `NotOpen`, ... (the `Failure` values of chapter [8](08-cpp-api.md), name for name) |
| `code` | int | SQLite's own code when it refused |
| `message` | string | |
| `changes` | int | |
| `lastRowid` | int | saturated to 32 bits (rdil's `int`) |
| `rowCount` | int | rows that came back, or went into the model |
| `elapsed` | real | milliseconds |

Inside the element's own handlers these can be written bare (`{lastRowid}`, `{message}`).
Elsewhere they are qualified with the id (`add.busy`).

### `result`: what the query returned

| Read | For |
|---|---|
| `result.value` | a `returns: scalar ...` query: the value |
| `result.found` | a scalar or `returns: one`: whether there was a value or a row |
| `result.exists` | a `returns: exists` query |
| `result.<member>` | a `returns: one` query whose row is a **struct rdilc wrote**: each member (`result.title`) |

```dil fragment
Query {
    id: newest
    query: "newest"
    onFinished: { app.note = result.found ? "{result.title} ({result.stars} stars)" : "no notes" }
}
```

- `result` is read **in handlers**, not in bindings. Copy what the screen shows into
  properties, as `samples/qry` does.
- A row of the app's own class (`entity: native`) gives `result.found` only, since rdilc
  can't see its members (a `boxed` one too). A list is shown
  through `into model` and a `ListView`.
- A `returns: list T` or `map K -> V` query runs and reports `rowCount`, but there is **no
  `result.values`**: those values are for Rust only, and reading one is a build error that
  says so.

## A complete screen

`samples/qry` (`notes.qry`, `qry.dil`, `app.rs`) is a whole app built this way: a
`per_thread` Database, an insert, a count, a sum, the newest row and a clear, each run by a
`Query`. Build it with `.\build.ps1 samples\qry`, or run it in the preview with
`.\tools\preview.ps1 -App samples\qry`.
