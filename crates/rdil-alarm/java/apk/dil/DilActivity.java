// The app's activity for an alarm clock: NativeActivity, so
// android_main and everything DIL's host does are unchanged, plus two things
// a plain NativeActivity cannot do:
//
//   * when the intent that starts or returns to it says so (dil_wake, the
//     alarm's full-screen intent), it shows over the lock screen and turns
//     the screen on;
//   * a new intent (launchMode singleTask: the full-screen intent or the
//     notification's tap reaching an app already up) is handed to native code
//     as a tap, through dil::notify's queue, since onNewIntent never reaches
//     native code by itself.
//
// The app's manifest names it in place of android.app.NativeActivity, with
// android:launchMode="singleTask" and the same meta-data (android.app.lib_name).
package dil;

import android.app.NativeActivity;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.view.WindowManager;

public class DilActivity extends NativeActivity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        take(getIntent(), state == null);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        take(intent, true);
    }

    @SuppressWarnings("deprecation")
    private void take(Intent i, boolean fresh) {
        if (i == null) return;
        boolean wake = i.getBooleanExtra("dil_wake", false);
        if (wake) {
            if (Build.VERSION.SDK_INT >= 27) {
                setShowWhenLocked(true);
                setTurnScreenOn(true);
            } else {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                                     | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
            }
        }
        String payload = i.getStringExtra("dil_payload");
        if (fresh && payload != null && !payload.isEmpty() && !i.getBooleanExtra("dil_tap_taken", false)) {
            i.putExtra("dil_tap_taken", true);
            DilNotify.queueTap(this, i.getIntExtra("dil_id", 0), "alarm", payload);
        }
    }

    // Back to an ordinary window once the ring is over: native code asks for it
    // through dil::android (the next alarm's intent sets it again).
    public void setLockScreenMode(final boolean on) {
        runOnUiThread(new Runnable() {
            @Override
            @SuppressWarnings("deprecation")
            public void run() {
                if (Build.VERSION.SDK_INT >= 27) {
                    setShowWhenLocked(on);
                    setTurnScreenOn(on);
                } else if (on) {
                    getWindow().addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                                         | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
                } else {
                    getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                                           | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
                }
            }
        });
    }
}
