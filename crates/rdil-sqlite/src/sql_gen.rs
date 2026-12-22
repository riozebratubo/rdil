//! The text of the statements a .qry generates from a table's columns (DIL's
//! dil/sql/dil_sql_gen.h). A `kind: insert | upsert | update | delete` with no `set`/`where`
//! lines is written from the columns a query pairs with its members or properties, at run
//! time -- and rdilc prepares every form it can come to at build time. Both go through these
//! functions, so a form rdilc checked is the text the phone runs.
//!
//! Binds are numbered in the order the functions write them: for an update, the SET
//! columns first and then the key's.

/// "name", with any quote in it doubled: an identifier that is safe to splice.
pub fn quote(ident: &str) -> String {
    let mut o = String::with_capacity(ident.len() + 2);
    o.push('"');
    for c in ident.chars() {
        if c == '"' {
            o.push('"');
        }
        o.push(c);
    }
    o.push('"');
    o
}

fn join_names(out: &mut String, names: &[String]) {
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&quote(n));
    }
}

fn join_marks(out: &mut String, from: usize, count: usize) {
    for i in 0..count {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('?');
        out.push_str(&(from + i).to_string());
    }
}

/// `"a" = ?1, "b" = ?2` (a SET list), or with `sep` " AND " a condition; the marks start
/// at `first`.
fn join_assignments(out: &mut String, names: &[String], first: usize, sep: &str) {
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(&quote(n));
        out.push_str(" = ?");
        out.push_str(&(first + i).to_string());
    }
}

/// INSERT INTO "t" ("a", "b") VALUES (?1, ?2); with no column at all, the row the
/// database's own defaults make.
pub fn insert_sql(table: &str, cols: &[String]) -> String {
    let mut s = format!("INSERT INTO {}", quote(table));
    if cols.is_empty() {
        return s + " DEFAULT VALUES";
    }
    s.push_str(" (");
    join_names(&mut s, cols);
    s.push_str(") VALUES (");
    join_marks(&mut s, 1, cols.len());
    s.push(')');
    s
}

/// The columns an upsert updates: every written one but the conflict target's and the
/// table's own key (`keep`).
fn updated<'a>(cols: &'a [String], conflict: &[String], keep: &[String]) -> impl Iterator<Item = &'a String> {
    let skip: Vec<String> = conflict.iter().chain(keep).cloned().collect();
    cols.iter().filter(move |c| !skip.contains(c))
}

/// The same, and where a row with that key is already there, update it: ... ON CONFLICT
/// ("k") DO UPDATE SET "a" = excluded."a". When there is nothing left to update, the
/// conflict does nothing; a `DEFAULT VALUES` insert stays a plain one.
pub fn upsert_sql(table: &str, cols: &[String], conflict: &[String], keep: &[String]) -> String {
    let mut s = insert_sql(table, cols);
    if cols.is_empty() {
        return s;
    }
    s.push_str(" ON CONFLICT (");
    join_names(&mut s, conflict);
    s.push(')');
    let sets: Vec<String> = updated(cols, conflict, keep).map(|c| format!("{} = excluded.{}", quote(c), quote(c))).collect();
    if sets.is_empty() {
        return s + " DO NOTHING";
    }
    s + " DO UPDATE SET " + &sets.join(", ")
}

/// The same upsert for SQLite 3.22 (Android 9's), which has no ON CONFLICT clause. Same
/// columns, same ?N numbering as upsert_sql(): where the conflict updates nothing, one
/// INSERT ... SELECT ... WHERE NOT EXISTS; otherwise `update_first` gets the UPDATE and the
/// plain INSERT is returned, run only when that UPDATE changed no row.
pub fn upsert_sql_322(table: &str, cols: &[String], conflict: &[String], keep: &[String], update_first: &mut String) -> String {
    update_first.clear();
    if cols.is_empty() {
        return insert_sql(table, cols);
    }
    let mark = |c: &str| match cols.iter().position(|x| x == c) {
        Some(i) => format!("?{}", i + 1),
        None => "NULL".into(), // a target column the row does not write
    };
    let wh: Vec<String> = conflict.iter().map(|k| format!("{} = {}", quote(k), mark(k))).collect();
    let wh = wh.join(" AND ");
    let sets: Vec<String> = updated(cols, conflict, keep).map(|c| format!("{} = {}", quote(c), mark(c))).collect();
    if sets.is_empty() {
        let mut s = format!("INSERT INTO {} (", quote(table));
        join_names(&mut s, cols);
        s.push_str(") SELECT ");
        join_marks(&mut s, 1, cols.len());
        s.push_str(&format!(" WHERE NOT EXISTS (SELECT 1 FROM {} WHERE {wh})", quote(table)));
        return s;
    }
    *update_first = format!("UPDATE {} SET {} WHERE {wh}", quote(table), sets.join(", "));
    insert_sql(table, cols)
}

/// UPDATE "t" SET "a" = ?1, "b" = ?2 WHERE "k" = ?3. Empty when there is nothing to set or
/// nothing to say which row.
pub fn update_sql(table: &str, sets: &[String], keys: &[String]) -> String {
    if sets.is_empty() || keys.is_empty() {
        return String::new();
    }
    let mut s = format!("UPDATE {} SET ", quote(table));
    join_assignments(&mut s, sets, 1, ", ");
    s.push_str(" WHERE ");
    join_assignments(&mut s, keys, sets.len() + 1, " AND ");
    s
}

/// DELETE FROM "t" WHERE "k" = ?1. Empty when there is nothing to say which row.
pub fn delete_sql(table: &str, keys: &[String]) -> String {
    if keys.is_empty() {
        return String::new();
    }
    let mut s = format!("DELETE FROM {} WHERE ", quote(table));
    join_assignments(&mut s, keys, 1, " AND ");
    s
}
