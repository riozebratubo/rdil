#!/usr/bin/env python3
"""What run.ps1 -D3d's C++ runner is built from, written into <out>:

  kVsMain.h, kPsMain.h, ...  DIL's shader headers (dil_d3d11.cpp includes them), made from
                             rdil's checked-in bytecode (crates/rdil-shaders/src/d3d11/*.cso,
                             which tools/d3d-shaders/gen.py --check holds equal to a DIL
                             build's) -- so both runners draw with the same bytes
  g_shaders.h                the scripts' ShaderEffects (d3d/g*.cso) as arrays

    python d3d_setup.py <out>              # the headers
    python d3d_setup.py <out> --shaders    # first compile d3d/g.hlsl again (needs fxc)
"""
import glob
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CSO = os.path.normpath(os.path.join(HERE, "..", "..", "crates", "rdil-shaders", "src", "d3d11"))
G = os.path.join(HERE, "d3d")
NAMES = {"vs_main": "kVsMain", "ps_main": "kPsMain", "ps_blur": "kPsBlur", "ps_shadow": "kPsShadow", "ps_gradient": "kPsGradient",
         "ps_roundclip": "kPsRoundClip", "ps_blendshader": "kPsBlendShader", "ps_colormatrix": "kPsColorMatrix",
         "ps_opacitymask": "kPsOpacityMask", "ps_innershadow": "kPsInnerShadow", "ps_pattern": "kPsPattern",
         "ps_boxshadow": "kPsBoxShadow", "ps_sdftext": "kPsSdfText", "ps_lcdtext": "kPsLcdText"}
CUSTOM = [("g0", "ps_g0", "ps_4_0"), ("g1", "ps_g1", "ps_4_0"), ("g2", "ps_g2", "ps_4_0"), ("g3", "vs_g3", "vs_4_0")]


def array(name, data, ty):
    rows = [", ".join(str(b) for b in data[i:i + 24]) for i in range(0, len(data), 24)]
    return "const %s %s[] =\n{\n    %s\n};\n" % (ty, name, ",\n    ".join(rows))


def main():
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    if "--shaders" in sys.argv:
        kits = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), "Windows Kits", "10", "bin")
        fxc = sorted(glob.glob(os.path.join(kits, "10.*", "x64", "fxc.exe")))[-1]
        for name, entry, profile in CUSTOM:
            r = subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry, "/O3", "/Fo", os.path.join(G, name + ".cso"), os.path.join(G, "g.hlsl")], capture_output=True, text=True)
            if r.returncode != 0:
                sys.exit("fxc %s failed:\n%s%s" % (entry, r.stdout, r.stderr))
    for entry, name in NAMES.items():
        with open(os.path.join(out, name + ".h"), "w", newline="\n") as f:
            f.write(array(name, open(os.path.join(CSO, entry + ".cso"), "rb").read(), "BYTE"))
    with open(os.path.join(out, "g_shaders.h"), "w", newline="\n") as f:
        for name, _, _ in CUSTOM:
            f.write(array("k_" + name, open(os.path.join(G, name + ".cso"), "rb").read(), "unsigned char"))
    print("wrote %d headers into %s" % (len(NAMES) + 1, out))


if __name__ == "__main__":
    main()
