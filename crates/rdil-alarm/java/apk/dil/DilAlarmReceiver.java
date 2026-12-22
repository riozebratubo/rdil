// An alarm falling due, a button on its notification, and the device coming
// back from a reboot, an update or a clock change. Firing
// starts the foreground service; nothing here loads libmain.so.
package dil;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

public final class DilAlarmReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent i) {
        String a = i != null ? i.getAction() : null;
        if (a == null) return;
        android.util.Log.i(DilAlarm.TAG, "alarm: receiver " + a);
        if (a.equals(DilAlarm.ACTION_FIRE)) {
            DilAlarm.fire(c, i.getIntExtra("dil_id", 0));
        } else if (a.equals(DilAlarm.ACTION_BUTTON)) {
            DilAlarmService.button(c, i.getIntExtra("dil_id", 0), i.getStringExtra("dil_action"),
                                   i.getStringExtra("dil_payload"));
        } else if (a.equals(Intent.ACTION_BOOT_COMPLETED) || a.equals(Intent.ACTION_MY_PACKAGE_REPLACED)
                   || a.equals(Intent.ACTION_TIME_CHANGED) || a.equals(Intent.ACTION_TIMEZONE_CHANGED)) {
            DilAlarm.rearmAll(c);
        }
    }
}
