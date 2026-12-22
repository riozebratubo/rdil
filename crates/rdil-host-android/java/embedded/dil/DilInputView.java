// DIL platform support: Android's input method bridge.
//
// NativeActivity has no View that edits text, so an input method has nothing to
// connect to and sends raw key events at best: no accents, no other scripts, no
// gesture typing, no autocorrect. This is that View. It is added to the activity
// at run time, one pixel and invisible, and takes focus while a DIL TextInput has
// active focus. What the input method does to its text goes to native code as the
// whole new state -- text, selection, and what is being composed -- and what native
// code does to the text comes back the same way.
//
// Compiled to dex at build time and carried inside libmain.so, then loaded with
// InMemoryDexClassLoader (DexClassLoader on API 24 and 25), so the manifest keeps
// hasCode="false" and the APK has no classes.dex. Loaded and called only by
// dil/support/dil_android.cpp, which registers its native methods.
//
// Every entry point is called from the native render thread and does its work on
// the UI thread, where an input connection lives.
package dil;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Point;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.util.Log;
import android.view.DragEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

public final class DilInputView extends View
{
    private static DilInputView sView;

    private final InputMethodManager mImm;
    private final Editable           mText       = Editable.Factory.getInstance().newEditable("");
    private int                      mInputType  = InputType.TYPE_CLASS_TEXT;
    private int                      mImeOptions = EditorInfo.IME_ACTION_DONE;
    private boolean                  mEditing;
    private int                      mBatch;
    // Which ime_show() the editor being served came from: a connection made
    // for an earlier one is stale, and neither edits mText nor reports.
    private int                      mSession;

    // The keyboard: what was last told to native code, the bottom of the visible
    // frame when no keyboard was up (and the window's height then, so a turned
    // phone measures afresh), and whether the watcher below is running.
    private final Rect               mFrame      = new Rect();
    private final int[]              mLoc        = new int[2];
    private int                      mReported;
    private int                      mBaseBottom = -1;
    private int                      mBaseHeight = -1;
    private boolean                  mWatching;
    private final Runnable           mWatch      = new Runnable() {
        public void run()
        {
            watch();
        }
    };

    // What the input method did: the text, the selection, and the composing
    // region or -1, all in UTF-16 units.
    // The session number lets native code drop what an earlier editor's
    // connection said after the next editor had been shown.
    static native void nativeState(int session, String text, int selStart, int selEnd, int composeStart,
                                   int composeEnd);

    // An editor action: Done, Go, Next and the rest.
    static native void nativeAction(int session, int action);

    // How far up from the window's bottom edge the keyboard reaches, in pixels;
    // 0 when there is none. Native code lays the screen out above it.
    static native void nativeKeyboard(int px);

    DilInputView(Context context)
    {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
        mImm = (InputMethodManager) context.getSystemService(Context.INPUT_METHOD_SERVICE);
    }

    // ---- what native code calls ----------------------------------------------

    public static void show(final Activity activity, final int session, final int inputType,
                            final int imeOptions, final String text, final int selStart, final int selEnd)
    {
        activity.runOnUiThread(new Runnable() {
            public void run()
            {
                if (sView == null)
                {
                    sView = new DilInputView(activity);
                    activity.addContentView(sView, new ViewGroup.LayoutParams(1, 1));
                }
                sView.begin(session, inputType, imeOptions, text, selStart, selEnd);
            }
        });
    }

    public static void hide(final Activity activity)
    {
        activity.runOnUiThread(new Runnable() {
            public void run()
            {
                if (sView != null)
                    sView.end();
            }
        });
    }

    public static void setState(final Activity activity, final String text, final int selStart,
                                final int selEnd, final boolean restart)
    {
        activity.runOnUiThread(new Runnable() {
            public void run()
            {
                if (sView != null)
                    sView.update(text, selStart, selEnd, restart);
            }
        });
    }

    // The window's insets changed: the bars came or went (immersive, the
    // navigation bar alone), a rotation, a cutout. Native code reads them
    // afresh in its next frame. Lives here because this class is already the
    // dex native code loads; it has nothing to do with the input method.
    static native void nativeInsets();

