# 5. Sliders and pickers

Controls that pick a value by moving something: **Slider** and
**RangeSlider** along a line, **Dial** round a circle, **Tumbler** by spinning
a column of rows, **TimePicker** on a clock face. And two that are DIL's own:
**PianoKeyboard**, the drawing of a keyboard for a music app to play on;
**ColorPicker**, the ColorDialog's body in place, and **ColorPickerPalette**, a
colour picked from swatches; and the **colour picker's parts**, for an app that
draws its own colour chooser.

![Sliders and pickers in material](images/sliders-material.png)

They share a few rules worth knowing first:

- **`value` stays in range.** A value written past an end -- by the screen, or
  by `from` or `to` moving under it -- is brought back to that end, as
  setValue does. A binding on `value` stays, overruled only until what it
  reads changes. (The screen's own `onValueChanged` may be run twice for such
  a write, first with the value as written and then with the end it was
  brought back to: write values in range where that matters.)
- **A finger is taken as on a touch screen.** A press moves nothing; the
  gesture is the control's once the finger has gone past the drag threshold
  *along its axis* (any way for a Dial), and a finger that goes *across* first
  is the page's, so a slider in a scrolling list does not steal the scroll.
  Letting go sets the value where the finger is, so a tap on a slider jumps
  there (a tap on a Dial turns nothing). The mouse is treated the same way.
- **`moved` is the person.** `moved()` is said when the person moved it (a drag,
  a key), never when the app wrote `value`. `onValueChanged` hears both.
- **`position`** is where the handle is, 0 to 1, which is what the style draws
  from; under a finger it follows the finger.

## Slider

```dil
Volume : HorizontalLayout {
    property real volume: 40
    spacing: 12

    Label { text: "Volume"; alignment: "center" }
    Slider {
        stretch: 1
        from: 0
        to: 100
        value: volume
        onMoved: { volume = value }
    }
    Label { text: "{Math.round(volume)}"; width: 32; alignment: "center" }
}
```

The same round trip as every control: `value: volume` shows the state, the
drag writes `value`, `onMoved` writes the state.

### Steps and snapping

```dil
Rating : VerticalLayout {
    property int stars: 3

    Slider {
        width: fill
        from: 1
        to: 5
        stepSize: 1
        snapMode: Slider.SnapAlways
        value: stars
        onMoved: { stars = Math.round(value) }
    }
    Label { text: "{stars} stars" }
}
```

