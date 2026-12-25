// DIL platform support: Android's accessibility bridge.
//
// NativeActivity has no View at all by default, so TalkBack and every other
// accessibility service have nothing to query. This is that View: a real,
// always-present, full-screen overlay added once at startup (unlike
// DilInputView, which only appears while an editor has focus), whose
// AccessibilityNodeProvider virtualizes DIL's own accessibility tree --
// dil::a11y::tree() in dil/runtime/dil_a11y.h -- so TalkBack can walk it
// exactly as it would a tree of real widgets.
//
// Compiled to dex at build time and carried inside libmain.so alongside
// DilInputView's classes (dex_to_cpp.cmake bundles every .java under this
// directory into one dex), loaded the same way: InMemoryDexClassLoader on API
// 26+, DexClassLoader from a written file on API 24-25. See dil_android.cpp's
// accessibility section for the native half.
//
// Native pushes a fresh tree only when it actually changed (dil::a11y::rebuild
// says so), never every frame, and this view then tells the platform its
// content changed; Java calls back into native only for a click, which native
// turns into a real tap at the node's own bounds -- the same synthesized-tap
// path the desktop preview's --tap flag already uses -- so a virtual click
// behaves exactly like a finger would.
package dil;

import android.app.Activity;
import android.content.Context;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;

import java.util.List;

public final class DilAccessView extends View
{
    private static DilAccessView sView;

    // A native click on a virtual node's centre, at its last known bounds.
    static native void nativeClick(int nodeId);

    // A slider node stepped (TalkBack's swipe up or down, a volume key while
    // it has focus): dir +1 forward, -1 backward. Native turns it into the
    // arrow keys the control already takes.
    static native void nativeAdjust(int nodeId, int dir);

    // Whether any accessibility service is running. Native walks and pushes
    // the tree only while one is, so with TalkBack off a frame pays nothing.
    static native void nativeSetActive(boolean on);

    // The last tree native pushed. Each node is 7 ints in `packed`: parent,
    // role, flags (bit0 checkable, bit1 checked, bit2 enabled, bit3
    // clickable, bit4 adjustable), left, top, right, bottom -- all in screen pixels, DIL's own
    // space, which is also this view's space since it fills the window.
    private int[]      mPacked = new int[0];
    private String[]   mNames  = new String[0];
    private String[]   mDescs  = new String[0];
    private int        mFocused = AccessibilityNodeProvider.HOST_VIEW_ID;

    private final Provider mProvider = new Provider();

    DilAccessView(Context context)
    {
        super(context);
        setFocusable(false);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
    }

    // ---- what native code calls -----------------------------------------------

