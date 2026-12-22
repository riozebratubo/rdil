"""Copies DIL's dil/controls/materialp to rdil's controls/materialp.

Every file but theme.dil is copied as it is. theme.dil keeps rdil's own head (its `native`
blocks before `global Theme {`), takes DIL's Theme body, and has the body's native function
bodies turned into Rust's. Fails if a native body it does not know is in DIL's body.

DIL's checkout is $DIL_ROOT, else the dil folder beside this repository.

    python tools/materialp/sync_from_dil.py
"""
import os
import pathlib
import re
import shutil

ROOT = pathlib.Path(__file__).resolve().parents[2]
DIL = pathlib.Path(os.environ.get("DIL_ROOT") or ROOT.parent / "dil")
SRC = DIL / "dil/controls/materialp"
DST = ROOT / "controls/materialp"

NATIVE = {
    "return dil::font::style_em_px((float)px);":
        "return rdil_render::font::style_em_px(px as f32) as f64;",
    "return dil::platform::is_desktop();":
        "return rdil_ui::screen::platform::is_desktop(cx);",
    "return dil::menu_show_delay_ms();":
        "return rdil_ui::screen::platform::menu_show_delay_ms(cx);",
}


def main():
    if not SRC.is_dir():
        raise SystemExit(f"no DIL checkout with dil/controls/materialp at {DIL} (set DIL_ROOT)")
    for f in sorted(SRC.glob("*.dil")):
        if f.name != "theme.dil":
            shutil.copyfile(f, DST / f.name)
    cpp = (SRC / "theme.dil").read_text(encoding="utf-8")
    rs = (DST / "theme.dil").read_text(encoding="utf-8")
    mark = "global Theme {"
    body = cpp[cpp.index(mark):]
    for c, r in NATIVE.items():
        body = body.replace(c, r)
    left = [m for m in re.findall(r"native \{([^}]*)\}", body) if "dil::" in m and "rdil" not in m]
    if left:
        raise SystemExit(f"unknown native body in theme.dil: {left}")
    # The file's first comment block is shared too.
    head_cpp = cpp[:cpp.index("\n\n")]
    rs_head = rs[:rs.index(mark)]
    rs_head = head_cpp + rs_head[rs_head.index("\n\n"):]
    (DST / "theme.dil").write_text(rs_head + body, encoding="utf-8", newline="")
    print("synced", len(list(SRC.glob("*.dil"))), "files from", SRC)


if __name__ == "__main__":
    main()