| `snapMode` | |
|---|---|
| `Slider.NoSnap` (default) | the handle and the value run free; `stepSize` is only what the arrow keys step by |
| `Slider.SnapAlways` | both snap to a step while dragged (`snapAlways: true` is rdil's older spelling) |
| `Slider.SnapOnRelease` | free under the finger, settling on a step as it lets go |

A discrete slider reports `ticks` -- how many step marks a style may draw, by
a fixed rule -- and `material2` draws them.

### Live or not

`live: false` sets `value` only when the finger lets go -- for a value that is
expensive to apply (a seek in a long file, a request to a server). The handle,
`position`, still follows the finger:

```dil
Seek : VerticalLayout {
    property real seconds: 0
    property real length: 300
    property int requests: 0

    function seekTo(s: real) { seconds = s; requests += 1 }

    Slider {
        id: seek
        width: fill
        from: 0
        to: length
        value: seconds
        live: false
        onMoved: { seekTo(seek.value) }
    }
    Label {
        text: seek.pressed ? "to {Math.round(seek.from + seek.position * (seek.to - seek.from))} s"
                           : "{Math.round(seconds)} s"
    }
}
```

While the finger is down the label reads the handle's `position`; after, the
real state.

### Vertical, tinted

```dil
Mixer : HorizontalLayout {
    property list<real> levels: [0.8, 0.5, 0.65]
    spacing: 24
    height: 180

    for level[i] in levels {
        Slider {
            vertical: true
            height: 160
            value: level
            onMoved: { levels[i] = value }
        }
    }
}
```

`vertical: true` (or `orientation: Dil.Vertical`) stands it up, its start
at the bottom. A `tint` colour draws it in ink of its own, for a slider on a
coloured bar (`tinted` follows a `tint` that is written; white itself needs
`tinted: true`).

### Slider reference

| property | type | default | |
|---|---|---|---|
| `from`, `to` | real | 0, 1 | `from` may be more than `to`: the range runs backwards |
| `value` | real | 0 | kept in range |
| `stepSize` | real | 0 | |
| `snapMode`, `snapAlways` | | `NoSnap` | |
| `live` | bool | true | |
| `orientation`, `vertical`, `horizontal` | | horizontal | |
| `position`, `visualPosition` | real | | read only; `visualPosition` is mirrored right to left |
| `pressed`, `hovered`, `visualFocus`, `hoverEnabled`, `mirrored` | bool | | |
| `handleSize`, `groove`, `padding` | real | `Theme.handleSize`, `trackThickness`, `sliderPadding` | |
| `tinted`, `tint` | | false, white | |
| `steps`, `ticks` | | | read only |

Functions `increase()`, `decrease()` (a step -- 0.1 of the range with no
`stepSize` -- with no `moved`). Callback `moved`. Slot `handle` (the groove and
the handle together; the style's is `SliderGroove`). Keys: Left and Right along
a horizontal one (swapped right to left), Up and Down along a vertical one; Home
and End go to `from` and `to`, Page Up and Page Down a fifth of the range, in
whole steps. Accessible role `Slider`.

## RangeSlider

Two handles picking a range. `first` and `second` are grouped properties, as
elsewhere.

```dil
PriceFilter : VerticalLayout {
    property real low: 20
    property real high: 80
    spacing: 4

    RangeSlider {
        id: range
        width: fill
        from: 0
        to: 100
        stepSize: 5
        snapMode: RangeSlider.SnapAlways
        first.value: low
        second.value: high
        onMoved: { low = range.first.value; high = range.second.value }
    }
    Label { text: "{Math.round(low)} to {Math.round(high)} EUR" }
}
```

A grouped property is read through the control's id even inside its own
handler -- `range.first.value`, not `first.value`.

Whichever handle the finger lands nearer is the one it moves, and **neither
passes the other**. A Slider's keys (the arrows, Home and End, Page Up and
Page Down) move one handle, which shows the focus:
the one the finger last took, or the one Tab moved to. Tab goes from the first
handle to the second before it leaves the slider, and Backtab goes back, as
Each handle take the focus in turn. When the focus comes back, it starts
on the first handle. A screen reader sees two sliders, "Range start" and
"Range end", and adjusts each one on its own.

| property | |
|---|---|
| `first.value`, `second.value` | the two values, kept in order and in range |
| `first.position`, `second.position` | 0 to 1, read only |
| `first.pressed`, `second.pressed`, `first.hovered`, `second.hovered`, `first.focused`, `second.focused` | per-handle states, read only |
| `holding` | which handle the finger has: 1, 2, or 0 |

and a Slider's `from`, `to`, `stepSize`, `snapMode`, `live`, `orientation`,
`vertical`, `handleSize`, `groove`, `padding`, `ticks`, `moved`, states and
`handle` slot (the style's `RangeGroove`).

## Dial

A value **turned** rather than slid: a track three quarters of the way round,
the part below the value in the accent, and a needle.

```dil
Gain : VerticalLayout {
    property real gain: 30
    spacing: 4

    Dial {
        from: 0
        to: 100
        value: gain
        onMoved: { gain = value }
    }
    Label { text: "{Math.round(gain)} %"; alignment: "center" }
}
```

How a finger turns it is `inputMode`:

| `inputMode` | |
|---|---|
| `Dial.Circular` (default) | the needle points where the finger is, once it has moved past the drag threshold; a tap turns nothing |
| `Dial.Horizontal` | the value follows how far the finger has **dragged** across from where it pressed -- what most audio apps do, since a finger covers a small dial |
| `Dial.Vertical` | the same, dragged up |

`wrap: true` lets a circular drag, the arrow keys and the wheel (with
`wheelEnabled`) go round the ends, through the gap at the bottom, and says `wrapped(direction)` -- `Dial.Clockwise` past the maximum to
the minimum, `Dial.CounterClockwise` the other way -- an endless knob:

```dil
Knob : VerticalLayout {
    id: knob
    property int turns: 0
    property real angle: 0

    Dial {
        from: 0
        to: 360
        value: knob.angle
        wrap: true
        onMoved: { knob.angle = value }
        onWrapped: { knob.turns += direction == Dial.Clockwise ? 1 : -1 }
    }
    Label { text: "{knob.turns} turns + {Math.round(knob.angle)} degrees" }
}
```

It also takes a Slider's `stepSize`, `snapMode` and `live`; `size` is its side
(`Theme.dialSize`); `increase()` and `decrease()` step it. Left/Down turn it
down and Right/Up up, by `stepSize` or a tenth; Home and End go to the ends.
Slot `handle` (the style's `DialFace`). `startAngle` and `endAngle` 
say where its travel starts and ends, in degrees clockwise from the top: -140
and 140 by default, and at most 360 apart; the read-only `angle` is
where the needle points.

## Tumbler

A column of values, spun to the one wanted -- the current one in the middle,
the rows above and below faded.

```dil
Alarm : HorizontalLayout {
    property int hour: 7
    property int minute: 30
    spacing: 4

    Tumbler {
        model: 24
        currentIndex: hour
        onCurrentIndexChanged: { hour = currentIndex }
    }
    Label { text: ":"; alignment: "center"; fontSize: Theme.titleFontSize }
    Tumbler {
        model: ["00", "05", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55"]
        currentIndex: minute / 5
        onCurrentIndexChanged: { minute = currentIndex * 5 }
    }
}
```

- `model` is a list of strings, or a number: `model: 24` is the rows "0" to
  "23", as the number model.
- `visibleItemCount` (5, and odd) is how many rows show, which decides how tall
  it is; `rowHeight` is one row's height. Given a height of its own, a row is a
  `visibleItemCount`-th of it. Left to itself it is 60 dp wide.
- `wrap` runs the values round -- the last followed by the first -- and is on
  whenever there are at least as many values as rows shown. `wrap: false`
  makes it stop at the ends.
- It settles on a row when a flick stops; `currentIndex` moves then. Up and
  Down step it, round the ends when it wraps.
- `currentText` and `count` read back the current row's text and how many
  there are; `textColor` and `fontSize` style the rows; the `contentItem` slot
  replaces the list.

It has no `delegate:` of its own (the rows are always text).

> **Fixed 2026-10-19.** A Tumbler with `wrap: false` and a `currentIndex`
> other than 0 used to open on its first row: the list jumped to the current
> row before its rows had their height, and did not go there again. A
> ListView now goes to its current row at once until it has first been
> painted. Probes: `ProbeTumblerNoWrap` in `samples/controlsgallery/gallery.dil`
> and DIL's `tests/guide-fixes/runtime/tumbler/`.

`onActivated` (with `index`) is said when a person moves it -- a flick, a tap on a row, a key, the wheel -- and not when the app writes `currentIndex`, which `onCurrentIndexChanged` hears too.

## TimePicker

Material's time picker: a clock face the hour is pointed at, then the minute;
the two numbers above it are the buttons that switch between the two; AM and
PM beside them in 12-hour mode; and a keyboard mode with two spin boxes.

| 12-hour | 24-hour |
|---|---|
| ![](images/time-material.png) | ![](images/time24-material.png) |

```dil
AlarmEditor : VerticalLayout {
    id: editor
    property int hour: 7
    property int minute: 30
    property int saves: 0
    spacing: 12

    TimePicker {
        id: picker
        hour: editor.hour
        minute: editor.minute
        onEdited: { editor.hour = picker.hour; editor.minute = picker.minute }
    }
    HorizontalLayout {
        spacing: 8
        Button {
            text: picker.inputMode == "dial" ? "Type it" : "Clock"
            flat: true
            onClicked: { picker.inputMode = picker.inputMode == "dial" ? "keyboard" : "dial" }
        }
        Button { text: "Save"; highlighted: true; onClicked: { saves += 1 } }
    }
}
```

- `hour` is 0 to 23 whatever the mode. `is24Hour` follows the system's setting
  unless written; in 24-hour mode the dial has an inner ring, 00 and 13 to 23.
- A tap on the dial picks where it lands and a drag follows the finger (a
  press alone picks nothing; once it is a drag the dial keeps it from a page
  that scrolls); letting go in hour mode moves on to the minute, as Material
  does. `mode` is `"hour"` or `"minute"`.
- `inputMode` is `"dial"` or `"keyboard"`. The control draws no toggle: the
  screen puts its own button, as above.
- `edited` says **a person** changed the time, once per change -- a finger
  resting on one minute says nothing more; writing `hour` or `minute` does not
  say it, and a value out of range is clamped.
- From the keyboard the hour, minute, AM and PM boxes are **Tab stops**, as
  Material's are: Up and Down step the hour (round the clock in use; 12-hour
  mode keeps the period) or the minute (round the hour); Space or Return on a
  box picks its mode, on AM or PM the period. A screen reader reads each box
  (Hour and Minute as sliders with their value, AM and PM as radio buttons).
- It is as wide as it draws: in 12-hour mode the header (the two boxes and
  the AM/PM column) is wider than the dial, and the picker takes that width.
- AM and PM are `dTr("AM")` and `dTr("PM")`, for the app's catalog.
- Every colour and size is the style's (`Theme.timePicker*`:
  `timePickerDialSize` -- 256 dp -- the dial, hand, number and box colours).
  `dialSize` sets one picker's.

`showSeconds: true` adds the seconds: a third box, a third turn of the dial (`mode` is then `"hour"`, `"minute"` or `"second"`) and a third box to type in; `second` holds them. `minimumHour`, `minimumMinute`, `maximumHour` and `maximumMinute` are the earliest and the latest time a person can pick: a pick outside is brought to the nearer of the two, and the dial's numbers outside are greyed (a latest before the earliest is a span over midnight). `sideBySide: true` puts the boxes beside the dial instead of over it; a TimePickerDialog and a DatePickerDialog do the like by themselves in a window under 560 dp high and at least 600 wide (a phone on its side). A TimePickerDialog has the same `second`, `showSeconds` and the four limits.

## PianoKeyboard

The drawing of a piano keyboard, and the geometry to play it: white and black
keys, note names, a set of pressed notes and `noteAt(x, y)`. It has no common
counterpart and **takes no input of its own**: an app builds the playing
surface it wants -- one finger, chords, glissando, latch -- over it.

```dil
Keys : Item {
    property map<int, bool> down
    property int lastNote: -1

    function press(n: int) {
        var d: map<int, bool> = down
        d[n] = true
        down = d
        lastNote = n
    }
    function release(n: int) {
        var d: map<int, bool> = down
        d.remove(n)
        down = d
    }

    property int held: -1

    PianoKeyboard {
        id: piano
        anchors.fill: parent
        octaves: 2
        baseOctave: 4
        pressed: down
        markedNote: lastNote
    }
    MouseArea {
        id: area
        anchors.fill: parent
        onPressed: { held = piano.noteAt(area.mouseX, area.mouseY); if held >= 0 { press(held) } }
        onReleased: { if held >= 0 { release(held) }; held = -1 }
    }
}
```

| property | default | |
|---|---|---|
| `octaves` | 2 | how many octaves are drawn |
| `baseOctave` | 4 | the first C is MIDI `12 * (baseOctave + 1)`: 4 starts at middle C (60) |
| `showNoteNames` | true | names on the keys |
| `pressed` | empty | `map<int, bool>` by MIDI note: the keys drawn down |
| `labels` | empty | `map<int, string>`: what to print on a key instead of its name |
| `markedNote` | -1 | one note marked with a small dot |

Keys outside MIDI's 0..127 (a `baseOctave` under -1, or octaves that run past
G9) are not drawn, and `noteAt` never answers one. Functions: `noteAt(x, y)`
(the MIDI note under a point, -1 for none),
`noteName(midi, withOctave)`, `labelFor(midi, withOctave)`, `whiteMidi(i)`,
`isPressed(midi)`. Chords are played on it with a `MultiPointTouchArea`.

