#!/usr/bin/env python3
"""wm.sh under headless.sh --x11 with openbox (GNOME 50 has no gnome-shell --x11): the same
commands and the same lines as mutter's Eval gives, through EWMH on $DISPLAY.

usage: x11wm.py                 title|x y width height|type|transient-for|monitor|focused
       x11wm.py move T X Y      the frame's top left there
       x11wm.py resize T W H    the frame's size
       x11wm.py maximize T | unmaximize T
The rectangle is what mutter's frame rect is under GNOME: the title bar over the content
(openbox's thin side and bottom borders left out, as mutter's frame has none that show),
type is mutter's numbering (0 normal, 3 dialog, 4 modal dialog), and monitor is always 0
(the X server has one screen).
"""
import ctypes as c
import sys

X = c.CDLL("libX11.so.6")
Window = c.c_ulong
Atom = c.c_ulong


class ClientMessage(c.Structure):
    _fields_ = [("type", c.c_int), ("serial", c.c_ulong), ("send_event", c.c_int), ("display", c.c_void_p),
                ("window", Window), ("message_type", Atom), ("format", c.c_int), ("l", c.c_long * 5)]


class XEvent(c.Union):
    _fields_ = [("xclient", ClientMessage), ("pad", c.c_long * 24)]


X.XOpenDisplay.restype = c.c_void_p
X.XDefaultRootWindow.argtypes = [c.c_void_p]
X.XDefaultRootWindow.restype = Window
X.XInternAtom.argtypes = [c.c_void_p, c.c_char_p, c.c_int]
X.XInternAtom.restype = Atom
X.XGetWindowProperty.argtypes = [c.c_void_p, Window, Atom, c.c_long, c.c_long, c.c_int, Atom, c.POINTER(Atom),
                                 c.POINTER(c.c_int), c.POINTER(c.c_ulong), c.POINTER(c.c_ulong), c.POINTER(c.c_void_p)]
X.XFree.argtypes = [c.c_void_p]
X.XGetGeometry.argtypes = [c.c_void_p, Window, c.POINTER(Window), c.POINTER(c.c_int), c.POINTER(c.c_int),
                           c.POINTER(c.c_uint), c.POINTER(c.c_uint), c.POINTER(c.c_uint), c.POINTER(c.c_uint)]
X.XTranslateCoordinates.argtypes = [c.c_void_p, Window, Window, c.c_int, c.c_int, c.POINTER(c.c_int),
                                    c.POINTER(c.c_int), c.POINTER(Window)]
X.XSendEvent.argtypes = [c.c_void_p, Window, c.c_int, c.c_long, c.POINTER(XEvent)]
X.XFlush.argtypes = [c.c_void_p]
X.XSync.argtypes = [c.c_void_p, c.c_int]

dpy = X.XOpenDisplay(None)
if not dpy:
    sys.exit("x11wm.py: no display")
root = X.XDefaultRootWindow(dpy)


def atom(name):
    return X.XInternAtom(dpy, name.encode(), 0)


def prop(w, name, kind="CARDINAL"):
    """A property's items: numbers for 32-bit ones, bytes for 8-bit ones; None when unset."""
    t, fmt, n, after, data = Atom(), c.c_int(), c.c_ulong(), c.c_ulong(), c.c_void_p()
    any_type = 0 if kind is None else atom(kind)
    if X.XGetWindowProperty(dpy, w, atom(name), 0, 1 << 20, 0, any_type, c.byref(t), c.byref(fmt), c.byref(n),
                            c.byref(after), c.byref(data)) != 0 or not data.value:
        return None
    try:
        if fmt.value == 8:
            return c.string_at(data.value, n.value)
        # 32-bit items are longs in Xlib's memory
        return list((c.c_ulong * n.value).from_address(data.value))
    finally:
        X.XFree(data)


def title(w):
    t = prop(w, "_NET_WM_NAME", "UTF8_STRING") or prop(w, "WM_NAME", "STRING") or b""
    return t.decode("utf-8", "replace")


def clients():
    return prop(root, "_NET_CLIENT_LIST", "WINDOW") or []


def frame_rect(w):
    r, x, y, cw, ch, bw, d = Window(), c.c_int(), c.c_int(), c.c_uint(), c.c_uint(), c.c_uint(), c.c_uint()
    X.XGetGeometry(dpy, w, c.byref(r), c.byref(x), c.byref(y), c.byref(cw), c.byref(ch), c.byref(bw), c.byref(d))
    rx, ry, child = c.c_int(), c.c_int(), Window()
    X.XTranslateCoordinates(dpy, w, root, 0, 0, c.byref(rx), c.byref(ry), c.byref(child))
    left, right, top, bottom = (prop(w, "_NET_FRAME_EXTENTS") or [0, 0, 0, 0])[:4]
    return rx.value, ry.value - top, cw.value, ch.value + top, (left, right, top, bottom)


def kind(w):
    types = prop(w, "_NET_WM_WINDOW_TYPE", "ATOM") or []
    state = prop(w, "_NET_WM_STATE", "ATOM") or []
    if atom("_NET_WM_WINDOW_TYPE_DIALOG") in types or prop(w, "WM_TRANSIENT_FOR", "WINDOW"):
        return 4 if atom("_NET_WM_STATE_MODAL") in state else 3
    return 0


def message(w, name, *data):
    ev = XEvent()
    ev.xclient.type = 33  # ClientMessage
    ev.xclient.window = w
    ev.xclient.message_type = atom(name)
    ev.xclient.format = 32
    for i, v in enumerate(data):
        ev.xclient.l[i] = v
    # SubstructureRedirectMask | SubstructureNotifyMask: to the window manager
    X.XSendEvent(dpy, root, 0, (1 << 20) | (1 << 19), c.byref(ev))


def named(t):
    return [w for w in clients() if title(w) == t]


def main(argv):
    cmd = argv[0] if argv else ""
    if cmd == "move" or cmd == "resize":
        for w in named(argv[1]):
            _, _, _, _, (left, _right, top, _bottom) = frame_rect(w)
            a, b = int(argv[2]), int(argv[3])
            if cmd == "move":
                # NorthWest gravity: the position is openbox's frame's, its border to the left
                message(w, "_NET_MOVERESIZE_WINDOW", (1 << 8) | (1 << 9) | (2 << 12) | 1, a - left, b, 0, 0)
            else:
                message(w, "_NET_MOVERESIZE_WINDOW", (1 << 10) | (1 << 11) | (2 << 12) | 1, 0, 0,
                        max(1, a), max(1, b - top))
    elif cmd in ("maximize", "unmaximize"):
        for w in named(argv[1]):
            message(w, "_NET_WM_STATE", 1 if cmd == "maximize" else 0, atom("_NET_WM_STATE_MAXIMIZED_VERT"),
                    atom("_NET_WM_STATE_MAXIMIZED_HORZ"), 2)
    elif cmd == "":
        active = (prop(root, "_NET_ACTIVE_WINDOW", "WINDOW") or [0])[0]
        for w in clients():
            x, y, fw, fh, _ = frame_rect(w)
            owner = (prop(w, "WM_TRANSIENT_FOR", "WINDOW") or [0])[0]
            print("|".join([title(w), f"{x} {y} {fw} {fh}", str(kind(w)), title(owner) if owner else "", "0",
                            "true" if w == active else "false"]))
    else:
        sys.exit(f"x11wm.py: no command {cmd!r}")
    X.XSync(dpy, 0)


main(sys.argv[1:])
