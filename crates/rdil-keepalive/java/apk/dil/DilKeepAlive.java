// dil::keepalive's Java half (dil/keepalive/dil_keepalive.h): a foreground
// service that keeps the app's process up behind a quiet notification, watches
// content URIs and calls the app's task when they change.
//
// In classes.dex with DilKeepAliveReceiver, declared by dil_app(... KEEP_ALIVE)'s
// manifest fragment. The options live in SharedPreferences, so the service the
// system brings back (START_STICKY) or the receiver starts after a reboot runs
// as the app last asked. Its callback is nativeChanged(), registered from
// JNI_OnLoad when libmain.so is loaded (dil/app/dil_app_jni.cpp).
package dil;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.database.ContentObserver;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.util.Log;

import java.util.ArrayList;

public final class DilKeepAlive extends Service {
    static final String TAG     = "dil";
    static final String PREFS   = "dil.keepalive";
    static final String CHANNEL = "dil.keepalive";
    static final int    NOTE_ID = 0x4b41;   // "KA"

    static boolean loaded;

    static native void nativeChanged(Context c, String task, String data);

    static synchronized boolean load() {
        if (!loaded) {
            try {
                System.loadLibrary("main");
                loaded = true;
            } catch (Throwable t) {
                Log.e(TAG, "keepalive: cannot load libmain.so", t);
            }
        }
        return loaded;
    }

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    //-------------------------------------------------------------------------
    // What dil_keepalive_android.cpp calls
    //-------------------------------------------------------------------------

    public static boolean start(Context c, String task, String data, String title, String text, String[] uris,
                                long delay, boolean boot, boolean network) {
        StringBuilder u = new StringBuilder();
        for (String s : uris) {
            if (u.length() > 0) u.append('\n');
            u.append(s);
        }
        prefs(c).edit().putBoolean("on", true).putString("task", task).putString("data", data)
            .putString("title", title).putString("text", text).putString("uris", u.toString())
            .putLong("delay", delay).putBoolean("boot", boot).putBoolean("network", network).apply();
        return launch(c);
    }

    public static void stop(Context c) {
        prefs(c).edit().putBoolean("on", false).apply();
        try {
            c.stopService(new Intent(c, DilKeepAlive.class));
        } catch (Throwable t) {
            Log.e(TAG, "keepalive: stop", t);
        }
    }

    public static boolean enabled(Context c) {
        return prefs(c).getBoolean("on", false);
    }

    public static void setText(Context c, String title, String text) {
        SharedPreferences p = prefs(c);
        if (title.equals(p.getString("title", "")) && text.equals(p.getString("text", ""))) return;
        p.edit().putString("title", title).putString("text", text).apply();
        if (!enabled(c)) return;
        try {
            NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
            nm.notify(NOTE_ID, build(c));
        } catch (Throwable t) {
            Log.w(TAG, "keepalive: setText", t);
        }
    }

    static boolean launch(Context c) {
        try {
            Intent i = new Intent(c, DilKeepAlive.class);
            if (Build.VERSION.SDK_INT >= 26) c.startForegroundService(i);
            else c.startService(i);
            return true;
        } catch (Throwable t) {
            // Android 12+: not while the app is in the background.
            Log.e(TAG, "keepalive: cannot start the service", t);
            return false;
        }
    }

    //-------------------------------------------------------------------------
    // The notification
    //-------------------------------------------------------------------------