The touch area is written **beside** the keyboard, over it, not inside it: a
PianoKeyboard takes no children (the example in the control's own header
comment writes one inside, which rdilc refuses).

## ColorPicker and ColorPickerPalette

Two ways to pick a colour without opening a dialog. **ColorPicker** is the
ColorDialog's body as an element: the saturation and lightness square, the hue
strip, an alpha strip when asked for, and the colour typed as Hex, RGB, HSV or
HSL. **ColorPickerPalette** is a set of swatches: the app's own colours, or a
preset. By default it is a small button -- the colour picked and a chevron --
whose menu holds the swatches; `inlineMode: true` shows them in place.

```dil
AccentSettings : VerticalLayout {
    property color accent: "#356DDC"
    property color tag: "#FFD6D2"
    spacing: 16

    ColorPicker {
        id: wheel
        selectedColor: accent
        squareHeight: 160
        onEdited: { accent = wheel.selectedColor }
    }
    ColorPickerPalette {
        id: tags
        inlineMode: true
        width: fill
        preset: "pastelgood"
        selectedColor: tag
        allowCustom: true
        onEdited: { tag = tags.selectedColor }
    }
    ColorPickerPalette {
        id: inks
        colors: ["#000000", "#c62828", "#2e7d32", "#1565c0"]
        shape: "square"
        columns: 4
        selectedColor: accent
        onEdited: { accent = inks.selectedColor }
    }
}
```

