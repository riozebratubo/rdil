// A notification's tap: a trampoline with no UI.
//
// A NativeActivity cannot be handed a new intent -- onNewIntent never reaches
// native code -- so a tap does not go to it. It comes here: the payload is
// queued (DilNotify.takeTaps, drained by the native side each time the
// activity comes to the front), the app is brought up exactly as its launcher
// icon would bring it up (the task it already has, or a new one), and this
// finishes before it is ever drawn.
package dil;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;

public final class DilNotifyTap extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent i = getIntent();
        if (i != null && state == null)
            DilNotify.queueTap(this, i.getIntExtra("dil_id", 0), "local", i.getStringExtra("dil_payload"));
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
            startActivity(launch);
        }
        finish();
    }
}
