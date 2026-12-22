// The foreground service an alarm rings in.
//
// Started by the receiver when the alarm falls due -- in the app's process if
// there is one, in a new one with no activity if not. It goes foreground at
// once with the alarm's notification (whose full-screen intent opens the app
// over the lock screen), takes a wake lock, loads libmain.so (a no-op when the
// activity already did), which registers the natives below from JNI_OnLoad
// (dil/app/dil_app_jni.cpp), and runs the alarm's task on a thread of its own:
// dil::alarm's nativeFire(), which answers when the task is done -- the ring
// over -- and the service stops with it.
//
// Several alarms can ring at once: a reboot or a clock change fires every
// stored one already due (DilAlarm.rearmAll()), and two may simply be set for
// the same minute. Each ring keeps its own wake lock and notification; the one
// that ends first takes down only its own, puts another ring's notification up
// as the foreground one, and the service stops when the last ring is over
// (review 2026-11-04: the first to end stopped the service, and its
// notification and wake lock, under the others, and only the newest ring's
// buttons reached native code).
package dil;

import android.app.Notification;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

import org.json.JSONObject;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

public final class DilAlarmService extends Service {
    static boolean loaded;
    // The alarm ids a task is running for: a button of any of them reaches native code.
    static final Set<Integer> ringing = ConcurrentHashMap.newKeySet();

    // Loads libmain.so once per process. Any thread.
    public static synchronized boolean load() {
        if (!loaded) {
            try {
                System.loadLibrary("main");
                loaded = true;
            } catch (Throwable t) {
                Log.e("dil", "alarm: cannot load libmain.so", t);
            }
        }
        return loaded;
    }

    // 0 done, 2 failure. Blocks until the task is done.
    static native int nativeFire(Context c, int id, String payload, String task);
    static native void nativeAction(int id, String action, String payload);

    // A button on the notification. With a task up, native code hears it;
    // with none (the ring already over), the notification is taken down and
    // the app brought up with the payload as a tap.
    static void button(Context c, int id, String action, String payload) {
        if (loaded && ringing.contains(id)) {
            try {
                nativeAction(id, action == null ? "" : action, payload == null ? "" : payload);
                return;
            } catch (Throwable t) {
                Log.e("dil", "alarm: action", t);
            }
        }
        DilAlarm.dismissNotification(c, id);
    }

    // One alarm ringing: its notification and its wake lock.
    private static final class Ring {
        final Notification          notification;
        final PowerManager.WakeLock lock;
        Ring(Notification n, PowerManager.WakeLock l) { notification = n; lock = l; }
    }

    // The main thread's and the rings' threads': guarded by `this`.
    private final Map<Integer, Ring> rings = new LinkedHashMap<>();
    private int foregroundId;    // whose notification is the foreground one
    private int lastStartId;     // the newest onStartCommand's

    @Override
    public IBinder onBind(Intent i) { return null; }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        synchronized (this) {
            lastStartId = startId;
        }
        final int id = intent != null ? intent.getIntExtra("dil_id", 0) : 0;
        final JSONObject o = id != 0 ? DilAlarm.stored(this, id) : null;
        if (o == null) {
            // Nothing to ring (cancelled meanwhile): the system still wants a
            // foreground notification from a service it started as one (8.0
            // and later; before that the receiver started a plain service, and
            // Notification.Builder(Context, String) is not there).
            synchronized (this) {
                if (rings.isEmpty()) {
                    if (Build.VERSION.SDK_INT >= 26)
                        goForeground(id, new Notification.Builder(this, DilAlarm.ensureChannel(this, "alarm.ring"))
                                         .setSmallIcon(DilAlarm.smallIcon(this)).setContentTitle("").build());
                    stopForeground(true);
                    stopSelfResult(startId);
                } else {
                    // Another ring is up: this start, too, owes a startForeground.
                    Ring fg = rings.get(foregroundId);
                    if (fg != null)
                        goForeground(foregroundId, fg.notification);
                }
            }
            return START_NOT_STICKY;
        }
        final Notification n = DilAlarm.build(this, id, o);
        PowerManager.WakeLock lock = null;
        try {
            PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
            lock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "dil:alarm:" + id);
            lock.acquire(10 * 60 * 1000L);
        } catch (Throwable t) {
            Log.e("dil", "alarm: wake lock", t);
        }
        final Ring mine = new Ring(n, lock);
        synchronized (this) {
            Ring was = rings.put(id, mine);
            if (was != null) release(was.lock);   // the same alarm again: one ring of it
            goForeground(id, n);
            foregroundId = id;
        }
        DilAlarm.forget(this, id);

        final Context app = getApplicationContext();
        ringing.add(id);
        Thread t = new Thread(null, new Runnable() {
            @Override
            public void run() {
                if (load()) {
                    try {
                        nativeFire(app, id, o.optString("payload"), o.optString("task"));
                    } catch (Throwable e) {
                        Log.e("dil", "alarm: task threw", e);
                    }
                }
                ringOver(id, mine);
            }
        }, "dil-alarm-" + id, 4 << 20);
        t.start();
        return START_NOT_STICKY;
    }

    // A ring's thread: its task is over.
    private void ringOver(int id, Ring mine) {
        synchronized (this) {
            // The same alarm rang again meanwhile: that ring owns the record, the
            // wake lock and the notification now (this one's lock went when it
            // was replaced), so this one's end takes nothing down.
            if (rings.get(id) != mine)
                return;
            ringing.remove(id);
            Ring r = rings.remove(id);
            if (r != null) release(r.lock);
            if (rings.isEmpty()) {
                stopForeground(true);
                DilAlarm.dismissNotification(getApplicationContext(), id);
                // Not if a ring was asked for since: the service is that one's.
                stopSelfResult(lastStartId);
                return;
            }
            if (foregroundId == id) {
                // Another ring's notification becomes the foreground one, so
                // this one's can go (a foreground notification cannot).
                Map.Entry<Integer, Ring> next = rings.entrySet().iterator().next();
                goForeground(next.getKey(), next.getValue().notification);
                foregroundId = next.getKey();
            }
        }
        DilAlarm.dismissNotification(getApplicationContext(), id);
    }

    private static void release(PowerManager.WakeLock lock) {
        try {
            if (lock != null && lock.isHeld()) lock.release();
        } catch (Throwable t) {
            // nothing: the lock had a timeout anyway
        }
    }

    private void goForeground(int id, Notification n) {
        int nid = DilAlarm.NOTIFY_BASE + id;
        try {
            if (Build.VERSION.SDK_INT >= 34) {
                // systemExempted is what an alarm clock's ring is allowed to
                // use; mediaPlayback is the fallback where that is refused.
                try {
                    startForeground(nid, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SYSTEM_EXEMPTED);
                } catch (Throwable e) {
                    startForeground(nid, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
                }
            } else if (Build.VERSION.SDK_INT >= 29) {
                startForeground(nid, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                startForeground(nid, n);
            }
        } catch (Throwable t) {
            Log.e("dil", "alarm: startForeground", t);
        }
    }

    @Override
    public void onDestroy() {
        synchronized (this) {
            for (Ring r : rings.values())
                release(r.lock);
            rings.clear();
        }
        super.onDestroy();
    }
}
