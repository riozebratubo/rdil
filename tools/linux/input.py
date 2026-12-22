#!/usr/bin/env python3
"""Real input, only inside tools/linux/headless.sh: through an X server's XTEST, or with
--wayland through mutter's RemoteDesktop on the private compositor.

usage: input.py [--wayland [--touch]] [--window NAME] COMMAND...
  with --touch (pipewire must be running): tap X Y | swipe X1 Y1 X2 Y2 | pinch X Y FROM TO
  window NAME | screen | move X Y | down B | up B | click X Y [B] | glide X Y | drag X1 Y1 X2 Y2
  wheel up|down N | key KEYSYM[+KEYSYM...] | type TEXT | sleep SECONDS | where
Coordinates are the named window's (the screen's without one): on X11 its client window,
on Wayland its frame, title bar and all.
"""
import ctypes as c
import subprocess
import sys
import time

NAMED = {" ": "space", ".": "period", ",": "comma", "-": "minus", "/": "slash"}


class XTest:
    def __init__(self):
        self.x = X = c.CDLL("libX11.so.6")
        self.t = T = c.CDLL("libXtst.so.6")
        X.XOpenDisplay.restype = c.c_void_p
        X.XStringToKeysym.restype = c.c_ulong
        X.XKeysymToKeycode.restype = c.c_ubyte
        X.XKeysymToKeycode.argtypes = [c.c_void_p, c.c_ulong]
        X.XFlush.argtypes = [c.c_void_p]
        T.XTestFakeMotionEvent.argtypes = [c.c_void_p, c.c_int, c.c_int, c.c_int, c.c_ulong]
        T.XTestFakeButtonEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
        T.XTestFakeKeyEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
        self.dpy = X.XOpenDisplay(None)
        if not self.dpy:
            sys.exit("input.py: no display")

    def flush(self, pause):
        self.x.XFlush(self.dpy)
        time.sleep(pause)

    def origin(self, name):
        """The root position of the client window titled name (the window manager's frame
        has the same title, and is passed over)."""
        out = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True, timeout=10).stdout
        for line in out.splitlines():
            # (by its start: a title may go on with what changes, as the preview's does)
            # (the line's own title, not its class: GTK's hidden helpers are class "Peer.py")
            words = line.split(None, 1)
            if len(words) == 2 and words[1].startswith(f'"{name}') and "mutter-x11-frames" not in line:
                x, y = line.split()[-1].lstrip("+").split("+")
                return int(x), int(y)
        sys.exit(f"input.py: no window {name!r}")

    def move(self, x, y):
        self.t.XTestFakeMotionEvent(self.dpy, -1, x, y, 0)
        self.flush(0.05)

    def button(self, b, down):
        self.t.XTestFakeButtonEvent(self.dpy, b, down, 0)
        self.flush(0.05)

    def wheel(self, up):
        self.button(4 if up else 5, True)
        self.button(4 if up else 5, False)

    def key(self, name, down):
        sym = self.x.XStringToKeysym(name.encode())
        if not sym:
            sys.exit(f"input.py: no keysym {name!r}")
        self.t.XTestFakeKeyEvent(self.dpy, self.x.XKeysymToKeycode(self.dpy, sym), down, 0)
        self.flush(0.02)


class Mutter:
    BUS = "org.gnome.Mutter.RemoteDesktop"
    # evdev's BTN_LEFT, BTN_MIDDLE, BTN_RIGHT
    BUTTONS = {1: 0x110, 2: 0x112, 3: 0x111}

    def __init__(self, touch=False):
        from gi.repository import Gio, GLib

        self.glib = GLib
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.x = c.CDLL("libxkbcommon.so.0")
        self.x.xkb_keysym_from_name.restype = c.c_uint32
        path = self.bus.call_sync(self.BUS, "/org/gnome/Mutter/RemoteDesktop", self.BUS, "CreateSession", None, None, 0, 5000, None).unpack()[0]
        self.path = path
        # mutter takes touches only at a place on a screen cast stream
        self.stream = self.cast_screen() if touch else None
        self.call("Start", None)
        if touch:
            time.sleep(1.0)
        self.at = None
        # the seat gets its keyboard with the first key, which the clients then miss
        self.key("Shift_L", True)
        self.key("Shift_L", False)
        time.sleep(0.3)
        if touch:
            # the same for the touchscreen: one contact on bare desktop (bottom right of the
            # 1280x800 screen; not the top left, which opens the shell's overview)
            self.finger(0, 1250, 770)
            self.finger(0, None, None)
            time.sleep(1.5)

    def call(self, method, args):
        self.bus.call_sync(self.BUS, self.path, self.BUS + ".Session", method, args, None, 0, 5000, None)

    def cast_screen(self):
        """A stream of the first monitor, tied to this session (needs pipewire running)."""
        v, cast = self.glib.Variant, "org.gnome.Mutter.ScreenCast"

        def ask(path, interface, method, args):
            return self.bus.call_sync(cast if path.startswith("/org/gnome/Mutter/ScreenCast") else self.BUS, path, interface, method, args, None, 0, 5000, None).unpack()

        own = ask(self.path, "org.freedesktop.DBus.Properties", "Get", v("(ss)", (self.BUS + ".Session", "SessionId")))[0]
        session = ask("/org/gnome/Mutter/ScreenCast", cast, "CreateSession", v("(a{sv})", ({"remote-desktop-session-id": v("s", own)},)))[0]
        return ask(session, cast + ".Session", "RecordMonitor", v("(sa{sv})", ("Meta-0", {})))[0]

    def finger(self, slot, x, y):
        """A finger down at a screen position, or moved there; x None: lifted."""
        v = self.glib.Variant
        if x is None:
            self.call("NotifyTouchUp", v("(u)", (slot,)))
        else:
            method = "NotifyTouchMotion" if slot in self.down_fingers else "NotifyTouchDown"
            self.call(method, v("(sudd)", (self.stream, slot, float(x), float(y))))
        self.down_fingers = self.down_fingers - {slot} if x is None else self.down_fingers | {slot}
        time.sleep(0.03)

    down_fingers = frozenset()

    def origin(self, name):
        """The screen position of the frame of the window titled name, as the shell says."""
        from gi.repository import Gio

        js = ("global.get_window_actors().map(a => a.meta_window).filter(w => (w.get_title() || '').startsWith(%r))"
              ".map(w => { const r = w.get_frame_rect(); return [r.x, r.y, r.width, r.height]; })") % name
        ok, out = self.bus.call_sync("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval", self.glib.Variant("(s)", (js,)), None, Gio.DBusCallFlags.NONE, 5000, None).unpack()
        import json

        rects = json.loads(out) if ok and out else []
        if not rects:
            sys.exit(f"input.py: no window {name!r} ({out})")
        return rects[0][0], rects[0][1]

    def rel(self, dx, dy):
        self.call("NotifyPointerMotionRelative", self.glib.Variant("(dd)", (float(dx), float(dy))))
        time.sleep(0.02)

    def move(self, x, y):
        # relative motion only: from the screen's top left corner
        if self.at is None:
            self.rel(-20000, -20000)
            self.at = (0, 0)
        self.rel(x - self.at[0], y - self.at[1])
        self.at = (x, y)
        time.sleep(0.03)

    def button(self, b, down):
        self.call("NotifyPointerButton", self.glib.Variant("(ib)", (self.BUTTONS[b], down)))
        time.sleep(0.08)

    def wheel(self, up):
        self.call("NotifyPointerAxisDiscrete", self.glib.Variant("(ui)", (0, -1 if up else 1)))
        time.sleep(0.05)

    def key(self, name, down):
        sym = self.x.xkb_keysym_from_name(name.encode(), 0)
        if not sym:
            sys.exit(f"input.py: no keysym {name!r}")
        self.call("NotifyKeyboardKeysym", self.glib.Variant("(ub)", (sym, down)))
        time.sleep(0.02)


