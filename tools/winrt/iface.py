"""Prints a WinRT (or plain COM, from um\\) interface's IID and its methods in vtable order, from the Windows SDK's
C++ ABI headers: what rdil-sys/src/winrt.rs and the crates that call WinRT through raw
vtables need (slot 6 is the first method after IInspectable's).

    python tools/winrt/iface.py windows.ui.notifications.h IToastNotifier IToastNotification2
"""
import glob
import os
import re
import sys

def sdk_dir(sub='winrt'):
    base = r'C:\Program Files (x86)\Windows Kits\10\Include'
    vers = sorted(glob.glob(os.path.join(base, '10.*')))
    return os.path.join(vers[-1], sub)

def main():
    header = os.path.join(sdk_dir(), sys.argv[1])
    if not os.path.exists(header):
        header = os.path.join(sdk_dir('um'), sys.argv[1])
    text = open(header, encoding='utf-8', errors='replace').read()
    for name in sys.argv[2:]:
        m = re.search(r'MIDL_INTERFACE\("([0-9a-fA-F-]+)"\)\s*\n\s*' + re.escape(name) + r'\s*:\s*public\s+(\w+)\s*\{(.*?)\n\s*\};', text, re.S)
        if not m:
            print(f'{name}: not found')
            continue
        iid, base, body = m.group(1), m.group(2), m.group(3)
        print(f'{name}  {iid}  (base {base})')
        slot = {'IInspectable': 6, 'IDispatch': 7, 'IUnknown': 3}.get(base)
        if slot is None:
            print(f'  (base {base}: its methods come first; count them)')
            slot = 3
        body = re.sub(r'/\*.*?\*/', ' ', body, flags=re.S)
        for meth in re.finditer(r'virtual\s+HRESULT\s+STDMETHODCALLTYPE\s+(\w+)\s*\((.*?)\)\s*=\s*0;', body, re.S):
            args = ' '.join(meth.group(2).split())
            print(f'  {slot:2}  {meth.group(1)}({args})')
            slot += 1

main()
