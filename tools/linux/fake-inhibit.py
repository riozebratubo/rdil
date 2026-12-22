#!/usr/bin/env python3
"""A stand-in for the desktop's Inhibit portal, for the private session of headless.sh,
which has no session manager to back the real one. Takes over the portal's name there,
answers Inhibit with a request object and logs what is asked and closed.

usage: fake-inhibit.py SECONDS
"""
import os
import sys

from gi.repository import Gio, GLib

if "RDIL_HEADLESS_TMP" not in os.environ:
    sys.exit("fake-inhibit.py: only inside headless.sh (it takes over the portal's name)")

PATH = "/org/freedesktop/portal/desktop"
XML = """<node>
 <interface name="org.freedesktop.portal.Inhibit">
  <method name="Inhibit">
   <arg type="s" direction="in"/><arg type="u" direction="in"/>
   <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/>
  </method>
 </interface>
 <interface name="org.freedesktop.portal.Request"><method name="Close"/></interface>
</node>"""
inhibit, request = Gio.DBusNodeInfo.new_for_xml(XML).interfaces
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
count = [0]


def say(line):
    print("portal:", line, flush=True)


def call(_bus, sender, path, _interface, method, params, invocation):
    if method == "Inhibit":
        flags, options = params.unpack()[1:]
        count[0] += 1
        made = "%s/request/%s/%s" % (PATH, sender[1:].replace(".", "_"), options.get("handle_token", count[0]))
        bus.register_object(made, request, call, None, None)
        say("inhibit flags=%d" % flags)
        invocation.return_value(GLib.Variant("(o)", (made,)))
    else:
        say("closed")
        invocation.return_value(None)


bus.register_object(PATH, inhibit, call, None, None)
Gio.bus_own_name_on_connection(
    bus, "org.freedesktop.portal.Desktop", Gio.BusNameOwnerFlags.REPLACE,
    lambda *_: say("ready"), lambda *_: say("name lost"))
loop = GLib.MainLoop()
GLib.timeout_add_seconds(int(sys.argv[1]), loop.quit)
loop.run()
