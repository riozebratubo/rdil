"""Adds the host's window-look registration to each style's theme.dil init (R9, D60's
pattern): the Windows host reads Theme.window and Theme.desktopScale through it.

    python tools/r9/theme_window_look.py        (from the repo root; idempotent)
"""
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2] / "controls"
MARK = "pub fn dil_file_init(cx: &mut Cx) {\n"
LINE = (
    "    // The desktop host's colour behind the window and its dp size (DIL's host reads\n"
    "    // Theme::window() and Theme::desktopScale itself).\n"
    "    rdil_ui::screen::set_window_look_source(cx, |cx| rdil_ui::screen::WindowLook {\n"
    "        window: Theme::window(cx).u32(),\n"
    "        desktop_scale: Theme::desktop_scale(cx) as f32,\n"
    "    });\n"
)

for theme in sorted(ROOT.glob("*/theme.dil")):
    text = theme.read_text(encoding="utf-8")
    if "set_window_look_source" in text:
        print(f"{theme}: already there")
        continue
    if MARK not in text:
        print(f"{theme}: no dil_file_init")
        continue
    text = text.replace(MARK, MARK + LINE, 1)
    theme.write_text(text, encoding="utf-8")
    print(f"{theme}: added")
