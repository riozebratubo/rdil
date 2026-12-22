# rdil controls

A guide to every control rdil ships in `controls/`: what each one is for,
every property, callback and function it has, how each style draws it, and how
to change what it looks like -- with examples that start with one line and grow
into what a real screen writes.

![The buttons page of the gallery, in the material style](images/buttons-material.png)

This guide sits between two others:

- [`REFERENCE.md`](../REFERENCE.md) is the **reference**. It says exactly
  what the compiler and the runtime do; this guide links to it rather than
  repeating it.

This one is for someone who wants to **use** the controls: you know what a
rdil component and a binding are ([Creating an app](../CREATING_AN_APP.md) is enough), and
you want to know what to write.

## Chapters

| | chapter | controls |
|---|---|---|
| 1 | [Styles and the Theme](01-styles-and-theme.md) | choosing a style, `Theme`, dark mode, accents, `Material.*`, per-style looks |
| 2 | [Buttons](02-buttons.md) | `Button`, `ToolButton`, `RoundButton`, `DelayButton`, `AbstractButton`, icons and `Display` |
| 3 | [Checkable controls](03-checkables.md) | `CheckBox`, `RadioButton`, `Switch`, `ButtonGroup` |
| 4 | [Text](04-text.md) | `Label`, `TextField`, `TextArea`, `SpinBox`, `CodeView` |
| 5 | [Sliders and pickers](05-sliders-and-pickers.md) | `Slider`, `RangeSlider`, `Dial`, `Tumbler`, `TimePicker`, `PianoKeyboard`, the colour picker parts |
| 6 | [Indicators and messages](06-indicators.md) | `ProgressBar`, `BusyIndicator`, `LoadingIndicator`, `PageIndicator`, `ToolTip`, `Toast`, `ToastManager` |
| 7 | [Containers and windows](07-containers.md) | `ApplicationWindow`, `Page`, `Pane`, `Frame`, `GroupBox`, `ToolBar`, `SplitView`, `ScrollView`, `Window` |
| 8 | [Navigation](08-navigation.md) | `StackView`, `SwipeView`, `TabBar`, `TabButton`, `Drawer`, `MenuBar`, `Navigator` |
| 9 | [Popups, dialogs and menus](09-popups-dialogs-menus.md) | `Popup`, `Dialog`, `MessageDialog`, `FileDialog`, `FolderDialog`, `ColorDialog`, `Menu`, `MenuItem`, `MenuSeparator`, `ComboBox` |
| 10 | [Delegates and views](10-delegates-and-views.md) | `ItemDelegate`, `CheckDelegate`, `SwipeDelegate`, with `ListView`, `GridView`, `Repeater` |
| 11 | [Elements that draw nothing](11-non-visual.md) | `Process`, `WebSocket`, `Inbound`, `Audio`, `MediaPlayer`, `SoundEffect`, `AudioRecorder`, `Navigator` |
| 12 | [Making your own controls](12-your-own-controls.md) | slots, the style's artwork (`StateLayer`, `ButtonBackground`...), replacing a shipped control |
| 13 | [Mobile patterns](13-mobile-patterns.md) | `NavigationBar`, `NavigationRail`, `NavigationSuite`, `LargeTopAppBar`, pull to refresh, `BottomSheet`, `AutocompleteField`, `Skeleton` |
| -- | [EditableToolBar](editable-toolbar.md) | `EditableToolBar`, `EditableToolBarModel`, `EditableToolBarDivider`: a toolbar the user arranges |
| -- | [Theme reference](theme-reference.md) | every `Theme` property, with its value in each of the six styles (generated) |
| -- | [The six styles, side by side](styles-gallery.md) | every gallery page in every style (pictures) |

If you read only one page, read the rest of this one: everything below is true
of every control, and the chapters do not say it again.

## How a control is made

Every control is an ordinary `.dil` file -- nothing in it is hidden from you,
and reading one is the fastest way to answer a question this guide leaves
open. It is made of three layers:

