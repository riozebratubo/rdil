// DownloadManager saying one of the app's downloads ended.
// Runs the on-done task the download named, if any, as a job: nothing here
// loads libmain.so itself. dil_app(... DOWNLOADS).
package dil;

import android.app.DownloadManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

public final class DilDownloadReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent i) {
        if (i == null || !DownloadManager.ACTION_DOWNLOAD_COMPLETE.equals(i.getAction())) return;
        long id = i.getLongExtra(DownloadManager.EXTRA_DOWNLOAD_ID, 0);
        if (id != 0) DilWork.downloadDone(c, id);
    }
}
