# Roboto Flex, for the Material You style

Material 3's typeface, as three static faces: `RobotoFlex-Regular.ttf` (400),
`RobotoFlex-Medium.ttf` (500, Material's label weight) and `RobotoFlex-Bold.ttf`
(700), each registered as family **Roboto Flex**.

**Opt-in.** Nothing links or packs these unless an app lists the folder with its
fonts, and the `materialyou` style then draws its controls (and any text that
names no family) in Roboto Flex. Without it the style uses the platform's own face
-- Roboto on a phone, Segoe UI on Windows:

```cmake
dil_android_app(
    ...
    STYLE materialyou
    FONTS ${DIL_ROOT}/fonts/roboto-flex     # ~290 KB, packed uncompressed
    ...)
```

**Where they come from.** `ofl/robotoflex` in google/fonts (the variable font
`RobotoFlex[GRAD,XOPQ,XTRA,YOPQ,YTAS,YTDE,YTFI,YTLC,YTUC,opsz,slnt,wdth,wght].ttf`),
instanced at `wght` 400/500/700 with every other axis at its default by
DIL's `tools/materialyou/roboto-flex/make-instances.py` (fontTools), which also rewrote
the name table so that each face names its own weight. DIL's font loader reads a
variable font's default instance only, which is why the weights are separate
files.

Copyright 2017 The Roboto Flex Project Authors, under the SIL Open Font License
1.1 -- see `OFL.txt` beside this file. The licence names no Reserved Font Name.
