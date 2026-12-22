// DIL platform support: the activity-result bridge (an app F5).
//
// Android hands a picked file, a created document or a taken photo back to
// whoever called startActivityForResult() -- an Activity. A NativeActivity
// cannot receive that (onActivityResult is Java and it has none of its own),
// so this small, invisible Activity does it: native code starts it with a
// request, it starts the system's picker / document creator / camera, and
// when that answers it copies the data where native code asked (on a worker
// thread: a backup can be large), reports, and finishes.
//
// Like DilFileProvider, it is a real class in the APK's classes.dex, not bytes
// loaded at run time: the system has to be able to recreate it from the
// manifest. That is also why it survives Android killing the app while the
// picker is up -- the recreated activity finds no native code waiting (the
// library is not loaded in a fresh process; sNativeReady says so), drops the
// result and finishes, instead of crashing the way a headless Fragment
// restored by class name would. dil/CMakeLists.txt's RESULT_ACTIVITY option
// compiles it; the app declares it in its own AndroidManifest.xml:
//
//   <activity android:name="dil.DilResultActivity"
//             android:exported="false"
//             android:theme="@android:style/Theme.Translucent.NoTitleBar"
//             android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|keyboard|uiMode|density|fontScale|locale|layoutDirection"/>
//
// The native half is dil/support/dil_android_result.cpp.
package dil;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;

public final class DilResultActivity extends Activity {

    // What native code asks for.
    static final int KIND_OPEN    = 1;   // ACTION_OPEN_DOCUMENT, copied to `path`
    static final int KIND_CREATE  = 2;   // ACTION_CREATE_DOCUMENT, `path` copied into it
    static final int KIND_CAPTURE = 3;   // ACTION_IMAGE_CAPTURE into `uri` (a FileProvider one)
    static final int KIND_TREE    = 4;   // ACTION_OPEN_DOCUMENT_TREE, the tree copied into `path`;
                                         // `mimes` names what to skip
    static final int KIND_OPEN_MANY = 5; // ACTION_OPEN_DOCUMENT, several, each copied into the cache;
                                         // the paths and the names reported one a line

    // Set by native code when it registers nativeResult(). False in a process
    // Android recreated around this activity: nothing there is waiting.
    static volatile boolean sNativeReady;

    // The outcome of request `id`: ok, the local path the data is at, the name
    // the provider shows for it, and why it failed ("" for a plain cancel).
    static native void nativeResult(int id, boolean ok, String path, String name, String error);

    private static final String EXTRA_ID    = "dil.result.id";
    private static final String EXTRA_KIND  = "dil.result.kind";
    private static final String EXTRA_PATH  = "dil.result.path";
    private static final String EXTRA_NAME  = "dil.result.name";
    private static final String EXTRA_MIMES = "dil.result.mimes";
    private static final String EXTRA_URI   = "dil.result.uri";
    private static final String KEY_STARTED = "dil.result.started";

    private int      mId;
    private int      mKind;
    private String   mPath;
    private String   mName;
    private boolean  mStarted;
    private String[] mSkip;

    // ---- what native code calls ---------------------------------------------

    public static void start(final Activity activity, final int id, final int kind, final String path,
                             final String name, final String[] mimes, final String uri) {
        activity.runOnUiThread(new Runnable() {
            public void run() {
                final Intent i = new Intent(activity, DilResultActivity.class);
                i.putExtra(EXTRA_ID, id);
                i.putExtra(EXTRA_KIND, kind);
                i.putExtra(EXTRA_PATH, path);
                i.putExtra(EXTRA_NAME, name);
                i.putExtra(EXTRA_MIMES, mimes);
                i.putExtra(EXTRA_URI, uri);
                try {
                    activity.startActivity(i);
                } catch (RuntimeException e) {
                    report(id, false, "", "", "the result activity is not declared: " + e);
                }
            }
        });
    }

    // ---- the activity ---------------------------------------------------------

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        final Intent in = getIntent();
        mId   = in.getIntExtra(EXTRA_ID, 0);
        mKind = in.getIntExtra(EXTRA_KIND, 0);
        mPath = in.getStringExtra(EXTRA_PATH);
        mName = in.getStringExtra(EXTRA_NAME);
        mStarted = saved != null && saved.getBoolean(KEY_STARTED, false);
        mSkip    = in.getStringArrayExtra(EXTRA_MIMES);