- **`selectedColor` goes both ways.** Written from outside, it is shown; a
  person's pick writes it and says `edited` -- once per change, never when the
  app wrote it. A binding on it is kept, as a control keeps its bindings in rdil.
- **ColorPicker** is as wide as it is given and as tall as it draws. The square
  is `squareHeight` (200) tall; `showAlpha` adds the alpha strip and fields;
  `showInputs: false` leaves the typed row out. `hue`, `saturation`,
  `lightness` and `alpha` (0 to 1) read the colour as it is held -- as HSL, as
  The hue is held, so a grey keeps its hue. The ColorDialog is a ColorPicker inside
  a Dialog. The square sits 12 dp in from the sides and the top, so its handle
  stays inside the picker. Arrows step 10 %, Shift+arrow 1 % (one degree on the
  hue strip), Page Up and Page Down 10 %, and Home and End go to the ends. The
  hex field reads `#rrggbb` / `#aarrggbb`, the short `#rgb` / `#argb`, any of
  them without the `#`, and the SVG colour names ("teal", "transparent").
- **ColorDialog's Cancel** (or Escape, or a press outside) puts `selectedColor`
  back to what it was when the dialog opened. It follows the picking while the
  dialog is open.
- **Menu or in place.** A ColorPickerPalette is a button by default: a 20 dp
  chip of the colour picked (the squares through it when it is not solid) and a
  chevron. A tap, Space, Return or Down opens the menu under it (over it when
  there is no room below); a tap on a swatch picks and closes it, as does Space
  or Return on the swatch the arrows moved to -- the arrows only move there.
  Escape or a press outside closes it with nothing changed. With nothing picked
  (`hasSelection: false`) the button shows `placeholderText` ("Auto", say), or
  an empty chip. `inlineMode: true` -- opt-in -- lays the swatches out in place
  instead, as below. In place, it keeps 4 dp round the swatches for their
  ring, so it is 8 dp wider and taller than they are and a clipping parent does
  not cut the ring. The picked swatch has a ring and a check mark, the
  keyboard's has the ring in the accent colour, and a swatch under the mouse is
  veiled. (`inline` itself is a reserved word, which rdilc refuses as a name.) The swatches themselves are a **ColorPickerSwatches**, which only
  draws them and says `tapped(index)`.
