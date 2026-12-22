// The JobService every dil::work task runs in.
//
// The system starts it -- in the app's process if there is one, in a new one
// with no activity if not -- and this loads libmain.so (a no-op when the
// activity already did), which registers the natives below from JNI_OnLoad
// (dil/app/dil_app_jni.cpp), and runs the task on a thread of its own:
// dil::work::run(), which answers when the task is done.
package dil;

import android.app.job.JobParameters;
import android.app.job.JobService;
import android.content.Context;
import android.os.PersistableBundle;
import android.util.Log;

public final class DilWorkService extends JobService {
    static boolean loaded;

    // Loads libmain.so once per process. Any thread.
    public static synchronized boolean load() {
        if (!loaded) {
            try {
                System.loadLibrary("main");
                loaded = true;
            } catch (Throwable t) {
                Log.e("dil", "work: cannot load libmain.so", t);
            }
        }
        return loaded;
    }

    // 0 success, 1 retry, 2 failure. Blocks until the task is done.
    static native int nativeRun(Context c, int jobId, String task, String data);
    static native void nativeStop(int jobId);

    @Override
    public boolean onStartJob(final JobParameters p) {
        final PersistableBundle x = p.getExtras();
        final Context app = getApplicationContext();
        Thread t = new Thread(null, new Runnable() {
            @Override
            public void run() {
                int r = 2;
                if (load()) {
                    try {
                        r = nativeRun(app, p.getJobId(), x.getString("task", ""), x.getString("data", ""));
                    } catch (Throwable e) {
                        Log.e("dil", "work: task threw", e);
                    }
                }
                jobFinished(p, r == 1);
            }
        }, "dil-work", 4 << 20);
        t.start();
        return true;
    }

    @Override
    public boolean onStopJob(JobParameters p) {
        if (loaded) {
            try {
                nativeStop(p.getJobId());
            } catch (Throwable e) {
                Log.e("dil", "work: stop", e);
            }
        }
        return true;   // run it again later
    }
}
