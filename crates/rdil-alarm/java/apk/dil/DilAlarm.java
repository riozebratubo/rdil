// dil::alarm's Java half: arming AlarmManager's alarm clock,
// the alarm's notification, and the record of every alarm armed, so a reboot
// or a time change can arm them again.
//
// In the APK's classes.dex: the receiver and the service beside it are
// instantiated by the system from the manifest, often in a process where no
// native code has run. dil_app(... ALARMS) compiles these and merges their
// manifest entries (dil/alarm/android/manifest.xml).
//
// State lives in one SharedPreferences file, "dil.alarm": "a.<id>" is an
// armed alarm, as JSON. Called from dil_alarm_android.cpp through JNI on
// whatever thread asked, and from the receiver and the service; everything
// here is safe off the main thread.
package dil;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Map;

public final class DilAlarm {
    static final String TAG   = "dil";
    static final String PREFS = "dil.alarm";
    static final String ACTION_FIRE   = "dil.alarm.FIRE";
    static final String ACTION_BUTTON = "dil.alarm.BUTTON";
    // The alarm's notification id: its own id in a band of DIL's, clear of the
    // app's and of dil::notify's.
    static final int NOTIFY_BASE = 0x7a000000;

    private DilAlarm() {}

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    static int immutable() {
        return Build.VERSION.SDK_INT >= 23 ? PendingIntent.FLAG_IMMUTABLE : 0;
    }

    static String appLabel(Context c) {
        try {
            CharSequence l = c.getPackageManager().getApplicationLabel(c.getApplicationInfo());
            return l != null ? l.toString() : c.getPackageName();
        } catch (Throwable t) {
            return c.getPackageName();
        }
    }

    // The status-bar icon: the app's res/drawable-*/ic_notification.png when it
    // ships one (white on transparent, as Android draws a small icon -- an
    // opaque launcher icon comes out a plain square), else the launcher icon.
    static int smallIcon(Context c) {
        int icon = c.getResources().getIdentifier("ic_notification", "drawable", c.getPackageName());
        if (icon == 0) icon = c.getApplicationInfo().icon;
        return icon != 0 ? icon : android.R.drawable.ic_lock_idle_alarm;
    }

    //-------------------------------------------------------------------------
    // Arming
    //-------------------------------------------------------------------------

    // The broadcast that fires the alarm `id`.
    static PendingIntent fireIntent(Context c, int id, int flags) {
        Intent i = new Intent(c, DilAlarmReceiver.class);
        i.setAction(ACTION_FIRE);
        i.setData(Uri.parse("dil-alarm://" + id));
        i.putExtra("dil_id", id);
        return PendingIntent.getBroadcast(c, id, i, flags | immutable());
    }

    // The app, brought up over the lock screen: what the full-screen intent,
    // the notification's tap and the status bar's alarm icon open.
    static Intent launchIntent(Context c, String payload, boolean wake) {
        Intent launch = c.getPackageManager().getLaunchIntentForPackage(c.getPackageName());
        if (launch == null) launch = new Intent(Intent.ACTION_MAIN);
        launch.setPackage(c.getPackageName());
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP
                        | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
        if (payload != null) launch.putExtra("dil_payload", payload);
        if (wake) launch.putExtra("dil_wake", true);
        return launch;
    }

    static PendingIntent openIntent(Context c, int id, String payload, boolean wake) {
        Intent i = launchIntent(c, payload, wake);
        // Distinct per alarm and per kind, so one alarm's extras never replace another's.
        i.setData(Uri.parse("dil-alarm://" + id + (wake ? "/wake" : "/open")));
        return PendingIntent.getActivity(c, id, i, PendingIntent.FLAG_UPDATE_CURRENT | immutable());
    }

    // actions: id, label, id, label ...
    public static boolean set(Context c, int id, String title, String body, String payload, String task,
                              String channel, String[] actions, long at) {
        try {
            JSONObject o = new JSONObject();
            o.put("title", title == null ? "" : title);
            o.put("body", body == null ? "" : body);
            o.put("payload", payload == null ? "" : payload);
            o.put("task", task == null || task.isEmpty() ? "alarm" : task);
            o.put("channel", channel == null || channel.isEmpty() ? "alarm.ring" : channel);
            JSONArray a = new JSONArray();
            if (actions != null)
                for (int i = 0; i + 1 < actions.length && i < 6; i += 2) {
                    JSONObject x = new JSONObject();
                    x.put("id", actions[i]);
                    x.put("label", actions[i + 1]);
                    a.put(x);
                }
            o.put("actions", a);
            o.put("at", at);
            prefs(c).edit().putString("a." + id, o.toString()).apply();
            arm(c, id, o);
            Log.i(TAG, "alarm: set " + id + " at " + at + " (stored)");
            return true;
        } catch (Throwable t) {
            Log.e(TAG, "alarm: set " + id, t);
            return false;
        }
    }

