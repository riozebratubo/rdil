// DIL: dil::sql on Android's own SQLite (dil/sql/dil_sql_system.cpp).
//
// An app built `dil_app(... SQL SQLITE system)` links no SQLite: dil::sql runs on
// the phone's, through android.database.sqlite, which is the only way in -- the
// NDK does not expose libsqlite. This class is the Java half: one instance per
// dil::sql::Database, holding its SQLiteDatabase. Android 9 (API 28) is the floor.
//
// What it leans on, from AOSP android-9.0.0_r1:
//   * opened without ENABLE_WRITE_AHEAD_LOGGING the pool is one connection, so
//     a Database is one SQLite connection, as it is on the bundled engine, and
//     changes() / last_insert_rowid() read with a SELECT are exact; WAL comes
//     from OpenParams.setJournalMode instead;
//   * NO_LOCALIZED_COLLATORS, or Android writes an android_metadata table into
//     the app's file;
//   * BEGIN / COMMIT / ROLLBACK reach the session as its own transaction calls;
//     SAVEPOINT, RELEASE and (API 28+) ROLLBACK TO reach SQLite unchanged;
//   * rows come through a CursorWindow; a SQLiteCursor subclass binds typed
//     values on the SQLiteQuery (as androidx.sqlite does) and keeps a window
//     the connection reuses.
//
// The C++ side reads every answer out of `buf`, a direct buffer in the
// platform's byte order -- one JNI call per statement or per batch of rows,
// not one per cell. Its layout (HEADER bytes, then the rows):
//
//   0  int  status: 0 ok, 1 failed (message() says what)
//   4  int  SQLite's primary result code of the failure
//   8  int  rows in this batch
//   12 int  1 when the cursor has rows after them
//   16 int  columns
//   20 int  1 when buf was replaced by a bigger one (C++ asks buffer() again)
//   24 long changes(), 32 long total_changes(), 40 long last_insert_rowid()
//   48 int  1 when changes and total_changes were read after this statement (a write)
//   52 int  1 when last_insert_rowid was too (an insert that inserted)
//
// A row is its columns in order, each a tag byte and its value: 0 NULL;
// 1 INTEGER, 8 bytes; 2 REAL, 8 bytes; 3 TEXT and 4 BLOB, a 4-byte length and
// the bytes (TEXT as UTF-8, exactly as SQLite holds it). Unaligned; read with memcpy.
//
// Binds arrive as one byte[] in the same tags, little-endian, one entry per
// parameter from ?1 on.
//
// One thread uses an instance; cancel() alone may come from another.
package dil;

import android.database.Cursor;
import android.database.CursorWindow;
import android.database.sqlite.SQLiteBlobTooBigException;
import android.database.sqlite.SQLiteCursor;
import android.database.sqlite.SQLiteCursorDriver;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteException;
import android.database.sqlite.SQLiteProgram;
import android.database.sqlite.SQLiteQuery;
import android.database.sqlite.SQLiteStatement;
import android.os.CancellationSignal;
import android.os.OperationCanceledException;

import java.io.File;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;

public final class DilSql {
    static final int HEADER = 64;

    // What a statement is, as the C++ side classified it (dil_sql_system.cpp).
    static final int KIND_READ = 0;     // SELECT, VALUES, EXPLAIN: rows, no change
    static final int KIND_ROWS = 1;     // PRAGMA, WITH: rows, and it may change something
    static final int KIND_WRITE = 2;    // UPDATE, DELETE
    static final int KIND_EXEC = 3;     // everything else: no rows, no row changed
    static final int KIND_INSERT = 4;   // INSERT, REPLACE: a write that may set last_insert_rowid()

    private SQLiteDatabase db;
    private ByteBuffer buf;
    private String message = "";
    private SQLiteStatement qTotal, qRowid;
    private final ArrayList<Window> windows = new ArrayList<>();
    private long windowBytes = 2L * 1024 * 1024;
    private volatile CancellationSignal running;

    private DilSql() {
        buf = ByteBuffer.allocateDirect(256 * 1024).order(ByteOrder.nativeOrder());
    }

    // ---- opening ------------------------------------------------------------------