```
dil/controls/common/button.dil           behaviour: what a press, a key, a hold
   Button : ButtonBase { ... }            does; the states; the properties;
        |                                 the slots the artwork goes in
        | draws with
        v
dil/controls/<style>/button_background.dil   artwork: only draws, from what
   ButtonBackground : Rectangle { ... }       the control hands it
        |
        | reads its colours and sizes from
        v
dil/controls/<style>/theme.dil            global Theme { ... }: the palette,
                                          the sizes, the type scale
```

- Everything that is a button is based on **`ButtonBase`**
  (`common/button_base.dil`), which holds what a press, a hold, Space and a
  tap do, the states and being one of a set, once: Button, AbstractButton,
  CheckBox, RadioButton, Switch, ItemDelegate, CheckDelegate and TabButton
  directly, and ToolButton, RoundButton, DelayButton and MenuBarItem through
  Button. So they all have the same members -- `text`, the icon group and
  `display`, the font group, `checkable`, `checked`, `autoRepeat`,
  `autoExclusive`, `group`, `pressX` and `pressY`, the six callbacks,
  `click()` and `toggle()` -- and each file only adds what is its own.
  ButtonBase is itself based on **`ControlBase`** (`common/control_base.dil`),
  the padding family and `spacing`, which the controls that hold content
  share with the buttons: the panes, the bars, the popups, the text controls.
- **`common/`** is the same in every style: what a press, a hold, a key and a
  tap do, which state the control is in, and the holders its artwork goes in.
- **`<style>/`** holds the style's artwork -- small components such as
  `ButtonBackground`, `CheckIndicator`, `SliderGroove`, `StateLayer` -- and its
  `Theme`. A file in the style's folder wins over one of the same name in
  `common/`, so a style can also ship a whole control of its own.
- **`Theme`** is one `global` per style, with the **same property names in
  every style**, so a screen that reads `Theme.primary` compiles whichever
  style the app is built with.

Only the style the app is built with is compiled (`style: "fluent"` in `build.rs`),
and only the controls a screen actually names: a `.dil` that writes
`Button { }` gets the control **without importing anything**, and one that
never mentions a Button never opens the file. A component of your own called
`Button` wins over the shipped one, which is then left out of the build.

## What every control has

Read this table once; the chapters only list what each control adds.

### States

