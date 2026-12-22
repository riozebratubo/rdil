-- The schema another program owns: what `table legacy_log` in qry_test.qry is
-- compared with. `n` has no declared type (SQLite gives it no affinity), so any
-- described type matches it, with a warning.
CREATE TABLE legacy_log(
    id   INTEGER PRIMARY KEY,
    line TEXT NOT NULL,
    n
);
