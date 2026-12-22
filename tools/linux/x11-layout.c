// The sizes and offsets rdil-sys/src/linux/x11.rs's structs are asserted against:
//   clang -idirafter $HOME/.cache/rdil/sysroot-x86_64/usr/include tools/linux/x11-layout.c -o /tmp/x && /tmp/x
#include <stddef.h>
#include <stdio.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/XInput2.h>
#include <X11/extensions/Xrandr.h>

#define S(t) printf("%-28s %zu\n", #t, sizeof(t))
#define O(t, f) printf("%-28s .%s %zu\n", #t, #f, offsetof(t, f))

int main(void)
{
    S(XEvent);
    S(XKeyEvent); O(XKeyEvent, window); O(XKeyEvent, time); O(XKeyEvent, x); O(XKeyEvent, state); O(XKeyEvent, keycode);
    S(XButtonEvent); O(XButtonEvent, button);
    S(XMotionEvent); O(XMotionEvent, x); O(XMotionEvent, state);
    S(XCrossingEvent); O(XCrossingEvent, x); O(XCrossingEvent, mode);
    S(XFocusChangeEvent); O(XFocusChangeEvent, mode);
    S(XExposeEvent); O(XExposeEvent, count);
    S(XConfigureEvent); O(XConfigureEvent, event); O(XConfigureEvent, window); O(XConfigureEvent, width); O(XConfigureEvent, send_event);
    S(XClientMessageEvent); O(XClientMessageEvent, window); O(XClientMessageEvent, message_type); O(XClientMessageEvent, format); O(XClientMessageEvent, data);
    S(XPropertyEvent); O(XPropertyEvent, atom); O(XPropertyEvent, state);
    S(XSelectionRequestEvent); O(XSelectionRequestEvent, owner); O(XSelectionRequestEvent, property); O(XSelectionRequestEvent, time);
    S(XSelectionEvent); O(XSelectionEvent, property); O(XSelectionEvent, time);
    S(XSelectionClearEvent); O(XSelectionClearEvent, selection);
    S(XGenericEventCookie); O(XGenericEventCookie, extension); O(XGenericEventCookie, evtype); O(XGenericEventCookie, data);
    S(XSetWindowAttributes); O(XSetWindowAttributes, border_pixel); O(XSetWindowAttributes, event_mask); O(XSetWindowAttributes, override_redirect); O(XSetWindowAttributes, colormap);
    S(XVisualInfo); O(XVisualInfo, visualid); O(XVisualInfo, depth);
    S(XSizeHints); O(XSizeHints, min_width); O(XSizeHints, win_gravity);
    S(XClassHint);
    S(XColor);
    S(XErrorEvent); O(XErrorEvent, error_code); O(XErrorEvent, request_code);
    S(XIEventMask); O(XIEventMask, mask_len); O(XIEventMask, mask);
    S(XIDeviceInfo); O(XIDeviceInfo, num_classes); O(XIDeviceInfo, classes);
    S(XIScrollClassInfo); O(XIScrollClassInfo, number); O(XIScrollClassInfo, scroll_type); O(XIScrollClassInfo, increment);
    S(XIDeviceEvent); O(XIDeviceEvent, evtype); O(XIDeviceEvent, deviceid); O(XIDeviceEvent, detail); O(XIDeviceEvent, event); O(XIDeviceEvent, event_x); O(XIDeviceEvent, flags); O(XIDeviceEvent, valuators); O(XIDeviceEvent, mods);
    S(XIEnterEvent); O(XIEnterEvent, event); O(XIEnterEvent, event_x); O(XIEnterEvent, mode);
    S(XRRScreenResources); O(XRRScreenResources, noutput); O(XRRScreenResources, outputs);
    S(XRROutputInfo); O(XRROutputInfo, crtc); O(XRROutputInfo, name); O(XRROutputInfo, nameLen); O(XRROutputInfo, mm_width); O(XRROutputInfo, connection);
    S(XRRCrtcInfo); O(XRRCrtcInfo, x); O(XRRCrtcInfo, width);
    return 0;
}
