// dil::work's Java half: JobScheduler, and the
// system's DownloadManager.
//
// In classes.dex with DilWorkService, which the system instantiates from the
// manifest -- dil_app(... BACKGROUND_WORK) puts them there. Called from
// dil_work_android.cpp through JNI on any thread, and from DilFcmService and
// DilDownloadReceiver in Java.
package dil;

import android.app.DownloadManager;
import android.app.job.JobInfo;
import android.app.job.JobScheduler;
import android.content.ComponentName;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Environment;
import android.os.PersistableBundle;
import android.util.Log;

public final class DilWork {
    static final String TAG   = "dil";
    static final String PREFS = "dil.work";

    private static final Object DL_LOCK = new Object();

    private DilWork() {}

    static JobScheduler scheduler(Context c) {
        return (JobScheduler) c.getSystemService(Context.JOB_SCHEDULER_SERVICE);
    }

    // A job id from a tag: the same tag is the same job, so scheduling it
    // again replaces it. Kept clear of 0 and of negative numbers.
    public static int jobId(String tag) {
        int h = tag.hashCode() & 0x3fffffff;
        return h == 0 ? 1 : h;
    }

    public static boolean schedule(Context c, String tag, String task, String data, long delay, long period,
                                   boolean network, boolean unmetered, boolean charging, boolean idle,
                                   boolean persisted) {
        try {
            PersistableBundle x = new PersistableBundle();
            x.putString("task", task);
            x.putString("data", data == null ? "" : data);
            x.putString("tag", tag);
            JobInfo.Builder b = new JobInfo.Builder(jobId(tag), new ComponentName(c, DilWorkService.class));
            b.setExtras(x);
            boolean constrained = network || unmetered || charging || idle;
            if (period > 0) {
                b.setPeriodic(Math.max(period, JobInfo.getMinPeriodMillis()));
            } else {
                if (delay > 0) b.setMinimumLatency(delay);
                // A one-shot job must have a constraint; with none, "not
                // before `delay`" is also "by then".
                if (!constrained) b.setOverrideDeadline(Math.max(delay, 0));
            }
            if (unmetered) b.setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED);
            else if (network) b.setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY);
            if (charging) b.setRequiresCharging(true);
            if (idle) b.setRequiresDeviceIdle(true);
            if (persisted && c.checkSelfPermission("android.permission.RECEIVE_BOOT_COMPLETED")
                                 == PackageManager.PERMISSION_GRANTED)
                b.setPersisted(true);
            if (!idle) b.setBackoffCriteria(30000, JobInfo.BACKOFF_POLICY_EXPONENTIAL);
            int r = scheduler(c).schedule(b.build());
            if (r != JobScheduler.RESULT_SUCCESS) Log.e(TAG, "work: JobScheduler refused " + tag);
            return r == JobScheduler.RESULT_SUCCESS;
        } catch (Throwable t) {
            Log.e(TAG, "work: schedule " + tag, t);
            return false;
        }
    }

    // When content changes (dil::work Request::content_uris): a one-shot job
    // with TriggerContentUris, neither periodic nor persisted -- JobScheduler
    // allows neither with a content trigger. The task reschedules itself.
    public static boolean scheduleOnContent(Context c, String tag, String task, String data, String[] uris,
                                            boolean descendants, long updateDelay, long maxDelay,
                                            boolean network, boolean unmetered, boolean charging) {
        try {
            PersistableBundle x = new PersistableBundle();
            x.putString("task", task);
            x.putString("data", data == null ? "" : data);
            x.putString("tag", tag);
            JobInfo.Builder b = new JobInfo.Builder(jobId(tag), new ComponentName(c, DilWorkService.class));
            b.setExtras(x);
            int flags = descendants ? JobInfo.TriggerContentUri.FLAG_NOTIFY_FOR_DESCENDANTS : 0;
            for (String u : uris) b.addTriggerContentUri(new JobInfo.TriggerContentUri(Uri.parse(u), flags));
            if (updateDelay > 0) b.setTriggerContentUpdateDelay(updateDelay);
            if (maxDelay > 0) b.setTriggerContentMaxDelay(maxDelay);
            if (unmetered) b.setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED);
            else if (network) b.setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY);
            if (charging) b.setRequiresCharging(true);
            b.setBackoffCriteria(30000, JobInfo.BACKOFF_POLICY_EXPONENTIAL);
            int r = scheduler(c).schedule(b.build());
            if (r != JobScheduler.RESULT_SUCCESS) Log.e(TAG, "work: JobScheduler refused " + tag);
            return r == JobScheduler.RESULT_SUCCESS;
        } catch (Throwable t) {
            Log.e(TAG, "work: scheduleOnContent " + tag, t);
            return false;
        }
    }

    // Now, with no conditions: a push message's task, a download's on-done task.
    public static boolean runNow(Context c, String tag, String task, String data) {
        return schedule(c, tag, task, data, 0, 0, false, false, false, false, false);
    }

    public static void cancel(Context c, String tag) {
        try {
            scheduler(c).cancel(jobId(tag));
        } catch (Throwable t) {
            Log.e(TAG, "work: cancel " + tag, t);
        }
    }

    public static boolean pending(Context c, String tag) {
        try {
            return scheduler(c).getPendingJob(jobId(tag)) != null;
        } catch (Throwable t) {
            return false;
        }
    }

    //-------------------------------------------------------------------------
    // DownloadManager
    //-------------------------------------------------------------------------

    static DownloadManager downloads(Context c) {
        return (DownloadManager) c.getSystemService(Context.DOWNLOAD_SERVICE);
    }

    // headers: name, value, name, value ...  Answers the id, or 0.
    public static long systemDownload(Context c, String url, String path, String title, String[] headers,
                                      boolean unmetered, boolean visible, String onDoneTask) {
        try {
            DownloadManager.Request r = new DownloadManager.Request(Uri.parse(url));
            if (title != null && !title.isEmpty()) r.setTitle(title);
            if (headers != null)
                for (int i = 0; i + 1 < headers.length; i += 2) r.addRequestHeader(headers[i], headers[i + 1]);
            r.setAllowedOverMetered(!unmetered);
            r.setAllowedOverRoaming(!unmetered);
            r.setNotificationVisibility(visible ? DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED
                                                : DownloadManager.Request.VISIBILITY_VISIBLE);
            if (path.startsWith("Download/"))
                r.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, path.substring(9));
            else
                r.setDestinationInExternalFilesDir(c, null, path);
            // Under the lock downloadDone() takes: a small file can finish, and
            // its broadcast arrive, before the task is recorded under its id.
            synchronized (DL_LOCK) {
                long id = downloads(c).enqueue(r);
                if (onDoneTask != null && !onDoneTask.isEmpty())
                    c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                        .putString("dl." + id, onDoneTask).commit();
                return id;
            }
        } catch (Throwable t) {
            Log.e(TAG, "work: systemDownload", t);
            return 0;
        }
    }

    // state (0 unknown, 1 queued, 2 running, 3 paused, 4 done, 5 failed),
    // received, total, reason -- and the path, through statusPath().
    public static long[] systemStatus(Context c, long id) {
        long[] out = new long[] { 0, 0, -1, 0 };
        Cursor q = null;
        try {
            q = downloads(c).query(new DownloadManager.Query().setFilterById(id));
            if (q == null || !q.moveToFirst()) return out;
            int st = q.getInt(q.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS));
            switch (st) {
                case DownloadManager.STATUS_PENDING:    out[0] = 1; break;
                case DownloadManager.STATUS_RUNNING:    out[0] = 2; break;
                case DownloadManager.STATUS_PAUSED:     out[0] = 3; break;
                case DownloadManager.STATUS_SUCCESSFUL: out[0] = 4; break;
                case DownloadManager.STATUS_FAILED:     out[0] = 5; break;
                default: break;
            }
            out[1] = q.getLong(q.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR));
            out[2] = q.getLong(q.getColumnIndexOrThrow(DownloadManager.COLUMN_TOTAL_SIZE_BYTES));
            out[3] = q.getLong(q.getColumnIndexOrThrow(DownloadManager.COLUMN_REASON));
        } catch (Throwable t) {
            Log.e(TAG, "work: systemStatus", t);
        } finally {
            if (q != null) q.close();
        }
        return out;
    }

    public static String systemPath(Context c, long id) {
        Cursor q = null;
        try {
            q = downloads(c).query(new DownloadManager.Query().setFilterById(id));
            if (q == null || !q.moveToFirst()) return "";
            String uri = q.getString(q.getColumnIndexOrThrow(DownloadManager.COLUMN_LOCAL_URI));
            if (uri == null) return "";
            Uri u = Uri.parse(uri);
            return "file".equals(u.getScheme()) ? u.getPath() : uri;
        } catch (Throwable t) {
            return "";
        } finally {
            if (q != null) q.close();
        }
    }

    public static void systemCancel(Context c, long id) {
        try {
            downloads(c).remove(id);
            c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().remove("dl." + id).apply();
        } catch (Throwable t) {
            Log.e(TAG, "work: systemCancel", t);
        }
    }

    // DilDownloadReceiver's: one finished; run its task, if it named one.
    static void downloadDone(Context c, long id) {
        synchronized (DL_LOCK) { }   // wait out a systemDownload still recording its task
        SharedPreferences p = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String task = p.getString("dl." + id, null);
        if (task == null) return;
        p.edit().remove("dl." + id).apply();
        long[] s = systemStatus(c, id);
        String data = id + "\n" + (s[0] == 4 ? "done" : "failed") + "\n" + systemPath(c, id);
        runNow(c, "dil.download.done:" + id, task, data);
    }
}
