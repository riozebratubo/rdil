#!/usr/bin/env python3
"""R8, run once: the six theme.dil files' native C++ rewritten in Rust, where the text is
the same in every style (the toast and pull looks, the include-only blocks, textSize and
the platform answers). What only one style has (Fluent's accent shades, Material You's
scheme) is written by hand in that file. Kept as the record of what was done by rule.

    python tools/controls-dev/port/themes.py        (from the repository's root)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CONTROLS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "controls"))

TOAST = re.compile(r'native \{\n#include "dil/runtime/dil_toast\.h"\n#ifndef DIL_PREVIEW_PANEL[^\n]*\nnamespace \{\nconst bool dil_toast_look_ = .*?\n\}\);\n\}\n#endif\n\}\n', re.S)
PULL = re.compile(r'// Pull to refresh\'s look[^\n]*\n(?://[^\n]*\n)*native \{\n#include "dil/runtime/dil_flick\.h"\n#ifndef DIL_PREVIEW_PANEL[^\n]*\nnamespace \{\nconst bool dil_pull_look_ = .*?\n\}\);\n\}\n#endif\n\}\n\n', re.S)
INCLUDES = re.compile(r'native \{\n(?:#include "[^"\n]+"\n)+\}\n\n?')

# What each style also does as the program starts (DIL: a static initializer).
EXTRA = {
    "fluent": "    // A Windows build draws its text in Segoe UI Variable (the host's resolver reads this).\n"
              "    #[cfg(windows)]\n    rdil_ui::screen::platform::use_fluent_faces(cx, true);\n",
    "materialyou": "    // Ask the host for the phone's dynamic colours, and prefer Roboto Flex whenever the\n"
                   "    // app registered it.\n"
                   "    rdil_ui::screen::want_dynamic_colors(cx);\n    rdil_render::font::set_style_family(\"Roboto Flex\");\n",
    "material2": "    // This style's sizes are the em, as usual: on before any text is measured.\n"
                  "    rdil_render::font::set_em_sizes(true);\n",
}

INIT = '''native {
/// What DIL's theme does as the program starts (a static initializer there): the app's
/// start-up calls it once for each context (DECISIONS D60).
pub fn dil_file_init(cx: &mut Cx) {
%s    rdil_ui::toast::set_look_source(cx, |cx| rdil_ui::toast::Look {
        fill: Theme::toast_color(cx).u32(),
        ink: Theme::toast_text_color(cx).u32(),
        text_dp: Theme::toast_font_size(cx) as f32,
        radius: Theme::toast_radius(cx) as f32,
        min_h: Theme::toast_min_height(cx) as f32,
        pad_h: Theme::toast_padding_x(cx) as f32,
        pad_v: Theme::toast_padding_y(cx) as f32,
        bottom: Theme::toast_margin(cx) as f32,
    });
    // Pull to refresh's look (rdil_ui::flick::pull): the pull* knobs, asked at each use,
    // so a dark/light flip shows at once.
    rdil_ui::flick::pull::set_look_source(cx, |cx| rdil_ui::flick::pull::Look {
        mode: Theme::pull_mode(cx) as i32,
        threshold: Theme::pull_threshold(cx) as f32,
        max: Theme::pull_max(cx) as f32,
        size: Theme::pull_size(cx) as f32,
        stroke: Theme::pull_stroke(cx) as f32,
        spinner: Theme::pull_spinner(cx) as f32,
        disc: Theme::pull_disc_color(cx).u32(),
        arc: Theme::pull_arc_color(cx).u32(),
    });
}
}
'''

LINES = [
    ("return dil::font::style_em_px((float)px);", "return rdil_render::font::style_em_px(px as f32) as f64;"),
    ("return dil::font::style_px((float)px) * (dil::platform::is_desktop() ? 1.1f : 1.0f);",
     "return (rdil_render::font::style_px(px as f32) * if rdil_ui::screen::platform::is_desktop(cx) { 1.1f32 } else { 1.0f32 }) as f64;"),
    ("return dil::font::style_px((float)px);", "return rdil_render::font::style_px(px as f32) as f64;"),
    ("native { return dil::platform::is_desktop(); }", "native { return rdil_ui::screen::platform::is_desktop(cx); }"),
    ("native { return dil::platform::is_mobile(); }", "native { return rdil_ui::screen::platform::is_mobile(cx); }"),
    ("native { return dil::menu_show_delay_ms(); }", "native { return rdil_ui::screen::platform::menu_show_delay_ms(cx); }"),
]


def main():
    for style in ("simple", "material", "cupertino", "fluent", "materialyou", "material2"):
        path = os.path.join(CONTROLS, style, "theme.dil")
        s = open(path, encoding="utf-8").read()
        if "dil_file_init" in s:
            print("%s: done already" % style)
            continue
        # the style's own start-up block, where it has one: its C++ goes, EXTRA has its Rust
        if style == "fluent":
            s, n = re.subn(r'native \{\n#include "dil/runtime/dil_screen\.h"\n#if defined\(_WIN32\).*?#endif\n\}\n\n', "", s, count=1, flags=re.S)
            assert n == 1, style
        elif style == "materialyou":
            s, n = re.subn(r'native \{\n#include "dil/color/dil_dynamic_color\.h"\n.*?\n\}\n\}\n\n', "", s, count=1, flags=re.S)
            assert n == 1, style
        elif style == "material2":
            s, n = re.subn(r'native \{\n#include "dil/render/dil_font\.h"\nnamespace \{\n.*?\n\}\n\}\n\n', "", s, count=1, flags=re.S)
            assert n == 1, style
        s, n = PULL.subn("", s, count=1)
        assert n == 1, (style, "pull")
        s, n = TOAST.subn(lambda m: INIT % EXTRA.get(style, ""), s, count=1)
        assert n == 1, (style, "toast")
        s = INCLUDES.sub("", s)
        for a, b in LINES:
            s = s.replace(a, b)
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(s)
        left = len(re.findall(r"dil::", s))
        print("%s: done, %d `dil::` left for the hand" % (style, left))


if __name__ == "__main__":
    main()
