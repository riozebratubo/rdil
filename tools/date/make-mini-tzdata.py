#!/usr/bin/env python3
"""Cuts crates/rdil-text/tests/data/date/tzdata-mini out of an Android tzdata file: the zones the
date test checks, in bionic's own format (the header, an index of 52-byte entries,
the TZif blobs), so rdil-text's date::zone reading of Android's file and of TZif is
tested on any machine.

    adb pull /apex/com.android.tzdata/etc/tz/tzdata <dir>/tzdata
    python tools/date/make-mini-tzdata.py <dir>/tzdata   (a copy of DIL's tests/runtime-date one)
"""
import os, struct, sys

ZONES = [
    "America/Caracas", "America/New_York", "America/Santiago", "America/Sao_Paulo", "America/St_Johns",
    "Antarctica/Troll", "Asia/Kolkata", "Asia/Tehran", "Asia/Tokyo", "Australia/Lord_Howe", "Europe/Dublin",
    "Europe/London", "Europe/Paris", "Pacific/Apia", "Pacific/Chatham", "Pacific/Kiritimati",
]

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    data = open(sys.argv[1], "rb").read()
    version = data[:12]
    index_at, data_at, final_at = struct.unpack(">iii", data[12:24])
    entries = {}
    for at in range(index_at, data_at, 52):
        name = data[at:at + 40].split(b"\0")[0].decode()
        start, length, raw = struct.unpack(">iii", data[at + 40:at + 52])
        entries[name] = (start, length, raw)
    blobs, index = b"", b""
    for z in sorted(ZONES):
        start, length, raw = entries[z]
        blob = data[data_at + start:data_at + start + length]
        index += z.encode().ljust(40, b"\0") + struct.pack(">iii", len(blobs), length, raw)
        blobs += blob
        footer = blob[blob.rfind(b"\n", 0, len(blob) - 1) + 1:-1].decode()
        print("%-22s %6d bytes  %s" % (z, length, footer))
    index_at = 24
    data_at = index_at + len(index)
    final_at = data_at + len(blobs)
    out = version + struct.pack(">iii", index_at, data_at, final_at) + index + blobs
    with open(os.path.join(HERE, "..", "..", "crates", "rdil-text", "tests", "data", "date", "tzdata-mini"), "wb") as f:
        f.write(out)
    print("tzdata-mini: %d bytes, %s" % (len(out), version.split(b"\0")[0].decode()))


if __name__ == "__main__":
    main()