- **ColorPickerPalette** shows `colors` when it has any, otherwise `preset`:

  | preset | what it is |
  |---|---|
  | `"simple"` | 12 plain colours: white, grey, black, red, orange, yellow, green, cyan, blue, purple, magenta, brown |
  | `"good"` | the default: 20 colours tuned in OKLCH to sit at one visual weight -- 17 hues, a brown, slate and graphite |
  | `"lightgood"` | good, lightened: the same hues as tints for chips, tags and highlights |
  | `"pastelgood"` | good, soft: very light and low in chroma, all at one level |

  An unknown preset shows `"good"`. The values come from
  DIL's `tools/colorpicker/palettes.py`.
- **The app's own colours around a preset.** `leadingColors` are shown before
  the preset's (or `colors`') swatches and `trailingColors` after them, before
  the "+": `leadingColors: ["transparent", "#ffffff"]` puts those two ahead of
  `"pastelgood"`. A screen reader calls them "Transparent", "White", "Black" or
  their hex.
- **Layout.** `columns` is how many swatches a row has. 0, the default, in place
  fits as many as the palette's width takes, so give it a width (`width: fill`)
  to wrap -- unsized, it is one row; in the menu it is about square, at least 5
  a row. `shape` is `"circle"` or `"square"`; `swatchSize`
  (32) and `spacing` (8) are in dp. Right to left, the rows start at the right.
