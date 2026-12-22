// dil::keepalive's background helpers (dil/keepalive/dil_keepalive.h): whether
// the system's battery optimisation leaves the app alone, the system's dialog
// to ask for that, and the phone maker's own screen that also decides whether
// an app may start in the background (Xiaomi's Autostart and its kin), which no
// API asks for or reads.
//
// The makers' screens are activities of their own system apps, by component
// name; each is tried in turn and the app's own info page is the fallback. The
// packages are listed under <queries> in the manifest fragment, without which
// Android 11+ hides them from startActivity().
package dil;

import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;
import android.util.Log;

import java.util.Locale;

public final class DilBackground {
    static final String TAG = "dil";

    private DilBackground() {}

    public static boolean batteryExempt(Context c) {
        if (Build.VERSION.SDK_INT < 23) return true;
        try {
            PowerManager pm = (PowerManager) c.getSystemService(Context.POWER_SERVICE);
            return pm.isIgnoringBatteryOptimizations(c.getPackageName());
        } catch (Throwable t) {
            return false;
        }
    }

    // Android's "Let the app always run in the background?" dialog; its list of
    // apps when the dialog cannot be shown.
    public static boolean requestBatteryExemption(Context c) {
        if (Build.VERSION.SDK_INT < 23) return false;
        Intent i = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                              Uri.parse("package:" + c.getPackageName()));
        if (start(c, i)) return true;
        return start(c, new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
    }

    // The maker's screens, by manufacturer: what each is called in its own
    // settings, and the activities that show it (newest system first).
    static final String[][] SCREENS = {
        { "xiaomi|redmi|poco", "Autostart",
          "com.miui.securitycenter/com.miui.permcenter.autostart.AutoStartManagementActivity" },
        { "huawei|honor", "App launch",
          "com.huawei.systemmanager/com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity",
          "com.huawei.systemmanager/com.huawei.systemmanager.optimize.process.ProtectActivity",
          "com.hihonor.systemmanager/com.hihonor.systemmanager.startupmgr.ui.StartupNormalAppListActivity" },
        { "oppo|realme|oneplus", "Auto launch",
          "com.coloros.safecenter/com.coloros.safecenter.startupapp.StartupAppListActivity",
          "com.coloros.safecenter/com.coloros.safecenter.permission.startup.StartupAppListActivity",
          "com.oppo.safe/com.oppo.safe.permission.startup.StartupAppListActivity" },
        { "vivo|iqoo", "Background startup",
          "com.vivo.permissionmanager/com.vivo.permissionmanager.activity.BgStartUpManagerActivity",
          "com.iqoo.secure/com.iqoo.secure.ui.phoneoptimize.AddWhiteListActivity" },
        { "samsung", "Battery: never sleeping apps",
          "com.samsung.android.lool/com.samsung.android.sm.battery.ui.BatteryActivity" },
        { "asus", "Auto-start manager",
          "com.asus.mobilemanager/com.asus.mobilemanager.autostart.AutoStartActivity" },
    };

    static String[] screensHere() {
        String m = (Build.MANUFACTURER + " " + Build.BRAND).toLowerCase(Locale.ROOT);
        for (String[] s : SCREENS)
            for (String name : s[0].split("\\|"))
                if (m.contains(name)) return s;
        return null;
    }

    // What the maker's screen is called, or "" when this phone's maker is not
    // one that adds one.
    public static String vendorScreen(Context c) {
        String[] s = screensHere();
        return s == null ? "" : s[1];
    }

    public static boolean openVendorScreen(Context c) {
        String[] s = screensHere();
        if (s != null)
            for (int k = 2; k < s.length; ++k) {
                Intent i = new Intent();
                i.setComponent(ComponentName.unflattenFromString(s[k]));
                if (start(c, i)) return true;
            }
        return openAppInfo(c);
    }

    public static boolean openAppInfo(Context c) {
        return start(c, new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                   Uri.parse("package:" + c.getPackageName())));
    }

    static boolean start(Context c, Intent i) {
        try {
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            c.startActivity(i);
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        } catch (SecurityException e) {
            // Not exported on this version of the maker's system app.
            return false;
        } catch (Throwable t) {
            Log.w(TAG, "background: cannot open " + i, t);
            return false;
        }
    }
}
