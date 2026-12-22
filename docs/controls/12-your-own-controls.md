# 12. Making your own controls

The shipped controls are ordinary `.dil` components, so making one of your own
uses nothing they do not. This chapter goes from the smallest step -- a
control with your defaults -- to a new control drawn with the style's own
artwork, so it looks native in all six styles.

## 1. A control with your defaults

A component based on a control **is** that control, with the defaults you give:

```dil allstyles
PrimaryButton : Button {
    highlighted: true
    font.weight: 600
    horizontalPadding: 32
}

Screen : HorizontalLayout {
    spacing: 8
    Button { text: "Later"; flat: true }
    PrimaryButton { text: "Continue" }
}
```

Every property, callback and slot of Button is PrimaryButton's; an instance can
still override what the component set (`PrimaryButton { highlighted: false }`).
`ToolButton : Button` in `controls/common/tool_button.dil` is exactly this.

## 2. A component of controls, with properties and callbacks

Most "controls" an app needs are a few shipped ones arranged together, with
state of their own and something to say:

```dil allstyles
Stepper : HorizontalLayout {
    id: stepper
    property int value: 0
    property int from: 0
    property int to: 10
    property string unit: ""
    callback valueModified()

    function step(by: int) {
        let v = Math.max(from, Math.min(to, value + by))
        if v != value {
            value = v
            valueModified()
        }
    }

    spacing: 4
    RoundButton { text: "-"; enabled: value > from; autoRepeat: true; onClicked: { stepper.step(-1) } }
    Label { text: unit == "" ? "{value}" : "{value} {unit}"; width: 64; horizontalAlignment: "center"; alignment: "center" }
    RoundButton { text: "+"; enabled: value < to; autoRepeat: true; onClicked: { stepper.step(1) } }
}

Order : VerticalLayout {
    property int cups: 2
    Stepper { value: cups; from: 1; to: 12; unit: "cups"; onValueModified: { cups = value } }
    Label { text: "{cups * 18} g of coffee" }
}
```

The shape is the shipped controls' own:

- **Properties** for what the screen tells it (`from`, `to`, `unit`) and what
  it shows (`value`).
- A **callback** (`callback` and `signal` are one thing under two names) for
  what the *person* did -- `valueModified`, not "value changed", so the screen
  can tell its own writes from the person's, exactly like SpinBox.
- **Functions** for what it does; `step()` is callable from outside as
  `stepper.step(1)`, as `button.click()` is.

Used, it is the round trip of every chapter: `value: cups` shows the state,
`onValueModified` writes it back.

## 3. Slots

A **slot** lets an instance hand your component an element to draw in place of
the default. Declare it by naming a container inside the component; that
container's children are the default:

```dil allstyles
Card : Rectangle {
    id: card
    slot header: headerHolder
    default property alias content: body.children
    property string title: ""

    width: fill
    height: content
    color: Theme.surfaceContainer
    radius: Theme.radius

    VerticalLayout {
        width: fill
        padding: Theme.padding
        spacing: Theme.spacing
        StackLayout {
            id: headerHolder
            width: fill
            height: content
            Label { text: card.title; fontSize: Theme.titleFontSize }
        }
        VerticalLayout { id: body; width: fill; spacing: Theme.spacing }
    }
}

Screen : VerticalLayout {
    width: fill
    padding: 16
    spacing: 12

    Card { title: "Plain"; Label { text: "The default header" } }
    Card {
        header: HorizontalLayout {
            spacing: 8
            Label { text: "Custom"; stretch: 1; fontSize: Theme.titleFontSize }
            ToolButton { icon.source: "icons/more_vert.svg"; Accessible.name: "More" }
        }
        Label { text: "A header with a menu button" }
    }
}
```

- A slot is held by a container that is not inside a repeated block; a
  `StackLayout` is the usual holder, since it sizes its child to itself.
- An instance gives each slot at most one element. The default children stay
  members of the component, unused, when replaced.
- `default property alias content: body.children` is the other half: what an
  instance writes **inside** goes into `body`. That is how a Pane's or a
  Popup's content is a column.
