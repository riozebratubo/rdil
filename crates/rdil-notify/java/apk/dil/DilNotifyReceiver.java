// A scheduled notification falling due, and the device coming back from a
// reboot or the app from an update. Both are handled in
// Java alone: nothing here loads libmain.so.
package dil;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

public final class DilNotifyReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent i) {
        String a = i != null ? i.getAction() : null;
        if (a == null) return;
        if (a.equals(DilNotify.ACTION_ALARM)) {
            DilNotify.fire(c, i.getIntExtra("dil_id", 0));
        } else if (a.equals(Intent.ACTION_BOOT_COMPLETED) || a.equals(Intent.ACTION_MY_PACKAGE_REPLACED)) {
            DilNotify.armAll(c);
        }
    }
}