    public static void init(final Activity activity)
    {
        activity.runOnUiThread(new Runnable() {
            public void run() {
                if (sView == null) {
                    sView = new DilAccessView(activity);
                    activity.addContentView(sView, new ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    AccessibilityManager am =
                        (AccessibilityManager) activity.getSystemService(Context.ACCESSIBILITY_SERVICE);
                    if (am != null) {
                        nativeSetActive(am.isEnabled());
                        am.addAccessibilityStateChangeListener(
                            new AccessibilityManager.AccessibilityStateChangeListener() {
                                public void onAccessibilityStateChanged(boolean enabled) {
                                    nativeSetActive(enabled);
                                }
                            });
                    }
                }
            }
        });
    }

    // focus: the node accessibility focus moves to, or -1; pane: 1 a popup,
    // menu or drawer opened (paneTitle what to say), 2 the top one closed, 0
    // neither. announce: what an AlertMessage that appeared
    // or changed says (a toast), spoken where focus is; "" for nothing.
    public static void setTree(final Activity activity, final int[] packed, final String[] names,
                               final String[] descriptions, final int focus, final int pane,
                               final String paneTitle, final String announce)
    {
        activity.runOnUiThread(new Runnable() {
            public void run() {
                if (sView == null)
                    return;
                sView.mPacked = packed;
                sView.mNames  = names;
                sView.mDescs  = descriptions;
                // The unchecked send skips the platform's own "is anything
                // listening" test, and with no service on it throws
                // IllegalStateException ("Accessibility off") -- every app with
                // a Drawer, Dialog or Popup died at its first pane change.
                if (pane != 0 && sView.accessibilityOn()) {
                    AccessibilityEvent e = AccessibilityEvent.obtain(AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED);
                    e.setPackageName(sView.getContext().getPackageName());
                    e.setClassName(DilAccessView.class.getName());
                    if (pane == 1 && paneTitle != null && paneTitle.length() > 0)
                        e.getText().add(paneTitle);
                    sView.sendAccessibilityEventUnchecked(e);
                }
                if (focus >= 0 && focus < sView.count())
                    sView.focusVirtual(focus);
                // TYPE_WINDOW_CONTENT_CHANGED, not per-node invalidation: the
                // node count and structure can change between pushes (a
                // control appearing or leaving), and a full re-announce of
                // "content changed" is what TalkBack expects for that rather
                // than a stale virtual-view id.
                sView.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
                // Like the pane event above, only with a service on: the send
                // throws with none.
                if (announce != null && announce.length() > 0 && sView.accessibilityOn())
                    sView.announceForAccessibility(announce);
            }
        });
    }

    // Accessibility focus on a virtual node, as TalkBack would put it there:
    // the node says it is focused, and the event comes from that node.
    private void focusVirtual(int id)
    {
        mFocused = id;
        // requestSendAccessibilityEvent throws, as the unchecked send does,
        // when no accessibility service is on.
        if (getParent() == null || !accessibilityOn())
            return;
        AccessibilityEvent e = AccessibilityEvent.obtain(AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED);
        e.setPackageName(getContext().getPackageName());
        e.setClassName(classNameOf(roleOf(id)));
        e.setSource(this, id);
        getParent().requestSendAccessibilityEvent(this, e);
    }

    // Whether any accessibility service is on: what an unchecked send must
    // ask first.
    private boolean accessibilityOn()
    {
        AccessibilityManager am =
            (AccessibilityManager) getContext().getSystemService(Context.ACCESSIBILITY_SERVICE);
        return am != null && am.isEnabled();
    }

    // ---- the node count, read by the provider ----------------------------------

    private int count() { return mPacked.length / 7; }

    private int parentOf(int id)    { return mPacked[id * 7];     }
    private int roleOf(int id)      { return mPacked[id * 7 + 1]; }
    private boolean checkableOf(int id) { return (mPacked[id * 7 + 2] & 1) != 0; }
    private boolean checkedOf(int id)   { return (mPacked[id * 7 + 2] & 2) != 0; }
    private boolean enabledOf(int id)   { return (mPacked[id * 7 + 2] & 4) != 0; }
    private boolean clickableOf(int id) { return (mPacked[id * 7 + 2] & 8) != 0; }
    private boolean adjustableOf(int id) { return (mPacked[id * 7 + 2] & 16) != 0; }
    private int leftOf(int id)   { return mPacked[id * 7 + 3]; }
    private int topOf(int id)    { return mPacked[id * 7 + 4]; }
    private int rightOf(int id)  { return mPacked[id * 7 + 5]; }
    private int bottomOf(int id) { return mPacked[id * 7 + 6]; }

    // Android's class name for a dil::AccessibleRole ordinal -- kept in step
    // with dil::a11y::android_class_name() by hand; there being only the one
    // small enum, a generated table was not worth the build-time coupling.
    private static String classNameOf(int role)
    {
        switch (role) {
        case 1:  return "android.widget.Button";
        case 2:  return "android.widget.CheckBox";
        case 3:  return "android.widget.RadioButton";
        case 4:  return "android.widget.Switch";
        case 5:  return "android.widget.TextView";     // StaticText
        case 6:  return "android.widget.EditText";      // EditableText
        case 7:  return "android.widget.ImageView";      // Image
        case 8:  return "android.widget.SeekBar";        // Slider
        case 9:  return "android.widget.ProgressBar";
        case 10: return "android.widget.Spinner";        // ComboBox
        case 11: return "android.widget.TextView";       // Link
        case 12: return "android.widget.TextView";       // Header
        case 13: return "android.widget.TextView";       // ListItem
        case 14: return "android.widget.TextView";       // AlertMessage
        case 15: return "android.widget.Button";         // PageTab
        case 16: return "android.widget.Button";         // MenuItem
        case 17: return "android.app.Dialog";            // Dialog
        case 18: return "android.widget.ListView";       // List
        default: return "android.view.View";
        }
    }

    @Override
    public AccessibilityNodeProvider getAccessibilityNodeProvider()
    {
        return mProvider;
    }

    private final class Provider extends AccessibilityNodeProvider
    {
        @Override
        public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId)
        {
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID)
            {
                AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain(DilAccessView.this);
                // What any View says of itself first -- its parent, its bounds
                // in the parent and on screen, visible to the user, enabled.
                // Built bare, the host was an invisible node with no parent:
                // TalkBack (and uiautomator) skip an invisible node and
                // everything under it, so no DIL control could be reached.
                onInitializeAccessibilityNodeInfo(info);
                info.setClassName("android.view.ViewGroup");
                info.setPackageName(getContext().getPackageName());
                info.setVisibleToUser(true);
                info.setEnabled(true);
                if (android.os.Build.VERSION.SDK_INT >= 24)
                    info.setImportantForAccessibility(true);
                int[] loc = new int[2];
                getLocationOnScreen(loc);
                info.setBoundsInScreen(new Rect(loc[0], loc[1], loc[0] + getWidth(), loc[1] + getHeight()));
                for (int i = 0; i < count(); i++)
                    if (parentOf(i) < 0)
                        info.addChild(DilAccessView.this, i);
                return info;
            }

            if (virtualViewId < 0 || virtualViewId >= count())
                return null;

            AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain(DilAccessView.this, virtualViewId);
            info.setPackageName(getContext().getPackageName());
            info.setClassName(classNameOf(roleOf(virtualViewId)));

            String name = mNames.length > virtualViewId ? mNames[virtualViewId] : "";
            String desc = mDescs.length > virtualViewId ? mDescs[virtualViewId] : "";
            if (name != null && name.length() > 0)
                info.setText(name);
            if (desc != null && desc.length() > 0)
                info.setContentDescription(desc);

            info.setParent(DilAccessView.this,
                           parentOf(virtualViewId) < 0 ? AccessibilityNodeProvider.HOST_VIEW_ID
                                                        : parentOf(virtualViewId));
            for (int i = 0; i < count(); i++)
                if (parentOf(i) == virtualViewId)
                    info.addChild(DilAccessView.this, i);

            int[] screen = new int[2];
            getLocationOnScreen(screen);
            Rect bounds = new Rect(leftOf(virtualViewId), topOf(virtualViewId),
                                   rightOf(virtualViewId), bottomOf(virtualViewId));
            bounds.offset(screen[0], screen[1]);
            info.setBoundsInScreen(bounds);

            final boolean enabled   = enabledOf(virtualViewId);
            final boolean clickable  = clickableOf(virtualViewId) && enabled;
            final boolean adjustable = adjustableOf(virtualViewId) && enabled;
            info.setEnabled(enabled);
            info.setVisibleToUser(true);
            if (android.os.Build.VERSION.SDK_INT >= 24)
                info.setImportantForAccessibility(true);
            info.setCheckable(checkableOf(virtualViewId));
            info.setChecked(checkedOf(virtualViewId));
            info.setClickable(clickable);
            info.setFocusable(clickable || adjustable);
            info.setAccessibilityFocused(mFocused == virtualViewId);

            if (clickable)
                info.addAction(AccessibilityNodeInfo.ACTION_CLICK);
            // A SeekBar's actions: TalkBack's swipe up or down (and the volume
            // keys on a focused slider) step it, as they step a real SeekBar.
            if (adjustable) {
                info.setScrollable(true);
                info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
                info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
            }
            if (mFocused == virtualViewId)
                info.addAction(AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS);
            else
                info.addAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS);

            return info;
        }

        @Override
        public boolean performAction(int virtualViewId, int action, Bundle arguments)
        {
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID)
                return false;
            if (virtualViewId < 0 || virtualViewId >= count())
                return false;

            switch (action) {
            case AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS:
                mFocused = virtualViewId;
                sendAccessibilityEvent(AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED);
                return true;
            case AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS:
                if (mFocused == virtualViewId)
                    mFocused = AccessibilityNodeProvider.HOST_VIEW_ID;
                return true;
            case AccessibilityNodeInfo.ACTION_CLICK:
                if (!clickableOf(virtualViewId) || !enabledOf(virtualViewId))
                    return false;
                nativeClick(virtualViewId);
                sendAccessibilityEvent(AccessibilityEvent.TYPE_VIEW_CLICKED);
                return true;
            case AccessibilityNodeInfo.ACTION_SCROLL_FORWARD:
            case AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD:
                if (!adjustableOf(virtualViewId) || !enabledOf(virtualViewId))
                    return false;
                nativeAdjust(virtualViewId, action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ? 1 : -1);
                return true;
            default:
                return false;
            }
        }

        @Override
        public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByText(String text, int virtualViewId)
        {
            return null;   // not offered: TalkBack falls back to a linear walk
        }
    }
}