        // Recreated after the process died: whoever asked is gone.
        if (!sNativeReady) {
            finish();
            return;
        }
        if (mStarted)
            return;   // the picker is still up; its answer comes to onActivityResult

        final Intent ask;
        switch (mKind) {
        case KIND_OPEN:
        case KIND_OPEN_MANY: {
            ask = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            ask.addCategory(Intent.CATEGORY_OPENABLE);
            if (mKind == KIND_OPEN_MANY)
                ask.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            final String[] mimes = in.getStringArrayExtra(EXTRA_MIMES);
            if (mimes != null && mimes.length == 1) {
                ask.setType(mimes[0]);
            } else {
                ask.setType("*/*");
                if (mimes != null && mimes.length > 1)
                    ask.putExtra(Intent.EXTRA_MIME_TYPES, mimes);
            }
            break;
        }
        case KIND_CREATE: {
            ask = new Intent(Intent.ACTION_CREATE_DOCUMENT);
            ask.addCategory(Intent.CATEGORY_OPENABLE);
            final String[] mimes = in.getStringArrayExtra(EXTRA_MIMES);
            ask.setType(mimes != null && mimes.length > 0 ? mimes[0] : "application/octet-stream");
            if (mName != null && !mName.isEmpty())
                ask.putExtra(Intent.EXTRA_TITLE, mName);
            break;
        }
        case KIND_TREE:
            ask = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
            break;
        case KIND_CAPTURE: {
            ask = new Intent("android.media.action.IMAGE_CAPTURE");
            final Uri out = Uri.parse(in.getStringExtra(EXTRA_URI));
            // The file has to exist for DilFileProvider to hand it out.
            final File f = new File(mPath);
            try {
                final File dir = f.getParentFile();
                if (dir != null)
                    dir.mkdirs();
                if (!f.exists())
                    f.createNewFile();
            } catch (IOException e) {
                done(false, "", "", "cannot create " + mPath + ": " + e.getMessage());
                return;
            }
            ask.putExtra("output", out);
            ask.setClipData(ClipData.newRawUri("", out));
            ask.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            break;
        }
        default:
            done(false, "", "", "unknown request " + mKind);
            return;
        }

        try {
            startActivityForResult(ask, 1);
            mStarted = true;
        } catch (ActivityNotFoundException e) {
            done(false, "", "", "nothing on this device can do that");
        } catch (SecurityException e) {
            done(false, "", "", e.getMessage() == null ? "not allowed" : e.getMessage());
        }
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putBoolean(KEY_STARTED, mStarted);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (!sNativeReady) {
            finish();
            return;
        }
        if (result != RESULT_OK) {
            if (mKind == KIND_CAPTURE)
                new File(mPath).delete();   // the empty file made for the camera
            done(false, "", "", "");
            return;
        }
        if (mKind == KIND_CAPTURE) {
            final File f = new File(mPath);
            if (f.length() > 0)
                done(true, mPath, f.getName(), "");
            else
                done(false, "", "", "the camera saved nothing");
            return;
        }
        if (mKind == KIND_OPEN_MANY) {
            copyMany(data);
            return;
        }
        final Uri uri = data == null ? null : data.getData();
        if (uri == null) {
            done(false, "", "", "no document came back");
            return;
        }
        if (mKind == KIND_TREE) {
            copyTree(uri);
            return;
        }