    static Notification build(Context c) {
        SharedPreferences p = prefs(c);
        Notification.Builder b;
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm.getNotificationChannel(CHANNEL) == null) {
                NotificationChannel ch = new NotificationChannel(CHANNEL, "Background", NotificationManager.IMPORTANCE_MIN);
                ch.setShowBadge(false);
                nm.createNotificationChannel(ch);
            }
            b = new Notification.Builder(c, CHANNEL);
        } else {
            b = new Notification.Builder(c);
            b.setPriority(Notification.PRIORITY_MIN);
        }
        // An app with no icon of its own: a foreground service's notification
        // without one is refused, and the system then kills the app.
        int icon = c.getApplicationInfo().icon;
        if (icon == 0) icon = android.R.drawable.stat_notify_sync;
        b.setSmallIcon(icon)
         .setContentTitle(p.getString("title", ""))
         .setContentText(p.getString("text", ""))
         .setOngoing(true)
         .setShowWhen(false);
        Intent open = c.getPackageManager().getLaunchIntentForPackage(c.getPackageName());
        if (open != null) {
            int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 23 ? PendingIntent.FLAG_IMMUTABLE : 0);
            b.setContentIntent(PendingIntent.getActivity(c, NOTE_ID, open, flags));
        }
        return b.build();
    }

    //-------------------------------------------------------------------------
    // The service
    //-------------------------------------------------------------------------

    private final ArrayList<ContentObserver> observers = new ArrayList<ContentObserver>();
    private ConnectivityManager.NetworkCallback netCallback;
    private Handler handler;
    private final Runnable fire = new Runnable() {
        @Override
        public void run() {
            changed();
        }
    };

    @Override
    public IBinder onBind(Intent i) { return null; }

    void changed() {
        SharedPreferences p = prefs(this);
        String task = p.getString("task", "");
        if (task.isEmpty() || !load()) return;
        try {
            nativeChanged(getApplicationContext(), task, p.getString("data", ""));
        } catch (Throwable t) {
            Log.e(TAG, "keepalive: the task could not be called", t);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        SharedPreferences p = prefs(this);
        try {
            if (Build.VERSION.SDK_INT >= 34)
                startForeground(NOTE_ID, build(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
            else
                startForeground(NOTE_ID, build(this));
        } catch (Throwable t) {
            Log.e(TAG, "keepalive: cannot go foreground", t);
            stopSelf();
            return START_NOT_STICKY;
        }
        if (!p.getBoolean("on", false)) {
            stopSelf();
            return START_NOT_STICKY;
        }
        if (handler == null) handler = new Handler(Looper.getMainLooper());
        for (ContentObserver o : observers) getContentResolver().unregisterContentObserver(o);
        observers.clear();
        final long delay = Math.max(0, p.getLong("delay", 3000));
        for (String u : p.getString("uris", "").split("\n")) {
            if (u.isEmpty()) continue;
            ContentObserver o = new ContentObserver(handler) {
                @Override
                public void onChange(boolean self) {
                    handler.removeCallbacks(fire);
                    handler.postDelayed(fire, delay);
                }
            };
            try {
                getContentResolver().registerContentObserver(Uri.parse(u), true, o);
                observers.add(o);
            } catch (Throwable t) {
                Log.e(TAG, "keepalive: cannot watch " + u, t);
            }
        }
        // A network that comes up (Wi-Fi joined, back home): the task runs, a
        // few seconds later so the network settles. Validated or not: a home
        // server needs no internet.
        if (netCallback != null) {
            try {
                ((ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE)).unregisterNetworkCallback(netCallback);
            } catch (Throwable t) {
            }
            netCallback = null;
        }
        if (p.getBoolean("network", false) && Build.VERSION.SDK_INT >= 24) {
            netCallback = new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network n) {
                    handler.removeCallbacks(fire);
                    handler.postDelayed(fire, Math.max(delay, 4000));
                }
            };
            try {
                ((ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE)).registerDefaultNetworkCallback(netCallback);
            } catch (Throwable t) {
                Log.e(TAG, "keepalive: cannot watch the network", t);
                netCallback = null;
            }
        }
        // Whatever changed while nothing was watching.
        handler.removeCallbacks(fire);
        handler.postDelayed(fire, 1000);
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        for (ContentObserver o : observers) getContentResolver().unregisterContentObserver(o);
        observers.clear();
        if (netCallback != null) {
            try {
                ((ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE)).unregisterNetworkCallback(netCallback);
            } catch (Throwable t) {
            }
            netCallback = null;
        }
        if (handler != null) handler.removeCallbacks(fire);
        super.onDestroy();
    }
}
