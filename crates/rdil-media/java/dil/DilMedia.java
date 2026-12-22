// dil::media's Java half (dil/media/dil_media.h): MediaStore.
//
// A dex of its own, embedded in libmain.so by dil_app(... MEDIA_LIBRARY) and
// loaded through dil::android::dex_class(), so an app that does not ask carries
// none of it. Called from dil_media_android.cpp on any thread -- the frame
// thread, a worker, DIL's decode workers. Lists come back packed into a byte[]
// (big-endian, DataOutputStream's order) so ten thousand rows are one JNI
// crossing, not ten thousand objects.
//
// Item, packed: i64 id, u8 kind (0 image, 1 video), i64 size, i64 taken_ms,
// i64 modified_ms, i32 width, i32 height, i32 orientation, i64 duration_ms,
// i64 generation, u8 trashed, i64 expires_ms, then name, folder, path, mime,
// each as i32 length and UTF-8 bytes. The list: i32 count, then the items.
//
// Album, packed: folder, name (as above), i32 count, i32 videos, i64 cover_id,
// u8 cover_kind, i64 cover_modified_ms, i64 latest_ms, i64 bytes.
package dil;

import android.Manifest;
import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.media.MediaScannerConnection;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.Settings;
import android.util.Log;
import android.util.Size;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.Set;

public final class DilMedia {
    static final String TAG = "dil";

    private DilMedia() {}

    private static final ThreadLocal<String> sError = new ThreadLocal<String>();

    // Why the last call on this thread failed; "" when it did not.
    public static String lastError() {
        String e = sError.get();
        sError.set(null);
        return e == null ? "" : e;
    }

    static void fail(String why) {
        if (sError.get() == null) sError.set(why);
    }

    static void fail(Throwable t) {
        String m = t.getMessage();
        fail(t.getClass().getSimpleName() + (m != null ? ": " + m : ""));
    }

    //-------------------------------------------------------------------------
    // Access
    //-------------------------------------------------------------------------

    static boolean granted(Context c, String p) {
        return c.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED;
    }