def main(a):
    wayland = bool(a) and a[0] == "--wayland"
    if wayland:
        a = a[1:]
    touch = wayland and bool(a) and a[0] == "--touch"
    if touch:
        a = a[1:]
    dev = Mutter(touch) if wayland else XTest()
    at = [0, 0]
    ox = oy = 0

    def move(x, y):
        at[:] = x, y
        dev.move(x, y)

    def glide(x, y):
        """In steps, as a hand moves: drags start and targets hear of it on the way."""
        x0, y0 = at
        for i in range(1, 21):
            move(x0 + (x - x0) * i // 20, y0 + (y - y0) * i // 20)
        time.sleep(0.3)

    def num():
        return int(a.pop(0))

    if a and a[0] == "--window":
        ox, oy = dev.origin(a[1])
        a = a[2:]
    while a:
        cmd = a.pop(0)
        if cmd == "window":
            ox, oy = dev.origin(a.pop(0))
        elif cmd == "screen":
            ox = oy = 0
        elif cmd == "move":
            move(ox + num(), oy + num())
        elif cmd in ("down", "up"):
            dev.button(num(), cmd == "down")
        elif cmd == "click":
            move(ox + num(), oy + num())
            b = num() if a and a[0].isdigit() else 1
            dev.button(b, True)
            dev.button(b, False)
            time.sleep(0.2)
        elif cmd == "glide":
            glide(ox + num(), oy + num())
        elif cmd == "drag":
            move(ox + num(), oy + num())
            dev.button(1, True)
            glide(ox + num(), oy + num())
            dev.button(1, False)
        elif cmd == "tap":
            dev.finger(0, ox + num(), oy + num())
            dev.finger(0, None, None)
            time.sleep(0.2)
        elif cmd == "swipe" or cmd == "pinch":
            # swipe X1 Y1 X2 Y2; pinch X Y FROM TO: two fingers FROM then TO px each side
            if cmd == "swipe":
                x0, y0, x1, y1 = ox + num(), oy + num(), ox + num(), oy + num()
                paths = [(x0, y0, x1, y1)]
            else:
                x, y, f, t = ox + num(), oy + num(), num(), num()
                paths = [(x - f, y, x - t, y), (x + f, y, x + t, y)]
            for i in range(21):
                for slot, (x0, y0, x1, y1) in enumerate(paths):
                    dev.finger(slot, x0 + (x1 - x0) * i // 20, y0 + (y1 - y0) * i // 20)
            for slot in range(len(paths)):
                dev.finger(slot, None, None)
            time.sleep(0.3)
        elif cmd == "wheel":
            up = a.pop(0) == "up"
            for _ in range(num()):
                dev.wheel(up)
        elif cmd == "key":
            keys = a.pop(0).split("+")
            for k in keys:
                dev.key(k, True)
            for k in reversed(keys):
                dev.key(k, False)
            time.sleep(0.1)
        elif cmd == "type":
            for ch in a.pop(0):
                if ch.isupper():
                    dev.key("Shift_L", True)
                dev.key(NAMED.get(ch, ch), True)
                dev.key(NAMED.get(ch, ch), False)
                if ch.isupper():
                    dev.key("Shift_L", False)
        elif cmd == "sleep":
            time.sleep(float(a.pop(0)))
        elif cmd == "where":
            print(ox, oy)
        else:
            sys.exit(f"input.py: unknown command {cmd!r}")


main(sys.argv[1:])