    // Always an instance: status 1 in its buffer, and message(), when the file
    // would not open. `journal` and `sync` are PRAGMA values, or null.
    public static DilSql open(String path, boolean readOnly, boolean create, String journal, String sync,
                              boolean foreignKeys, int busyTimeoutMs) {
        DilSql s = new DilSql();
        s.clearHeader();
        try {
            int flags = SQLiteDatabase.NO_LOCALIZED_COLLATORS;
            flags |= readOnly ? SQLiteDatabase.OPEN_READONLY : SQLiteDatabase.OPEN_READWRITE;
            if (create && !readOnly)
                flags |= SQLiteDatabase.CREATE_IF_NECESSARY;
            SQLiteDatabase.OpenParams.Builder p = new SQLiteDatabase.OpenParams.Builder().setOpenFlags(flags);
            // One connection, whatever the journal. Up to Android 12 the pool
            // grows only with ENABLE_WRITE_AHEAD_LOGGING, so WAL can be asked
            // for here. From Android 13 a WAL journal mode alone makes it
            // several connections (SQLiteConnectionPool.setMaxConnectionPoolSizeLocked
            // reads resolveJournalMode()), and a read could land on another
            // connection than the PRAGMA, the temp table or the insert before
            // it: there "" -- which Android 13+ reads as "leave the journal
            // alone" -- and WAL is set below, on the one connection there is.
            final boolean walByHand = journal != null && journal.equalsIgnoreCase("WAL")
                    && android.os.Build.VERSION.SDK_INT >= 33;
            if (journal != null)
                p.setJournalMode(walByHand ? "" : journal);
            if (sync != null)
                p.setSynchronousMode(sync);
            s.db = SQLiteDatabase.openDatabase(new File(path), p.build());
            if (walByHand) {
                Cursor jm = s.db.rawQuery("PRAGMA journal_mode=WAL", null);
                try { jm.moveToFirst(); } finally { jm.close(); }
            }
            if (!readOnly)
                s.db.setForeignKeyConstraintsEnabled(foreignKeys);
            s.qTotal = s.db.compileStatement("SELECT total_changes()");
            s.qRowid = s.db.compileStatement("SELECT last_insert_rowid()");
            // One connection, so a PRAGMA on it holds (Android's own is 2.5 s).
            // A cursor runs nothing until it is read: moveToFirst() runs it.
            Cursor bt = s.db.rawQuery("PRAGMA busy_timeout=" + busyTimeoutMs, null);
            try { bt.moveToFirst(); } finally { bt.close(); }
        } catch (Throwable t) {
            s.fail(t);
            if (s.db != null) {
                try { s.db.close(); } catch (Throwable ignored) { }
                s.db = null;
            }
        }
        return s;
    }

    public void close() {
        for (Window w : windows)
            w.close();
        windows.clear();
        if (db != null) {
            try { db.close(); } catch (Throwable ignored) { }
            db = null;
        }
    }

    public ByteBuffer buffer() { return buf; }
    public String message() { return message; }

    public boolean inTransaction() {
        try { return db != null && db.inTransaction(); } catch (Throwable t) { return false; }
    }

    // Stops the read running now, from any thread: it fails with SQLITE_INTERRUPT.
    public void cancel() {
        CancellationSignal s = running;
        if (s != null)
            s.cancel();
    }

    // The engine's own version, "3.22.0".
    public String version() {
        try {
            SQLiteStatement st = db.compileStatement("SELECT sqlite_version()");
            try { return st.simpleQueryForString(); } finally { st.close(); }
        } catch (Throwable t) {
            return "";
        }
    }

    // ---- statements ---------------------------------------------------------------

    // Compiles `sql` and lets it go: status 1 when it does not compile.
    public void check(String sql) {
        clearHeader();
        try {
            SQLiteStatement st = db.compileStatement(sql);
            st.close();
        } catch (Throwable t) {
            fail(t);
        }
    }

    // The result columns' names, without running it (null on failure).
    public String[] columns(String sql) {
        clearHeader();
        try {
            Cursor c = db.rawQuery(sql, null);
            try { return c.getColumnNames(); } finally { c.close(); }
        } catch (Throwable t) {
            fail(t);
            return null;
        }
    }

    // Runs one statement. For KIND_READ and KIND_ROWS the first batch of rows is
    // in buf and, when more are left, a Run comes back to be handed to next()
    // and close(); otherwise null.
    public Run run(int kind, String sql, byte[] binds, int bindsLength) {
        clearHeader();
        if (kind == KIND_READ || kind == KIND_ROWS)
            return query(kind, sql, binds, bindsLength);
        SQLiteStatement st = null;
        try {
            st = db.compileStatement(sql);
            bind(st, binds, bindsLength);
            if (kind == KIND_WRITE || kind == KIND_INSERT) {
                // sqlite3_changes() of this statement is what it answers; the
                // rowid is asked only when an insert inserted something.
                long changed = st.executeUpdateDelete();
                counters(changed, kind == KIND_INSERT && changed > 0);
            } else {
                // DDL, BEGIN / COMMIT, SAVEPOINT, ATTACH, VACUUM: no counter moves.
                st.execute();
            }
        } catch (Throwable t) {
            fail(t);
        } finally {
            if (st != null)
                st.close();
        }
        return null;
    }

