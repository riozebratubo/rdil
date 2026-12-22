# Calculator

A simple and scientific calculator that is also a tour of DIL's motion.

    .\build.ps1 samples\calculator -Install
    .\build.ps1 samples\calculator -Platform windows -Run
    .\tools\preview.ps1 -App samples\calculator
    .\tests\apps-calculator\engine-test.ps1      # the engine alone, 68 checks
    .\tools\calculator\shots.ps1            # scripted preview screenshots

| file | what it shows |
| --- | --- |
| `calculator.dil` | the screen: one key table laid out by functions, `animate x, y, width, height` per key, the mode toggle on a spring, the history tape (ListView add/remove/displaced) and settings sheet pulled on springs, shake/flash/echo animations, `persist` settings and history |
| `calc_key.dil` | a key: spring squish (Behavior + SpringAnimation), ripple from the touch point, the neighbour wave (PauseAnimation timed by distance), staggered OutBack fly-in, label flip (Scale transform) |
| `roll_glyph.dil` | an odometer wheel per token; a result rolls in digit by digit |
| `aurora.dil` | the ShaderEffect background, brightening on each result |
| `confetti.dil` | 90 pieces driven by one number in a repeated block |
| `neon_switch.dil`, `history_row.dil` | the settings switch and a swipe-to-delete row |
| `calc_engine.h` | the C++ engine: tokens, precedence parser, degrees done exactly, locale separators, the key machine |

Typing works as an expression (2+3×4 = 14), with a live preview. Turning a
phone sideways switches to scientific. Drag the display down for the history,
long-press the display to copy, and long-press = for confetti. On the desktop
there are keys for everything: digits, operators, Enter, Backspace, Delete, and
Ctrl+C / Ctrl+V.
"Reduce motion" in settings stills the background and the confetti, along with
every key effect.
