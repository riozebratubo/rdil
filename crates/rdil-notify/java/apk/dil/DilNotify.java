// dil::notify's Java half: posting, scheduling, and
// the queue of taps the native side drains.
//
// In the APK's classes.dex, not in libmain.so like the input method bridge:
// the receiver and the tap trampoline beside it are instantiated by the system
// from the manifest, often in a process where no native code has run -- a
// scheduled notification goes off with the app long gone, and is posted from
// here without loading libmain.so at all. dil_app(... NOTIFICATIONS) compiles
// these and merges their manifest entries (dil/notify/android/manifest.xml).
//
// State lives in one SharedPreferences file, "dil.notify":
//   next        the last id handed out
//   s.<id>      a scheduled notification, as JSON
//   taps        taps not yet handed to native code, as a JSON array
//
// Called from dil_notify_android.cpp through JNI, on whatever thread asked;
// everything here is safe off the main thread.
package dil;

import android.app.Activity;
import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Map;

public final class DilNotify {
    static final String TAG   = "dil";
    static final String PREFS = "dil.notify";
    static final String ACTION_ALARM = "dil.notify.ALARM";

    private DilNotify() {}

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    // Ids DIL picks count down from the top, so they never meet the small ones
    // an app picks itself.
    static synchronized int nextId(Context c) {
        SharedPreferences p = prefs(c);
        int n = p.getInt("next", 0x7ff00000) - 1;
        if (n < 0x70000000) n = 0x7ff00000 - 1;
        p.edit().putInt("next", n).apply();
        return n;
    }

    static NotificationManager manager(Context c) {
        return (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
    }

    static String appLabel(Context c) {
        try {
            CharSequence l = c.getPackageManager().getApplicationLabel(c.getApplicationInfo());
            return l != null ? l.toString() : c.getPackageName();
        } catch (Throwable t) {
            return c.getPackageName();
        }
    }

    //-------------------------------------------------------------------------
    // Channels
    //-------------------------------------------------------------------------

    static int importanceOf(int dil) {
        if (Build.VERSION.SDK_INT < 26) return 0;
        switch (dil) {
            case 0:  return NotificationManager.IMPORTANCE_LOW;
            case 2:  return NotificationManager.IMPORTANCE_HIGH;
            default: return NotificationManager.IMPORTANCE_DEFAULT;
        }
    }

    public static void createChannel(Context c, String id, String name, String description, int importance) {
        if (Build.VERSION.SDK_INT < 26) return;
        try {
            NotificationChannel ch = new NotificationChannel(id,
                (name == null || name.isEmpty()) ? id : name, importanceOf(importance));
            if (description != null && !description.isEmpty()) ch.setDescription(description);
            manager(c).createNotificationChannel(ch);
        } catch (Throwable t) {
            Log.e(TAG, "notify: createChannel " + id, t);
        }
    }

    static String ensureChannel(Context c, String id) {
        if (id == null || id.isEmpty()) id = "default";
        if (Build.VERSION.SDK_INT < 26) return id;
        NotificationManager nm = manager(c);
        if (nm.getNotificationChannel(id) == null)
            createChannel(c, id, id.equals("default") ? appLabel(c) : id, "", 1);
        return id;
    }

    //-------------------------------------------------------------------------
    // Posting
    //-------------------------------------------------------------------------

    // The status-bar icon: the app's res/drawable-*/ic_notification.png when it
    // ships one (white on transparent, as Android draws a small icon -- an
    // opaque launcher icon comes out a plain square), else the launcher icon.
    static int smallIcon(Context c) {
        int icon = c.getResources().getIdentifier("ic_notification", "drawable", c.getPackageName());
        if (icon == 0) icon = c.getApplicationInfo().icon;
        return icon != 0 ? icon : android.R.drawable.ic_dialog_info;
    }

    static int immutable() {
        return Build.VERSION.SDK_INT >= 23 ? PendingIntent.FLAG_IMMUTABLE : 0;
    }

    static PendingIntent tapIntent(Context c, int id, String payload) {
        Intent i = new Intent(c, DilNotifyTap.class);
        i.putExtra("dil_id", id);
        i.putExtra("dil_payload", payload == null ? "" : payload);
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_HISTORY
                   | Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS);
        // The data makes each id's intent distinct to the system, so one
        // notification's payload never replaces another's.
        i.setData(Uri.parse("dil-notify://" + id));
        return PendingIntent.getActivity(c, id, i, PendingIntent.FLAG_UPDATE_CURRENT | immutable());
    }