    // Tells native code whenever the decor view's insets change, instead of
    // its polling for them. The view's own handling still runs first, so
    // nothing about how the window treats insets changes. Asks for a pass at
    // once, so a change made before the listener was there is heard too.
    public static void watchInsets(final Activity activity)
    {
        activity.runOnUiThread(new Runnable() {
            public void run()
            {
                final View decor = activity.getWindow().getDecorView();
                decor.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                    public WindowInsets onApplyWindowInsets(View v, WindowInsets insets)
                    {
                        final WindowInsets out = v.onApplyWindowInsets(insets);
                        nativeInsets();
                        return out;
                    }
                });
                decor.requestApplyInsets();
            }
        });
    }

    // ---- an Automatic drag out of the app ----------------------
    //
    // Here for the same reason. The drag is the decor view's, carrying a ClipData:
    // text/plain and text/html as one item (newHtmlText's shape), any other type's
    // text as an item of its own under that type, and each URI as an item, a
    // content: one readable by whoever takes it (DRAG_FLAG_GLOBAL_URI_READ). Its
    // shadow is a pixel: the finger says where it is. While it is out the decor
    // view tells native code where it is over this window (1, x, y), that it left
    // (2), that it was let go here (3, x, y), and how it ended (4, result).
    static native void nativeDrag(int what, float x, float y, boolean result);

    private static final Object sDragMark = new Object();

    public static void startDrag(final Activity activity, final String[] mimes, final String[] texts,
                                 final String[] uris)
    {
        activity.runOnUiThread(new Runnable() {
            public void run()
            {
                final View decor = activity.getWindow().getDecorView();
                boolean ok = false;
                try
                {
                    String plain = null, html = null;
                    final java.util.ArrayList<String> types = new java.util.ArrayList<String>();
                    final java.util.ArrayList<ClipData.Item> items = new java.util.ArrayList<ClipData.Item>();
                    for (int i = 0; i < mimes.length; ++i)
                    {
                        if ("text/plain".equals(mimes[i]))
                            plain = texts[i];
                        else if ("text/html".equals(mimes[i]))
                            html = texts[i];
                    }
                    if (html != null)
                    {
                        items.add(new ClipData.Item(plain != null ? plain : html, html));
                        types.add(ClipDescription.MIMETYPE_TEXT_HTML);
                        types.add(ClipDescription.MIMETYPE_TEXT_PLAIN);
                    }
                    else if (plain != null)
                    {
                        items.add(new ClipData.Item(plain));
                        types.add(ClipDescription.MIMETYPE_TEXT_PLAIN);
                    }
                    for (int i = 0; i < mimes.length; ++i)
                        if (!"text/plain".equals(mimes[i]) && !"text/html".equals(mimes[i]))
                        {
                            items.add(new ClipData.Item(texts[i]));
                            types.add(mimes[i]);
                        }
                    for (String u : uris)
                    {
                        items.add(new ClipData.Item(Uri.parse(u)));
                        if (!types.contains(ClipDescription.MIMETYPE_TEXT_URILIST))
                            types.add(ClipDescription.MIMETYPE_TEXT_URILIST);
                    }
                    if (!items.isEmpty())
                    {
                        final ClipData clip = new ClipData(new ClipDescription("dil", types.toArray(new String[0])),
                                                           items.get(0));
                        for (int i = 1; i < items.size(); ++i)
                            clip.addItem(items.get(i));
                        decor.setOnDragListener(new View.OnDragListener() {
                            public boolean onDrag(View v, DragEvent e)
                            {
                                final boolean ours = e.getLocalState() == sDragMark;
                                switch (e.getAction())
                                {
                                case DragEvent.ACTION_DRAG_STARTED:
                                    return ours;
                                case DragEvent.ACTION_DRAG_LOCATION:
                                    nativeDrag(1, e.getX(), e.getY(), false);
                                    return true;
                                case DragEvent.ACTION_DRAG_EXITED:
                                    nativeDrag(2, 0.0f, 0.0f, false);
                                    return true;
                                case DragEvent.ACTION_DROP:
                                    nativeDrag(3, e.getX(), e.getY(), false);
                                    return true;
                                case DragEvent.ACTION_DRAG_ENDED:
                                    if (ours)
                                    {
                                        v.setOnDragListener(null);
                                        nativeDrag(4, 0.0f, 0.0f, e.getResult());
                                    }
                                    return true;
                                default:
                                    return true;
                                }
                            }
                        });
                        // A pixel, not nothing: a shadow of no size is refused from API 28 on.
                        final View.DragShadowBuilder shadow = new View.DragShadowBuilder() {
                            public void onProvideShadowMetrics(Point size, Point touch)
                            {
                                size.set(1, 1);
                                touch.set(0, 0);
                            }
                            public void onDrawShadow(Canvas canvas) {}
                        };
                        ok = decor.startDragAndDrop(clip, shadow, sDragMark,
                                                    View.DRAG_FLAG_GLOBAL | View.DRAG_FLAG_GLOBAL_URI_READ);
                    }
                }
                catch (RuntimeException ex)
                {
                    Log.w("dil", "drag out: " + ex);
                }
                if (!ok)
                {
                    decor.setOnDragListener(null);
                    nativeDrag(4, 0.0f, 0.0f, false);
                }
            }
        });
    }

    // ---- the UI thread -----------------------------------------------------------

    private void begin(int session, int inputType, int imeOptions, String text, int selStart, int selEnd)
    {
        mSession    = session;
        mBatch      = 0;
        mInputType  = inputType;
        mImeOptions = imeOptions;
        mEditing    = true;
        replace(text, selStart, selEnd);
        setFocusable(true);
        setFocusableInTouchMode(true);
        requestFocus();
        if (mReported <= 0)
            mBaseHeight = -1;   // no keyboard yet: the frame it will be measured against
        if (!mWatching)
            watch();
        mImm.restartInput(this);
        mImm.showSoftInput(this, 0);
    }

    private void end()
    {
        if (!mEditing)
            return;
        mEditing = false;
        mImm.hideSoftInputFromWindow(getWindowToken(), 0);
        mImm.restartInput(this);
        // Not focusable until the next editor wants it. This is the one
        // focusable view in a NativeActivity's window, and clearFocus() alone
        // hands focus straight back to it: the next key a hardware keyboard
        // sends then takes the window out of touch mode, Android focuses the
        // first focusable view -- this one -- and, it being a text editor,
        // brings the keyboard up and types the key into an editor native code
        // has already let go (found in an app's reader: T, its reflow key,
        // after a search).
        setFocusable(false);
        setFocusableInTouchMode(false);
        clearFocus();
    }

    // ---- the keyboard's height ---------------------------------------------------

    // Once a frame while an editor is being served, and until the keyboard has
    // gone after that: how much of the window it covers, told to native code
    // when it changed. Poll rather than listen because an input method that pans
    // or overlays the window sends the app no callback at all.
    private void watch()
    {
        final int now = keyboardExtent();
        if (now != mReported)
        {
            mReported = now;
            nativeKeyboard(now);
        }
        if (mEditing || mReported > 0)
        {
            mWatching = true;
            postOnAnimation(mWatch);
        }
        else
            mWatching = false;
    }

    private int keyboardExtent()
    {
        final View root = getRootView();
        if (root == null || !isAttachedToWindow())
            return 0;

        // API 30 says so outright: the input method's inset, when it is shown.
        int extent = 0;
        if (Build.VERSION.SDK_INT >= 30)
        {
            final WindowInsets wi = root.getRootWindowInsets();
            if (wi != null && wi.isVisible(WindowInsets.Type.ime()))
                extent = wi.getInsets(WindowInsets.Type.ime()).bottom;
        }

        // Older ones, and a window that is not told: what the input method
        // takes off the visible frame, which is however far it fell short of
        // where it stood with no keyboard up.
        root.getWindowVisibleDisplayFrame(mFrame);
        final int height = root.getHeight();
        if (mBaseHeight != height && mReported <= 0)
        {
            mBaseBottom = mFrame.bottom;
            mBaseHeight = height;
        }
        if (extent == 0 && mBaseBottom >= 0 && mBaseBottom - mFrame.bottom > height / 8)
        {
            root.getLocationOnScreen(mLoc);
            extent = mLoc[1] + height - mFrame.bottom;
        }
        if (extent != mReported)
            Log.i("dil", "keyboard " + extent + " px (visible frame bottom " + mFrame.bottom
                    + ", base " + mBaseBottom + ", window " + height + ")");
        return extent;
    }

    // Native code changed the text or the selection. A replaced text restarts
    // the input method; an edit at the cursor only moves its selection.
    private void update(String text, int selStart, int selEnd, boolean restart)
    {
        if (!mEditing)
            return;
        replace(text, selStart, selEnd);
        if (restart)
            mImm.restartInput(this);
        else
            mImm.updateSelection(this, Selection.getSelectionStart(mText),
                                 Selection.getSelectionEnd(mText), -1, -1);
    }

    private void replace(String text, int selStart, int selEnd)
    {
        BaseInputConnection.removeComposingSpans(mText);
        mText.replace(0, mText.length(), text);
        final int n = mText.length();
        Selection.setSelection(mText, Math.max(0, Math.min(selStart, n)),
                               Math.max(0, Math.min(selEnd, n)));
    }

    // Once what the input method is doing has settled -- outside a batch -- the
    // new state goes to native code, and back to the input method as its
    // selection.
    private void changed()
    {
        if (mBatch > 0)
            return;
        final int s  = Selection.getSelectionStart(mText);
        final int e  = Selection.getSelectionEnd(mText);
        final int cs = BaseInputConnection.getComposingSpanStart(mText);
        final int ce = BaseInputConnection.getComposingSpanEnd(mText);
        mImm.updateSelection(this, s, e, cs, ce);
        nativeState(mSession, mText.toString(), s, e, cs, ce);
    }

    @Override
    public boolean onCheckIsTextEditor()
    {
        return mEditing;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo out)
    {
        // Between editors there is nothing to type into. end()'s restartInput
        // asks again once editing has stopped, and a connection handed out
        // then kept the input method bound to an editor native code had let
        // go: a hardware key went to the input method, which typed it into
        // nothing and brought the keyboard up over whatever was showing.
        if (!mEditing)
        {
            out.inputType = InputType.TYPE_NULL;
            return null;
        }
        out.inputType       = mInputType;
        out.imeOptions      = mImeOptions;
        out.initialSelStart = Selection.getSelectionStart(mText);
        out.initialSelEnd   = Selection.getSelectionEnd(mText);
        return new Connection();
    }

    private final class Connection extends BaseInputConnection
    {
        private final int mMine = mSession;

        Connection()
        {
            super(DilInputView.this, true);
        }

        // Made for an editor native code has since moved on from.
        private boolean stale()
        {
            return mMine != mSession;
        }

        @Override
        public Editable getEditable()
        {
            return mText;
        }

        @Override
        public boolean beginBatchEdit()
        {
            if (stale())
                return false;
            ++mBatch;
            return true;
        }

        @Override
        public boolean endBatchEdit()
        {
            if (stale())
                return false;
            if (mBatch > 0 && --mBatch == 0)
                changed();
            return mBatch > 0;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition)
        {
            if (stale())
                return false;
            final boolean r = super.commitText(text, newCursorPosition);
            changed();
            return r;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition)
        {
            if (stale())
                return false;
            final boolean r = super.setComposingText(text, newCursorPosition);
            changed();
            return r;
        }

        @Override
        public boolean setComposingRegion(int start, int end)
        {
            if (stale())
                return false;
            final boolean r = super.setComposingRegion(start, end);
            changed();
            return r;
        }

        @Override
        public boolean finishComposingText()
        {
            if (stale())
                return false;
            final boolean r = super.finishComposingText();
            changed();
            return r;
        }

        @Override
        public boolean deleteSurroundingText(int beforeLength, int afterLength)
        {
            if (stale())
                return false;
            final boolean r = super.deleteSurroundingText(beforeLength, afterLength);
            changed();
            return r;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength)
        {
            if (stale())
                return false;
            final boolean r = super.deleteSurroundingTextInCodePoints(beforeLength, afterLength);
            changed();
            return r;
        }

        @Override
        public boolean setSelection(int start, int end)
        {
            if (stale())
                return false;
            final boolean r = super.setSelection(start, end);
            changed();
            return r;
        }

        @Override
        public boolean performContextMenuAction(int id)
        {
            if (stale())
                return false;
            final boolean r = super.performContextMenuAction(id);
            changed();
            return r;
        }

        @Override
        public boolean performEditorAction(int action)
        {
            if (stale())
                return false;
            nativeAction(mMine, action);
            // Done, as an EditText does it: the keyboard goes; a tap on the field
            // brings it back.
            if (action == EditorInfo.IME_ACTION_DONE || action == EditorInfo.IME_ACTION_GO ||
                action == EditorInfo.IME_ACTION_SEARCH || action == EditorInfo.IME_ACTION_SEND)
                mImm.hideSoftInputFromWindow(getWindowToken(), 0);
            return true;
        }
    }
}
