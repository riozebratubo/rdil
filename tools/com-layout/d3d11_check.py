#!/usr/bin/env python3
"""Checks rdil-sys's hand-written Direct3D 11 binding against the Windows SDK's headers:
every constant, struct size, interface id and vtable slot in crates/rdil-sys/src/d3d11.rs
and d3d11_video.rs
is compared with what the C++ compiler says.

    python tools/com-layout/d3d11_check.py            # check
    python tools/com-layout/d3d11_check.py --print    # only print what the compiler says

In d3d11.rs:  `pub const D3D11_X: u32 = n;` is a constant named as in the headers;
`const SIZE_<STRUCT>: usize = n;` is sizeof(<STRUCT>); `const IID_<Iface>: Guid = Guid(...)`
is __uuidof(<Iface>); `const SLOT_<Iface>_<Method>: usize = n;` is a vtable slot, looked
up in d3d11.txt (written by layout.ps1 from the compiler's class layouts).
"""
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.normpath(os.path.join(HERE, "..", "..", "crates", "rdil-sys", "src"))
FILES = [os.path.join(SRC, "d3d11.rs"), os.path.join(SRC, "d3d11_video.rs")]
SLOTS = os.path.join(HERE, "d3d11.txt")

HEAD = r"""
#define NOMINMAX
#include <windows.h>
#include <d3d11_1.h>
#include <dxgi1_6.h>
#include <d3d10.h>
#include <dcomp.h>
#include <stdio.h>
static void guid(const char* n, const GUID& g)
{
    printf("IID_%s Guid(0x%08lX, 0x%04X, 0x%04X, [0x%02X, 0x%02X, 0x%02X, 0x%02X, 0x%02X, 0x%02X, 0x%02X, 0x%02X])\n", n,
           g.Data1, g.Data2, g.Data3, g.Data4[0], g.Data4[1], g.Data4[2], g.Data4[3], g.Data4[4], g.Data4[5], g.Data4[6], g.Data4[7]);
}
int main()
{
"""


def find_vcvars():
    vswhere = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), "Microsoft Visual Studio", "Installer", "vswhere.exe")
    root = subprocess.run([vswhere, "-latest", "-products", "*", "-property", "installationPath"], capture_output=True, text=True).stdout.strip()
    return os.path.join(root, "VC", "Auxiliary", "Build", "vcvars64.bat")


def main():
    text = "\n".join(open(f, encoding="utf-8").read() for f in FILES)
    consts = re.findall(r"^pub const ((?:D3D|DXGI|D3D11)_[A-Z0-9_]+): (\w+) = ([^;]+);", text, re.M)
    sizes = re.findall(r"^const SIZE_([A-Z0-9_]+): usize = (\d+);", text, re.M)
    iids = re.findall(r"^const IID_(\w+): Guid = (Guid\([^;]+\));", text, re.M)
    slots = re.findall(r"^const SLOT_([A-Za-z0-9]+)_([A-Za-z0-9]+): usize = (\d+);", text, re.M)

    body = [HEAD]
    for name, ty, _ in consts:
        if ty == "f32":
            body.append('    printf("%s %%.9g\\n", (double)%s);' % (name, name))
        else:
            body.append('    printf("%s %%lld\\n", (long long)(unsigned long)%s);' % (name, name))
    for name, _ in sizes:
        body.append('    printf("SIZE_%s %%d\\n", (int)sizeof(%s));' % (name, name))
    for name, _ in iids:
        body.append('    guid("%s", __uuidof(%s));' % (name, name))
    body.append("    return 0;\n}\n")

    with tempfile.TemporaryDirectory() as tmp:
        cpp = os.path.join(tmp, "c.cpp")
        open(cpp, "w").write("\n".join(body))
        bat = os.path.join(tmp, "b.bat")
        open(bat, "w").write('@call "%s" >nul 2>nul\r\n@cl /nologo /EHsc /Fo"%s\\c.obj" /Fe"%s\\c.exe" "%s"\r\n' % (find_vcvars(), tmp, tmp, cpp))
        r = subprocess.run(["cmd", "/c", bat], capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit("cl failed:\n" + r.stdout + r.stderr)
        out = subprocess.run([os.path.join(tmp, "c.exe")], capture_output=True, text=True).stdout
    if "--print" in sys.argv:
        print(out)
        return
    says = dict(line.split(" ", 1) for line in out.splitlines() if " " in line)

    def num(s):
        s = s.strip().replace("_", "")
        return float(s) if ("." in s and not s.startswith("0x")) else int(s, 0)

    bad = 0
    for name, ty, val in consts:
        c = says[name]
        # (a float is printed to nine digits: equal as 32-bit floats)
        if (abs(float(c) - num(val)) > abs(float(c)) * 1e-7) if ty == "f32" else (int(c) != num(val)):
            bad += 1
            print("constant %s: rdil says %s, the header %s" % (name, val, c))
    for name, val in sizes:
        if int(says["SIZE_" + name]) != int(val):
            bad += 1
            print("sizeof(%s): rdil says %s, the compiler %s" % (name, val, says["SIZE_" + name]))
    norm = lambda s: re.sub(r"[\s_]", "", s).upper()
    for name, val in iids:
        if norm(says["IID_" + name]) != norm(val):
            bad += 1
            print("IID_%s: rdil says %s, the header %s" % (name, val, says["IID_" + name]))
    table, cur = {}, None
    for line in open(SLOTS, encoding="utf-8-sig"):
        line = line.strip()
        if line.startswith("== "):
            cur = line[3:]
        elif line:
            n, m = line.split(" ", 1)
            table[(cur, m.split("::")[-1])] = int(n)
            if m.startswith("IUnknown::"):
                table[("IUnknown", m.split("::")[-1])] = int(n)
    for iface, method, val in slots:
        have = table.get((iface, method))
        if have is None:
            bad += 1
            print("slot %s::%s: not in d3d11.txt (run layout.ps1 with that interface)" % (iface, method))
        elif have != int(val):
            bad += 1
            print("slot %s::%s: rdil says %s, the compiler %d" % (iface, method, val, have))
    print("%d constants, %d sizes, %d interface ids, %d slots checked: %d wrong" % (len(consts), len(sizes), len(iids), len(slots), bad))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
