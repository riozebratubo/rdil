// dil::audio's audio focus on Android: the listener the
// AudioManager calls, and the request and abandon around it. Compiled to a dex
// of its own and carried in libmain.so (dil/CMakeLists.txt, AUDIO only);
// dil_audio_focus_android.cpp loads it and registers nativeFocus.
//
// The request says it will pause itself when ducked (setWillPauseWhenDucked),
// so the system never lowers the app's volume behind its back: every change
// goes to the app, which decides -- the "request and callback, never silently
// pause" rule.
package dil;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.os.Build;

public final class DilAudioFocus implements AudioManager.OnAudioFocusChangeListener {
    static native void nativeFocus(int change);

    private static DilAudioFocus sListener;
    private static Object sRequest;   // an AudioFocusRequest on 26+

    @Override
    public void onAudioFocusChange(int change) {
        nativeFocus(change);
    }

    // AudioManager.AUDIOFOCUS_REQUEST_GRANTED or not.
    // usage: 0 media, 1 alarm (dil::audio::Usage).
    public static boolean request(Context ctx, int usage) {
        AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
        if (am == null)
            return false;
        if (sListener == null)
            sListener = new DilAudioFocus();
        int r;
        if (Build.VERSION.SDK_INT >= 26) {
            AudioAttributes attrs = new AudioAttributes.Builder()
                    .setUsage(usage == 1 ? AudioAttributes.USAGE_ALARM : AudioAttributes.USAGE_MEDIA)
                    .setContentType(usage == 1 ? AudioAttributes.CONTENT_TYPE_SONIFICATION
                                              : AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build();
            AudioFocusRequest req = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(attrs)
                    .setWillPauseWhenDucked(true)
                    .setOnAudioFocusChangeListener(sListener)
                    .build();
            sRequest = req;
            r = am.requestAudioFocus(req);
        } else {
            r = am.requestAudioFocus(sListener, usage == 1 ? AudioManager.STREAM_ALARM : AudioManager.STREAM_MUSIC,
                                     AudioManager.AUDIOFOCUS_GAIN);
        }
        return r == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
    }

    public static void abandon(Context ctx) {
        AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
        if (am == null || sListener == null)
            return;
        if (Build.VERSION.SDK_INT >= 26 && sRequest != null)
            am.abandonAudioFocusRequest((AudioFocusRequest) sRequest);
        else
            am.abandonAudioFocus(sListener);
        sRequest = null;
    }
}
