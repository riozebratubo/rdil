#!/usr/bin/env python3
"""Another application (GTK 3) for the host's clipboard and drag-and-drop to talk to,
inside tools/linux/headless.sh. GDK_BACKEND picks X11 or Wayland.

usage: peer.py get                  the clipboard's targets, length and text (head, tail)
       peer.py set TEXT SECONDS     own the clipboard with TEXT for a while
       peer.py set-big N SECONDS    ... with N bytes (INCR on X11)
       peer.py window SECONDS       a window titled Peer: drag its upper half out (a file
                                    URI, or text), drop onto its lower half; typed into
                                    it, g reads the clipboard, s sets a text, b a big one
get, set and set-big work on X11 only (Wayland: the window's keys).
"""
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402


def say(*a):
    print("peer:", *a, flush=True)


def hold(seconds):
    GLib.timeout_add(int(float(seconds) * 1000), Gtk.main_quit)
    Gtk.main()


def read(clip):
    ok, targets = clip.wait_for_targets()
    say("targets", [t.name() for t in targets] if ok else None)
    text = clip.wait_for_text()
    say("text", None if text is None else (len(text), text[:60], text[-20:]))


def big(n):
    return ("0123456789" * (n // 10 + 1))[: n - 3] + "END"


def window(seconds):
    w = Gtk.Window(title="Peer")
    w.set_default_size(240, 240)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, homogeneous=True)
    source, target = Gtk.EventBox(), Gtk.EventBox()
    source.add(Gtk.Label(label="drag me"))
    target.add(Gtk.Label(label="drop here"))
    box.add(source)
    box.add(target)
    w.add(box)

    entries = [Gtk.TargetEntry.new("text/uri-list", 0, 0), Gtk.TargetEntry.new("text/plain;charset=utf-8", 0, 1)]
    source.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, entries, Gdk.DragAction.COPY)

    def give(_w, _ctx, data, info, _time):
        if info == 0:
            data.set_uris(["file:///etc/hostname"])
        else:
            data.set(data.get_target(), 8, b"dragged from peer")
        say("gave", data.get_target().name())

    source.connect("drag-data-get", give)
    source.connect("drag-end", lambda *_: say("drag ended"))
    target.drag_dest_set(Gtk.DestDefaults.ALL, entries, Gdk.DragAction.COPY)

    def got(_w, _ctx, _x, _y, data, _info, _time):
        say("dropped", data.get_data_type().name(), bytes(data.get_data()))

    target.connect("drag-data-received", got)

    # Wayland gives the clipboard to the focused client only, and takes it from one with
    # an input serial: so these are done on a key typed into the window.
    def typed(_w, e):
        clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        key = Gdk.keyval_name(e.keyval)
        if key == "g":
            read(clip)
        elif key == "s":
            clip.set_text("from the peer", -1)
            say("set")
        elif key == "b":
            clip.set_text(big(600000), -1)
            say("set", 600000)
        return True

    w.connect("key-press-event", typed)
    w.show_all()
    hold(seconds)


def main(a):
    clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    if a[0] == "get":
        read(clip)
    elif a[0] == "set":
        clip.set_text(a[1], -1)
        say("set")
        hold(a[2])
    elif a[0] == "set-big":
        n = int(a[1])
        clip.set_text(big(n), -1)
        say("set", n)
        hold(a[2])
    elif a[0] == "window":
        window(a[1])
    else:
        sys.exit(__doc__)


main(sys.argv[1:])