        // Copied off the UI thread; the activity goes at once, the copy
        // reports when it is done.
        final ContentResolver cr   = getContentResolver();
        final String          name = displayName(cr, uri);
        final int             kind = mKind;
        final int             id   = mId;
        // No destination given: a copy in the cache, under the name the
        // provider shows (made safe for a file name).
        final String path = (kind == KIND_OPEN && (mPath == null || mPath.isEmpty()))
            ? new File(new File(getCacheDir(), "dil-picked"),
                       name.isEmpty() ? "picked" : name.replaceAll("[/\\\\:*?\"<>|]", "_")).getPath()
            : mPath;
        new Thread(new Runnable() {
            public void run() {
                // The first stream is opened before the second's constructor can
                // throw, so it is closed on that path too (copy() closes both).
                InputStream in = null;
                try {
                    if (kind == KIND_OPEN) {
                        final File dest = new File(path);
                        final File dir  = dest.getParentFile();
                        if (dir != null)
                            dir.mkdirs();
                        in = cr.openInputStream(uri);
                        copy(in, new FileOutputStream(dest));
                        in = null;
                        report(id, true, path, name, "");
                    } else {
                        in = new FileInputStream(path);
                        copy(in, cr.openOutputStream(uri, "wt"));
                        in = null;
                        report(id, true, uri.toString(), name, "");
                    }
                } catch (IOException | RuntimeException e) {
                    report(id, false, "", name, e.getMessage() == null ? e.toString() : e.getMessage());
                } finally {
                    if (in != null) {
                        try { in.close(); } catch (IOException e) { }
                    }
                }
            }
        }, "dil-result-copy").start();
        finish();
    }

    // ---- several files ----------------------------------------------------------

    // Every document picked (ClipData; one alone may come as getData()),
    // copied into the cache's dil-picked-many folder -- emptied first, so a
    // pick does not pile up on the last one's -- under its provider name, made
    // safe for a file name and unique among them ("a.txt", "a (2).txt"). On a
    // worker; the activity goes at once.
    private void copyMany(final Intent data) {
        final java.util.ArrayList<Uri> uris = new java.util.ArrayList<Uri>();
        if (data != null) {
            final ClipData clip = data.getClipData();
            if (clip != null) {
                for (int i = 0; i < clip.getItemCount(); ++i)
                    if (clip.getItemAt(i).getUri() != null)
                        uris.add(clip.getItemAt(i).getUri());
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        if (uris.isEmpty()) {
            done(false, "", "", "no document came back");
            return;
        }
        final ContentResolver cr  = getContentResolver();
        final int             id  = mId;
        final File            dir = new File(getCacheDir(), "dil-picked-many");
        new Thread(new Runnable() {
            public void run() {
                final StringBuilder paths = new StringBuilder();
                final StringBuilder names = new StringBuilder();
                final Set<String>   taken = new HashSet<String>();
                String name = "";
                try {
                    deleteAll(dir);
                    dir.mkdirs();
                    for (Uri uri : uris) {
                        name = displayName(cr, uri);
                        String safe = name.isEmpty() ? "picked" : name.replaceAll("[/\\\\:*?\"<>|\\r\\n]", "_");
                        if (taken.contains(safe.toLowerCase(java.util.Locale.ROOT))) {
                            final int dot  = safe.lastIndexOf('.');
                            final String stem = dot > 0 ? safe.substring(0, dot) : safe;
                            final String ext  = dot > 0 ? safe.substring(dot) : "";
                            int n = 2;
                            while (taken.contains((stem + " (" + n + ")" + ext).toLowerCase(java.util.Locale.ROOT)))
                                ++n;
                            safe = stem + " (" + n + ")" + ext;
                        }
                        taken.add(safe.toLowerCase(java.util.Locale.ROOT));
                        final File dest = new File(dir, safe);
                        // Opened first, and closed by hand if the output
                        // cannot be made (copy() closes both otherwise).
                        final InputStream in = cr.openInputStream(uri);
                        final OutputStream out;
                        try {
                            out = new FileOutputStream(dest);
                        } catch (IOException | RuntimeException e) {
                            if (in != null) {
                                try { in.close(); } catch (IOException c) { }
                            }
                            throw e;
                        }
                        copy(in, out);
                        if (paths.length() > 0) {
                            paths.append('\n');
                            names.append('\n');
                        }
                        paths.append(dest.getPath());
                        names.append(name.replace('\n', ' '));
                    }
                    report(id, true, paths.toString(), names.toString(), "");
                } catch (IOException | RuntimeException e) {
                    report(id, false, "", name, e.getMessage() == null ? e.toString() : e.getMessage());
                }
            }
        }, "dil-result-many").start();
        finish();
    }

    // ---- a folder, whole -------------------------------------------------------

    // The tree under `tree` copied into mPath (or a folder in the cache), on
    // a worker; the activity goes at once.
    private void copyTree(final Uri tree) {
        final ContentResolver cr   = getContentResolver();
        final int             id   = mId;
        final File            dest = (mPath == null || mPath.isEmpty())
            ? new File(getCacheDir(), "dil-picked-tree") : new File(mPath);
        final Set<String> skip = new HashSet<String>();
        if (mSkip != null)
            skip.addAll(Arrays.asList(mSkip));
        new Thread(new Runnable() {
            public void run() {
                String name = "";
                try {
                    final String root = DocumentsContract.getTreeDocumentId(tree);
                    name = documentName(cr, DocumentsContract.buildDocumentUriUsingTree(tree, root));
                    deleteAll(dest);
                    dest.mkdirs();
                    copyChildren(cr, tree, root, dest, skip, 0);
                    report(id, true, dest.getPath(), name, "");
                } catch (IOException | RuntimeException e) {
                    report(id, false, "", name, e.getMessage() == null ? e.toString() : e.getMessage());
                }
            }
        }, "dil-result-tree").start();
        finish();
    }

    private static void copyChildren(ContentResolver cr, Uri tree, String parentId, File dir, Set<String> skip,
                                     int depth) throws IOException {
        if (depth > 64)
            throw new IOException("the folder is nested too deeply");
        final Uri kids = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        Cursor c = null;
        try {
            c = cr.query(kids, new String[] {
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE }, null, null, null);
            if (c == null)
                throw new IOException("the provider would not list the folder");
            while (c.moveToNext()) {
                final String docId = c.getString(0);
                final String name  = c.getString(1);
                final String mime  = c.getString(2);
                if (name == null || name.isEmpty() || name.equals(".") || name.equals("..") ||
                    name.indexOf('/') >= 0 || skip.contains(name))
                    continue;
                final File out = new File(dir, name);
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    out.mkdirs();
                    copyChildren(cr, tree, docId, out, skip, depth + 1);
                } else {
                    final InputStream in = cr.openInputStream(DocumentsContract.buildDocumentUriUsingTree(tree, docId));
                    copy(in, new FileOutputStream(out));
                }
            }
        } finally {
            if (c != null)
                c.close();
        }
    }

    private static String documentName(ContentResolver cr, Uri doc) {
        Cursor c = null;
        try {
            c = cr.query(doc, new String[] { DocumentsContract.Document.COLUMN_DISPLAY_NAME }, null, null, null);
            if (c != null && c.moveToFirst() && !c.isNull(0))
                return c.getString(0);
        } catch (RuntimeException e) {
            // No name: the caller does without.
        } finally {
            if (c != null)
                c.close();
        }
        return "";
    }

    private static void deleteAll(File f) {
        final File[] kids = f.listFiles();
        if (kids != null)
            for (File k : kids)
                deleteAll(k);
        f.delete();
    }

    private void done(boolean ok, String path, String name, String error) {
        report(mId, ok, path, name, error);
        finish();
    }

    private static void report(int id, boolean ok, String path, String name, String error) {
        if (!sNativeReady)
            return;
        try {
            nativeResult(id, ok, path == null ? "" : path, name == null ? "" : name, error == null ? "" : error);
        } catch (UnsatisfiedLinkError e) {
            // No native side in this process: nothing to tell.
        }
    }

    private static String displayName(ContentResolver cr, Uri uri) {
        Cursor c = null;
        try {
            c = cr.query(uri, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null);
            if (c != null && c.moveToFirst() && !c.isNull(0))
                return c.getString(0);
        } catch (RuntimeException e) {
            // A provider that will not say: the last path segment will do.
        } finally {
            if (c != null)
                c.close();
        }
        final String last = uri.getLastPathSegment();
        return last == null ? "" : last;
    }

    private static void copy(InputStream in, OutputStream out) throws IOException {
        if (in == null || out == null)
            throw new IOException("the provider gave no stream");
        try {
            final byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) > 0)
                out.write(buf, 0, n);
            out.flush();
        } finally {
            try { in.close(); } catch (IOException e) { }
            try { out.close(); } catch (IOException e) { }
        }
    }
}
