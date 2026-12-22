// DIL platform support: the opt-in FileProvider.
//
// Books, and anything else an app keeps in its private storage, cannot be
// handed to another application as a file:// path -- Android 7 and later raise
// FileUriExposedException the moment such a URI leaves the app. The ordinary
// fix is androidx.core.content.FileProvider, which DIL does not carry (no
// Gradle, no androidx jar); this is the same idea, written directly against
// the platform SDK, serving whatever is under the app's own files directory
// (Context.getFilesDir()) and nothing else.
//
// Unlike the input method and accessibility bridges beside this file, this
// class is NOT embedded as bytes in libmain.so and loaded at run time: a
// ContentProvider is instantiated by the system from the manifest before any
// native code runs, so it has to be a real class in a real classes.dex the
// APK carries. dil/CMakeLists.txt's FILE_PROVIDER option compiles this one
// file with javac and d8 into gen/dil_provider.classes.dex; build.ps1 packs
// that as the APK's classes.dex when it exists. An app that asks for it also
// has to say so in its own AndroidManifest.xml -- dil_android_app() never
// writes an app's manifest -- with:
//
//   <application ... android:hasCode="true">
//     <provider android:name="dil.DilFileProvider"
//               android:authorities="${applicationId}.dilfileprovider"
//               android:exported="false"
//               android:grantUriPermissions="true"/>
//   </application>
//
// No meta-data and no path-restriction XML: the whole files directory is the
// root namespace a content:// URI's path is resolved against, and it is
// dil::android::content_uri_for() (dil_android.cpp) that decides what a
// caller may point one at -- this class refuses only a path that tries to
// leave the tree ("..").
package dil;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;

import java.io.File;
import java.io.FileNotFoundException;
import java.util.Locale;

public final class DilFileProvider extends ContentProvider {

    @Override
    public boolean onCreate() {
        return true;
    }

    // The URI's path, with the leading slash(es) trimmed and stitched onto
    // getFilesDir(). Refuses to resolve outside that directory -- the one
    // check this class makes on its own behalf, everything else is the
    // caller's business (dil::android::content_uri_for() only ever builds a
    // URI from a path it already knows is under files/).
    private File resolve(Uri uri) throws FileNotFoundException {
        String path = uri.getPath();
        if (path == null)
            throw new FileNotFoundException("DilFileProvider: no path in " + uri);
        while (path.startsWith("/"))
            path = path.substring(1);
        if (path.isEmpty() || path.contains(".."))
            throw new FileNotFoundException("DilFileProvider: refused " + uri);

        File file = new File(getContext().getFilesDir(), path);
        if (!file.exists())
            throw new FileNotFoundException(file.getPath());
        return file;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        // "r" is the only mode dil::android ever asks for -- a downloaded book
        // is shared and opened, never written to through this provider -- but
        // a camera writing into a capture Uri asks with "rw" or "rwt", and
        // mode.startsWith("w") missed both (they start with 'r'): the camera
        // silently got a read-only descriptor, wrote nothing, and the capture
        // was reported as empty. ParcelFileDescriptor.parseMode() is the
        // platform's own parser for every mode string a caller can pass.
        return ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.parseMode(mode));
    }

    // OpenableColumns.DISPLAY_NAME/SIZE: several share targets (and the
    // system's own "Open with" sheet) query these before opening, and a
    // provider that answers null to every query looks, to them, like the file
    // does not exist.
    @Override
    public Cursor query(Uri uri, String[] projection, String selection,
                         String[] selectionArgs, String sortOrder) {
        final File file;
        try {
            file = resolve(uri);
        } catch (FileNotFoundException e) {
            return null;
        }

        final String[] columns = { OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE };
        final MatrixCursor cursor = new MatrixCursor(columns, 1);
        cursor.addRow(new Object[] { file.getName(), file.length() });
        return cursor;
    }

    // Guessed from the extension. The caller sets an explicit MIME type on the
    // Intent regardless (calibre's formats are not all ones Android's own
    // table knows), so this is only what a receiver asks the provider itself
    // for a URI it resolved some other way.
    @Override
    public String getType(Uri uri) {
        final String name = uri.getLastPathSegment();
        final int dot = name == null ? -1 : name.lastIndexOf('.');
        if (dot < 0 || dot == name.length() - 1)
            return null;
        return MimeTypeMap.getSingleton()
                .getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(Locale.ROOT));
    }

    // Read-only: nothing DIL hands out through this provider is meant to be
    // written, renamed or deleted by whoever it was shared with.
    @Override
    public Uri insert(Uri uri, ContentValues values) { return null; }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) { return 0; }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) { return 0; }
}
