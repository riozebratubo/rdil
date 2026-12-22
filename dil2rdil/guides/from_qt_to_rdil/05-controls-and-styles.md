# 5. Controls and styles

## The controls are written in rdil

Qt Quick Controls is a C++/QML library styled by QML. rdil's controls are
`.dil` files in `controls/`: `common/` holds each control's behaviour,
states and the holders its artwork goes in; `controls/<style>/` holds the
style's artwork and its `Theme`.

A `.dil` that writes `Button { }` gets the control without importing anything.
A component of your own with the same name **wins**, and the shipped one is
then dropped from the build.

## Choosing a style

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { style: "material2".to_string(), ..Default::default() });
```

| style | use it when |
| --- | --- |
| `material` | (default) new apps; Material 3 baseline, light by default; a Button is tonal, filled when `highlighted`, text-only when `flat` |
| `simple` | flat, rounded, violet accent, dark by default |
| `material2` | **porting a Qt Quick Controls Material app** — draws what Qt's own Material style draws, to the dp: Qt's sizes, ripple, elevation shadows, Roboto sizes and weights |

Only the chosen style is generated and linked. `dil_add_preview` takes the
same `STYLE`.

`material2` also turns on `rdil_render::font::set_em_sizes(true)` so `fontSize: 14`
means Qt's `font.pixelSize` (the em) rather than line height.

## The control list

Names and properties match Qt Quick Controls:

`AbstractButton`, `Button`, `ToolButton`, `RoundButton`, `DelayButton`,
`CheckBox`, `RadioButton`, `Switch`, `ButtonGroup`, `Slider`, `RangeSlider`,
`Dial`, `SpinBox`, `Tumbler`, `ProgressBar`, `BusyIndicator`, `PageIndicator`,
`Label`, `Pane`, `Frame`,
`GroupBox`, `TextField`, `TextArea`, `ComboBox`, `ToolBar`, `TabBar`/`TabButton`, `SwipeView`, `StackView`, `Drawer`, `Popup`,
`Menu`/`MenuItem`/`MenuSeparator`, `MenuBar`/`MenuBarItem`, `Dialog`,
`MessageDialog`, `ToolTip`, `SplitView`,
`ScrollView`, `ScrollBar`, `ScrollIndicator`, `ItemDelegate`, `CheckDelegate`,
`SwipeDelegate`, `ApplicationWindow`,
`Page`, `FileDialog`, `ColorDialog`, `Window`, plus rdil-only `ToastManager`.

See the reference's *Controls* section for each control's properties, signals
and states. What you mostly need to know is where rdil **differs**:

- **Dial** takes Qt's `inputMode` (`Dial.Circular`, the default, where a
  finger anywhere on it sets the angle; `Dial.Horizontal` and `Dial.Vertical`,
  where the position follows the drag from the press) and `wrap` with its
  `wrapped(direction)` signal. Qt 6.6's `startAngle`/`endAngle` (-140 and 140 by
  default) and the read-only `angle` are taken as Qt has them.
- **SpinBox** supports `validator`, `textFromValue` and `valueFromText` (as
  function-valued properties) and `editable`; without `textFromValue` an
  editable field takes digits only. `up.`/`down.` carry `pressed` and
  `hovered`; `up.indicator:` is not taken (the style draws the buttons). It
  is one tab stop, as Qt's (an editable one types from it).
- **The text boxes stand the same height**: TextField, SpinBox, ComboBox and
  a one-line TextArea are `Theme.textFieldMinHeight` tall with the same
  horizontal padding, as Qt's Material gives them one background -- and all
  four grow with a larger face, as Qt's do (`max(box, content + paddings)`).
  A TextField's floating label (material2) rides *above* the field's bounds,
  as Qt's does, and a TextArea floats its label the same way. A field first
  in a ScrollView (which always clips) writes Qt's `topInset:
  f.labelOverhang` to take the overhang into its bounds -- what Qt's field
  does by itself on `clip: true`, which cannot be written on a rdil instance;
  a TextArea in a ScrollView insets itself, as Qt's does in a clipping
  Flickable.
- **TextArea scrolls its own text** when it is given a height its text is
  taller than, and shows the style's scroll bar along its box while the text
  moves (it fades once the text rests). In a `ScrollView { TextArea {} }`
  the view scrolls it, as in Qt, and a view with no bar of its own is handed
  the area's.
- **A checked flat Button or ToolButton looks checked** in every style
  (`Theme.flatCheckedButtonColor` / `flatCheckedButtonTextColor`): Qt
  Material's accent label with no fill, M3's secondary container, WinUI's
  subtle fill under the accent text, UIKit's tinted fill.
- **SwipeDelegate** is a tab stop and Space taps it (clicks a closed row,
  closes an open one), as Qt's AbstractButton is; `CheckDelegate` and
  `SwipeDelegate` read `Theme.listFontSize` (Qt's ListView font: 16 regular
  in Material) where `ItemDelegate` reads the delegate font (14 medium).
- **An editable ComboBox's Return** on text no row has sets `currentIndex`
  to -1 and keeps the typed text, as Qt's `acceptInput` does.
- **A TabButton written with a width keeps it** in a TabBar; the others share
  the rest (Qt's `widthValid`), and the underline follows the real geometry.
  Outside a bar a TabButton is `Theme.tabHeight` tall (Qt's 48 implicit); in
  a bar it is as tall as the bar.
- **A bare CheckBox or RadioButton centres its box** in its own width, as Qt
  centres a textless indicator (`leftPadding + (availableWidth - width) / 2`),
  so the halo round it and the area a finger presses agree; with text the box
  sits at the leading edge as before.
- **CheckDelegate and MenuItem grow with their face**, as ItemDelegate and
  SwipeDelegate do (Qt's `max(background, content + paddings)`): CheckDelegate
  has Qt's padding group (`padding`, `verticalPadding` =
  `Theme.delegateVerticalPadding`, each side), MenuItem pads its label by
  `Theme.menuItemVerticalPadding` (Qt Material's 12).
- **A DelayButton rounds like a Button** of the same height in the pill
  styles; material2 keeps Qt's radius-2 track look.
- **A disabled checked flat Button or ToolButton** keeps a faded trace of its
  checked fill (`Theme.flatCheckedButtonColor` at 38% of its alpha), so a
  toolbar toggle that is on but locked still reads as on; material2, whose
  checked fill is none, shows none, as Qt does.
- **A checked ItemDelegate reads as a highlighted one all the way**: the
  highlight's fill, its ink (`Theme.delegateHighlightText`) and its shape
  (fluent's inset patch with the accent pill); a highlighted SwipeDelegate
  or MenuItem takes the highlight ink too.
- **Slider, RangeSlider and Dial take a finger as Qt's do on a touch screen**:
  a press moves nothing; the gesture is theirs once the finger has gone past
  the drag threshold along their axis (any direction for a Dial), and a drag
  across a slider scrolls the page around it. Letting go sets a slider to
  where the finger is (a tap jumps there); a tap on a Dial turns nothing.
  (Qt's mouse path jumps on the press; rdil's MouseArea does not tell a mouse
  from a finger, so the desktop waits too.)
- **RoundButton** grows into a pill when its label or icon is wider than its
  circle (Qt's rule: content + padding + insets each way) and keeps its
  circle otherwise. A pill-style Button (material, materialyou, material2)
  rounds to half its height whatever height it is given
  (`Theme.buttonFullRound`).
- **Tumbler** takes a list of strings or a number (`model: 24` is the rows
  "0" to "23", as QML's number model); it has no `delegate:` of its own.
- **RangeSlider** takes Qt's `orientation` (and rdil's `vertical: true`
  spelling); its arrow keys move the handle the finger last took -- Qt
  focuses each handle separately, which a rdil control does not -- and that
  handle shows the focus. `first.hovered`/`second.hovered` are the handle
  the pointer is nearer. Every style draws its RangeSlider's handles as its
  Slider's (halo, rim, shadow), with Qt's step dots where the style has them.
- A double click says `clicked` once and `doubleClicked` once, as Qt's
  controls do (a checkable still turns over on both releases; with nobody
  listening for `doubleClicked` it is two plain clicks). rdil says
  `doubleClicked` at the second *release* -- where a touch double-tap says
  it in Qt too; Qt's mouse path says it at the second press.
- A Button with `autoRepeat` says `released` and `clicked` for every repeat
  and once more when the finger (or Space) lets go, as Qt's AbstractButton
  does; a SpinBox's own buttons do not step again on that release, as Qt's
  SpinBox does not.
- **ToolTip** opens above the item it is written in (every Qt style does:
  Material 24 dp up), and below it only when there is no room above.
- **ScrollView** always clips; `contentWidth/Height`/`clip` are read and dropped.
- **StackView** pushes/pops the pages *written inside it*; there is no
  registry to push by name or file. `pushEnter/pushExit/popEnter/popExit` are
  transitions that see the entering and leaving page.
- **`stack.push("X.qml", { id: 42 })` from another file** is a route: declare
  `route x(id: int) -> X` in a `.nav` file (`routes` in `build.rs`),
  write `Navigator { routes: Nav; stack: stack }` beside the stack, and call
  `Nav.x(42)` from anywhere -- Rust too. The arguments land in X's properties,
  a page written inside the stack is reused (held) and one written nowhere is
  made when it is opened, like QML's `push(component)`; `Nav.back()` pops,
  `Nav.current` tells a rail which page is up, `Nav.open(url)` turns a link into
  the route, and `persist: true` brings the stack back after a kill. A page
  that did work in `Component.onCompleted` each time QML made it does it in
  `function routed()`. See "Navigation: routes and the Navigator" in
  the reference.
- **A `Popup`/`Menu`/`Drawer`'s content is not in the accessibility tree** yet
  (known limit).
- `hoverEnabled` is everywhere; `hovered` is always false on touch.
- A `TextField` takes `filledContainer: true` for the filled box Qt's colour
  inputs use.
- **ToolTip**: attached `ToolTip.text/visible/delay/timeout` on any element show
  one tip, the window's, provided by a `ToolTip { shared: true }` in the
  `ApplicationWindow`.
- **Toasts** (Android `Toast`): `Toast.show("text", Toast.Long)` builtin, or the
  `ToastManager` control that shows toasts inside its own box.

### Control states

Every control reports the same states, read-only unless noted:

| | |
| --- | --- |
| `pressed` | finger or mouse is down and still over the control (dragged off, it lets go and coming back retakes it, as Qt's; a drag that owns the gesture -- a Switch thumb, a swipe -- keeps it) |
| `down` | drawn pressed; follows `pressed` unless given a value |
| `hovered` | mouse over (never on touch) |
| `visualFocus` | has keyboard focus |
| `checked` | on, for checkable controls |
| `enabled` | every element's; a disabled control hears nothing |

A binding that reads a control's `pressed`/`down` sees it in the frame *after*
the finger moved (what an instance changes by itself reaches whoever holds it
through a poll).

## Theming: `Theme`, `Material.*`, and per-control properties

### Qt's `Material` attached properties

`Material.theme`, `Material.primary`, `Material.accent`, `Material.foreground`,
`Material.background`, `Material.elevation` are written on any element. `rdilc`
works them out at **compile time, in the file that writes them**: a write passes
to the elements beneath it (never `elevation`), and a read gives the nearest write
above it in the file. On the root `ApplicationWindow` the write is the Theme's
own and reaches every control. Nothing of it exists while running. The
split is Qt's in every style: `Material.accent` is what the controls are drawn
in (checked boxes, switches, sliders, indicators, highlighted buttons, the
focus line, the tab underline), `Material.primary` the tool bar's colour
(`material2`) and, in material and simple, the few roles Qt draws in
neither; the accent falls back to the primary when only that is set.

`Material.hintTextColor`, `dividerColor`, `secondaryTextColor`, ... read as the
style's Theme properties of the same names. `Material.roundedScale` is accepted
and (as in Qt) has no effect.

### `Theme`

Each style declares one `global Theme` with the **same properties**, so a screen
that reads `Theme` compiles under every style:

- Set: `dark`, `accentLight/Dark`, `onAccentLight/Dark`.
- Palette roles: Material 3's (`primary`, `onPrimary`, `surface`, `onSurface`,
  `outline`, `error`, ...) and QML's (`window`, `windowText`, `base`, `text`,
  `button`, `buttonText`, `highlight`, `link`, `mid`, ...).
- Sizes in dp (`spacing`, `padding`, `radius`, `touchTarget`), type in dp
  (`fontSize`, `titleFontSize`, ...), and per-control defaults
  (`buttonColor`, `buttonRadius`, ...).

Switching `Theme.dark = !Theme.dark` recolours every control and everything that
reads the Theme, **in the same frame**. `Screen.darkMode` reads the system
setting.

You can't declare your own global called `Theme` while using the shipped
controls.

### Per-control customisation

Two ways, both free where unused.

**Properties.** Every colour and size a control draws with is a property that
defaults to a Theme property. Give it a value to replace the default for that
control. A value given at the use site *replaces the binding* (QML's rule).

**Slots.** `background:` and `contentItem:` take an element drawn instead of the
style's. The element belongs to the screen that wrote it and reads the screen's
state, and the control's through the control's id:

```qml
Button {
    id: save
    text: "Save"
    background: Rectangle { color: save.down ? "#333333" : "#555555"; radius: 4 }
    contentItem: Text { text: save.text; color: "#ffffff"; verticalAlignment: "center" }
}
```

`background: "#b3261e"` (a colour) is Button's colour property; given an element
it's the slot.

Your own components declare slots the same way:

```dil
Badge : Rectangle { property string label: ""; width: 24; height: 24; radius: 12
    Text { text: label } }
