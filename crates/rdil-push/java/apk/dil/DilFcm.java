// dil::push's Java half: the token, topics, and the
// messages kept until native code takes them.
//
// In classes.dex, beside Firebase Messaging itself, only in an app built with
// dil_app(... PUSH). State in SharedPreferences "dil.push":
//   token   the last registration token
//   msgs    messages not yet handed to native code (a JSON array, at most 50)
package dil;

import android.content.Context;
import android.content.SharedPreferences;
import android.util.Log;

import com.google.android.gms.tasks.OnCompleteListener;
import com.google.android.gms.tasks.Task;
import com.google.firebase.messaging.FirebaseMessaging;
import com.google.firebase.messaging.RemoteMessage;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Map;

public final class DilFcm {
    static final String TAG   = "dil";
    static final String PREFS = "dil.push";
    static final int    KEEP  = 50;

    private DilFcm() {}

    // Registered by JNI_OnLoad when libmain.so has dil::push in it: something
    // arrived, take it.
    static native void nativeArrived();

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    // Tells the native side, if it is running and has dil::push in it.
    static void poke() {
        if (!DilWorkService.load()) return;
        try {
            nativeArrived();
        } catch (Throwable t) {
            // UnsatisfiedLinkError: this libmain.so never names dil::push.
        }
    }

    static void setToken(Context c, String token) {
        prefs(c).edit().putString("token", token == null ? "" : token).apply();
        poke();
    }

    public static String token(Context c) {
        return prefs(c).getString("token", "");
    }

    // Asks FCM for the token; the answer is stored and poked like a new one.
    public static void requestToken(final Context c) {
        try {
            FirebaseMessaging.getInstance().getToken().addOnCompleteListener(new OnCompleteListener<String>() {
                @Override
                public void onComplete(Task<String> t) {
                    if (t.isSuccessful() && t.getResult() != null) setToken(c, t.getResult());
                    else Log.e(TAG, "push: no token", t.getException());
                }
            });
        } catch (Throwable t) {
            Log.e(TAG, "push: requestToken", t);
        }
    }

    public static void subscribe(String topic) {
        try {
            FirebaseMessaging.getInstance().subscribeToTopic(topic);
        } catch (Throwable t) {
            Log.e(TAG, "push: subscribe " + topic, t);
        }
    }

    public static void unsubscribe(String topic) {
        try {
            FirebaseMessaging.getInstance().unsubscribeFromTopic(topic);
        } catch (Throwable t) {
            Log.e(TAG, "push: unsubscribe " + topic, t);
        }
    }

    public static void deleteToken(final Context c) {
        try {
            prefs(c).edit().remove("token").apply();
            FirebaseMessaging.getInstance().deleteToken().addOnCompleteListener(new OnCompleteListener<Void>() {
                @Override
                public void onComplete(Task<Void> t) {
                    requestToken(c);
                }
            });
        } catch (Throwable t) {
            Log.e(TAG, "push: deleteToken", t);
        }
    }

    static synchronized void keep(Context c, RemoteMessage m) {
        try {
            SharedPreferences p = prefs(c);
            JSONArray a = new JSONArray(p.getString("msgs", "[]"));
            JSONObject o = new JSONObject();
            o.put("id", m.getMessageId() == null ? "" : m.getMessageId());
            o.put("from", m.getFrom() == null ? "" : m.getFrom());
            RemoteMessage.Notification n = m.getNotification();
            o.put("title", n != null && n.getTitle() != null ? n.getTitle() : "");
            o.put("body", n != null && n.getBody() != null ? n.getBody() : "");
            JSONObject d = new JSONObject();
            for (Map.Entry<String, String> e : m.getData().entrySet()) d.put(e.getKey(), e.getValue());
            o.put("data", d);
            a.put(o);
            JSONArray kept = a;
            if (a.length() > KEEP) {
                kept = new JSONArray();
                for (int i = a.length() - KEEP; i < a.length(); ++i) kept.put(a.get(i));
            }
            p.edit().putString("msgs", kept.toString()).commit();
        } catch (Throwable t) {
            Log.e(TAG, "push: keep", t);
        }
    }

    // Every message kept, flattened as id, from, title, body, data ("k=v"
    // lines: a newline as \n and a backslash as \\ in both, '=' as \= in the
    // key) per message; the store is emptied.
    public static synchronized String[] takeMessages(Context c) {
        try {
            SharedPreferences p = prefs(c);
            String s = p.getString("msgs", null);
            if (s == null) return new String[0];
            p.edit().remove("msgs").commit();
            JSONArray a = new JSONArray(s);
            String[] out = new String[a.length() * 5];
            for (int i = 0; i < a.length(); ++i) {
                JSONObject o = a.getJSONObject(i);
                out[i * 5]     = o.optString("id");
                out[i * 5 + 1] = o.optString("from");
                out[i * 5 + 2] = o.optString("title");
                out[i * 5 + 3] = o.optString("body");
                StringBuilder b = new StringBuilder();
                JSONObject d = o.optJSONObject("data");
                if (d != null) {
                    java.util.Iterator<String> k = d.keys();
                    while (k.hasNext()) {
                        String key = k.next();
                        // The key escaped as the value is, and its '=' too: FCM allows
                        // any key, and the reader splits at the first bare '='.
                        b.append(key.replace("\\", "\\\\").replace("\n", "\\n").replace("=", "\\="))
                         .append('=').append(d.optString(key).replace("\\", "\\\\").replace("\n", "\\n"))
                         .append('\n');
                    }
                }
                out[i * 5 + 4] = b.toString();
            }
            return out;
        } catch (Throwable t) {
            Log.e(TAG, "push: takeMessages", t);
            return new String[0];
        }
    }
}