    static void arm(Context c, int id, JSONObject o) {
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        long at = o.optLong("at");
        PendingIntent fire = fireIntent(c, id, PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent show = openIntent(c, id, o.optString("payload"), false);
        // setAlarmClock: exact, allowed while idle, the alarm icon in the status
        // bar and the next alarm on the lock screen. Android 12+ needs
        // SCHEDULE_EXACT_ALARM or USE_EXACT_ALARM for it; without either it
        // throws, and the inexact call is what is left.
        try {
            am.setAlarmClock(new AlarmManager.AlarmClockInfo(at, show), fire);
        } catch (SecurityException e) {
            Log.e(TAG, "alarm: no exact alarms; " + id + " will be inexact", e);
            am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, fire);
        }
    }

    public static void cancel(Context c, int id) {
        try {
            Log.i(TAG, "alarm: cancel " + id);
            SharedPreferences p = prefs(c);
            p.edit().remove("a." + id).apply();
            PendingIntent pi = fireIntent(c, id, PendingIntent.FLAG_NO_CREATE);
            if (pi != null) {
                ((AlarmManager) c.getSystemService(Context.ALARM_SERVICE)).cancel(pi);
                pi.cancel();
            }
            dismissNotification(c, id);
        } catch (Throwable t) {
            Log.e(TAG, "alarm: cancel " + id, t);
        }
    }

    public static void cancelAll(Context c) {
        try {
            for (Map.Entry<String, ?> e : prefs(c).getAll().entrySet())
                if (e.getKey().startsWith("a."))
                    cancel(c, Integer.parseInt(e.getKey().substring(2)));
        } catch (Throwable t) {
            Log.e(TAG, "alarm: cancelAll", t);
        }
    }

    // After a reboot, an update, or the clock or the zone moving: every stored
    // alarm armed again; one whose moment has passed fires now.
    static void rearmAll(Context c) {
        try {
            long now = System.currentTimeMillis();
            Map<String, ?> all = prefs(c).getAll();
            Log.i(TAG, "alarm: rearm: " + all.size() + " stored");
            for (Map.Entry<String, ?> e : all.entrySet()) {
                if (!e.getKey().startsWith("a.")) continue;
                int id = Integer.parseInt(e.getKey().substring(2));
                JSONObject o = new JSONObject((String) e.getValue());
                boolean past = o.optLong("at") <= now;
                Log.i(TAG, "alarm: rearm " + id + " at " + o.optLong("at") + (past ? ": fires now" : ": armed"));
                if (past) fire(c, id);
                else arm(c, id, o);
            }
        } catch (Throwable t) {
            Log.e(TAG, "alarm: rearmAll", t);
        }
    }

    //-------------------------------------------------------------------------
    // Firing
    //-------------------------------------------------------------------------

    // The receiver's: the alarm fell due. The foreground service rings it.
    static void fire(Context c, int id) {
        try {
            String s = prefs(c).getString("a." + id, null);
            if (s == null) return;
            Intent i = new Intent(c, DilAlarmService.class);
            i.putExtra("dil_id", id);
            if (Build.VERSION.SDK_INT >= 26) c.startForegroundService(i);
            else c.startService(i);
        } catch (Throwable t) {
            Log.e(TAG, "alarm: fire " + id, t);
        }
    }

    static JSONObject stored(Context c, int id) {
        try {
            String s = prefs(c).getString("a." + id, null);
            return s == null ? null : new JSONObject(s);
        } catch (Throwable t) {
            return null;
        }
    }

    // The alarm rang (or was cancelled): its record is spent.
    static void forget(Context c, int id) {
        Log.i(TAG, "alarm: forget " + id);
        prefs(c).edit().remove("a." + id).apply();
    }

