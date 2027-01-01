# 3. Checkable controls

**CheckBox**, **RadioButton** and **Switch** are on or off, with a label beside
them; **ButtonGroup** ties checkable controls together wherever they are
written. All three share the Button's behaviour from
[chapter 2](02-buttons.md#what-a-button-says) -- `clicked`, `toggled`,
`pressAndHold`, `doubleClicked`, `released`, `canceled`, Space on the keyboard,
`click()` and `toggle()` -- and differ in what they mean:

| | means | use it for |
|---|---|---|
| CheckBox | "include this" | options that are independent of each other, items picked from a list |
| RadioButton | "this one, not the others" | one choice out of a few, all visible at once |
| Switch | "this is on" -- takes effect at once | a setting, a feature, a device |

![Checkable controls in material](images/checks-material.png)

## CheckBox

```dil
Options : VerticalLayout {
    property bool wrap: true
    property bool numbers: false

    CheckBox { text: "Wrap lines"; checked: wrap; onToggled: { wrap = checked } }
    CheckBox { text: "Line numbers"; checked: numbers; onToggled: { numbers = checked } }
}
```

The pattern is the one from the Mute button: `checked:` **shows** the state,
`onToggled` **writes** it back. Inside the CheckBox's own handler `checked` is
the CheckBox's, so `wrap = checked` reads "the box's new value".

A tap turns `checked` over, then says `toggled`, then `clicked`. Setting
`checked` from code says neither (watch it with `onCheckedChanged` if you need
to hear every change, whoever made it).

**A third state.** `checkState` is `Dil.Unchecked`, `Dil.PartiallyChecked`
or `Dil.Checked`, kept in step with `checked` (true only for Checked), whichever
is written. Partly checked, the box is drawn filled with a dash for the tick,
and a screen reader hears "Partially checked". With `tristate: true` a tap goes
round all three (Unchecked, PartiallyChecked, Checked, as
nextCheckState); without it a tap toggles `checked`, so a partial box the app
set goes to Checked. A "select all" over a list:

```dil fragment
CheckBox {
    text: "All"
    checkState: picked == 0 ? Dil.Unchecked : picked == count ? Dil.Checked : Dil.PartiallyChecked
    onToggled: { if checked { selectAll() } else { selectNone() } }
}
```

### Its label

The label is `text`, drawn in `textColor` at `fontSize`; `spacing` is the gap
between the box and the label. The box sits at the leading edge -- the right
one in a right-to-left language -- and a CheckBox with no text centres its box
in its own width, so the halo and the area a finger presses agree.

A long label is cut with an ellipsis when the box is given less room than it
asks for. To wrap it instead, write `wrapMode: "WordWrap"` (a CheckBox, a
RadioButton and a Switch have it): the label wraps in the width the control is
given and the control is as tall as its lines.

```dil
CheckBox { width: fill; text: "I have read the terms, and I agree to them"; wrapMode: "WordWrap" }
```

A label of your own is a `contentItem:`, keeping clear of the box the way the
default label does:

```dil
Consent : VerticalLayout {
    property bool agreed: false

    CheckBox {
        id: consent
        width: fill
        text: "I have read the terms, and I agree that my roasts are kept on the server for as long as the account exists"
        checked: agreed
        onToggled: { agreed = checked }
        contentItem: Text {
            text: consent.text
            color: consent.textColor
            font.pixelSize: consent.font.pixelSize
            wrapMode: Text.WordWrap
            leftPadding: consent.mirrored ? 0 : consent.indicator.width + consent.spacing
            rightPadding: consent.mirrored ? consent.indicator.width + consent.spacing : 0
            verticalAlignment: "center"
        }
    }
}
```

That is the layout: the content item spans the whole control
less its padding, the indicator sits over its leading edge, and a replacement
reads `indicator.width`, `spacing`, `mirrored` and `font` to stay clear of it.
Given a width, the control is as tall as the wrapped lines.

### Its box

`indicator:` replaces the box itself. The element is drawn at the leading
edge, `indicator.width` by `indicator.height` (`Theme.indicatorSize`):

```dil
Star : Item {
    property bool starred: false

    CheckBox {
        id: star
        text: "Favourite"
        checked: starred
        onToggled: { starred = checked }
        indicator: Text {
            text: star.checked ? "★" : "☆"
            color: star.checked ? "#ffb300" : Theme.onSurfaceVariant
            font.pixelSize: 22
            horizontalAlignment: "center"
            verticalAlignment: "center"
        }
    }
}
```

The style's own box -- `CheckIndicator` -- can also be used on its own, in a
row of your own design ([chapter 12](12-your-own-controls.md)).

### CheckBox reference

| property | type | default | |
|---|---|---|---|
| `text` | string | `""` | the label |
| `checked` | bool | false | |
| `checkState` | int | `Dil.Unchecked` | `Dil.Unchecked`, `Dil.PartiallyChecked` or `Dil.Checked`, in step with `checked` |
| `tristate` | bool | false | a tap goes through PartiallyChecked too |
| `autoExclusive` | bool | false | one of its checkable siblings |
| `group` | ButtonGroup | | one of a group's; `ButtonGroup.group: g` is the same |
| `textColor` | color | `Theme.labelColor`, `disabledText` while disabled | |
| `fontSize`, `font.*` | | `Theme.fontSize` | |
| `spacing` | real | `Theme.indicatorSpacing` | box to label |
| `leftPadding`, `rightPadding`, `topPadding`, `bottomPadding` | real | the style's | room round the content |
| `indicator.width`, `indicator.height` | real | `Theme.indicatorSize` | read only |
| `mirrored` | bool | | read only: laid out right to left |
| `hoverEnabled`, `pressed`, `down`, `hovered`, `visualFocus` | | | the states |

Functions `click()`, `toggle()`; slots `indicator`, `contentItem`; callbacks
`clicked`, `toggled`, `pressAndHold`, `released`, `canceled`, `doubleClicked`.
Accessible role `CheckBox`.

## RadioButton

A CheckBox that is **exclusive by default** (`autoExclusive: true`) and cannot
be turned off by tapping it again: the set decides. Radio buttons that are
siblings -- children of the same parent -- form a set by themselves:

```dil
Speed : VerticalLayout {
    property int speed: 1

    RadioButton { text: "Slow";   checked: speed == 0; onClicked: { speed = 0 } }
    RadioButton { text: "Normal"; checked: speed == 1; onClicked: { speed = 1 } }
    RadioButton { text: "Fast";   checked: speed == 2; onClicked: { speed = 2 } }
}
```

Each button's `checked` is a binding to `speed` and each handler writes
`speed`: the state is the number, and the buttons show it. Tapping the one
already on says `clicked` again but leaves it on.

With many options, write them from a list:

```dil
Units : VerticalLayout {
    property list<string> names: ["Celsius", "Fahrenheit", "Kelvin"]
    property int unit: 0

    for name[i] in names {
        RadioButton {
            text: name
            checked: unit == i
            onClicked: { unit = i }
        }
    }
}
```

`for name[i] in names` names each copy's element and its index. The copies are
siblings, so they are one exclusive set.

Radio buttons that are *not* siblings -- in two columns, in different cards --
join a [ButtonGroup](#buttongroup).

A radio button that answers to no set -- `autoExclusive: false` and no
exclusive ButtonGroup -- is an ordinary checkable button: tapping it when it is
on turns it off.

Its properties, slots and callbacks are a CheckBox's, with `autoExclusive`
defaulting to true and the indicator sized by `Theme.radioIndicatorSize`.
Accessible role `RadioButton`.

## Switch

On or off, with a thumb that slides between them. A Switch is for something
that **takes effect at once** -- turning Wi-Fi on does not wait for a Save
button.

```dil
Radios : VerticalLayout {
    property bool wifi: true
    property bool bluetooth: false

    Switch { text: "Wi-Fi"; checked: wifi; onToggled: { wifi = checked } }
    Switch { text: "Bluetooth"; checked: bluetooth; onToggled: { bluetooth = checked } }
}
```

A tap toggles it, and the thumb also follows a **drag** along the track, as
As is usual: let go past halfway and it is on, short of it off; a drag that only
wiggles springs back.

`position` runs from 0 (off) to 1 (on) as the thumb moves -- under a finger it
follows the finger, otherwise it slides to where `checked` says -- and the
style draws from it, so it animates rather than jumping. `visualPosition` is
where that is drawn, which right to left runs the other way. A screen can
follow the thumb too:

```dil
Lamp : HorizontalLayout {
    property bool on: false
    spacing: 16

    Switch { id: lamp; checked: on; onToggled: { on = checked } }
    Rectangle {
        width: 40; height: 40; radius: 20
        color: Dil.rgba(1, 0.8, 0.2, 0.15 + 0.85 * lamp.position)
        alignment: "center"
    }
}
```

The bulb fades in as the thumb travels, frame by frame, because it binds to
`position`, not to `checked`.

Like a CheckBox, a Switch takes a `contentItem:` that wraps (it reads
`indicator.width` -- `Theme.switchWidth` -- `spacing`, `mirrored` and `font`)
and an `indicator:` that replaces the track and thumb.

| | material | materialyou | material2 | fluent | cupertino | simple |
|---|---|---|---|---|---|---|
| size | 52 x 32 | 52 x 32 | 52 x 32 | 40 x 20 | 51 x 31 | 44 x 26 |
| off | outlined track, small thumb | outlined track, 16 dp thumb | plain | outlined | grey | dim track |
| on | accent track, white thumb | primary track, 24 dp thumb with a tick, bounce | plain | accent | **green** | accent |

### Switch reference

The CheckBox's properties, slots and callbacks, plus:

| property | | |
|---|---|---|
| `position` | real, settable | 0 off to 1 on; follows the finger while dragged |
| `visualPosition` | real, read only | `position` as drawn (mirrored right to left) |
| `indicator.width`, `indicator.height` | read only | `Theme.switchWidth`, `switchHeight` |

Accessible role `Switch`.

## ButtonGroup

Checkable controls that answer for each other **wherever they are written**:
in different layouts, in different cards, of different kinds. It draws nothing
and takes no room.

```dil
Plan : HorizontalLayout {
    spacing: 24

    ButtonGroup { id: plan }

    VerticalLayout {
        Label { text: "Personal" }
        RadioButton { text: "Free"; checked: true; ButtonGroup.group: plan }
        RadioButton { text: "Plus"; ButtonGroup.group: plan }
    }
    VerticalLayout {
        Label { text: "Business" }
        RadioButton { text: "Team"; ButtonGroup.group: plan }
        RadioButton { text: "Enterprise"; ButtonGroup.group: plan }
    }
}
```

`ButtonGroup.group: plan` is the long spelling of the control's own `group`
property; `group: plan` is the same thing. CheckBox, RadioButton, Switch,
Button, ItemDelegate, CheckDelegate, MenuItem and AbstractButton all take one,
and a group may mix them.

### Exclusive or not

`exclusive: true` (the default) keeps one checked at a time. With
`exclusive: false` the group only watches: `checkState` says whether **none**
(0), **some** (1) or **all** (2) of its members are checked, and `checkAll()`
and `uncheckAll()` set them all -- which is a "select all" row:

```dil
Toppings : VerticalLayout {
    spacing: 4

    ButtonGroup { id: toppings; exclusive: false }

    HorizontalLayout {
        spacing: 8
        Label {
            stretch: 1
            text: toppings.checkState == 2 ? "All toppings"
                : toppings.checkState == 1 ? "Some toppings" : "No toppings"
        }
        Button {
            text: toppings.checkState == 2 ? "None" : "All"
            flat: true
            onClicked: { if toppings.checkState == 2 { toppings.uncheckAll() } else { toppings.checkAll() } }
        }
    }
    CheckBox { text: "Cheese"; checked: true; ButtonGroup.group: toppings }
    CheckBox { text: "Olives"; ButtonGroup.group: toppings }
    CheckBox { text: "Basil"; checked: true; ButtonGroup.group: toppings }
}
```

A "select all" **CheckBox** can do the same. The usual pattern binds the box and the
group to each other, but rdilc refuses that as a binding cycle. Instead, the box
binds to the group and writes the group when it is clicked (its `checkState` is
already the new one in `onClicked`):

```dil fragment
ButtonGroup { id: kinds; exclusive: false }
CheckBox {
    id: all
    text: "All kinds"
    checkState: kinds.checkState
    onClicked: { kinds.checkState = all.checkState }
}
CheckBox { text: "Arabica"; ButtonGroup.group: kinds }
CheckBox { text: "Robusta"; ButtonGroup.group: kinds }
```

### Which one is checked

`checkedButton` is a **handle** to the checked member (`checkedButton.valid`
says whether there is one), and `clicked(button)` says which member was
tapped. Most screens do not need either: give each member a handler that
writes the state, as the radio buttons above do, and read the state.

### ButtonGroup reference

| | | |
|---|---|---|
| `exclusive` | bool, true | one at a time |
| `checkedButton` | Item handle | the checked member, in an exclusive group |
| `checkState` | int | 0 none, 1 some, 2 all; written, `Dil.Unchecked` unchecks all (the checked one of an exclusive group too) and `Dil.Checked` checks all of a group that is not exclusive; a write that cannot be leaves it at what the members say |
| `clicked(button)` | callback | a member was clicked |
| `checkAll()`, `uncheckAll()` | functions | every member at once |

Keeping a set straight is DIL's `dil/runtime/dil_checkgroup.cpp`: a screen with no
checkable control links none of it.

## Putting it together: notification settings

A settings card with the three kinds working together: a master Switch that
turns the rest on and off, radio buttons for how often, and check boxes in a
non-exclusive group with "all / none". Every control shows state the screen
owns, and every handler writes that state.

```dil
NotificationSettings : Pane {
    persist property bool notify: true
    persist property int  frequency: 0
    persist property bool mentions: true
    persist property bool replies: true
    persist property bool digests: false

    VerticalLayout {
        width: fill
        spacing: 4

        Switch {
            width: fill
            text: "Notifications"
            checked: notify
            onToggled: { notify = checked }
        }

        Label { text: "How often"; color: Theme.onSurfaceVariant; fontSize: Theme.smallFontSize }
        RadioButton { text: "As they happen"; enabled: notify; checked: frequency == 0; onClicked: { frequency = 0 } }
        RadioButton { text: "Every hour";     enabled: notify; checked: frequency == 1; onClicked: { frequency = 1 } }
        RadioButton { text: "Once a day";     enabled: notify; checked: frequency == 2; onClicked: { frequency = 2 } }

        ButtonGroup { id: kinds; exclusive: false }
        HorizontalLayout {
            Label { text: "What"; stretch: 1; color: Theme.onSurfaceVariant; fontSize: Theme.smallFontSize }
            Button {
                text: kinds.checkState == 2 ? "None" : "All"
                flat: true
                enabled: notify
                onClicked: { if kinds.checkState == 2 { kinds.uncheckAll() } else { kinds.checkAll() } }
            }
        }
        CheckBox { text: "Mentions"; enabled: notify; checked: mentions; group: kinds; onCheckedChanged: { mentions = checked } }
        CheckBox { text: "Replies";  enabled: notify; checked: replies;  group: kinds; onCheckedChanged: { replies = checked } }
        CheckBox { text: "Digests";  enabled: notify; checked: digests;  group: kinds; onCheckedChanged: { digests = checked } }
    }
}
```

Three details worth copying:

- The state is called `notify`, not `enabled`: a component's root already has
  an `enabled` (every element does), and rdilc refuses a property that would
  hide it.

- The check boxes write their state back in **`onCheckedChanged`**, not
  `onToggled`, because `checkAll()` changes them without a tap -- and
  `toggled` is only said for a tap. `onCheckedChanged` hears every change.
- `persist property` keeps every choice across the app being closed; nothing
  else is written to save it.

Next: [Text](04-text.md) -- Label, TextField, TextArea, SpinBox and CodeView.
