#!/usr/bin/env python3
"""Writes the neu style's theme.dil from the simple style's.

A style's Theme must declare every property the base styles declare, and the simple
style's is the base (docs/CUSTOM_CONTROLS_AND_STYLES.md, part 5). This script copies it
and changes what the neu material changes: the palette becomes a derivation from one
surface colour, the sizes become neu's, and the material's own tokens (the lamp, the
shadow pair, the faces, the cap) are added. Everything it does not name stays simple's,
native blocks included, so the same script makes DIL's theme and rdil's:

    python tools/neu/neu_theme.py <simple/theme.dil> <neu/theme.dil>

It was run once to start the style; the theme is edited by hand since. Run it again only
to see what a property added to simple's theme would default to here.
"""

import re
import sys

HEADER = """// Theme -- the neu style's colours, sizes and type, read by every control.
//
// neu is a neumorphic material: soft extruded surfaces lit by one lamp. It is
// a port of the neu theme for React (MIT, Copyright (c) 2026 Beyond The
// Innovation; see controls/neu/LICENSE-neu.txt), whose rule this Theme keeps:
// one colour, the surface, is the whole input. Every shadow, face, edge and
// text colour is worked out from it, in OKLCH (Dil.oklch) and by contrast
// (Dil.contrasting), so dark mode is another surface and nothing else, and an
// app that sets `surfaceLight` and `surfaceDark` has reskinned everything.
//
// The lamp is one number too: `lightAngle` is where it stands, clockwise from
// the top (315 is the top left), and every shadow and gradient the style's
// parts draw follows it.
//
// It declares the same properties as every other style, so a screen that
// reads Theme compiles under any of them. Those marked "set" are plain values
// an app may set; the rest are worked out from them.
"""