    @SuppressWarnings("deprecation")
    public static int show(Context c, int id, String channel, String title, String body, String payload,
                           int progress, int max, boolean ongoing, boolean silent) {
        try {
            if (id == 0) id = nextId(c);
            channel = ensureChannel(c, channel);
            Notification.Builder b = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(c, channel) : new Notification.Builder(c);
            b.setSmallIcon(smallIcon(c))
             .setContentTitle(title)
             .setContentText(body)
             .setContentIntent(tapIntent(c, id, payload))
             .setAutoCancel(!ongoing)
             .setOngoing(ongoing)
             .setWhen(System.currentTimeMillis())
             .setShowWhen(true);
            if (body != null && body.length() > 40)
                b.setStyle(new Notification.BigTextStyle().bigText(body));
            if (progress >= 0 || progress == -2)
                b.setProgress(Math.max(max, 1), Math.max(progress, 0), progress == -2);
            if (silent || progress >= 0 || progress == -2) {
                b.setOnlyAlertOnce(true);
                if (Build.VERSION.SDK_INT < 26) b.setDefaults(0);
            }
            // Silent whatever the channel says: a notification in a group that
            // only lets the group's summary alert -- and there is no summary.
            if (silent && Build.VERSION.SDK_INT >= 26)
                b.setGroup("dil.silent").setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY);
            manager(c).notify(id, b.build());
            return id;
        } catch (Throwable t) {
            Log.e(TAG, "notify: show", t);
            return 0;
        }
    }

    public static void cancel(Context c, int id) {
        try {
            manager(c).cancel(id);
            unschedule(c, id);
        } catch (Throwable t) {
            Log.e(TAG, "notify: cancel", t);
        }
    }

    public static void cancelAll(Context c) {
        try {
            manager(c).cancelAll();
            SharedPreferences p = prefs(c);
            for (Map.Entry<String, ?> e : p.getAll().entrySet())
                if (e.getKey().startsWith("s."))
                    unschedule(c, Integer.parseInt(e.getKey().substring(2)));
        } catch (Throwable t) {
            Log.e(TAG, "notify: cancelAll", t);
        }
    }

    public static boolean permitted(Context c) {
        try {
            if (Build.VERSION.SDK_INT >= 33 &&
                c.checkSelfPermission("android.permission.POST_NOTIFICATIONS") != PackageManager.PERMISSION_GRANTED)
                return false;
            return manager(c).areNotificationsEnabled();
        } catch (Throwable t) {
            return false;
        }
    }

    //-------------------------------------------------------------------------
    // Scheduling
    //-------------------------------------------------------------------------

    public static boolean canScheduleExact(Context c) {
        if (Build.VERSION.SDK_INT < 31) return true;
        try {
            return ((AlarmManager) c.getSystemService(Context.ALARM_SERVICE)).canScheduleExactAlarms();
        } catch (Throwable t) {
            return false;
        }
    }

    public static void openExactAlarmSettings(Context c) {
        if (Build.VERSION.SDK_INT < 31) return;
        try {
            Intent i = new Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM,
                                  Uri.parse("package:" + c.getPackageName()));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            c.startActivity(i);
        } catch (Throwable t) {
            Log.e(TAG, "notify: exact alarm settings", t);
        }
    }

    public static int schedule(Context c, int id, String channel, String title, String body, String payload,
                               boolean silent, long at, long repeat) {
        try {
            if (id == 0) id = nextId(c);
            JSONObject o = new JSONObject();
            o.put("channel", channel == null ? "default" : channel);
            o.put("title", title == null ? "" : title);
            o.put("body", body == null ? "" : body);
            o.put("payload", payload == null ? "" : payload);
            o.put("silent", silent);
            o.put("at", at);
            o.put("repeat", repeat > 0 ? Math.max(repeat, 60000L) : 0L);
            prefs(c).edit().putString("s." + id, o.toString()).apply();
            arm(c, id, at);
            return id;
        } catch (Throwable t) {
            Log.e(TAG, "notify: schedule", t);
            return 0;
        }
    }

    static PendingIntent alarmIntent(Context c, int id, int flags) {
        Intent i = new Intent(c, DilNotifyReceiver.class);
        i.setAction(ACTION_ALARM);
        i.setData(Uri.parse("dil-notify://" + id));
        i.putExtra("dil_id", id);
        return PendingIntent.getBroadcast(c, id, i, flags | immutable());
    }

    static void arm(Context c, int id, long at) {
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        PendingIntent pi = alarmIntent(c, id, PendingIntent.FLAG_UPDATE_CURRENT);
        if (canScheduleExact(c)) {
            if (Build.VERSION.SDK_INT >= 23) am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi);
            else am.setExact(AlarmManager.RTC_WAKEUP, at, pi);
        } else {
            am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi);
        }
    }

    static void unschedule(Context c, int id) {
        SharedPreferences p = prefs(c);
        if (!p.contains("s." + id)) return;
        p.edit().remove("s." + id).apply();
        PendingIntent pi = alarmIntent(c, id, PendingIntent.FLAG_NO_CREATE);
        if (pi != null) {
            ((AlarmManager) c.getSystemService(Context.ALARM_SERVICE)).cancel(pi);
            pi.cancel();
        }
    }

    // The receiver's: one fell due. Posts it and, when it repeats, arms the
    // next one after now (a phone that was off skips the ones it missed).
    static void fire(Context c, int id) {
        try {
            String s = prefs(c).getString("s." + id, null);
            if (s == null) return;
            JSONObject o = new JSONObject(s);
            show(c, id, o.optString("channel"), o.optString("title"), o.optString("body"),
                 o.optString("payload"), -1, 100, false, o.optBoolean("silent"));
            long repeat = o.optLong("repeat");
            if (repeat > 0) {
                long at = o.optLong("at"), now = System.currentTimeMillis();
                if (at <= now) at += ((now - at) / repeat + 1) * repeat;
                o.put("at", at);
                prefs(c).edit().putString("s." + id, o.toString()).apply();
                arm(c, id, at);
            } else {
                prefs(c).edit().remove("s." + id).apply();
            }
        } catch (Throwable t) {
            Log.e(TAG, "notify: fire", t);
        }
    }

    // After a reboot or an update the alarms are gone; the stored ones are not.
    static void armAll(Context c) {
        try {
            for (Map.Entry<String, ?> e : prefs(c).getAll().entrySet()) {
                if (!e.getKey().startsWith("s.")) continue;
                int id = Integer.parseInt(e.getKey().substring(2));
                JSONObject o = new JSONObject((String) e.getValue());
                arm(c, id, Math.max(o.optLong("at"), System.currentTimeMillis() + 1000));
            }
        } catch (Throwable t) {
            Log.e(TAG, "notify: armAll", t);
        }
    }

    //-------------------------------------------------------------------------
    // Taps
    //-------------------------------------------------------------------------

    static synchronized void queueTap(Context c, int id, String source, String payload) {
        try {
            SharedPreferences p = prefs(c);
            JSONArray a = new JSONArray(p.getString("taps", "[]"));
            JSONObject o = new JSONObject();
            o.put("id", id);
            o.put("source", source == null ? "local" : source);
            o.put("payload", payload == null ? "" : payload);
            a.put(o);
            // commit, not apply: the activity it brings up reads it at once.
            p.edit().putString("taps", a.toString()).commit();
        } catch (Throwable t) {
            Log.e(TAG, "notify: queueTap", t);
        }
    }

    // A push message's notification, which the system showed itself (FCM
    // does, for a message with a notification part while the app is not in
    // front): its tap launches the activity with the message's data as
    // extras. Queued once per intent, as a tap with source "push"; the payload
    // is the data's "dil_payload", or all of the data as key=value lines.
    static void launchTap(Activity a) {
        Intent i = a.getIntent();
        if (i == null || i.getExtras() == null) return;
        Bundle x = i.getExtras();
        if (!x.containsKey("google.message_id") || x.getBoolean("dil_tap_taken", false)) return;
        i.putExtra("dil_tap_taken", true);
        String payload = x.getString("dil_payload");
        if (payload == null) {
            StringBuilder b = new StringBuilder();
            for (String k : x.keySet()) {
                if (k.startsWith("google.") || k.startsWith("gcm.") || k.equals("from")
                    || k.equals("collapse_key") || k.startsWith("dil_tap")) continue;
                Object v = x.get(k);
                if (v instanceof String) b.append(k).append('=').append((String) v).append('\n');
            }
            payload = b.toString();
        }
        queueTap(a, 0, "push", payload);
    }

    // Every tap not yet taken, flattened as id, source, payload, id, ...;
    // the queue is emptied.
    public static synchronized String[] takeTaps(Context c) {
        try {
            if (c instanceof Activity) launchTap((Activity) c);
            SharedPreferences p = prefs(c);
            String s = p.getString("taps", null);
            if (s == null) return new String[0];
            p.edit().remove("taps").commit();
            JSONArray a = new JSONArray(s);
            String[] out = new String[a.length() * 3];
            for (int i = 0; i < a.length(); ++i) {
                JSONObject o = a.getJSONObject(i);
                out[i * 3]     = Integer.toString(o.optInt("id"));
                out[i * 3 + 1] = o.optString("source", "local");
                out[i * 3 + 2] = o.optString("payload");
            }
            return out;
        } catch (Throwable t) {
            Log.e(TAG, "notify: takeTaps", t);
            return new String[0];
        }
    }
}