- The element given to a slot belongs to the screen that wrote it: it reads
  that screen's state, and the component's through its id. It can bind, be
  read by id and take handlers (see [chapter 7](07-containers.md#groupbox)).

**A repeated slot** gives each row of something an element of the screen's --
ComboBox's `delegate:`. Declare it with the holder inside a `for` block, the
count property it runs over, and the function a row's `clicked` calls:

```dil
Chips : Flow {
    id: chips
    property list<string> labels: []
    property int count: labels.length
    property int picked: -1
    slot delegate: chipHolder clicked pick

    function pick(i: int) { picked = i }

    spacing: 8
    for i in 0..count {
        StackLayout {
            id: chipHolder
            width: content
            height: content
            Button { text: chips.labels[i]; flat: chips.picked != i; onClicked: { chips.pick(i) } }
        }
    }
}

Screen : VerticalLayout {
    property list<string> moods: ["calm", "busy", "away"]

    Chips {
        id: moodChips
        labels: moods
        delegate: Button {
            text: moods[index].toUpperCase()
            highlighted: moodChips.picked == index
        }
    }
}
```

rdilc compiles what the instance gives once per row, in a block of its own
beside the instance, with `index` the row -- so the instance must sit in a
layout of its own, not be a block's only element.

## 4. Drawing with the style's artwork

A control of your own looks native in every style when it is drawn with the
**style's art components**, the same ones the shipped controls use. Each style
ships them with the same names and the same properties, so a control written
against them compiles -- and looks right -- under all six:

| art | draws | its inputs |
|---|---|---|
| `ButtonBackground` | a button's container, rim and state layer | `fill`, `ink`, `cornerRadius`, `outline`, `outlineWidth`, `flat`, `highlighted`, `checked`, `pressed`, `hovered`, `focused`, `active`, `pressX`, `pressY`, `elevation`, `progress` |
| `DelegateBackground` | a list row's background and highlight | as ButtonBackground, without the button's extras |
| `StateLayer` | the press ripple and the hover/focus veil, alone | `ink`, `cornerRadius`, `pressed`, `hovered`, `focused`, `active`, `pressX`, `pressY` |
| `CheckIndicator`, `RadioIndicator` | the box, the ring | `checked`, `pressed`, `hovered`, `focused`, `active`, `pressX`, `pressY` |
| `SwitchIndicator` | the track and thumb | `position`, `checked`, `pressed`, `hovered`, `focused`, `active` |
| `SliderGroove`, `RangeGroove` | the groove and handle(s) | `position` (or `first`, `second`), `vertical`, `ticks`, the states, `handleSize`, `groove` |
| `TextFieldBox` | the box round an editor | `focused`, `hovered`, `pressed`, `pressX`, `pressY`, `active`, `filled`, `filledContainer`, `accent`, `gapStart`, `gapWidth` |
| `PopupBackground` | a popup's card | `fill`, `cornerRadius`, `outline`, `outlineWidth`, `elevation` |
| `PaneBackground`, `ToolBarBackground` | a pane's and a bar's surface | `fill`, `cornerRadius`, `outline`, `elevation` |

`fluent`, `cupertino` and `materialyou` also have a `FocusRing`, and
`material2` an `ElevationShadow` (drawn with its helper `ShadowLayer`); a control that uses those builds only in
those styles.

A **chip** -- a small checkable button -- from AbstractButton's behaviour and
the style's button art:

```dil allstyles
Chip : AbstractButton {
    id: chip
    checkable: true
    horizontalPadding: 16
    verticalPadding: 6

    background: ButtonBackground {
        fill: chip.checked ? Theme.secondaryContainer : "#00000000"
        ink: chip.checked ? Theme.onSecondaryContainer : Theme.onSurfaceVariant
        cornerRadius: Theme.smallRadius
        outline: chip.checked ? "#00000000" : Theme.outline
        outlineWidth: 1
        checked: chip.checked
        pressed: chip.down
        hovered: chip.hovered
        focused: chip.visualFocus
        active: chip.enabled
        pressX: chip.pressX
        pressY: chip.pressY
    }
    contentItem: Label {
        text: chip.text
        color: chip.checked ? Theme.onSecondaryContainer : Theme.onSurfaceVariant
        fontSize: Theme.labelFontSize
    }
}

Filters : Flow {
    property bool roasted: true
    property bool green: false
    spacing: 8
    Chip { text: "Roasted"; checked: roasted; onToggled: { roasted = checked } }
    Chip { text: "Green"; checked: green; onToggled: { green = checked } }
}
```

Everything a person can do to it -- tap, hold, Space, Tab, being one of a
`ButtonGroup` -- comes from AbstractButton; the ripple in material, the fill
change in fluent and the dim in cupertino come from the style's
ButtonBackground, which is handed the states.

## 5. States, keys and accessibility

A control of your own should behave like the shipped ones. The checklist:

- **States**: report `pressed`, `hovered` and `visualFocus` (AbstractButton
  gives you all three), and draw them -- the art components do when handed
  them.
- **The Tab chain**: `activeFocusOnTab: true` on the root, and something drawn
  for `visualFocus`.
- **Keys**: `Keys.onPressed` / `Keys.onReleased` on the root, `accepted = true`
  for a key you used. Space presses buttons on the release; arrows move values.
- **Accessibility**: `Accessible.role`, `Accessible.name`, and for something
  checkable `Accessible.checkable` and `Accessible.checked`, in an app built
  with `ACCESSIBILITY`.
- **Right to left**: lay out with layouts and anchors, which mirror by
  themselves; raw `x` arithmetic has to read the language's direction.
- **Cost**: stopped animations ask for no frames. An indicator that runs only
  `while running` is what lets an idle screen draw nothing.

A value control from scratch -- a five-star rating -- with all of it:

```dil
Rating : HorizontalLayout {
    id: rating
    property int value: 0
    property int count: 5
    callback valueModified()

    function set(v: int) {
        let c = Math.max(0, Math.min(count, v))
        if c != value { value = c; valueModified() }
    }

    spacing: 4
    activeFocusOnTab: true
    Accessible.role: Accessible.Slider
    Accessible.name: "Rating"
    Accessible.description: "{value} of {count}"
    Keys.onLeftPressed: { rating.set(value - 1); accepted = true }
    Keys.onRightPressed: { rating.set(value + 1); accepted = true }

    for i in 0..count {
        AbstractButton {
            id: star
            width: 36
            height: 36
            activeFocusOnTab: false
            Accessible.name: "{i + 1} stars"
            onClicked: { rating.set(i + 1) }
            contentItem: Text {
                text: i < rating.value ? "★" : "☆"
                color: i < rating.value ? "#ffb300" : Theme.onSurfaceVariant
                font.pixelSize: 28
                horizontalAlignment: "center"
                verticalAlignment: "center"
                opacity: star.down ? 0.6 : 1
            }
        }
    }
    Rectangle {
        width: 2
        height: 28
        color: Theme.primary
        visible: rating.activeFocus
        alignment: "center"
    }
}
```

## 6. Replacing a shipped control

A component of the app's own **with the same name as a shipped control** wins:
the shipped one is then left out of the build entirely, and every `Button { }`
in the app is yours. That is how a ported app keeps its own `Toast`, and how a
design system replaces one control without forking the style:

```dil fragment
// ui/button.dil, listed in build.rs's rdilc::build::app(...): every Button in the app is this one
Button : AbstractButton {
    id: b
    background: Rectangle { radius: 4; color: b.down ? "#004d40" : "#00695c" }
    contentItem: Text { text: b.text; color: "#ffffff"; horizontalAlignment: "center"; verticalAlignment: "center" }
    horizontalPadding: 20
    verticalPadding: 10
}
```

Be careful with this: the other controls that *contain* a Button (RoundButton,
DelayButton, SpinBox's ends) get yours too, and they use properties of the
shipped Button that yours may not have. Prefer a new name (section 1) unless
you mean to replace it everywhere.

## 7. Making a style

A style is a folder: `controls/<style>/` with a `theme.dil` declaring
`global Theme` with every shared property (the first table of the
[Theme reference](theme-reference.md)), and the art components above. A file
there wins over `common/`'s, so a style can also ship a whole control. rdilc
takes `--controls <dir> --style <name>` and looks in `<dir>/<style>`, then
`<dir>/common`. The six shipped styles are the examples; `simple` is the
shortest.

That is the end of the controls. The [Theme reference](theme-reference.md) lists
every Theme property in every style; the [README](README.md) has the index of
every control.