- **Picked** is a ring round the swatch and a tick on it, dark or white as the
  colour needs; nothing is ticked while `selectedColor` is none of them, or
  while `hasSelection` is false. `currentIndex` says which (-1: none).
- **Transparent is a colour.** `"#00000000"` shown as a swatch is picked and
  ticked like any other (the squares show through it). "Nothing picked" -- an
  app's automatic or unset value -- is `hasSelection: false`, not a transparent
  `selectedColor`; a pick makes `hasSelection` true.
- **`allowCustom`** adds a last swatch, a "+", that opens a ColorDialog. The
  colour accepted there is picked and stays in that swatch (`customColor`) as
  one more to choose; a tap on it opens the dialog again, on that colour. The
  swatch holds it while `hasCustomColor` is true -- by default while
  `customColor` is not transparent; an app giving a transparent one binds
  `hasCustomColor: true` itself.
- **Keyboard.** The palette is one Tab stop. In the menu, see above. In place,
  the arrow keys move and pick, as a
  radio group's do (Up and Down by a row), handing the key on at an edge; Space
  or Return picks, and on the "+" opens the dialog. A ring in the accent shows
  where the keyboard is. A screen reader hears each swatch as a radio button
  named for its colour ("Red", "Sky"...; the app's own colours by their hex).

## The colour picker's parts

The ColorDialog ([chapter 9](09-popups-dialogs-menus.md#colordialog)) is built
from parts that are controls in their own right, for an app that draws its
own picker -- inline in a settings page, say:

![The parts in a screen of their own](images/color-material.png)

```dil
AccentPicker : VerticalLayout {
    id: accent
    property real hue: 0.6
    property real saturationValue: 0.8
    property real lightnessValue: 0.5
    readonly property color picked: Dil.hsla(hue, saturationValue, lightnessValue, 1)
    width: fill
    spacing: 12

    Item {
        width: fill
        height: 160
        SaturationLightnessPicker {
            hue: accent.hue
            saturation: accent.saturationValue
            lightness: accent.lightnessValue
            color: accent.picked
            onPicked: { accent.saturationValue = sat; accent.lightnessValue = light }
        }
    }
    PickerSlider {
        position: accent.hue
        onPicked: { accent.hue = value }
        track: Rectangle {
            radius: 4
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0.0;   color: "#ff0000" }
                GradientStop { position: 0.167; color: "#ffff00" }
                GradientStop { position: 0.333; color: "#00ff00" }
                GradientStop { position: 0.5;   color: "#00ffff" }
                GradientStop { position: 0.667; color: "#0000ff" }
                GradientStop { position: 0.833; color: "#ff00ff" }
                GradientStop { position: 1.0;   color: "#ff0000" }
            }
        }
    }
    Rectangle { width: fill; height: 32; radius: 6; color: picked }
}
```

The handlers read the **callback's arguments** by name -- `picked(real sat,
real light)`, `picked(real value)`. An argument hides a property of the same
name inside the handler, and it cannot be assigned, which is why the screen's
state is called `saturationValue` and not `sat`.

| part | what it is | its interface |
|---|---|---|
| `SaturationLightnessPicker` | one hue as a square, lightness across and saturation down, with a ring where the colour is; a fragment shader, so no image | `hue`, `saturation`, `lightness`, `color` (the ring's fill); `picked(sat, light)`; arrow keys |
| `PickerSlider` | a 20 dp strip with a handle, over whatever `track:` the app draws | `position` (0 to 1); `picked(value)`; arrow keys |
| `PickerHandle` | the ring: white with a dark outline (accent with the keyboard), the picked colour inside | `pressed`, `focused`, `handleColor` |
| `Checkers` | the tiles that show through a colour that is not solid (8 dp) | as big as it is given |
| `ColorInputs` | the Hex / RGB / HSV / HSL box and its fields | `hue`, `saturation`, `lightness`, `alpha`, `showAlpha`, `mode`; `colorModified(h, s, l, a)` |

None of them writes the colour itself: each says what the finger picked, and
the screen decides -- which is why `position:` and `hue:` can be bindings. The
arithmetic they share is DIL's `dil/runtime/dil_colorpick.h`.

Next: [Indicators and messages](06-indicators.md).
