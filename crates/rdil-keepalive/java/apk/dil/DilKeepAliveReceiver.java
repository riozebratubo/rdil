// dil::keepalive after a reboot or an app update: the service comes back when it
// was on when the phone went down (dil/keepalive/dil_keepalive.h).
package dil;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

public final class DilKeepAliveReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent i) {
        if (DilKeepAlive.enabled(c) && DilKeepAlive.prefs(c).getBoolean("boot", true))
            DilKeepAlive.launch(c);
    }
}