| property | | |
|---|---|---|
| `pressed` | read only | a finger or the mouse is down on it **and still over it** -- drag off and it lets go, come back and it presses again (a drag the control owns, such as a Switch's thumb or a swiped row, keeps it). A control disabled or hidden under the finger lets go too, and says `canceled` |
| `down` | settable | drawn pressed; follows `pressed` unless you give it a value |
| `hovered` | read only | a mouse is over it; always false on a touch screen. `hoverEnabled: false` turns it off |
| `visualFocus` | read only | it has keyboard focus (Tab got there, or the app gave it focus) |
| `checked` | settable | on, for a checkable control |
| `enabled` | settable | every element's: a disabled control hears nothing and draws greyed out |

### Properties that follow a pattern

You will meet the same names over and over, and they always mean the same
thing:

- **`text`**, **`icon.source`**, **`icon.color`**, **`icon.width`**,
  **`icon.height`** and **`display`** on everything that shows a label (a
  [Button](02-buttons.md#icons-and-display), a TabButton, a delegate, a
  MenuItem).
- **`font.pixelSize`**, **`font.family`**, **`font.weight`**, **`font.bold`**,
  **`font.italic`**, **`font.underline`**, **`font.strikeout`**,
  **`font.capitalization`** and **`font.letterSpacing`** -- the font group,
  on every button, delegate and text control -- and rdil's shorter
  **`fontSize`**, which `font.pixelSize` follows until you set it.
- **`padding`** and its family -- `horizontalPadding`, `verticalPadding`,
  `leftPadding`, `rightPadding`, `topPadding`, `bottomPadding` -- the room
  between the control's edge and its content, with **`spacing`**, the gap
  between its parts. The same on every control that holds something: each
  side follows its pair, and each pair follows `padding`, unless you write
  it. So `padding: 0` takes all the room away and `leftPadding: 24` moves one
  side, on a Button as on a Dialog.

  A style often gives the sides different room at rest (a row's 16 at its
  ends and 8 above and below; a dialog's own top), which one number cannot
  say. Where `padding` had a value worth reading it keeps it (`dialog.padding`
  is still the style's 24), and the side the style sets apart follows as soon
  as you write `padding` or its pair. On a Button, ToolButton, DelayButton,
  MenuBarItem, CheckBox, RadioButton and Switch -- whose room is the style's
  own arithmetic -- `padding` reads **-1** until you write it: "the style's".
- **`wheelEnabled`** on Slider, Dial, SpinBox, ComboBox, Tumbler and TabBar:
  whether the mouse wheel over it steps it. Off unless you turn it on, as in
  Others differ -- a control in a page that scrolls would otherwise take the wheel from
  the page. A touchpad's small parts of a notch are gathered: a SpinBox, a
  ComboBox, a Tumbler and a TabBar step once per whole notch, as do a Slider
  and a Dial with a `stepSize` (with none they follow the parts smoothly).
- **`topInset`**, **`bottomInset`**, **`leftInset`**, **`rightInset`** on
  buttons: how far the artwork is drawn in from the box the finger can press.
- **Colours** with rdil's plain names -- `background`, `textColor`, `color`,
  `outline`, `outlineWidth`, `cornerRadius` -- each defaulting to a Theme
  property. Writing one changes **that control only**.
- **`Material.foreground`**, **`Material.background`**, **`Material.accent`**,
  **`Material.elevation`**: The attached Material properties, which every
  control takes in every style (see
  [chapter 1](01-styles-and-theme.md#material-properties)).

### Slots

A **slot** is a property that takes an element instead of a value: the element
is drawn where the style's own artwork would be. The common ones:

| slot | on | what it replaces |
|---|---|---|
| `background:` | almost every control | everything behind the content, the whole box |
| `contentItem:` | buttons, delegates, text fields, popups... | the label (or the content), the box less the padding |
| `indicator:` | CheckBox, RadioButton, Switch, CheckDelegate, MenuItem | the box, the ring, the track and thumb |
| `handle:` | Slider, RangeSlider, Dial | the groove and the handle together |
| `label:` | GroupBox | the title |
| `header:`, `footer:`, `menuBar:` | ApplicationWindow, Page, Dialog | the bars |
| `delegate:` | ComboBox | each row of the open list (a *repeated* slot) |
| `swipe.left:`, `swipe.right:` | SwipeDelegate | what a swipe uncovers |
| `track:` | PickerSlider | the strip under the handle |

The element you give a slot belongs to **your** screen: it reads your screen's
properties, and the control's through the control's `id`:

```dil
Screen : Item {
    property bool busy: false

    Button {
        id: save
        text: busy ? "Saving..." : "Save"
        background: Rectangle {
            color: save.down ? "#1b5e20" : "#2e7d32"
            radius: 6
        }
    }
}
```

`background:` given a **colour** (`background: "#2e7d32"`) is the Button's
colour property; given an **element** it is the slot. Chapter 12 shows how to
declare slots on components of your own.

### Callbacks, change handlers and functions

What a control *says* -- `clicked`, `toggled`, `moved`, `accepted` -- is
written as a handler on the instance:

```dil fragment
Button { text: "Save"; onClicked: { save() } }
```

Every property also has a change handler, `on<Property>Changed`, which runs
once in the frame the value really changed, whoever changed it:

```dil fragment
Slider { onValueChanged: { volume = value } }
```

And a control's functions are called through its `id` from any handler:
`saveButton.click()`, `wifi.toggle()`, `menu.open()`, `stack.push(detail)`. A
call is a statement, so it goes in a handler or a function, never in a binding.
Everything that is a button -- Button, ToolButton, RoundButton, DelayButton,
the check box, radio button and switch, the three delegates, TabButton,
MenuItem, MenuBarItem -- has **`click()`**, which does what a tap does (and
nothing on a disabled one), and every one that can be checked has
**`toggle()`**, which turns `checked` over and says nothing.

Inside an instance's own handlers its properties are in scope unqualified
(`onToggled: { radio = checked }` reads the Switch's `checked`); everywhere
else name the control by its id.

### Keyboard

Every control a person can act on is in the **Tab chain**
(`activeFocusOnTab: true`) and draws the style's focus ring while it has
focus. **Space** presses buttons, check boxes, switches, tabs and delegates (on
the release). **Arrow keys** move sliders, dials, spin boxes,
tumblers, combo boxes and menus; **Return** picks from an open list or menu;
**Escape** and the phone's **Back** close whatever is open over the screen.
The chapters list each control's keys.

### Accessibility

Every control sets `Accessible.role`, `Accessible.name` (its text) and, for a
checkable one, `Accessible.checkable` and `Accessible.checked`. In an app built
with the `accessibility` feature TalkBack, Narrator and VoiceOver read them
with nothing more written. Give an icon-only button a name of its own:

```dil fragment
ToolButton { icon.source: "icons/search.svg"; Accessible.name: dTr("Search") }
```

### Right to left

In a right-to-left language every control lays itself out mirrored -- a
CheckBox's box goes to the right, a Slider runs from the right, a Switch is on
at its left end. Controls that draw something directional expose the
read-only **`mirrored`**, and the ones with a position expose
**`visualPosition`** (the position as drawn), so artwork of your own can follow.

## Every control, and where it is

The controls a screen writes:

| control | chapter | | control | chapter |
|---|---|---|---|---|
| `AbstractButton` | [2](02-buttons.md#abstractbutton) | | `MessageDialog` | [9](09-popups-dialogs-menus.md#messagedialog) |
| `ApplicationWindow` | [7](07-containers.md#applicationwindow) | | `Navigator` | [8](08-navigation.md#navigator-and-routes) |
| `Audio`, `MediaPlayer`, `SoundEffect`, `AudioRecorder` | [11](11-non-visual.md#audio) | | `Page` | [7](07-containers.md#page) |
| `BusyIndicator` | [6](06-indicators.md#busyindicator) | | `PageIndicator` | [6](06-indicators.md#pageindicator) |
| `Button` | [2](02-buttons.md#button) | | `Pane` | [7](07-containers.md#pane) |
| `ButtonGroup` | [3](03-checkables.md#buttongroup) | | `PianoKeyboard` | [5](05-sliders-and-pickers.md#pianokeyboard) |
| `CheckBox` | [3](03-checkables.md#checkbox) | | `Popup` | [9](09-popups-dialogs-menus.md#popup) |
| `CheckDelegate` | [10](10-delegates-and-views.md#checkdelegate) | | `Process` | [11](11-non-visual.md#process) |
| `CodeView` | [4](04-text.md#codeview) | | `ProgressBar` | [6](06-indicators.md#progressbar) |
| `ColorDialog` | [9](09-popups-dialogs-menus.md#colordialog) | | `RadioButton` | [3](03-checkables.md#radiobutton) |
| `ComboBox` | [9](09-popups-dialogs-menus.md#combobox) | | `RangeSlider` | [5](05-sliders-and-pickers.md#rangeslider) |
| `DelayButton` | [2](02-buttons.md#delaybutton) | | `RoundButton` | [2](02-buttons.md#roundbutton) |
| `Dial` | [5](05-sliders-and-pickers.md#dial) | | `Slider` | [5](05-sliders-and-pickers.md#slider) |
| `Dialog` | [9](09-popups-dialogs-menus.md#dialog) | | `SpinBox` | [4](04-text.md#spinbox) |
| `Drawer` | [8](08-navigation.md#drawer) | | `SplitView` | [7](07-containers.md#splitview) |
| `FileDialog`, `FolderDialog` | [9](09-popups-dialogs-menus.md#filedialog) | | `StackView` | [8](08-navigation.md#stackview) |
| `Frame` | [7](07-containers.md#frame) | | `SwipeDelegate` | [10](10-delegates-and-views.md#swipedelegate) |
| `GroupBox` | [7](07-containers.md#groupbox) | | `SwipeView` | [8](08-navigation.md#swipeview) |
| `Inbound` | [11](11-non-visual.md#inbound) | | `Switch` | [3](03-checkables.md#switch) |
| `ItemDelegate` | [10](10-delegates-and-views.md#itemdelegate) | | `TabBar`, `TabButton` | [8](08-navigation.md#tabbar-and-tabbutton) |
| `Label` | [4](04-text.md#label) | | `TextArea` | [4](04-text.md#textarea) |
| `LoadingIndicator` | [6](06-indicators.md#loadingindicator) | | `TextField` | [4](04-text.md#textfield) |
| `Menu`, `MenuItem`, `MenuSeparator` | [9](09-popups-dialogs-menus.md#menu) | | `TimePicker` | [5](05-sliders-and-pickers.md#timepicker) |
| `MenuBar`, `MenuBarItem` | [8](08-navigation.md#menubar) | | `ToastManager` | [6](06-indicators.md#toasts) |
| | | | `ToolBar` | [7](07-containers.md#toolbar) |
| | | | `ToolButton` | [2](02-buttons.md#toolbutton) |
| | | | `ToolTip` | [6](06-indicators.md#tooltip) |
| | | | `Tumbler` | [5](05-sliders-and-pickers.md#tumbler) |
| | | | `WebSocket` | [11](11-non-visual.md#websocket) |
| | | | `Window` | [7](07-containers.md#window) |

The parts the controls are built from, which a screen may also use on their
own (chapters 5 and 12):

| part | what it is |
|---|---|
| `IconLabel` | a picture, a text, or both -- every button's default label |
| `SaturationLightnessPicker`, `PickerSlider`, `PickerHandle`, `Checkers`, `ColorInputs` | the ColorDialog's pieces |
| `DialFace`, `BusySpinner`, `ProgressTrack`, `RangeGroove` | what a Dial, a BusyIndicator, a ProgressBar and a RangeSlider draw |
| `PaneBackground`, `ToolBarBackground` | what a Pane and a ToolBar draw |
| **style art**: `ButtonBackground`, `CheckIndicator`, `RadioIndicator`, `SwitchIndicator`, `SliderGroove`, `RangeGroove`, `TextFieldBox`, `DelegateBackground`, `PopupBackground`, `StateLayer`, and in some styles `FocusRing`, `ElevationShadow` | each style's own drawing of the controls |

Not in `controls/` but used alongside them -- they are built into the
language and documented in the reference: `Item`, `Rectangle`, `Text`,
`Image`, `MouseArea`, `TapHandler`, `Flickable`, `ScrollView`, `ScrollBar`,
`ListView`, `GridView`, `Repeater`, `TableView`, `TreeView`, the layouts.

## The pictures

Every picture in this guide is a screenshot of `samples/controlsgallery` taken
by the desktop preview, which draws exactly what the phone draws. One
component of `samples/controlsgallery/gallery.dil` is one picture's screen, so
to see any of them live:

```powershell
.\tools\preview.ps1 -App samples\controlsgallery -Style fluent      # one style at a time
```

The pictures on these pages are DIL's: rdil draws the same pixels (the sample checks,
`tests\samples\shots.ps1`, compare them), and they are taken again with DIL's
`tools\docs-guides\dil-controls\shoot.ps1` after a control changes, as is the Theme
table (`theme_table.py`). Every `dil` example in this folder is compiled by
`tests\guide-docs\doc_examples.py`; one marked `fragment` is a piece of a screen and is
not.
