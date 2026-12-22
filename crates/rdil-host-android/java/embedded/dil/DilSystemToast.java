// dil::toast::system_show(): android.widget.Toast itself.
//
// Embedded in libmain.so as a dex of its own (dil::notify::kSystemToastDex),
// linked only when an app names system_show() -- no classes.dex, no flag.
package dil;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.widget.Toast;

public final class DilSystemToast {
    private DilSystemToast() {}

    public static void show(Context c, final String text, final boolean longer) {
        final Context app = c.getApplicationContext() != null ? c.getApplicationContext() : c;
        new Handler(Looper.getMainLooper()).post(new Runnable() {
            @Override
            public void run() {
                Toast.makeText(app, text, longer ? Toast.LENGTH_LONG : Toast.LENGTH_SHORT).show();
            }
        });
    }
}
