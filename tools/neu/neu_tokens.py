#!/usr/bin/env python3
"""The neu material's colours, worked out from one surface colour.

neu (MIT, Copyright (c) 2026 Beyond The Innovation) derives every shadow, face, text and
accent colour from a single surface in CSS, with oklch relative colours and a WCAG
contrast solve. This script does the same sums outside a browser and prints the results
as sRGB, for a surface in light and one in dark:

    python tools/neu/neu_tokens.py                      # the two default surfaces
    python tools/neu/neu_tokens.py --dil                # as the lines of a .dil global
    python tools/neu/neu_tokens.py 0.92,0.005,250 0.25,0.02,250

It is the reference the neu style's Theme (controls/neu/theme.dil) is checked against:
the Theme does the same sums with Dil.oklch() and Dil.contrasting().
"""

import math
import sys

SHADE = 0.1
FACE = 0.03
ALPHA = 0.55
HIGHLIGHT = 0.3
GLINT = 0.25


def clamp(lo, x, hi):
    return max(lo, min(hi, x))


def oklch_to_linear(l, c, h):
    a = c * math.cos(math.radians(h))
    b = c * math.sin(math.radians(h))
    l_ = l + 0.3963377774 * a + 0.2158037573 * b
    m_ = l - 0.1055613458 * a - 0.0638541728 * b
    s_ = l - 0.0894841775 * a - 1.2914855480 * b
    l3, m3, s3 = l_ ** 3, m_ ** 3, s_ ** 3
    return (
        4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
        -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
        -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3,
    )


def in_gamut(rgb):
    return all(-0.0005 <= v <= 1.0005 for v in rgb)


def oklch_to_linear_mapped(l, c, h):
    """As a browser shows it: lightness clipped, chroma pulled in until it fits."""
    l = clamp(0.0, l, 1.0)
    rgb = oklch_to_linear(l, c, h)
    if in_gamut(rgb):
        return rgb
    lo, hi = 0.0, c
    for _ in range(24):
        mid = (lo + hi) * 0.5
        if in_gamut(oklch_to_linear(l, mid, h)):
            lo = mid
        else:
            hi = mid
    return oklch_to_linear(l, lo, h)


def encode(v):
    v = clamp(0.0, v, 1.0)
    return 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055


def hex_of(rgb):
    return "#" + "".join("%02x" % round(encode(v) * 255) for v in rgb)


def oklch_hex(l, c, h):
    return hex_of(oklch_to_linear_mapped(l, c, h))


def luminance(rgb):
    return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]


def solved_text(surface_rgb, target):
    """The surface blended towards white or black, in linear light, by just enough to
    reach `target` to 1 against it; pure white or black where that is out of reach."""
    y = luminance(surface_rgb)
    flip = 1.0 if y < 0.1791 else 0.0
    if flip:
        a = (target * (y + 0.05) - 0.05 - y) / max(1 - y, 0.0001)
    else:
        a = 1 - ((y + 0.05) / target - 0.05) / max(y, 0.0001)
    a = clamp(0.0, a, 1.0)
    return tuple(a * flip + (1 - a) * v for v in surface_rgb)


def solved_l(l, target, light_floor, dark_ceiling):
    """An accent's lightness: far enough from the surface's for `target` to 1, l cubed
    standing in for luminance, and the house lightness where that already clears it."""
    l3 = l ** 3
    if l < 0.5637:
        v = min(target * (l3 + 0.05) - 0.05, 1) ** (1 / 3)
        return v if light_floor is None else max(light_floor, v)
    v = max((l3 + 0.05) / target - 0.05, 0) ** (1 / 3)
    return v if dark_ceiling is None else min(dark_ceiling, v)


