// Links and shares into the app: a trampoline with no UI.
//
// A NativeActivity is never handed a new intent -- onNewIntent does not reach
// native code -- so what other apps send comes here instead, declared by
// dil_app(... LINKS / SHARE_IN) in gen/dil_inbound_manifest.xml. A link is
// queued as it is; a share's text is queued as text and its files are copied
// into the cache first (the read grant is this activity's, and ends with it).
// Then the app is brought up as its launcher icon would bring it up, and the
// native side (dil_inbound_android.cpp) drains the queue each time it comes
// to the front.
package dil;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Parcelable;
import android.provider.OpenableColumns;
import android.util.Log;
import android.webkit.MimeTypeMap;

import org.json.JSONArray;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;

public final class DilInbound extends Activity {
    static final String TAG = "dil";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        final Intent i = getIntent();
        if (i == null || state != null) {
            open();
            return;
        }
        final String a = i.getAction();
        if (Intent.ACTION_VIEW.equals(a)) {
            Uri d = i.getData();
            if (d != null)
                queue(this, new String[] { "L", d.toString() });
            open();
            return;
        }
        if (Intent.ACTION_SEND.equals(a) || Intent.ACTION_SEND_MULTIPLE.equals(a)) {
            // Off the main thread: a video can take a while to copy.
            new Thread(new Runnable() {
                public void run() {
                    try {
                        queue(DilInbound.this, share(i));
                    } catch (Throwable t) {
                        Log.e(TAG, "inbound: share", t);
                    }
                    runOnUiThread(new Runnable() {
                        public void run() { open(); }
                    });
                }
            }, "dil-share-in").start();
            return;
        }
        open();
    }

    void open() {
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
            startActivity(launch);
        }
        finish();
    }

    // "S", text, subject, then path and MIME type per file.
    String[] share(Intent i) {
        ArrayList<String> r = new ArrayList<String>();
        r.add("S");
        CharSequence text = i.getCharSequenceExtra(Intent.EXTRA_TEXT);
        String subject = i.getStringExtra(Intent.EXTRA_SUBJECT);
        r.add(text == null ? "" : text.toString());
        r.add(subject == null ? "" : subject);

        ArrayList<Uri> uris = new ArrayList<Uri>();
        if (Intent.ACTION_SEND_MULTIPLE.equals(i.getAction())) {
            ArrayList<Parcelable> l = i.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (l != null)
                for (Parcelable p : l)
                    if (p instanceof Uri) uris.add((Uri) p);
        } else {
            Parcelable p = i.getParcelableExtra(Intent.EXTRA_STREAM);
            if (p instanceof Uri) uris.add((Uri) p);
        }
        if (uris.isEmpty() && i.getClipData() != null && text == null)
            for (int k = 0; k < i.getClipData().getItemCount(); ++k) {
                Uri u = i.getClipData().getItemAt(k).getUri();
                if (u != null) uris.add(u);
            }

        File dir = new File(getCacheDir(), "dil_shared/" + System.currentTimeMillis());
        dir.mkdirs();
        ContentResolver cr = getContentResolver();
        int n = 0;
        for (Uri u : uris) {
            String mime = cr.getType(u);
            if (mime == null) mime = i.getType();
            if (mime == null || mime.endsWith("*")) {
                String ext = MimeTypeMap.getFileExtensionFromUrl(u.toString());
                String m = ext == null ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
                if (m != null) mime = m;
            }
            if (mime == null) mime = "application/octet-stream";
            String name = displayName(cr, u);
            if (name == null || name.isEmpty()) {
                String ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime);
                name = "shared" + (n + 1) + (ext == null ? "" : "." + ext);
            }
            name = name.replace('/', '_').replace('\\', '_').replace('\0', '_');
            File f = new File(dir, name);
            if (f.exists()) f = new File(dir, (n + 1) + "_" + name);
            if (copy(cr, u, f)) {
                r.add(f.getAbsolutePath());
                r.add(mime);
                ++n;
            }
        }
        return r.toArray(new String[0]);
    }

    static String displayName(ContentResolver cr, Uri u) {
        if ("file".equals(u.getScheme())) return u.getLastPathSegment();
        Cursor c = null;
        try {
            c = cr.query(u, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null);
            if (c != null && c.moveToFirst() && !c.isNull(0)) return c.getString(0);
        } catch (Throwable t) {
            // a provider that will not say
        } finally {
            if (c != null) c.close();
        }
        return u.getLastPathSegment();
    }

    static boolean copy(ContentResolver cr, Uri u, File to) {
        InputStream in = null;
        OutputStream out = null;
        try {
            in = cr.openInputStream(u);
            if (in == null) return false;
            out = new FileOutputStream(to);
            byte[] buf = new byte[65536];
            for (int k; (k = in.read(buf)) > 0;) out.write(buf, 0, k);
            return true;
        } catch (Throwable t) {
            Log.e(TAG, "inbound: copying " + u, t);
            to.delete();
            return false;
        } finally {
            try { if (in != null) in.close(); } catch (Throwable t) { }
            try { if (out != null) out.close(); } catch (Throwable t) { }
        }
    }

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences("dil_inbound", Context.MODE_PRIVATE);
    }

    static synchronized void queue(Context c, String[] record) {
        try {
            SharedPreferences p = prefs(c);
            JSONArray q = new JSONArray(p.getString("q", "[]"));
            JSONArray r = new JSONArray();
            for (String s : record) r.put(s);
            q.put(r);
            // commit, not apply: the activity it brings up reads it at once.
            p.edit().putString("q", q.toString()).commit();
        } catch (Throwable t) {
            Log.e(TAG, "inbound: queue", t);
        }
    }

    // Every record not yet taken, each as its length then its fields; the queue
    // is emptied. Called by the native side.
    public static synchronized String[] take(Context c) {
        try {
            SharedPreferences p = prefs(c);
            String s = p.getString("q", null);
            if (s == null) return new String[0];
            p.edit().remove("q").commit();
            JSONArray q = new JSONArray(s);
            ArrayList<String> out = new ArrayList<String>();
            for (int k = 0; k < q.length(); ++k) {
                JSONArray r = q.getJSONArray(k);
                out.add(Integer.toString(r.length()));
                for (int j = 0; j < r.length(); ++j) out.add(r.getString(j));
            }
            return out.toArray(new String[0]);
        } catch (Throwable t) {
            Log.e(TAG, "inbound: take", t);
            return new String[0];
        }
    }
}