NEU_BLOCK = """
    // ---- set: the neu material ----------------------------------------------

    // The surface everything is made of, in each mode.
    property color surfaceLight: Dil.oklch(0.92, 0.005, 250)
    property color surfaceDark:  Dil.oklch(0.25, 0.02, 250)
    // Where the lamp stands, in degrees clockwise from the top.
    property real  lightAngle:    315
    // How far a full-depth shadow is thrown, and how soft it is, in dp. A
    // control takes a share of these (a key all of it, a check box a quarter).
    property real  depthDistance: 12
    property real  depthBlur:     24
    // How much darker and lighter than the surface the shadow pair is, in
    // OKLCH lightness, and how see-through: below 1 they tint what they fall on.
    property real  depthShade:    0.1
    property real  depthAlpha:    0.55
    // The lit half of a raised pair, against the dark half.
    property real  highlightAlpha: 0.3
    // How far a domed or dished face runs from one end to the other.
    property real  faceShade:     0.03
    // The lit hairline dark surfaces get; 0 for none.
    property real  glintAmount:   0.25

    // ---- the neu material, worked out ---------------------------------------

    // The way the dark shadow falls, a unit vector: away from the lamp.
    property real  lampDx: -Math.sin(lightAngle * Math.PI / 180)
    property real  lampDy: Math.cos(lightAngle * Math.PI / 180)
    // A Gradient's angle that runs towards the lamp, and one that runs away.
    property real  towardsLamp: 180 - lightAngle
    property real  fromLamp:    360 - lightAngle

    // The surface, taken apart.
    property real  surfaceL: Dil.oklchL(surface)
    property real  surfaceC: Dil.oklchC(surface)
    property real  surfaceH: Dil.oklchH(surface)
    // The shade is stronger on a dark surface, where the same step shows less.
    property real  shadeGain: Math.min(1.6, Math.max(1, 1.9 - surfaceL * 1.5))

    property color shadowDarkColor:  Dil.oklch(surfaceL - depthShade * shadeGain, surfaceC, surfaceH, depthAlpha)
    property color shadowLightColor: Dil.oklch(surfaceL + depthShade * shadeGain,
                                               surfaceL + depthShade * shadeGain < 1 ? surfaceC : 0, surfaceH, depthAlpha)
    property color faceDarkColor:    Dil.oklch(surfaceL - faceShade, surfaceC, surfaceH)
    property color faceLightColor:   Dil.oklch(surfaceL + faceShade, surfaceC, surfaceH)
    // None above a lightness of 0.62, and stronger the darker the surface.
    property color glintColor:       Dil.oklch(0.97, surfaceC, surfaceH,
                                               Math.min(1, Math.max(0, (0.62 - surfaceL) * 3)) * 0.3 * glintAmount)
    // The shadow of what floats above the paper (a handle, a menu): near
    // black, and as deep on the paper as the dark half of the pair.
    property color castShadowColor:  Dil.oklch(surfaceL * 0.15, surfaceC, surfaceH,
                                               Math.min(1, depthAlpha * depthShade * shadeGain / Math.max(surfaceL * 0.85, 0.01)))

    // The lightness that stands 3 to 1 against the surface -- above a dark
    // one, below a light one -- with l cubed standing in for luminance; and
    // the same at 4.5 to 1 for the error colour, held to a house lightness.
    property real  surfaceL3: surfaceL * surfaceL * surfaceL
    property real  edgeL:  surfaceL < 0.5637 ? Math.cbrt(Math.min(3.4 * (surfaceL3 + 0.05) - 0.05, 1))
                                             : Math.cbrt(Math.max((surfaceL3 + 0.05) / 3.4 - 0.05, 0))
    property real  errorL: surfaceL < 0.5637 ? Math.max(0.65, Math.cbrt(Math.min(5.4 * (surfaceL3 + 0.05) - 0.05, 1)))
                                             : Math.min(0.52, Math.cbrt(Math.max((surfaceL3 + 0.05) / 5.4 - 0.05, 0)))
    // A line that must be found by its edge, and a well's quieter one: the
    // edge, 30% of the way out of the surface.
    property color edgeColor:      Dil.oklch(edgeL, surfaceC, surfaceH)
    property color fieldEdgeColor: Dil.oklch(surfaceL + (edgeL - surfaceL) * 0.3, surfaceC, surfaceH)

    // The groove a switch's cap rides in, the cap -- a key that stays light on
    // any surface -- and the knob, a bead of the surface itself.
    property color grooveColor:      Dil.oklch(surfaceL - depthShade * 0.45 * shadeGain, surfaceC, surfaceH)
    property real  capL:             Math.max(surfaceL + 0.08, 0.84)
    property color capTopColor:      Dil.oklch(capL - 0.01, surfaceC * 0.5, surfaceH)
    property color capBottomColor:   Dil.oklch(capL - 0.035, surfaceC * 0.5, surfaceH)
    property color capRimLightColor: Dil.oklch(capL + 0.04, surfaceC * 0.5, surfaceH)
    property color capRimDarkColor:  Dil.oklch(capL - 0.05, surfaceC * 0.5, surfaceH)
    property color knobDarkColor:     Dil.oklch(surfaceL - 0.03, surfaceC, surfaceH)
    property color knobRimDarkColor:  Dil.oklch(surfaceL - 0.09, surfaceC, surfaceH)
    property color knobRimLightColor: Dil.oklch(surfaceL - 0.02, surfaceC, surfaceH)

    // The accent as text: the accent fills at 3 to 1 against the surface, and
    // text needs 4.5. An app's own accent is taken as it is.
    property color accentInk: customAccent ? accent : (dark ? "#3f97eb" : "#005fa6")
"""

