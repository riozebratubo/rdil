"""Starts an app, waits, and saves a picture of each of its visible top-level windows
(PrintWindow with PW_RENDERFULLCONTENT, the client area), then ends the process it
started. Nothing is sent to the desktop: an app's own switches (--click x,y) do any
clicking inside it.

    python tools/r9/capture_windows.py <out-prefix> <wait-seconds> <exe> [args...]

Writes <out-prefix>.<n>.png for each window, in z-order (topmost first), and prints each
one's title, client size and position. Used to compare DIL's and rdil's secondary windows
(Window elements, popups in windows of their own).
"""
import ctypes
import ctypes.wintypes as wt
import subprocess
import sys
import time

from PIL import Image

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32")
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))

EnumWindowsProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)


def windows_of(pid):
    out = []

    def cb(h, _):
        p = wt.DWORD()
        user32.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and user32.IsWindowVisible(h):
            out.append(h)
        return True

    user32.EnumWindows(EnumWindowsProc(cb), 0)
    return out


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


def grab(h):
    r = wt.RECT()
    user32.GetClientRect(h, ctypes.byref(r))
    w, hh = r.right - r.left, r.bottom - r.top
    if w <= 0 or hh <= 0:
        return None
    wdc = user32.GetDC(h)
    dc = gdi32.CreateCompatibleDC(wdc)
    bmp = gdi32.CreateCompatibleBitmap(wdc, w, hh)
    gdi32.SelectObject(dc, bmp)
    user32.PrintWindow(h, dc, 1 | 2)  # PW_CLIENTONLY | PW_RENDERFULLCONTENT
    bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -hh, 1, 32, 0, 0, 0, 0, 0, 0)
    buf = ctypes.create_string_buffer(w * hh * 4)
    gdi32.GetDIBits(dc, bmp, 0, hh, buf, ctypes.byref(bi), 0)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(dc)
    user32.ReleaseDC(h, wdc)
    return Image.frombuffer("RGBA", (w, hh), buf.raw, "raw", "BGRA", 0, 1).convert("RGB")


def main():
    if len(sys.argv) < 4:
        print(__doc__)
        return 2
    prefix, wait, exe, args = sys.argv[1], float(sys.argv[2]), sys.argv[3], sys.argv[4:]
    import os
    p = subprocess.Popen([os.path.abspath(exe)] + args)
    try:
        time.sleep(wait)
        for n, h in enumerate(windows_of(p.pid)):
            title = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(h, title, 256)
            pt = wt.POINT(0, 0)
            user32.ClientToScreen(h, ctypes.byref(pt))
            img = grab(h)
            if img is None:
                continue
            img.save(f"{prefix}.{n}.png")
            print(f"{n}: \"{title.value}\" {img.size[0]}x{img.size[1]} at {pt.x},{pt.y}")
    finally:
        p.kill()
        p.wait()
    return 0


if __name__ == "__main__":
    sys.exit(main())