    // A statement that reads no rows, compiled once and kept by the C++
    // Statement for every run after: run(kind, statement, ...) re-binds and runs
    // it, release() lets it go. Null (status 1) when it does not compile.
    public SQLiteStatement compile(String sql) {
        clearHeader();
        try {
            return db.compileStatement(sql);
        } catch (Throwable t) {
            fail(t);
            return null;
        }
    }

    public void release(SQLiteStatement st) {
        st.close();
    }

    public void run(int kind, SQLiteStatement st, byte[] binds, int bindsLength) {
        clearHeader();
        try {
            st.clearBindings();
            bind(st, binds, bindsLength);
            if (kind == KIND_WRITE || kind == KIND_INSERT) {
                long changed = st.executeUpdateDelete();
                counters(changed, kind == KIND_INSERT && changed > 0);
            } else {
                st.execute();
            }
        } catch (Throwable t) {
            fail(t);
        }
    }

    // The next batch of a Run that run() handed back.
    public void next(Run r) {
        clearHeader();
        try {
            if (fill(r))
                return;
        } catch (Throwable t) {
            fail(t);
        }
        close(r);
    }

    public void close(Run r) {
        if (r.cursor == null)
            return;
        Window w = r.cursor.window;
        // A fill that failed (a cancel, a broken query) closed the window
        // itself and let go of it: only one the cursor still holds is open.
        if (r.cursor.getWindow() != w)
            w = null;
        r.cursor.closeKeepingWindow();
        r.cursor = null;
        if (running == r.signal)
            running = null;
        if (w != null && windows.size() < 2 && w.bytes == windowBytes)
            windows.add(w);
        else if (w != null)
            w.close();
    }

    // ---- the cursor path ----------------------------------------------------------

    // One query in progress, as the C++ side holds it: its cursor can be
    // replaced underneath (a row too big for the window).
    public static final class Run {
        Cur cursor;
        CancellationSignal signal;
        int kind;
        String sql;
        byte[] binds;
        int bindsLength;
        int delivered;   // rows already handed to C++
    }

    // A SQLiteCursor on a window this connection keeps: the window is not closed
    // with the cursor but handed back for the next query.
    static final class Cur extends SQLiteCursor {
        Window window;

        Cur(SQLiteCursorDriver driver, String table, SQLiteQuery query) {
            super(driver, table, query);
        }

        void lend(Window w) {
            window = w;
            setWindow(w);
        }

        // Closes the cursor and keeps its window open: the cursor lets go of it
        // first (mWindow is the SDK's protected field; the method that would
        // close it is not part of the SDK).
        void closeKeepingWindow() {
            mWindow = null;
            close();
        }
    }

    // A CursorWindow that remembers the size it was made with.
    static final class Window extends CursorWindow {
        final long bytes;

        Window(long bytes) {
            super("dil.sql", bytes);
            this.bytes = bytes;
        }

    }

    private Window takeWindow() {
        while (!windows.isEmpty()) {
            Window w = windows.remove(windows.size() - 1);
            if (w.bytes == windowBytes)
                return w;
            w.close();
        }
        return new Window(windowBytes);
    }

    private Cur open(final String sql, final byte[] binds, final int bindsLength, CancellationSignal sig) {
        final Window w = takeWindow();
        SQLiteDatabase.CursorFactory f = new SQLiteDatabase.CursorFactory() {
            @Override
            public Cursor newCursor(SQLiteDatabase d, SQLiteCursorDriver driver, String table, SQLiteQuery query) {
                bind(query, binds, bindsLength);
                Cur c = new Cur(driver, table, query);
                c.lend(w);
                return c;
            }
        };
        try {
            return (Cur) db.rawQueryWithFactory(f, sql, null, null, sig);
        } catch (RuntimeException e) {
            windows.add(w);
            throw e;
        }
    }

    private Run query(int kind, String sql, byte[] binds, int bindsLength) {
        Run r = new Run();
        r.kind = kind;
        r.sql = sql;
        r.binds = binds;
        r.bindsLength = bindsLength;
        r.signal = new CancellationSignal();
        running = r.signal;
        try {
            r.cursor = open(sql, binds, bindsLength, r.signal);
            buf.putInt(16, r.cursor.getColumnCount());
            if (fill(r))
                return r;
        } catch (Throwable t) {
            fail(t);
        }
        close(r);
        return null;
    }

