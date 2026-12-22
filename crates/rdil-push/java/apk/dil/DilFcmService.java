// Firebase Messaging's service for a DIL app.
//
// Every message is kept for the native side (dil::push's message hook, now if
// the app is running, else when it next runs). With the app closed, two data
// keys are acted on here, in Java, with no native code needed:
//   dil_title / dil_body [dil_payload, dil_channel]   a local notification
//   dil_task [dil_data]                               that dil::work task, now
package dil;

import android.util.Log;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;

import java.util.Map;

public final class DilFcmService extends FirebaseMessagingService {
    @Override
    public void onNewToken(String token) {
        DilFcm.setToken(this, token);
    }

    @Override
    public void onMessageReceived(RemoteMessage m) {
        try {
            Map<String, String> d = m.getData();
            String title = d.get("dil_title"), body = d.get("dil_body");
            if (title != null || body != null) {
                String ch = d.get("dil_channel");
                DilNotify.show(this, 0, ch == null ? "default" : ch, title == null ? "" : title,
                               body == null ? "" : body, d.get("dil_payload"), -1, 100, false, false);
            }
            String task = d.get("dil_task");
            if (task != null && !task.isEmpty()) {
                String data = d.get("dil_data");
                String id = m.getMessageId() == null ? Long.toString(System.currentTimeMillis()) : m.getMessageId();
                DilWork.runNow(this, "dil.push:" + id, task, data == null ? "" : data);
            }
        } catch (Throwable t) {
            Log.e("dil", "push: onMessageReceived", t);
        }
        DilFcm.keep(this, m);
        DilFcm.poke();
    }
}
