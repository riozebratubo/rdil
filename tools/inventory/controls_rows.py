"""Ticks FEATURE_PARITY.md's "Controls" rows from controls_used.py (R20): a control file a
test screen reaches, directly or through a control that uses it, is `done`; one no test
reaches stays `partial`, with that said in its row.

    python tools/inventory/controls_rows.py [--dry]
"""

import pathlib
import subprocess
import sys

RUST = pathlib.Path(__file__).resolve().parents[2]


def main():
    dry = "--dry" in sys.argv
    out = subprocess.run([sys.executable, "-I", str(RUST / "tools" / "inventory" / "controls_used.py"), "--rows"],
                         capture_output=True, text=True, check=True).stdout
    used = {}
    for line in out.splitlines():
        if line.startswith("used\t"):
            _, rel, names = line.split("\t")
            used[rel] = names
    path = RUST / "FEATURE_PARITY.md"
    lines = path.read_text(encoding="utf-8").split("\n")
    section, changed, left = "", 0, []
    for i, line in enumerate(lines):
        if line.startswith("## "):
            section = line
        if not section.startswith("## Controls") or not line.startswith("| dil/controls/"):
            continue
        cells = line.split("|")
        rel = cells[1].strip().replace("dil/controls/", "controls/", 1)
        if rel in used:
            cells[2] = f" {rel.replace('controls/', 'controls/', 1)} (reached by a passing test screen: {used[rel]}; tools/inventory/controls_used.py, R20) "
            cells[3] = " done "
            changed += 1
        else:
            cells[2] = f" {rel.replace('controls/', 'controls/', 1)} (no rdil test screen reaches it; R20, RELEASE.md) "
            cells[3] = " partial "
            left.append(rel)
        lines[i] = "|".join(cells)
    print(f"{changed} rows done; left partial: {', '.join(left) or 'none'}")
    if not dry:
        path.write_text("\n".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