    // 0 none, 1 read, 2 all.
    public static int access(Context c) {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                if (Environment.isExternalStorageManager()) return 2;
                if (Build.VERSION.SDK_INT >= 33)
                    return granted(c, "android.permission.READ_MEDIA_IMAGES")
                        || granted(c, "android.permission.READ_MEDIA_VIDEO") ? 1 : 0;
                return granted(c, Manifest.permission.READ_EXTERNAL_STORAGE) ? 1 : 0;
            }
            if (!granted(c, Manifest.permission.READ_EXTERNAL_STORAGE)) return 0;
            return granted(c, Manifest.permission.WRITE_EXTERNAL_STORAGE) ? 2 : 1;
        } catch (Throwable t) {
            fail(t);
            return 0;
        }
    }

    public static boolean requestAccess(Context c) {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                Intent i = new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                      Uri.parse("package:" + c.getPackageName()));
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                try {
                    c.startActivity(i);
                } catch (Throwable t) {
                    Intent all = new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION);
                    all.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                    c.startActivity(all);
                }
                return true;
            }
            if (c instanceof Activity) {
                ((Activity) c).requestPermissions(new String[] { Manifest.permission.READ_EXTERNAL_STORAGE,
                                                                 Manifest.permission.WRITE_EXTERNAL_STORAGE },
                                                  0x4d45);
                return true;
            }
            fail("no activity to ask from");
            return false;
        } catch (Throwable t) {
            fail(t);
            return false;
        }
    }

    //-------------------------------------------------------------------------
    // Reading
    //-------------------------------------------------------------------------

    static Uri files() {
        return MediaStore.Files.getContentUri("external");
    }

    static Uri itemUri(int kind, long id) {
        Uri base = kind == 1 ? MediaStore.Video.Media.EXTERNAL_CONTENT_URI
                             : MediaStore.Images.Media.EXTERNAL_CONTENT_URI;
        return ContentUris.withAppendedId(base, id);
    }

    public static String uri(int kind, long id) {
        return itemUri(kind, id).toString();
    }

    static String root() {
        String r = Environment.getExternalStorageDirectory().getAbsolutePath();
        return r.endsWith("/") ? r : r + "/";
    }

    // The folder relative to the volume, from the absolute path: before
    // Android 10, which has no RELATIVE_PATH.
    static String folderOf(String data) {
        if (data == null) return "";
        int slash = data.lastIndexOf('/');
        String dir = slash >= 0 ? data.substring(0, slash + 1) : "";
        String r = root();
        if (dir.startsWith(r)) return dir.substring(r.length());
        // Another volume: /storage/XXXX-XXXX/rest
        if (dir.startsWith("/storage/")) {
            int s = dir.indexOf('/', 9);
            if (s > 0) return dir.substring(s + 1);
        }
        return dir;
    }

    static final class Cols {
        int id, type, name, rel, data, mime, size, taken, modified, width, height, orient, duration, gen,
            trashed, expires;
    }

    static String[] projection() {
        ArrayList<String> p = new ArrayList<String>();
        p.add(MediaStore.Files.FileColumns._ID);
        p.add(MediaStore.Files.FileColumns.MEDIA_TYPE);
        p.add(MediaStore.MediaColumns.DISPLAY_NAME);
        p.add(MediaStore.MediaColumns.DATA);
        p.add(MediaStore.MediaColumns.MIME_TYPE);
        p.add(MediaStore.MediaColumns.SIZE);
        p.add("datetaken");
        p.add(MediaStore.MediaColumns.DATE_MODIFIED);
        p.add(MediaStore.MediaColumns.WIDTH);
        p.add(MediaStore.MediaColumns.HEIGHT);
        p.add("orientation");
        p.add("duration");
        if (Build.VERSION.SDK_INT >= 29) {
            p.add(MediaStore.MediaColumns.RELATIVE_PATH);
            p.add(MediaStore.MediaColumns.DATE_EXPIRES);
        }
        if (Build.VERSION.SDK_INT >= 30) {
            p.add(MediaStore.MediaColumns.GENERATION_MODIFIED);
            p.add(MediaStore.MediaColumns.IS_TRASHED);
        }
        return p.toArray(new String[0]);
    }

    static Cols cols(Cursor q) {
        Cols c = new Cols();
        c.id = q.getColumnIndex(MediaStore.Files.FileColumns._ID);
        c.type = q.getColumnIndex(MediaStore.Files.FileColumns.MEDIA_TYPE);
        c.name = q.getColumnIndex(MediaStore.MediaColumns.DISPLAY_NAME);
        c.data = q.getColumnIndex(MediaStore.MediaColumns.DATA);
        c.mime = q.getColumnIndex(MediaStore.MediaColumns.MIME_TYPE);
        c.size = q.getColumnIndex(MediaStore.MediaColumns.SIZE);
        c.taken = q.getColumnIndex("datetaken");
        c.modified = q.getColumnIndex(MediaStore.MediaColumns.DATE_MODIFIED);
        c.width = q.getColumnIndex(MediaStore.MediaColumns.WIDTH);
        c.height = q.getColumnIndex(MediaStore.MediaColumns.HEIGHT);
        c.orient = q.getColumnIndex("orientation");
        c.duration = q.getColumnIndex("duration");
        c.rel = q.getColumnIndex("relative_path");
        c.expires = q.getColumnIndex("date_expires");
        c.gen = q.getColumnIndex("generation_modified");
        c.trashed = q.getColumnIndex("is_trashed");
        return c;
    }

    static long lng(Cursor q, int i) {
        return i >= 0 && !q.isNull(i) ? q.getLong(i) : 0;
    }

    static String str(Cursor q, int i) {
        if (i < 0 || q.isNull(i)) return "";
        String s = q.getString(i);
        return s == null ? "" : s;
    }

    static void putStr(DataOutputStream o, String s) throws IOException {
        byte[] b = (s == null ? "" : s).getBytes(StandardCharsets.UTF_8);
        o.writeInt(b.length);
        o.write(b);
    }

    static String folder(Cursor q, Cols c) {
        String f = c.rel >= 0 ? str(q, c.rel) : "";
        if (f.isEmpty()) f = folderOf(str(q, c.data));
        if (!f.isEmpty() && !f.endsWith("/")) f = f + "/";
        // The volume's top level: "/" (MediaStore's own RELATIVE_PATH for it), so
        // a query for it is not the empty folder, which means every folder.
        if (f.isEmpty()) f = "/";
        return f;
    }

    static void putItem(DataOutputStream o, Cursor q, Cols c) throws IOException {
        long modified = lng(q, c.modified) * 1000;
        long taken = lng(q, c.taken);
        o.writeLong(lng(q, c.id));
        o.writeByte(lng(q, c.type) == MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO ? 1 : 0);
        o.writeLong(lng(q, c.size));
        o.writeLong(taken > 0 ? taken : modified);
        o.writeLong(modified);
        o.writeInt((int) lng(q, c.width));
        o.writeInt((int) lng(q, c.height));
        o.writeInt((int) lng(q, c.orient));
        o.writeLong(lng(q, c.duration));
        o.writeLong(lng(q, c.gen));
        o.writeByte(lng(q, c.trashed) != 0 ? 1 : 0);
        o.writeLong(lng(q, c.expires) * 1000);
        putStr(o, str(q, c.name));
        putStr(o, folder(q, c));
        putStr(o, str(q, c.data));
        putStr(o, str(q, c.mime));
    }

    static String typeSelection(boolean images, boolean videos) {
        String img = String.valueOf(MediaStore.Files.FileColumns.MEDIA_TYPE_IMAGE);
        String vid = String.valueOf(MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO);
        if (images && videos) return MediaStore.Files.FileColumns.MEDIA_TYPE + " IN (" + img + "," + vid + ")";
        return MediaStore.Files.FileColumns.MEDIA_TYPE + "=" + (videos ? vid : img);
    }

    // trashed: 0 not trashed, 1 only trashed, 2 either.
    static Cursor query(Context c, String[] proj, String sel, String[] args, String order, int trashed, int limit,
                        int offset) {
        ContentResolver r = c.getContentResolver();
        if (Build.VERSION.SDK_INT >= 30) {
            Bundle b = new Bundle();
            b.putString(ContentResolver.QUERY_ARG_SQL_SELECTION, sel);
            if (args != null) b.putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, args);
            b.putString(ContentResolver.QUERY_ARG_SQL_SORT_ORDER, order);
            b.putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, trashed == 1 ? MediaStore.MATCH_ONLY
                                                         : trashed == 2 ? MediaStore.MATCH_INCLUDE
                                                                        : MediaStore.MATCH_EXCLUDE);
            b.putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_EXCLUDE);
            if (limit > 0) {
                b.putInt(ContentResolver.QUERY_ARG_LIMIT, limit);
                b.putInt(ContentResolver.QUERY_ARG_OFFSET, offset);
            }
            return r.query(files(), proj, b, null);
        }
        if (trashed == 1) return null;   // no trash before Android 11
        if (limit > 0) order = order + " LIMIT " + limit + " OFFSET " + offset;
        return r.query(files(), proj, sel, args, order);
    }

    static final String ORDER_NEW = "datetaken DESC, date_modified DESC, _id DESC";
    static final String ORDER_OLD = "datetaken ASC, date_modified ASC, _id ASC";

    public static byte[] items(Context c, String folder, int trashed, boolean images, boolean videos, long sinceGen,
                               int limit, int offset, boolean oldestFirst) {
        Cursor q = null;
        try {
            StringBuilder sel = new StringBuilder(typeSelection(images, videos));
            ArrayList<String> args = new ArrayList<String>();
            boolean filterHere = false;
            if (folder != null && !folder.isEmpty()) {
                if (Build.VERSION.SDK_INT >= 29) {
                    sel.append(" AND relative_path=?");
                    args.add(folder.endsWith("/") ? folder : folder + "/");
                } else {
                    filterHere = true;
                }
            }
            if (sinceGen > 0 && Build.VERSION.SDK_INT >= 30) {
                sel.append(" AND generation_modified>?");
                args.add(String.valueOf(sinceGen));
            }
            q = query(c, projection(), sel.toString(), args.toArray(new String[0]),
                      oldestFirst ? ORDER_OLD : ORDER_NEW, trashed, filterHere ? 0 : limit, offset);
            ByteArrayOutputStream bytes = new ByteArrayOutputStream(64 * 1024);
            DataOutputStream o = new DataOutputStream(bytes);
            if (q == null) {
                o.writeInt(0);
                return bytes.toByteArray();
            }
            Cols cl = cols(q);
            String want = folder == null ? "" : (folder.endsWith("/") ? folder : folder + "/");
            ByteArrayOutputStream body = new ByteArrayOutputStream(64 * 1024);
            DataOutputStream b = new DataOutputStream(body);
            int n = 0, skipped = 0;
            while (q.moveToNext()) {
                if (filterHere) {
                    if (!folder(q, cl).equals(want)) continue;
                    if (skipped < offset) { ++skipped; continue; }
                    if (limit > 0 && n >= limit) break;
                }
                putItem(b, q, cl);
                ++n;
            }
            b.flush();
            o.writeInt(n);
            body.writeTo(o);
            o.flush();
            return bytes.toByteArray();
        } catch (Throwable t) {
            fail(t);
            return null;
        } finally {
            if (q != null) q.close();
        }
    }

    public static byte[] item(Context c, int kind, long id) {
        Cursor q = null;
        try {
            q = query(c, projection(), MediaStore.Files.FileColumns._ID + "=?", new String[] { String.valueOf(id) },
                      ORDER_NEW, 2, 0, 0);
            if (q == null || !q.moveToFirst()) return null;
            ByteArrayOutputStream bytes = new ByteArrayOutputStream(512);
            DataOutputStream o = new DataOutputStream(bytes);
            o.writeInt(1);
            putItem(o, q, cols(q));
            o.flush();
            return bytes.toByteArray();
        } catch (Throwable t) {
            fail(t);
            return null;
        } finally {
            if (q != null) q.close();
        }
    }

    static final class Album {
        String folder, name;
        int count, videos;
        long coverId, coverModified, latest, bytes;
        int coverKind;
    }

    public static byte[] albums(Context c) {
        Cursor q = null;
        try {
            ArrayList<String> p = new ArrayList<String>();
            p.add(MediaStore.Files.FileColumns._ID);
            p.add(MediaStore.Files.FileColumns.MEDIA_TYPE);
            p.add(MediaStore.MediaColumns.DATA);
            p.add(MediaStore.MediaColumns.SIZE);
            p.add("datetaken");
            p.add(MediaStore.MediaColumns.DATE_MODIFIED);
            if (Build.VERSION.SDK_INT >= 29) p.add(MediaStore.MediaColumns.RELATIVE_PATH);
            q = query(c, p.toArray(new String[0]), typeSelection(true, true), null, ORDER_NEW, 0, 0, 0);
            ByteArrayOutputStream bytes = new ByteArrayOutputStream(8 * 1024);
            DataOutputStream o = new DataOutputStream(bytes);
            if (q == null) {
                o.writeInt(0);
                return bytes.toByteArray();
            }
            Cols cl = cols(q);
            LinkedHashMap<String, Album> map = new LinkedHashMap<String, Album>();
            while (q.moveToNext()) {
                String f = folder(q, cl);
                Album a = map.get(f);
                boolean video = lng(q, cl.type) == MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO;
                if (a == null) {
                    a = new Album();
                    a.folder = f;
                    String t = f.endsWith("/") ? f.substring(0, f.length() - 1) : f;
                    int s = t.lastIndexOf('/');
                    a.name = t.isEmpty() ? "Internal storage" : (s >= 0 ? t.substring(s + 1) : t);
                    a.coverId = lng(q, cl.id);
                    a.coverKind = video ? 1 : 0;
                    long modified = lng(q, cl.modified) * 1000;
                    long taken = lng(q, cl.taken);
                    a.coverModified = modified;
                    a.latest = taken > 0 ? taken : modified;
                    map.put(f, a);
                }
                ++a.count;
                if (video) ++a.videos;
                a.bytes += lng(q, cl.size);
            }
            o.writeInt(map.size());
            for (Album a : map.values()) {
                putStr(o, a.folder);
                putStr(o, a.name);
                o.writeInt(a.count);
                o.writeInt(a.videos);
                o.writeLong(a.coverId);
                o.writeByte(a.coverKind);
                o.writeLong(a.coverModified);
                o.writeLong(a.latest);
                o.writeLong(a.bytes);
            }
            o.flush();
            return bytes.toByteArray();
        } catch (Throwable t) {
            fail(t);
            return null;
        } finally {
            if (q != null) q.close();
        }
    }

    // Every item not trashed, as (id << 1) | (video ? 1 : 0).
    public static long[] ids(Context c) {
        Cursor q = null;
        try {
            q = query(c, new String[] { MediaStore.Files.FileColumns._ID, MediaStore.Files.FileColumns.MEDIA_TYPE },
                      typeSelection(true, true), null, "_id", 0, 0, 0);
            if (q == null) return new long[0];
            long[] out = new long[q.getCount()];
            int n = 0;
            while (q.moveToNext() && n < out.length) {
                boolean video = q.getInt(1) == MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO;
                out[n++] = (q.getLong(0) << 1) | (video ? 1 : 0);
            }
            return n == out.length ? out : java.util.Arrays.copyOf(out, n);
        } catch (Throwable t) {
            fail(t);
            return null;
        } finally {
            if (q != null) q.close();
        }
    }

    public static String folderPath(String folder) {
        String root = android.os.Environment.getExternalStorageDirectory().getAbsolutePath();
        if (folder == null || folder.isEmpty() || folder.equals("/")) return root + "/";
        return root + "/" + (folder.endsWith("/") ? folder : folder + "/");
    }

    // Waits for the scanner to have taken each in (or a minute).
    public static boolean scanWait(Context c, String[] paths) {
        try {
            final java.util.concurrent.CountDownLatch left = new java.util.concurrent.CountDownLatch(paths.length);
            final int[] taken = new int[1];
            android.media.MediaScannerConnection.scanFile(c, paths, null,
                new android.media.MediaScannerConnection.OnScanCompletedListener() {
                    @Override
                    public void onScanCompleted(String path, Uri uri) {
                        synchronized (taken) { if (uri != null) taken[0]++; }
                        left.countDown();
                    }
                });
            if (!left.await(60, java.util.concurrent.TimeUnit.SECONDS)) return false;
            synchronized (taken) { return taken[0] == paths.length; }
        } catch (Throwable t) {
            fail(t);
            return false;
        }
    }

    public static long generation(Context c) {
        if (Build.VERSION.SDK_INT < 30) return 0;
        try {
            long g = 0;
            Set<String> vols = MediaStore.getExternalVolumeNames(c);
            for (String v : vols) g += MediaStore.getGeneration(c, v);
            return g;
        } catch (Throwable t) {
            fail(t);
            return 0;
        }
    }

    public static String version(Context c) {
        if (Build.VERSION.SDK_INT < 29) return "";
        try {
            StringBuilder s = new StringBuilder();
            for (String v : MediaStore.getExternalVolumeNames(c)) {
                if (s.length() > 0) s.append(';');
                s.append(v).append('=').append(MediaStore.getVersion(c, v));
            }
            return s.toString();
        } catch (Throwable t) {
            fail(t);
            return "";
        }
    }

    public static boolean openExternal(Context c, int kind, long id, String mime) {
        try {
            Intent i = new Intent(Intent.ACTION_VIEW);
            i.setDataAndType(itemUri(kind, id), mime == null || mime.isEmpty() ? (kind == 1 ? "video/*" : "image/*")
                                                                                : mime);
            i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
            c.startActivity(i);
            return true;
        } catch (Throwable t) {
            fail(t);
            return false;
        }
    }

    // The share sheet with their content URIs, read permission granted.
    public static boolean share(Context c, int[] kinds, long[] ids, String title) {
        try {
            if (ids.length == 0) return false;
            ArrayList<Uri> uris = new ArrayList<Uri>();
            boolean video = false, image = false;
            for (int i = 0; i < ids.length; ++i) {
                uris.add(itemUri(kinds[i], ids[i]));
                if (kinds[i] == 1) video = true; else image = true;
            }
            String type = video && image ? "*/*" : video ? "video/*" : "image/*";
            Intent send;
            if (uris.size() == 1) {
                send = new Intent(Intent.ACTION_SEND);
                send.putExtra(Intent.EXTRA_STREAM, uris.get(0));
            } else {
                send = new Intent(Intent.ACTION_SEND_MULTIPLE);
                send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris);
            }
            send.setType(type);
            send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            // The chooser lists apps that can read the URIs; ClipData carries the
            // grant to whichever is picked.
            android.content.ClipData clip = android.content.ClipData.newRawUri("", uris.get(0));
            for (int i = 1; i < uris.size(); ++i) clip.addItem(new android.content.ClipData.Item(uris.get(i)));
            send.setClipData(clip);
            Intent chooser = Intent.createChooser(send, title == null || title.isEmpty() ? null : title);
            chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            c.startActivity(chooser);
            return true;
        } catch (Throwable t) {
            fail(t);
            return false;
        }
    }

    //-------------------------------------------------------------------------
    // Pictures
    //-------------------------------------------------------------------------

    // What the C++ half reads with jnigraphics: ARGB_8888 in memory, never
    // HARDWARE.
    static Bitmap software(Bitmap b) {
        if (b == null) return null;
        if (b.getConfig() == Bitmap.Config.ARGB_8888) return b;
        Bitmap s = b.copy(Bitmap.Config.ARGB_8888, false);
        b.recycle();
        return s;
    }

    public static Bitmap thumbnail(Context c, int kind, long id, int w, int h) {
        try {
            if (Build.VERSION.SDK_INT >= 29)
                return software(c.getContentResolver().loadThumbnail(itemUri(kind, id), new Size(w, h), null));
            ContentResolver r = c.getContentResolver();
            Bitmap b = kind == 1
                ? MediaStore.Video.Thumbnails.getThumbnail(r, id, MediaStore.Video.Thumbnails.MINI_KIND, null)
                : MediaStore.Images.Thumbnails.getThumbnail(r, id, MediaStore.Images.Thumbnails.MINI_KIND, null);
            return software(b);
        } catch (Throwable t) {
            fail(t);
            return null;
        }
    }

    static int[] fitInside(int w, int h, int maxW, int maxH) {
        double s = 1.0;
        if (maxW > 0 && w > maxW) s = Math.min(s, (double) maxW / w);
        if (maxH > 0 && h > maxH) s = Math.min(s, (double) maxH / h);
        return new int[] { Math.max(1, (int) Math.round(w * s)), Math.max(1, (int) Math.round(h * s)) };
    }

    public static Bitmap decode(Context c, int kind, long id, final int maxW, final int maxH) {
        try {
            if (kind == 1) {
                int w = maxW > 0 ? maxW : 1920, h = maxH > 0 ? maxH : 1920;
                return thumbnail(c, kind, id, w, h);
            }
            if (Build.VERSION.SDK_INT >= 28) {
                ImageDecoder.Source src = ImageDecoder.createSource(c.getContentResolver(), itemUri(kind, id));
                return software(ImageDecoder.decodeBitmap(src, new ImageDecoder.OnHeaderDecodedListener() {
                    @Override
                    public void onHeaderDecoded(ImageDecoder d, ImageDecoder.ImageInfo info, ImageDecoder.Source s) {
                        d.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                        Size sz = info.getSize();
                        int[] t = fitInside(sz.getWidth(), sz.getHeight(), maxW, maxH);
                        if (t[0] != sz.getWidth() || t[1] != sz.getHeight()) d.setTargetSize(t[0], t[1]);
                    }
                }));
            }
            // Android 7 and 8: the file, sampled down by powers of two.
            String path = null;
            Cursor q = c.getContentResolver().query(itemUri(kind, id),
                                                   new String[] { MediaStore.MediaColumns.DATA }, null, null, null);
            if (q != null) {
                if (q.moveToFirst()) path = q.getString(0);
                q.close();
            }
            if (path == null) return null;
            BitmapFactory.Options o = new BitmapFactory.Options();
            o.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(path, o);
            int sample = 1;
            while ((maxW > 0 && o.outWidth / (sample * 2) >= maxW) || (maxH > 0 && o.outHeight / (sample * 2) >= maxH))
                sample *= 2;
            o = new BitmapFactory.Options();
            o.inSampleSize = sample;
            o.inPreferredConfig = Bitmap.Config.ARGB_8888;
            return software(BitmapFactory.decodeFile(path, o));
        } catch (Throwable t) {
            fail(t);
            return null;
        }
    }

    //-------------------------------------------------------------------------
    // Changing
    //-------------------------------------------------------------------------

    static void scan(Context c, String... paths) {
        try {
            MediaScannerConnection.scanFile(c, paths, null, null);
        } catch (Throwable t) {
            Log.w(TAG, "media: scan", t);
        }
    }

    public static int trash(Context c, int[] kinds, long[] ids, boolean trashed) {
        if (Build.VERSION.SDK_INT < 30) {
            fail("the system trash needs Android 11");
            return 0;
        }
        int n = 0;
        ContentResolver r = c.getContentResolver();
        for (int i = 0; i < ids.length; ++i) {
            try {
                ContentValues v = new ContentValues();
                v.put(MediaStore.MediaColumns.IS_TRASHED, trashed ? 1 : 0);
                Bundle extras = new Bundle();
                extras.putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, MediaStore.MATCH_INCLUDE);
                if (r.update(itemUri(kinds[i], ids[i]), v, extras) > 0) ++n;
                else fail("not changed: " + ids[i]);
            } catch (Throwable t) {
                fail(t);
            }
        }
        return n;
    }

    public static int remove(Context c, int[] kinds, long[] ids, String[] paths) {
        int n = 0;
        ContentResolver r = c.getContentResolver();
        for (int i = 0; i < ids.length; ++i) {
            try {
                int got;
                if (Build.VERSION.SDK_INT >= 30) {
                    Bundle extras = new Bundle();
                    extras.putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, MediaStore.MATCH_INCLUDE);
                    got = r.delete(itemUri(kinds[i], ids[i]), extras);
                } else {
                    got = r.delete(itemUri(kinds[i], ids[i]), null, null);
                }
                if (got > 0) {
                    ++n;
                    continue;
                }
            } catch (Throwable t) {
                fail(t);
            }
            // The row would not go: the file itself, then a rescan.
            File f = paths[i] == null || paths[i].isEmpty() ? null : new File(paths[i]);
            if (f != null && f.delete()) {
                scan(c, paths[i]);
                ++n;
            }
        }
        return n;
    }

    static File freeName(File dir, String name) {
        File f = new File(dir, name);
        if (!f.exists()) return f;
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        String ext = dot > 0 ? name.substring(dot) : "";
        for (int i = 1; i < 10000; ++i) {
            f = new File(dir, stem + " (" + i + ")" + ext);
            if (!f.exists()) return f;
        }
        return f;
    }

    public static int move(Context c, int[] kinds, long[] ids, String[] paths, String[] names, String folder) {
        if (folder == null || folder.isEmpty() || folder.contains("..")) {
            fail("not a folder an album can be: " + folder);
            return 0;
        }
        String rel = folder.endsWith("/") ? folder : folder + "/";
        int n = 0;
        ContentResolver r = c.getContentResolver();
        for (int i = 0; i < ids.length; ++i) {
            if (Build.VERSION.SDK_INT >= 29) {
                try {
                    ContentValues v = new ContentValues();
                    v.put(MediaStore.MediaColumns.RELATIVE_PATH, rel);
                    if (r.update(itemUri(kinds[i], ids[i]), v, null, null) > 0) {
                        ++n;
                        continue;
                    }
                } catch (Throwable t) {
                    Log.w(TAG, "media: move through MediaStore failed, renaming the file", t);
                }
            }
            // The file itself (Android 7-9, or a MediaStore that refused), then
            // a rescan of both places.
            try {
                if (paths[i] == null || paths[i].isEmpty()) {
                    fail("no path for " + ids[i]);
                    continue;
                }
                File from = new File(paths[i]);
                String volRoot = paths[i].startsWith(root()) ? root() : null;
                if (volRoot == null) {
                    fail("not on the primary volume: " + paths[i]);
                    continue;
                }
                File dir = new File(volRoot + rel);
                if (!dir.isDirectory() && !dir.mkdirs()) {
                    fail("cannot make " + dir);
                    continue;
                }
                File to = freeName(dir, names[i]);
                if (from.renameTo(to)) {
                    scan(c, from.getAbsolutePath(), to.getAbsolutePath());
                    ++n;
                } else {
                    fail("cannot move " + from + " to " + to);
                }
            } catch (Throwable t) {
                fail(t);
            }
        }
        return n;
    }
}