# name -> the value it has here
VALUES = {
    "dark": "false",
    "followSystemDark": "true",
    "accentLight": '"#0074c8"',
    "accentDark": '"#007ad2"',
    "onAccentLight": '"#ffffff"',
    "onAccentDark": '"#ffffff"',
    "primaryContainer": "Dil.tint(surface, Dil.alpha(primary, 0.2))",
    "onPrimaryContainer": "Dil.contrasting(primaryContainer, 7.2)",
    "secondary": "onSurfaceVariant",
    "onSecondary": "surface",
    "secondaryContainer": "Dil.tint(surface, Dil.alpha(onSurface, 0.08))",
    "onSecondaryContainer": "onSurface",
    "tertiary": "Dil.oklch(dark ? 0.78 : 0.5, 0.12, 60)",
    "error": "Dil.oklch(errorL, 0.2 * Math.min(1, (1 - errorL) * 4), 25)",
    "onError": 'Dil.luminance(error) > 0.1791 ? "#000000" : "#ffffff"',
    "surface": "dark ? surfaceDark : surfaceLight",
    "onSurface": "Dil.contrasting(surface, 7.2)",
    "surfaceVariant": "grooveColor",
    "onSurfaceVariant": "Dil.contrasting(surface, 4.6)",
    "surfaceContainerLow": "surface",
    "surfaceContainer": "surface",
    "surfaceContainerHigh": "faceLightColor",
    "surfaceContainerHighest": "grooveColor",
    "inverseSurface": "Dil.oklch(dark ? 0.9 : 0.27, surfaceC, surfaceH)",
    "inverseOnSurface": "Dil.contrasting(inverseSurface, 7.2)",
    "outline": "edgeColor",
    "outlineVariant": "fieldEdgeColor",
    "toolTipBase": "surface",
    "toolTipText": "onSurface",
    "link": "accentInk",
    "disabledText": "Dil.oklch(surfaceL + (edgeL - surfaceL) * 0.6, surfaceC, surfaceH)",
    "disabledContainer": "faceDarkColor",
    "hoveredOpacity": "0.06",
    "focusedOpacity": "0.1",
    "pressedOpacity": "0.12",
    "dialogColor": "surface",
    "radius": "16",
    "smallRadius": "10",
    "buttonColor": "surface",
    "buttonTextColor": "onSurface",
    "highlightedButtonColor": "accent",
    "flatHighlightedButtonTextColor": "accentInk",
    "flatCheckedButtonColor": '"#00000000"',
    "flatCheckedButtonTextColor": "accentInk",
    "flatButtonTextColor": "onSurface",
    "checkedButtonColor": "surface",
    "checkedButtonTextColor": "onSurface",
    "disabledButtonColor": "surface",
    "highlightedCheckedButtonColor": "Dil.darker(accent, 1.12)",
    "checkedDisabledButtonColor": "surface",
    "buttonRadius": "12",
    "buttonHorizontalPadding": "16",
    "indicatorSize": "26",
    "indicatorRadius": "8",
    "indicatorSpacing": "10",
    "indicatorTickColor": "accent",
    "switchWidth": "56",
    "switchHeight": "28",
    "switchThumbSize": "22",
    "switchTrackColor": "grooveColor",
    "switchThumbColor": "capTopColor",
    "switchThumbOnColor": "capTopColor",
    "switchTrackOutline": '"#00000000"',
    "trackThickness": "14",
    "trackColor": "grooveColor",
    "handleColor": "surface",
    "progressHeight": "14",
    "skeletonColor": "grooveColor",
    "navBarColor": "surface",
    "appBarScrolledColor": "surface",
    "pullDiscColor": "surface",
    "sheetColor": "surface",
    "sheetElevation": "2",
    "paneColor": "surface",
    "popupColor": "surface",
    "popupRadius": "16",
    "dialogRadius": "16",
    "menuColor": "surface",
    "menuRadius": "12",
    "menuItemRadius": "8",
    "drawerColor": "surface",
    "toolTipColor": "surface",
    "toolTipTextColor": "onSurface",
    "toolTipOutline": "edgeColor",
    "toolTipOutlineWidth": "1",
    "toolTipRadius": "8",
    "toolBarColor": "surface",
    "tabBarColor": "surface",
    "tabSelectedTextColor": "accentInk",
    "spinBoxColor": "surface",
    "comboPopupColor": "surface",
    "comboPopupRadius": "12",
    "comboRowRadius": "8",
    "comboPopupElevation": "1",
    "textFieldPaddingX": "14",
    "textFieldMinHeight": "touchTarget",
    "popupElevation": "1",
    "dialogElevation": "2",
    "menuElevation": "1",
    "drawerElevation": "2",
}

PROP = re.compile(r"^(\s*property\s+\w+\s+)(\w+)(:\s*)(.*)$")


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, dst = sys.argv[1], sys.argv[2]
    lines = open(src, encoding="utf-8").read().split("\n")
    # the header comment: up to the first blank line
    first_blank = lines.index("")
    out = HEADER.rstrip("\n").split("\n")
    seen = set()
    for ln in lines[first_blank:]:
        if ln.strip() == "// ---- palette roles, Material 3 names -------------------------------------":
            out.pop()  # the blank line before it: the block brings its own
            out += NEU_BLOCK.rstrip("\n").split("\n")
            out.append("")
        m = PROP.match(ln)
        if m and m.group(2) in VALUES:
            name = m.group(2)
            seen.add(name)
            # a comment after the old value goes with the old value
            ln = f"{m.group(1)}{name}{m.group(3)}{VALUES[name]}"
        out.append(ln)
    missing = sorted(set(VALUES) - seen)
    if missing:
        sys.exit("not in the simple theme (or not on one line): " + ", ".join(missing))
    with open(dst, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(out))
    print(f"wrote {dst}: {len(seen)} properties changed")


if __name__ == "__main__":
    main()