    // Packs rows from where the cursor is into buf; true when rows are left after
    // them (the Run is kept), false at the end.
    private boolean fill(Run r) {
        int at = HEADER;
        int rows = 0;
        buf.putInt(16, r.cursor.getColumnCount());   // every batch says, not only the first
        for (;;) {
            Cur c = r.cursor;
            final int cols = c.getColumnCount();
            boolean moved;
            try {
                moved = c.moveToNext();
            } catch (SQLiteBlobTooBigException big) {
                // A row bigger than the window: a bigger one, and the query
                // again, from the row it had reached.
                if (windowBytes >= 256L * 1024 * 1024)
                    throw big;
                windowBytes *= 4;
                reopen(r);
                continue;
            }
            if (!moved) {
                buf.putInt(8, rows);
                buf.putInt(12, 0);
                return false;
            }
            int end = packRow(c, cols, at);
            if (end < 0) {
                if (rows > 0) {
                    c.moveToPrevious();
                    buf.putInt(8, rows);
                    buf.putInt(12, 1);
                    return true;
                }
                // One row bigger than the whole buffer: a buffer that holds it.
                ByteBuffer bigger = ByteBuffer.allocateDirect(Math.max(buf.capacity() * 2, HEADER - end))
                                              .order(ByteOrder.nativeOrder());
                for (int i = 0; i < HEADER; i += 4)
                    bigger.putInt(i, buf.getInt(i));
                // Said in the old buffer, the one the C++ side still reads.
                buf.putInt(20, 1);
                buf = bigger;
                end = packRow(c, cols, at);
            }
            at = end;
            ++rows;
            ++r.delivered;
        }
    }

    // The query again on a window of the new size, moved to just before the
    // first row not yet handed over.
    private void reopen(Run r) {
        Cur old = r.cursor;
        r.cursor = null;
        if (old != null) {
            // The failed fill may have closed the window already (see close()).
            Window w = old.getWindow() == old.window ? old.window : null;
            old.closeKeepingWindow();
            if (w != null)
                w.close();
        }
        r.cursor = open(r.sql, r.binds, r.bindsLength, r.signal);
        if (r.delivered > 0)
            r.cursor.moveToPosition(r.delivered - 1);
    }

    // The bytes of one row at `at`; the end offset, or -(bytes needed) when it
    // does not fit.
    private int packRow(Cur c, int cols, int at) {
        int need = 0;
        for (int i = 0; i < cols; ++i) {
            switch (c.getType(i)) {
                case Cursor.FIELD_TYPE_INTEGER:
                case Cursor.FIELD_TYPE_FLOAT:
                    need += 9;
                    break;
                case Cursor.FIELD_TYPE_STRING:
                case Cursor.FIELD_TYPE_BLOB:
                    need += 5 + c.getBlob(i).length;
                    break;
                default:
                    need += 1;
            }
        }
        if (at + need > buf.capacity())
            return -need;
        for (int i = 0; i < cols; ++i) {
            switch (c.getType(i)) {
                case Cursor.FIELD_TYPE_INTEGER:
                    buf.put(at, (byte) 1);
                    buf.putLong(at + 1, c.getLong(i));
                    at += 9;
                    break;
                case Cursor.FIELD_TYPE_FLOAT:
                    buf.put(at, (byte) 2);
                    buf.putDouble(at + 1, c.getDouble(i));
                    at += 9;
                    break;
                case Cursor.FIELD_TYPE_STRING: {
                    // The window holds the text as SQLite's UTF-8 with a NUL after it.
                    byte[] b = c.getBlob(i);
                    int n = b.length > 0 ? b.length - 1 : 0;
                    buf.put(at, (byte) 3);
                    buf.putInt(at + 1, n);
                    putBytes(at + 5, b, n);
                    at += 5 + n;
                    break;
                }
                case Cursor.FIELD_TYPE_BLOB: {
                    byte[] b = c.getBlob(i);
                    buf.put(at, (byte) 4);
                    buf.putInt(at + 1, b.length);
                    putBytes(at + 5, b, b.length);
                    at += 5 + b.length;
                    break;
                }
                default:
                    buf.put(at, (byte) 0);
                    at += 1;
            }
        }
        return at;
    }