    //-------------------------------------------------------------------------
    // The notification
    //-------------------------------------------------------------------------

    // A channel that makes no sound and no vibration of its own -- the task
    // rings -- of high importance, so the full-screen intent and the heads-up
    // are allowed, and let through Do Not Disturb when the person lets it.
    static String ensureChannel(Context c, String id) {
        if (Build.VERSION.SDK_INT < 26) return id;
        NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm.getNotificationChannel(id) == null) {
            NotificationChannel ch = new NotificationChannel(id, appLabel(c) + " alarms",
                                                             NotificationManager.IMPORTANCE_HIGH);
            ch.setSound(null, null);
            ch.enableVibration(false);
            ch.setBypassDnd(true);
            ch.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
            nm.createNotificationChannel(ch);
        }
        return id;
    }

    static PendingIntent buttonIntent(Context c, int id, String action, String payload, int n) {
        Intent i = new Intent(c, DilAlarmReceiver.class);
        i.setAction(ACTION_BUTTON);
        i.setData(Uri.parse("dil-alarm://" + id + "/" + action));
        i.putExtra("dil_id", id);
        i.putExtra("dil_action", action);
        i.putExtra("dil_payload", payload);
        return PendingIntent.getBroadcast(c, id * 8 + n + 1, i, PendingIntent.FLAG_UPDATE_CURRENT | immutable());
    }

    @SuppressWarnings("deprecation")
    static Notification build(Context c, int id, JSONObject o) {
        String channel = ensureChannel(c, o.optString("channel", "alarm.ring"));
        String payload = o.optString("payload");
        Notification.Builder b = Build.VERSION.SDK_INT >= 26
            ? new Notification.Builder(c, channel) : new Notification.Builder(c);
        b.setSmallIcon(smallIcon(c))
         .setContentTitle(o.optString("title"))
         .setContentText(o.optString("body"))
         .setCategory(Notification.CATEGORY_ALARM)
         .setPriority(Notification.PRIORITY_MAX)
         .setVisibility(Notification.VISIBILITY_PUBLIC)
         .setOngoing(true)
         .setAutoCancel(false)
         .setOnlyAlertOnce(true)
         .setWhen(System.currentTimeMillis())
         .setShowWhen(true)
         .setContentIntent(openIntent(c, id, payload, false))
         .setFullScreenIntent(openIntent(c, id, payload, true), true);
        if (Build.VERSION.SDK_INT < 26) b.setDefaults(0);
        JSONArray a = o.optJSONArray("actions");
        if (a != null)
            for (int i = 0; i < a.length() && i < 3; ++i) {
                JSONObject x = a.optJSONObject(i);
                if (x == null) continue;
                b.addAction(new Notification.Action.Builder(null, x.optString("label"),
                        buttonIntent(c, id, x.optString("id"), payload, i)).build());
            }
        return b.build();
    }

    public static void dismissNotification(Context c, int id) {
        try {
            ((NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE)).cancel(NOTIFY_BASE + id);
        } catch (Throwable t) {
            Log.e(TAG, "alarm: dismissNotification", t);
        }
    }

    //-------------------------------------------------------------------------
    // Android 14: the full-screen intent permission
    //-------------------------------------------------------------------------

    public static boolean canUseFullScreenIntent(Context c) {
        if (Build.VERSION.SDK_INT < 34) return true;
        try {
            return ((NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE)).canUseFullScreenIntent();
        } catch (Throwable t) {
            return true;
        }
    }

    public static void openFullScreenIntentSettings(Context c) {
        if (Build.VERSION.SDK_INT < 34) return;
        try {
            Intent i = new Intent(Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT,
                                  Uri.parse("package:" + c.getPackageName()));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            c.startActivity(i);
        } catch (Throwable t) {
            Log.e(TAG, "alarm: full-screen intent settings", t);
        }
    }

    //-------------------------------------------------------------------------
    // Over the lock screen or not: the activity's window flags
    //-------------------------------------------------------------------------

    // `c` is the activity when native code runs in one (dil::android::context());
    // from a service or a receiver there is no window to change.
    public static void setLockScreenMode(Context c, boolean on) {
        try {
            if (c instanceof DilActivity) ((DilActivity) c).setLockScreenMode(on);
        } catch (Throwable t) {
            Log.e(TAG, "alarm: setLockScreenMode", t);
        }
    }
}
