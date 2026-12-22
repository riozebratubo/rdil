# Calculator Theme

samples/calculator's calculator, built from the stock DIL controls with no
animation of its own, so it looks like whichever DIL style it is built with.
Every style is a variant of this one project.

    .\build.ps1 samples\calculatortheme -Variant all                     # every style, Android
    .\build.ps1 samples\calculatortheme -Variant all -Platform windows   # every style, Windows
    .\build.ps1 samples\calculatortheme -Variant fluent -Install
    .\tools\preview.ps1 -App samples\calculatortheme -Variant cupertino
    .\tests\apps-calculatortheme\shots.ps1                 # preview shots of every built variant
    .\tests\apps-calculatortheme\drawer-swipe-dtest.ps1 -App [-Style fluent]   # the screen, headless

| | |
| --- | --- |
| features | samples/calculator's engine (`../calculator/calc_engine.h`): expression entry with precedence, a live preview, the person's own separators, simple and scientific (tabs, and turning a phone sideways), 2nd, DEG/RAD, memory, Ans, long-press ⌫ to clear, long-press the display to copy, Ctrl+C / Ctrl+V and the keyboard on the desktop, the last 100 calculations kept, text size 80–150% |
| controls | ApplicationWindow, ToolBar + ToolButton + TabBar, Button keys (operators `highlighted`, scientific keys `flat`), Label, a left Drawer holding a ListView of SwipeDelegates (tap: back on the line; swipe aside: deleted), a Dialog with a Slider |
| motion | none declared by the app; what moves is what the style's controls do themselves (ripples, the drawer's slide, the switch of a tab) |
| variants | `set(DIL_APP_VARIANTS ${DIL_STYLES})` in CMakeLists.txt, STYLE from DIL_APP_VARIANT; one manifest per platform, which each variant takes with the variant added to its identity (`com.example.dil.calculatortheme.fluent`, "Calculator Theme (fluent)"; dil/cmake/dil_variants.cmake) |

Built without `-Variant`, it is the default style (material) under the plain
package, beside the six variants.