    private void putBytes(int at, byte[] b, int n) {
        ByteBuffer d = buf.duplicate();
        d.position(at);
        d.put(b, 0, n);
    }

    // ---- binding ------------------------------------------------------------------

    private static void bind(SQLiteProgram p, byte[] binds, int length) {
        if (binds == null)
            return;
        ByteBuffer b = ByteBuffer.wrap(binds, 0, length).order(ByteOrder.LITTLE_ENDIAN);
        int index = 1;
        while (b.hasRemaining()) {
            byte tag = b.get();
            switch (tag) {
                case 1: p.bindLong(index, b.getLong()); break;
                case 2: p.bindDouble(index, b.getDouble()); break;
                case 3: {
                    int n = b.getInt();
                    p.bindString(index, new String(binds, b.position(), n, StandardCharsets.UTF_8));
                    b.position(b.position() + n);
                    break;
                }
                case 4: {
                    int n = b.getInt();
                    byte[] v = new byte[n];
                    b.get(v);
                    p.bindBlob(index, v);
                    break;
                }
                default: p.bindNull(index);
            }
            ++index;
        }
    }

    // ---- the answer -----------------------------------------------------------------

    private void clearHeader() {
        for (int i = 0; i < HEADER; i += 4)
            buf.putInt(i, 0);
    }

    // changes(), total_changes(), last_insert_rowid() -- after a statement that
    // may have changed them, on the one connection that ran it.
    private void counters(long changed, boolean rowid) {
        buf.putLong(24, changed);
        buf.putLong(32, qTotal.simpleQueryForLong());
        buf.putInt(48, 1);
        if (rowid) {
            buf.putLong(40, qRowid.simpleQueryForLong());
            buf.putInt(52, 1);
        }
    }

    // Android words a failure "<SQLite's message> (code <extended> <NAME>)", and
    // sometimes ": , while compiling: <sql>" after it: SQLite's message and its
    // primary code are taken back out of that.
    private void fail(Throwable t) {
        String m = t.getMessage() != null ? t.getMessage() : t.toString();
        int code = 1;
        int at = m.indexOf(" (code ");
        if (at >= 0) {
            int p = at + 7, n = 0;
            boolean digits = false;
            while (p < m.length() && Character.isDigit(m.charAt(p))) {
                n = n * 10 + (m.charAt(p) - '0');
                ++p;
                digits = true;
            }
            if (digits)
                code = n & 0xFF;
            m = m.substring(0, at);
        } else if (t instanceof OperationCanceledException) {
            code = 9;     // SQLITE_INTERRUPT
            m = "interrupted";
        } else if (t instanceof IllegalArgumentException) {
            code = 25;    // SQLITE_RANGE: Android's own check of a bind index
        } else if (!(t instanceof SQLiteException)) {
            code = 21;    // SQLITE_MISUSE: something that is not SQLite's at all
        } else {
            // A message Android wrote itself, with no code in it ("Cannot open
            // database ..."): the exception's class says which.
            code = codeOf(t);
        }
        message = m;
        buf.putInt(0, 1);
        buf.putInt(4, code);
    }

    // SQLite's primary code for each of Android's SQLiteException classes.
    private static int codeOf(Throwable t) {
        if (t instanceof android.database.sqlite.SQLiteCantOpenDatabaseException) return 14;
        if (t instanceof android.database.sqlite.SQLiteConstraintException) return 19;
        if (t instanceof android.database.sqlite.SQLiteDatabaseLockedException) return 5;
        if (t instanceof android.database.sqlite.SQLiteTableLockedException) return 6;
        if (t instanceof android.database.sqlite.SQLiteReadOnlyDatabaseException) return 8;
        if (t instanceof android.database.sqlite.SQLiteDiskIOException) return 10;
        if (t instanceof android.database.sqlite.SQLiteDatabaseCorruptException) return 11;
        if (t instanceof android.database.sqlite.SQLiteFullException) return 13;
        if (t instanceof android.database.sqlite.SQLiteAbortException) return 4;
        if (t instanceof android.database.sqlite.SQLiteAccessPermException) return 3;
        if (t instanceof SQLiteBlobTooBigException) return 18;
        if (t instanceof android.database.sqlite.SQLiteDatatypeMismatchException) return 20;
        if (t instanceof android.database.sqlite.SQLiteOutOfMemoryException) return 7;
        if (t instanceof android.database.sqlite.SQLiteMisuseException) return 21;
        if (t instanceof android.database.sqlite.SQLiteBindOrColumnIndexOutOfRangeException) return 25;
        return 1;
    }
}