def tokens(l, c, h):
    k = clamp(1.0, 1.9 - l * 1.5, 1.6)
    surface_rgb = oklch_to_linear_mapped(l, c, h)
    t = {}
    t["surface"] = (hex_of(surface_rgb), 1)

    light_l = l + SHADE * k
    t["shadowDark"] = (oklch_hex(l - SHADE * k, c, h), ALPHA)
    t["shadowLight"] = (oklch_hex(light_l, c * clamp(0, (1 - light_l) * 1000, 1), h), ALPHA)
    t["faceDark"] = (oklch_hex(l - FACE, c, h), 1)
    t["faceLight"] = (oklch_hex(l + FACE, c, h), 1)
    t["glint"] = (oklch_hex(0.97, c, h), clamp(0, (0.62 - l) * 3, 1) * 0.3 * GLINT)
    t["drop"] = (oklch_hex(l * 0.15, c, h), min(1, ALPHA * SHADE * k / max(l * 0.85, 0.01)))

    t["text"] = (hex_of(solved_text(surface_rgb, 7.2)), 1)
    t["textMuted"] = (hex_of(solved_text(surface_rgb, 4.6)), 1)

    ring_l = solved_l(l, 3.6, 0.55, 0.55)
    ink_l = solved_l(l, 5.2, 0.6, 0.5)
    bad_l = solved_l(l, 5.4, 0.65, 0.52)
    edge_l = solved_l(l, 3.4, None, None)
    t["ring"] = (oklch_hex(ring_l, 0.17 * min(1, (1 - ring_l) * 4), h), 1)
    t["knobInk"] = (oklch_hex(ink_l, 0.15 * min(1, (1 - ink_l) * 4), h), 1)
    t["destructive"] = (oklch_hex(bad_l, 0.2 * min(1, (1 - bad_l) * 4), 25), 1)
    t["edge"] = (oklch_hex(edge_l, c, h), 1)
    # A field's tonal line: the edge, 30% of the way out of the surface.
    t["fieldEdge"] = (oklch_hex(l + (edge_l - l) * 0.3, c, h), 1)

    # The groove a cap rides in, and the cap: a key that stays light on any surface.
    t["groove"] = (oklch_hex(l - SHADE * 0.45 * k, c, h), 1)
    cap_l, cap_c = max(l + 0.08, 0.84), c * 0.5
    t["capTop"] = (oklch_hex(cap_l - 0.01, cap_c, h), 1)
    t["capBottom"] = (oklch_hex(cap_l - 0.035, cap_c, h), 1)
    t["capRimLight"] = (oklch_hex(cap_l + 0.04, cap_c, h), 1)
    t["capRimDark"] = (oklch_hex(cap_l - 0.05, cap_c, h), 1)
    ring_c = 0.17 * min(1, (1 - ring_l) * 4)
    t["capInk"] = (oklch_hex(min(ring_l, 0.42), ring_c, h), 1)
    # The cap retinted to the accent (a radio's dot).
    t["ringCapTop"] = (oklch_hex(ring_l - 0.01, ring_c, h), 1)
    t["ringCapBottom"] = (oklch_hex(ring_l - 0.035, ring_c, h), 1)
    t["ringCapRimLight"] = (oklch_hex(ring_l + 0.04, ring_c, h), 1)
    t["ringCapRimDark"] = (oklch_hex(ring_l - 0.05, ring_c, h), 1)

    # The knob (a slider's bead): the surface, shaded away from the lamp.
    t["knobDark"] = (oklch_hex(l - 0.03, c, h), 1)
    t["knobRimDark"] = (oklch_hex(l - 0.09, c, h), 1)
    t["knobRimLight"] = (oklch_hex(l - 0.02, c, h), 1)
    return t


def parse(arg):
    l, c, h = (float(v) for v in arg.split(","))
    return l, c, h


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    as_dil = "--dil" in sys.argv
    light = parse(args[0]) if len(args) > 0 else (0.92, 0.005, 250)
    dark = parse(args[1]) if len(args) > 1 else (0.25, 0.02, 250)
    tl, td = tokens(*light), tokens(*dark)
    for name in tl:
        (lh, la), (dh, da) = tl[name], td[name]
        if as_dil:
            if la == 1 and da == 1:
                print(f'    property color {name}: Theme.dark ? "{dh}" : "{lh}"')
            else:
                print(f'    property color {name}: Theme.dark ? Dil.alpha("{dh}", {da:.3f}) : Dil.alpha("{lh}", {la:.3f})')
        else:
            print(f"{name:16} light {lh} a={la:.3f}   dark {dh} a={da:.3f}")


if __name__ == "__main__":
    main()
