# Where rdil behaves differently from Qt

rdil follows Qt Quick's behaviour wherever it can, and the reviews of October and
November 2026 compared it against Qt 6.11/6.12 (its sources, `qml.exe` pictures,
and the same random scripts run through `qmltestrunner` and rdil side by side).
Most differences those comparisons found were fixed to match Qt. This page
collects the ones that were **kept**: rdil's own design, a Qt quirk not copied,
or a question still waiting for a decision.

It was gathered from the "Qt differences" / "left alone" / "not copied" sections
of the review sessions in `chats/` (2026-10 and 2026-11), with each item checked
against what later sessions fixed. The date after an item is the session that
found it. When this page and [`REFERENCE.md`](../../docs/REFERENCE.md) disagree, the
reference and `rdilc` win.

For porting advice rather than a list, read [From Qt to rdil](from_qt_to_rdil/README.md);
its chapters explain the big design differences (language, layout, C++ side,
models, networking) that are not repeated here.

- [Still open](#still-open-waiting-for-a-decision)
- [Language and rdilc](#language-and-rdilc)
- [Layout and positioning](#layout-and-positioning)
- [Text](#text)
- [Drawing: Shape, Canvas, images](#drawing-shape-canvas-images)
- [Pointer input](#pointer-input)
- [Keyboard and focus](#keyboard-and-focus)
- [Text editing, validators, input masks](#text-editing-validators-input-masks)
- [Shortcuts](#shortcuts)
- [Flickable and views](#flickable-and-views)
- [Controls](#controls)
- [Popups, dialogs, drawers](#popups-dialogs-drawers)
- [Animations and states](#animations-and-states)
- [Dates, numbers, JavaScript, rich text, XML](#dates-numbers-javascript-rich-text-xml)
- [Platform](#platform)

## Still open (waiting for a decision)

These were raised for a decision and have not been decided yet.

| difference | rdil | Qt | raised |
| --- | --- | --- | --- |
| A copy's own `on<X>Changed` on its first value | an element written inline in a `for`/`if` does not fire for its first bound value (a component instance in the same place does) | fires for the first bound value in Repeater, Loader and at top level | 11-12 |
| A `for`/`if` whose count or condition reads a child component's computed property | can create and drop copies for an in-between value in one frame | no in-between copies | 11-12 |
| `lineHeight` ≠ 1 with `verticalAlignment` centre/bottom | the extra spacing stays under every line, so a centred single line at `lineHeight: 1.5` sits about a quarter line higher | aligns as if the last line had its natural height | 11-12 |
| An int literal where a real is wanted | becomes a real: `property real r: n * 2` gives 4000000000 while `let v = n * 2` wraps to -294967296 (n = 2000000000) | — (JavaScript numbers) | 11-11 |
| Mouse cursor shapes | `cursorShape` on a MouseArea or a HoverHandler works on Windows (11-16); the controls set none, so the pointer stays an arrow over a text field, a link, a SplitView handle; Linux and the Mac show none yet | `cursorShape`, and the I-beam, hand and resize cursors its controls set | 11-16 |
| Outside press with several popups open | closes all of them | Qt 6.12 closes only the topmost | 11-11 |
| RowLayout/ColumnLayout room to spare (no stretch factors given) | shared equally among the children that fill | shared in proportion to each filler's preferred size (`QGridLayoutEngine`) | 11-05 |
| `DocumentPage` and `dil::doc` | the HTML standard's parser, CSS 2.1 layout and CSS Fragmentation: other line breaks, pages and positions | `QTextDocument`'s subset and layout | 12-20 |

## Language and rdilc

- Changing the same property from two `State`s' sets, the same property twice
  in one state, or assigning to a state that has a `when` are refused by `rdilc`.
  When a `when` state and an assigned state compete, the `when` state wins (Qt:
  the last change wins). (11-11)
- `PathArc`'s direction is written `clockwise:` in rdil. (10-26, 11-11)
- QML's mutual binding pair `currentIndex: other.currentIndex` on both sides is
  a binding cycle in rdil; write `currentIndex <=> view.currentIndex`. (11-12)
- A list passed to a child component (`p: root.l0`, `for x in me.p`) rebuilds
  its rows when it changes, where the owner's own list patches them. (11-12)
- Strings index by code point, not UTF-16 unit; `Math.floor/ceil/round/trunc`
  return int and saturate; ints wrap. See the JavaScript notes in
  [`REFERENCE.md`](../../docs/REFERENCE.md). (11-05, 11-07)
- A date is a value: there is no `setHours()`; write `withTime(9, 30)`. (11-03)
- Two ends of one `<=>` link written in the same handler, one of them inside an
  instance (its own function, an alias of its property, a property it hands on
  with a `<=>` of its own): every linked property ends on one of the two values,
  but which one does not follow the order they were written in. (11-12)

## Layout and positioning

- Elements without a size fill their parent's width; `implicitWidth` alone does
  not size a Rectangle (use `width: content`). (11-05, 11-11)
- ColumnLayout stretches its children across; RowLayout packs them at the start
  (see also the open question above on room to spare). (11-11)
- A positioner with an explicit size clamps its children. (11-11)
- `Grid` gives no spacing to empty tracks: only tracks that hold something take
  room. Qt counts the spacing when there are fewer items than tracks. (11-11)
- `GridLayout` has no `rows` / `flow`. (11-11)
- Layout positions are not snapped to whole pixels (Qt rounds); results agree
  within half a pixel. (11-05)
- A plain `Rectangle` thinner than 4.5 device pixels is drawn a whole number
  of pixels thick at any display scale (at least one); Qt lights one row or
  two by where its edges fall, so 1 dp lines differ in weight at 125% and
  150%. (11-15)
- ListView/GridView keep the header inside the content: `contentY` counts from
  the header's top (`originY` 0; Qt's is `-header`), and under
  `LayoutMirroring` `contentX` starts at `-width` (Qt `-width + header`). (11-05)

## Text

- `font.pixelSize` is the line height (ascent + descent); Qt's is the em. To
  compare, Qt's size N matches rdil's N × 1.1171875 for Arial. Qt's line is
  `ceil(ascent + descent + lineGap)`. (11-11)
- `lineHeight` < 1 shrinks the last line too (Qt's last line keeps its height).
  (11-11)
- `wordSpacing` is added per space, as in CSS; Qt adds it once per run of
  spaces. (11-11)
- rdil elides an overlong last wrapped line even without `maximumLineCount`; Qt
  does not elide multi-paragraph text, nor Left/Middle elide with wrap. (11-11)
- Qt's `implicitWidth` of truncated text is that of the kept lines. (11-11)
- Vertical alignment only applies in a box taller than the text (Qt lets text
  overflow upwards). (11-12)
- Qt justifies a one-word line by spreading its letters; rdil does not. (11-12)
- Line breaking follows current UAX #14: Qt breaks before "." after a space
  (older rule) and, in 6.12, between regional-indicator pairs after an emoji.
  (11-11)

## Drawing: Shape, Canvas, images

- ShapePath defaults are flat cap and miter join (Qt: square cap, bevel join).
  `miterLimit` defaults to 2 and is measured as Qt's pen limit, as in Qt. (10-25)
- Gradient stops at the same position keep their written order (a hard edge).
  Stops are sorted by position as in Qt; only ties differ, and Qt's own software
  and GPU renderers disagree on ties. (10-25, 10-27, 11-11)
- A dashed path that returns to its start is joined there; Qt caps it. (11-11)
- Canvas follows the HTML canvas where Qt deviates from it:
  - `transform()` composes on the HTML side (Qt multiplies `state × m`).
  - `clip()` uses nonzero winding (Qt's is odd-even unless `fill()` ran on that
    path first); the clip edge is antialiased (Qt's is aliased).
  - A path made only of separate straight lines is painted uniformly (Qt's
    raster fast path darkens the crossings); a stroke is painted once, so a
    translucent self-crossing stroke is not darker where it crosses.
  - `arc()` with out-of-range or equal angles, and a miter on a two-point closed
    path, follow HTML.
  - `lineDashOffset` with no dash pattern still draws (Qt draws nothing).
  - Width and height are clamped at 0 (Qt lets them go negative). (11-11)
- A child with negative `z` under an invisible negative-z sibling is drawn
  under its parent's fill (Qt draws later negative-z siblings above it). (11-11)
- Image mirroring with cropping matches Qt's GPU (D3D11) renderer, which flips
  the visible part; Qt's software renderer mirrors before cropping. (11-11)
- Clip under a free rotation and `sourceSize` as a decode bound are documented
  rdil behaviour. (11-11)
- `Image.PreserveAspectCrop` shows the exact part of the picture that covers
  the box; Qt cuts a whole number of the picture's own pixels, which stretches
  what it shows slightly more one way than the other (a row or column of a
  blocky picture lands a screen pixel away). (11-12)
- `paintedWidth` / `paintedHeight` are what shows in the box; under
  `PreserveAspectCrop` and `Pad` Qt reports the whole scaled picture, larger
  than the item. `implicitWidth` / `implicitHeight` of an Image are the
  picture's own size; with `PreserveAspectFit` and one side given smaller Qt's
  implicit size is the fitted one (the laid-out size is the same in both).
  (11-12)
- An Image always keeps to its box and has no `clip` property; Qt's overflows
  it under `PreserveAspectCrop`, `Pad` and the tile modes unless `clip: true`.
  (11-12)
- Rectangles and Shapes are antialiased; Qt's are not by default, so edge
  pixels differ from `qml.exe` pictures. (10-26)
- An 8-digit colour is `#rrggbbaa` (Qt: `#aarrggbb`). (10-26)
- JPEG chroma is upsampled in the DCT domain. (11-02)

## Pointer input

Also in [From Qt to rdil, chapter 7](from_qt_to_rdil/07-input-animation-states.md).

- `enabled: false` on a MouseArea takes its children out too; Qt's
  `MouseArea.enabled` is the area's own. (11-11)
- A child with negative `z` is pressed after its parent (Qt: before). (11-11)
- An item at `opacity: 0`, and everything inside it, takes no press: what cannot
  be seen is not pressed. Qt still delivers to it (only `visible: false` and
  `enabled: false` stop pointer events there), so something QML hides with
  `opacity: 0` and still expects to be tapped has to be left visible here, with
  nothing drawn in it. (11-13)
- `clip: true` under a rotation that is not a quarter turn cuts the picture to the
  bounding box, while a press is tested against the turned box itself: the corners
  of the bounding box show what is there but do not take a press. A layer
  (`layer.enabled: true`) cuts what hangs out of its box, which still takes
  presses, as in Qt. (11-13)
- A Flickable or list takes no press until it is dragged, so a tap on a bare
  part reaches a MouseArea behind it (Qt swallows it).
  `Rectangle { onClicked: ...; ListView { } }` relies on this. (11-11)
- A TapHandler and a MouseArea under the same point both hear a tap, as Qt does
  with a finger (with a mouse Qt 6.12 gives it to the TapHandler alone). (11-11)
- `onExited` is said before the next `onEntered`; an area released over is
  hovered again at once (Qt waits for a mouse move, and never re-enters an area
  dragged out of); a rejected press does not keep its area hovered; an area
  inside a disabled item is not hovered. (11-11)
- A hover-enabled MouseArea does not fire `onPositionChanged` while hovering
  (`mouseX`/`mouseY` and `containsMouse` do follow). (11-09)
- A drag goes active on the move past the threshold (Qt: the move after it).
  DragHandler moves its target from where the drag was recognised, not from the
  press, so it does not jump by the threshold. (11-11, 11-12)
- A DragHandler or TapHandler whose item or handler is disabled mid-gesture is
  cancelled (Qt keeps it active). A point sliding onto a DragHandler's item from
  elsewhere is not taken. (11-12)
- HoverHandler does not follow a mouse during another handler's exclusive grab,
  and goes false on the next hover after its item hides while pressed (Qt: at
  once). (11-12)
- Slider/RangeSlider: a press waits for the drag (the touch rule). Switch: any
  sideways drag belongs to the thumb (Qt toggles on a release anywhere). (11-12)

## Keyboard and focus

- An invisible item loses active focus (Qt keeps it). (11-11)
- Several `focus: true` in one scope: the last one wins (Qt: the first). (11-11)
- An explicit `KeyNavigation` link that equals an earlier implied one still
  counts as set (Qt treats it as unset and overwrites it).
  `KeyNavigation.priority` does not exist. (11-11)
- A `TextArea`/`TextEdit` does not type a tab; Tab moves focus. (porting guide)
- Key direction on inverted ranges (`from` > `to`) of Slider/Dial follows the
  arrow, as documented in the controls. (11-11)

## Text editing, validators, input masks

- End on a TextEdit line broken inside a word (`WrapAnywhere`, a word longer than
  the line) leaves the caret at that line's end; a click or Up/Down past it lands
  there too. Qt draws that position at the next line's start, so its End goes a
  line down and, pressed again, on down the paragraph. (11-13)
- TextInput takes Ctrl+Home/End and Ctrl+Shift+Home/End (Qt ignores them).
  (11-11, 11-12)
- Word jumps treat emoji as punctuation (Qt: word letters). (11-11)
- A mouse drag that follows a double click goes on by words and keeps the word
  it began with, as a desktop's own fields do (Qt's TextInput stops selecting
  after a double click). A double click selects the word whatever
  `selectByMouse` says. (11-12)
- Undo grouping is rdil's own. (11-11)
- Qt quirks not copied: Ctrl+Delete with a selection extends and then deletes;
  `TextInput.remove()` leaves a phantom selection; the goal column goes stale
  after Backspace. (11-11)
- `inputMask` is rdil's own model: it formats as you type and never shows empty
  slots, so `displayText` has no blanks. Qt is no reference here. (11-05, 11-12)
- Int/DoubleValidator accept no group separators ("10," is Intermediate in Qt's
  locale). (11-12)
- An out-of-range `cursorPosition` write is clamped (Qt ignores it); a `text`
  write that `maximumLength` cuts back to the current text keeps the caret (Qt
  moves it to the end). (11-12)

## Shortcuts

- A key that breaks a half-pressed chord is tried as a fresh start, and
  otherwise goes to the focused item (Qt swallows it and fires nothing). (11-12)
- When several Shortcuts are ambiguous, which hears first differs (both cycle).
  (11-12)
- A text field keeps Ctrl+Backspace, Ctrl+Delete and Ctrl+Shift+Delete from a
  Shortcut (Qt gives them to the Shortcut). (11-12)

## Flickable and views

- Flickable does not take a drag along an axis it cannot move on (Qt takes it
  and cancels the area under it). Nested views in the same direction: the inner
  one goes first (Qt: the outer steals). A dominant-axis rule decides diagonal
  drags. (11-11)
- A programmatic out-of-bounds `contentY` springs back (Qt keeps it); `contentY`
  past the ends and `currentIndex` past `count` are clamped. (11-05, 11-11)
- ListView:
  - Under `StrictlyEnforceRange` the current row is pinned at the range's
    beginning (Qt lets it sit anywhere inside a wider range), and the header
    counts outside the range.
  - An int model change keeps the index and position (Qt resets to 0).
  - `highlightFollowsCurrentItem: false` still scrolls to the current row.
  - `positionViewAtIndex` is not re-snapped by `snapMode`. (11-11)
  - There is no `verticalLayoutDirection` (no bottom-to-top list). (11-13)
- A view's content is laid out in single-precision device pixels (Qt's is in
  doubles): it is exact up to 16.7 million of them -- 160 000 rows of 40 dp on
  a phone at 2.6 px a dp, 420 000 on a desktop at 1 -- and past that a
  ListView's rows are placed to the nearest 2 px, then 4, so neighbours gap or
  overlap by a pixel and the content comes out a little short. Taps and
  `positionViewAtIndex` stay right. A plain Flickable's children have the same
  limit. (11-13)
- StackView: pushing a page already on the stack brings it up (Qt refuses).
  (11-11)
- PathView with `ApplyRange` or `NoHighlightRange`: a new current row that is
  already inside the range (or on the path) moves nothing. Qt follows its unseen
  highlight on the way there, so a row that started outside is pulled to the
  range's end even when the new one was in place, and with
  `highlightMoveDuration: 0` Qt does not move at all (rdil jumps). A whole-number
  model that changes keeps the index and appends or drops rows at the end (Qt
  resets to row 0). At an offset half way between rows with `pathItemCount: 1`
  rdil shows the row that is on the path (Qt's refill shows none). (11-12)
- SplitView is a stateful design of its own (sizes kept, scaled when they
  overflow; with no fill pane the room is shared out). (11-12)

## Controls

- Exclusive groups: several controls checked at start — the last one wins (Qt
  keeps odd leftovers). Writing `Qt.Checked` to an exclusive group's
  `checkState` does nothing (Qt reports "all checked" with nothing checked).
  (11-11)
- RangeSlider: raising `from` past both values clamps both (Qt leaves the
  first below `from`). (11-11)
- ComboBox and Menu:
  - Menu Up/Down wrap around (Qt stops at the ends).
  - A submenu replaces its menu (like Qt's `cascade: false`).
  - Opening resets the highlight (Qt keeps a stale `currentIndex`).
  - ComboBox keeps a still-valid index when the model changes (Qt goes to 0).
  - An empty or unhighlighted list activates nothing (Qt activates index 0 or
    says `activated(-1)`).
  - No inline completion in an editable ComboBox. (11-11)
- SpinBox: an emptied field on focus loss keeps the value (Qt: 0 and
  `valueModified`); `displayText` is `textFromValue(value)`, not the typing;
  "-18" in -14..0 is Intermediate; `decrease()` at the end does not rewrite an
  emptied field. (11-12)
- Tumbler: a model change keeps or clamps the index (Qt 6.12 goes to 0 on a new
  array); an index written with no rows stays pending but is shown. (11-12)
- DelayButton: unchecked by the program while held at full, it stays full and
  checks again on release (Qt drops to 0). (11-12)
- TabBar/SwipeView out of range: `bar.currentIndex = 9` leaves no tab checked
  (Qt keeps the old one); `view.setCurrentIndex(9)` is ignored (Qt takes 9); a
  tab written `checked: true` at the start is the only one checked (Qt shows two
  checked). (11-12)
- Not added: `TabButton.toggle()`/`click()`, `Dialog.result`/`done()`,
  `relativeX`/`relativeY` on path elements, per-corner bevel on PathRectangle.
  (11-12)

## Popups, dialogs, drawers

- Dialog: `accept()`, `reject()` and Escape close first and then say
  `accepted`/`rejected` (Qt signals first). This lets `onAccepted` reopen the
  dialog; it is documented in `dialog.dil` and tested. (11-12)
- Drawer `close(); open()` in one handler does not say `closed()` (Qt does).
  (11-12)
- The style keeps a popup 12 dp off the screen's edges. (11-11)
- See also the open question on closing several popups.

## Animations and states

- `start()` takes effect at the next frame, so start+stop, start+restart or
  start+start in one handler say nothing in between and apply no `from`.
  (11-11)
- `pause()` right after `start()` holds a zero-duration animation; Qt runs a
  zero-duration looped group once. (11-11)
- `complete()` on a looping group runs the remaining ScriptActions once (Qt:
  once per loop); with two parallel children on one property it ends on the
  later child (Qt: the one ending later in time). (11-11)
- `restoreEntryValues: false` with a binding freezes the value (Qt keeps
  following the binding). (11-11)
- Qt puts an extended state's bindings back after the extending state's values;
  rdil does not. (11-11)

## Dates, numbers, JavaScript, rich text, XML

- `tttt` writes the IANA zone name (`America/Sao_Paulo`); Qt writes a display
  name. (11-03)
- `Date.fromString` with a pattern reads a two-digit year as the one within 50
  years of now ("80" is 1980); Qt picks 1900–1999. (11-03)
- `Qt.ISODate` and the other fixed formats are rdil ints 256/257/264/265 (Qt's
  0/1/8/9 collide with locale formats). (11-03)
- Spanish am/pm keep CLDR's narrow no-break space (U+202F) where Qt 6.12 writes
  U+00A0. (11-05)
- `<font size="n">` in rich text is in pixels; Qt reads the HTML 1–7 scale.
  Markup converted from Qt needs pixel sizes. (11-03)
- The XML reader is lenient where `QXmlStreamReader` errors: undefined
  entities, `xmlns:p=''`, duplicate attributes, `--` in comments. (11-05)

## Platform

- Android status-bar icon colour follows the window's own colour (light window
  → dark icons), as on iOS and macOS; Qt follows the phone's light/dark setting.
  (10-08)
- A scrolled TextArea cuts its text off inside the box, 8 dp from the top and
  bottom edges, where Qt shows text in that strip. (10-09)