Card : Item {
    slot header: top
    StackLayout { id: top; width: parent.width; height: 40
        Text { text: "default header" } }
}
Screen : Item { Card { header: Badge { label: "3" } } }
```

`Switch/CheckBox/RadioButton.contentItem` follow Qt's layout: the item spans the
box less padding, with the indicator over its leading edge. A replacement reads
`control.indicator.width`, `control.spacing`, `control.mirrored` and
`control.font`.

`AbstractButton` is Qt's button with no look of its own: use it to make custom
buttons; `ToolButton : Button`.

### Fonts

- `font.pixelSize`, `font.family`, `font.weight` (100–900, or `Font.Bold` and
  the rest), `font.italic`, `font.bold`, `font.strikeout`, `font.underline`,
  `font.capitalization` (`Font.AllUppercase` or the word as a string) -- on
  Label, TextField, TextArea, ComboBox and SpinBox alike; `font.pointSize` is
  the same as `pixelSize`; `font: control.font` expands to its parts.
- `SplitView.orientation` is Qt's `Qt.Horizontal` / `Qt.Vertical` (a string
  there is an error). A Slider, Dial or RangeSlider whose range runs backwards
  (`from > to`) moves its handle the way the arrow key points; Qt moves the value
  by `+step`, which turns the handle against the key there. `increase()` and
  `decrease()` stay Qt's. RangeSlider has Qt's `setValues(first, second)`.
- `fonts` in `[package.metadata.rdil]` registers TTF/OTF before the first frame (uncompressed
  in assets). `rdil_render::font::set_app_font` / `app.setFont` equivalent sets the app font
  (rdilc marks Text/TextInput elements of your own files as using it).
- Where a phone ships one variable Roboto, weight 500 is drawn as a one-step
  thickening of the regular face.
- Font Awesome glyphs are private-use codepoints. **If you write a `.dil`
  through a tool that drops them, the icons vanish** — grep `text: ""` after a
  rewrite. (An actual gotcha from an app's port.)

## Windows and dialogs

- `ApplicationWindow` is the root you almost always want: `header`, `footer`,
  `contentItem`, `visibility: Window.FullScreen`, `edgeToEdge`.
- A second `Window` is a native window on desktop and a full-screen layer on
  Android (`onClosing`, `show()`, `close()`, `Window.Visibility`).
- `Dialog`: `standardButtons: Dialog.Ok | Dialog.Cancel`, `onAccepted`,
  `onRejected`, `closePolicy`. **A function stored in a property while running
  (a dialog's `acceptedHandler`) is not possible** — give the dialog a `mode`
  it's opened in and branch in the handler instead.
- `standardButton(Dialog.Ok).enabled = Qt.binding(...)` becomes the Dialog's
  `disabledButtons` bound to the same test.
- `FileDialog` reaches the platform picker (chapter 11).
- `Menu`: `modal`, `dim`, `closePolicy`, submenus, an `Instantiator` in a Menu,
  `MenuItem` holding other items and a `font` group.

## Back key

Back walks a chain, the first to take it ending it: (1) what is drawn over the
screen (popup, menu, combo list, open drawer); (2) a swiped-aside row; (3) a
`Navigator`'s newest routed page on a shown stack -- that page's own
`onBackPressed` asked first, then its stack pops; (4) a `StackView` with a page
to pop; (5) the screen's `onBackPressed` returning whether it took the key;
(6) the app. Register `onBackPressed` on component
roots (at most four live components are asked).

```dil fragment
onBackPressed: {
    if (page != 0) { page = 0; return true }
    return false
}
```

The Qt equivalent would be a `Keys.onBackPressed` plus `Qt.quit()`; here
the chain is fixed by kind rather than by which was used first.

## Accessibility

`Accessible.role/name/description/...` is supported, feeding a real TalkBack
bridge. Ten controls are already annotated; add `Accessible.*` on your custom
components. `Accessible.role`'s literal form (`Accessible.Word`) must be the
assignment's whole value; use a plain string inside a ternary.
