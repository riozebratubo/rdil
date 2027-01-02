# 2. Buttons

Five controls are buttons: **Button**, the one you will write most;
**ToolButton**, a Button set up for a tool bar; **RoundButton**, a Button as a
circle; **DelayButton**, which has to be held; and **AbstractButton**, a button
with no look at all, for when you draw your own. They share their behaviour --
what a tap, a hold, a double tap and the keyboard do -- so this chapter
describes it once, under Button, and then only what each of the others adds.

![Buttons in the material style](images/buttons-material.png)

## Button

### A first button

```dil
Counter : Item {
    property int taps: 0

    Button {
        text: "Tapped {taps} times"
        onClicked: { taps += 1 }
    }
}
```

That is the whole pattern of a rdil screen in four lines: **state** lives in
the component's properties (`taps`), the **UI binds** to it (`text: "...
{taps}..."` is recomputed whenever `taps` changes), and **handlers change the
state** (`onClicked`). The button never holds the count; it shows it.

The button is as wide as its label plus its padding, and at least as tall as
the style asks for (40 dp in material). Give it a `width`, a `height` or
`stretch` to say otherwise.

### Three kinds of button

```dil
SaveBar : HorizontalLayout {
    property string name: ""
    readonly property bool valid: name.trim() != ""

    function save() { }
    function discard() { }

    spacing: 8
    Button { text: "Discard"; flat: true; onClicked: { discard() } }
    Button { text: "Preview" }
    Button { text: "Save"; highlighted: true; enabled: valid; onClicked: { save() } }
}
```

| | material | what it is for |
|---|---|---|
| default | the **tonal** button: a soft container in the accent's family | most actions |
| `highlighted: true` | **filled** with the accent | the one action the screen is for -- one per screen |
| `flat: true` | **text only**, a fill only under the finger | the least important action, and actions inside cards and dialogs |
| `enabled: false` | greyed, deaf | an action that cannot happen yet |

`enabled: valid` is a binding: the moment `name` has text, `valid` becomes
true and the button comes alive -- no handler watches the field to switch the
button on.

Each style draws the three its own way: `fluent` gives the default button a
1 dp rim and a darker bottom edge and makes `highlighted` its accent button and
`flat` its subtle button; `cupertino` draws the *tinted* button (15% tint
behind tint-coloured text), filled for `highlighted`, plain for `flat`;
`material2` raises the default and highlighted buttons on a shadow. See
[chapter 1](01-styles-and-theme.md) for all six side by side.

### What a button says

| callback | when |
|---|---|
| `pressed()` | a press landed: the finger, Space going down, and again after each `autoRepeat` click (`onPressedChanged` hears the `pressed` state go both ways) |
| `clicked()` | a tap, Space released while it has focus, or `click()` called |
| `toggled()` | a checkable button turned over (said **before** `clicked`) |
| `pressAndHold()` | the finger held still for the hold time -- see below |
| `doubleClicked()` | two taps in quick succession -- see below |
| `released()` | the finger let go over the button (before any click) |
| `canceled()` | the press came to nothing: the finger let go off the button, slid onto a list that then scrolled, a popup opened over it, or the button was disabled under it |

**Hold.** A long press is still a click -- unless the screen *listens* for
`pressAndHold`. Then the hold says `pressAndHold` and the release says nothing,
and it means you never get both (Space held as long is the same hold):

```dil
Contact : Item {
    property string name: "Ada"
    property bool menuShown: false

    function call() { }

    Button {
        text: name
        onClicked: { call() }
        onPressAndHold: { menuShown = true }      // now a hold is not a call
    }
}
```

**Double tap.** With nobody listening for `doubleClicked`, two taps are two
clicks. With a listener, the first tap clicks and the second says
`doubleClicked` instead of a second click.

**A finger that slides off** lets the pressed look go, and coming back presses
it again; letting go outside clicks nothing. That is how a person changes their
mind, and it is why `pressed` is "down *and over it*".

### Checkable buttons

`checkable: true` makes a tap turn `checked` over. The button changes
`checked` first, then says `toggled`, then `clicked`:

```dil
Mute : Item {
    property bool muted: false

    Button {
        id: muteButton
        text: muteButton.checked ? "Muted" : "Mute"
        checkable: true
        checked: muted
        onToggled: { muted = muteButton.checked }
    }
}
```

Look at the round trip: `checked: muted` shows the state; the tap turns
`checked` over, which **replaces that binding** for the rest of the run (the usual
rule); `onToggled` writes the new value back into `muted`. Because the handler
keeps `muted` and `checked` equal, losing the binding does no harm here -- but
if something *else* also changes `muted` (a setting loaded from disk), the
button would no longer follow it. When the state can change from more than one
place, don't let the button change itself; make it a plain button that writes
the state, and bind everything to the state:

```dil
Mute : Item {
    property bool muted: false

    Button {
        text: muted ? "Muted" : "Mute"
        highlighted: muted
        onClicked: { muted = !muted }
    }
}
```

This second form is the rdil habit: **one owner for each piece of state**, and
controls that only show it and ask to change it.

A checked button is drawn with the style's checked colours
(`Theme.checkedButtonColor`, and `flatCheckedButtonColor` for a flat one -- a
toolbar toggle). A highlighted one takes `Theme.highlightedCheckedButtonColor`
when checked (its label `Theme.highlightedCheckedButtonTextColor`), so it reads differently on and off, and a disabled one stays
readable as on with `Theme.checkedDisabledButtonColor` (and
`checkedDisabledButtonTextColor`). Several checkable buttons can be made one-of-a-set with
`autoExclusive: true` (siblings) or a `ButtonGroup` -- see
[chapter 3](03-checkables.md#buttongroup).

### Repeating while held

```dil
Quantity : HorizontalLayout {
    property int count: 1
    spacing: 8

    Button { text: "-"; autoRepeat: true; enabled: count > 1; onClicked: { count -= 1 } }
    Label { text: "{count}"; width: 40; horizontalAlignment: "center" }
    Button { text: "+"; autoRepeat: true; onClicked: { count += 1 } }
}
```

With `autoRepeat`, holding the button clicks once after `autoRepeatDelay` ms
(300) and then every `autoRepeatInterval` ms (100) until it is let go -- each
repeat says `released` and `clicked`. (`SpinBox`, in
[chapter 4](04-text.md#spinbox), is this with a field in the middle.)

### Icons and Display

A button's label is an **IconLabel**: a picture, a text, or both.

```dil
Actions : Flow {
    spacing: 8
    Button { text: "Add"; icon.source: "icons/add.svg"; highlighted: true }
    Button { text: "Share"; icon.source: "icons/share.svg" }
    Button { text: "Star"; icon.source: "icons/star.svg"; display: Display.TextUnderIcon; flat: true }
    Button {
        icon.source: "icons/settings.svg"
        display: Display.IconOnly
        Accessible.name: "Settings"
    }
}
```

- `icon.source` is a picture as an Image takes one: an `.svg` compiled from
  the app's icons folder (`icons = ["icons"]` in `[package.metadata.rdil]`),
  a PNG among the assets, or a file.
- `icon.color` tints it, and defaults to what the label is drawn in, so an icon
  follows the button's state like its text does. A fully transparent colour
  (`icon.color: "#00000000"`) leaves the picture's own colours alone -- for a
  logo or a flag.
- `icon.width` and `icon.height` size it (`Theme.iconSize`, 18 dp in material).
- `display` is `Display.TextBesideIcon` (the default), `Display.IconOnly`,
  `Display.TextOnly` or `Display.TextUnderIcon`.
- `spacing` is the gap between the picture and the text.

An icon-only button has nothing for a screen reader to say; give it an
`Accessible.name`, as above.

A label longer than the room the button is given is cut with an ellipsis; the
size the button *asks for* is still the whole label.

### Changing how it looks

There are three levels, and each costs nothing where it is not used.

**1. A property.** Every colour and size a Button draws with is a property that
defaults to the Theme. Write one, and only this button changes:

```dil
DangerZone : Flow {
    spacing: 8
    Button { text: "Delete"; background: Theme.error; textColor: Theme.onError }
    Button { text: "Square"; cornerRadius: 0; outline: Theme.outline; outlineWidth: 1; flat: true }
    Button { text: "Roomy"; horizontalPadding: 40; fontSize: Theme.titleFontSize }
}
```

The look properties are:

| property | default | |
|---|---|---|
| `background` | the style's, by state | the fill (a colour) -- or the slot (an element), see below |
| `textColor` | the style's, by state | the label and, unless `icon.color` is set, the icon |
| `disabledBackground`, `disabledTextColor` | the style's | what replaces the two above while `enabled` is false |
| `outline`, `outlineWidth` | `Theme.buttonOutline`, `buttonOutlineWidth` | a rim; an `outline` colour written alone is 1 dp wide |
| `cornerRadius` | `Theme.buttonFullRound` | in pill styles a pill of any height; elsewhere `Theme.buttonRadius` |
| `fontSize`, `font.*` | `Theme.buttonFontSize`, `buttonFontWeight` | the label's type |
| `horizontalPadding`, `verticalPadding`, `leftPadding`... | the style's | room round the label; `horizontalPadding: -1` (the default) is the style's own, which is less for a flat button or one with an icon |
| `topInset`, `bottomInset`, `leftInset`, `rightInset` | `Theme.buttonInset` (material2's 6 dp above and below) | how far the art is drawn in from the pressable box |
| `Material.background`, `Material.foreground` | the style's | the long names: the fill and the ink when nothing more specific (highlighted, checked, flat) applies |
| `Material.elevation` | 2, 8 while pressed, in material2 | the shadow; other styles draw none |
| `shownBackground`, `shownTextColor` | read only | what is actually drawn right now, for a `contentItem:` of your own to match |

**2. A slot.** `background:` and `contentItem:` given an *element* replace the
style's artwork. The background fills the button; the content item fills it
less its padding. Both belong to your screen and read the button through its
id:

```dil
Pill : Item {
    property int unread: 3

    Button {
        id: inbox
        text: "Inbox"
        background: Rectangle {
            radius: height / 2
            color: inbox.down ? Theme.primary : Theme.primaryContainer
            border.width: inbox.visualFocus ? 2 : 0
            border.color: Theme.primary
        }
        contentItem: HorizontalLayout {
            spacing: 8
            Text {
                text: inbox.text
                color: inbox.down ? Theme.onPrimary : Theme.onPrimaryContainer
                font.pixelSize: inbox.fontSize
                verticalAlignment: "center"
            }
            Rectangle {
                width: 22; height: 22; radius: 11
                color: Theme.error
                visible: unread > 0
                alignment: "center"
                Text { anchors.centerIn: parent; text: "{unread}"; color: Theme.onError; font.pixelSize: 12 }
            }
        }
    }
}
```

When you replace the background you replace the state layer too -- the ripple
or the hover veil -- so draw `down`, `hovered` and `visualFocus` yourself, as
above, or put the style's own `StateLayer` in your background
([chapter 12](12-your-own-controls.md#4-drawing-with-the-styles-artwork)).

**3. Children.** What is written *inside* a Button (not in a slot) is the
button's own child, drawn over the label and placed with anchors -- a badge in
a corner:

```dil
Bell : Item {
    property int count: 4

    ToolButton {
        icon.source: "icons/star.svg"
        Rectangle {
            anchors.right: parent.right
            anchors.top: parent.top
            width: 16; height: 16; radius: 8
            color: Theme.error
            visible: count > 0
            Text { anchors.centerIn: parent; text: "{count}"; color: Theme.onError; font.pixelSize: 10 }
        }
    }
}
```

**4. A component.** When the same customisation appears twice, name it. A
component based on Button *is* a Button, with your defaults:

```dil
DangerButton : Button {
    background: Theme.error
    textColor: Theme.onError
    font.weight: 600
}

Screen : HorizontalLayout {
    spacing: 8
    Button { text: "Cancel"; flat: true }
    DangerButton { text: "Delete account" }
}
```

An instance can still override what the component set (`DangerButton {
background: "#880e4f" }`).

### Keyboard and accessibility

A Button is in the Tab chain. **Space** presses it while held (the pressed look
shows, `autoRepeat` runs) and clicks on the release. Its accessible role is
`Button`, or `CheckBox` when it is checkable, and its name is its `text`.

### Button reference

| property | type | default | |
|---|---|---|---|
| `text` | string | `""` | the label |
| `flat`, `highlighted` | bool | false | the kind (above) |
| `checkable`, `checked` | bool | false | a toggle |
| `autoExclusive` | bool | false | one of its checkable siblings |
| `group` | ButtonGroup | | one of a group's (`ButtonGroup.group: g` is the same) |
| `autoRepeat` | bool | false | click repeatedly while held |
| `autoRepeatDelay`, `autoRepeatInterval` | int | 300, 100 | ms |
| `icon.source`, `icon.color`, `icon.width`, `icon.height` | | | the picture |
| `display` | Display | `TextBesideIcon` | which of icon and text |
| `spacing` | real | `Theme.spacing` | icon to text |
| `hoverEnabled` | bool | true | whether hover shows |
| `pressed`, `hovered`, `visualFocus` | bool | | read only |
| `down` | bool | `pressed` | drawn pressed |
| `hasIcon`, `hasText` | bool | | read only: what is shown |
| `progress` | real | 0 | a DelayButton's progress, drawn by the art |
| look | | | see the table above |

Functions: `click()` (does nothing while disabled), `toggle()`.
Callbacks: `clicked`, `toggled`, `pressAndHold`, `doubleClicked`, `released`,
`canceled`. Slots: `background`, `contentItem`.

## ToolButton

A Button set up the way a tool bar wants one: flat, tight, square-ish corners.
`ToolButton : Button` -- it *is* a Button, so every property, callback and slot
above is its.

```dil
Editor : Item {
    property bool bold: false
    property bool italic: false

    ToolBar {
        ToolButton { icon.source: "icons/menu.svg"; Accessible.name: "Menu" }
        Label { text: "Notes"; stretch: 1; fontSize: Theme.titleFontSize }
        ToolButton {
            text: "B"
            checkable: true
            checked: bold
            onToggled: { bold = checked }
        }
        ToolButton {
            text: "I"
            checkable: true
            checked: italic
            onToggled: { italic = checked }
        }
        ToolButton { icon.source: "icons/more_vert.svg"; Accessible.name: "More" }
    }
}
```

What it changes from a Button:

- `flat: true`, and the style's tight paddings (`Theme.toolButtonPadding`,
  `toolButtonVerticalPadding`) and `Theme.toolButtonSpacing` between icon and
  text.
- Its minimum size is the style's: Material You's and material2's 48 dp touch
  target, material's and simple's none (it hugs what it holds).
- A **square** one -- no wider than it is tall: an icon, a glyph, a short label
  -- shows its state as a disc in its middle in `material2`
  (`Theme.toolButtonRoundInset`); a wider one uses the whole box.
- A checked one is drawn with `Theme.flatCheckedButtonColor` -- a toolbar
  toggle that reads as on in every style.
- On a coloured bar, `Material.foreground` on the bar (or the button) colours
  its icon and text.

## RoundButton

A Button as a circle -- the floating action button, the `+` in a stepper.

```dil
Inbox : Item {
    property int drafts: 0

    Label { text: "{drafts} drafts"; anchors.centerIn: parent }

    RoundButton {
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 16
        icon.source: "icons/add.svg"
        highlighted: true
        Accessible.name: "New draft"
        onClicked: { drafts += 1 }
    }
}
```

It **is** a Button (`RoundButton : Button`): every property, slot, callback
and function a Button has, it has. What it adds:

| property | default | |
|---|---|---|
| `size` | `Theme.roundButtonSize` | the side of the whole box; the style's inset leaves the circle a little smaller |
| `radius` | half the shorter side | how round: a smaller value is a rounded square |
| `padding` | `Theme.roundButtonPadding` (12) | room round the label, every side following it; a label wider than the circle grows the button into a **pill** |

`RoundButton { width: 60; height: 60 }` is a 60 dp circle too: the radius
follows the box, whatever sized it.

## DelayButton

A button that has to be **held** before it counts -- for actions that should
not happen by accident.

```dil
Danger : Item {
    property int erased: 0

    DelayButton {
        text: "Hold to erase"
        delay: 1500
        onActivated: { erased += 1 }
    }
}
```

While it is held, `progress` runs from 0 to 1 over `delay` ms, and the style
draws it across the button (`material2`: as a thin track along the bottom).
Let go early and the progress springs back. Reaching 1 says **`activated`**;
the release that follows **checks** it. Tap a checked one and it unchecks and
its progress springs back, ready to be armed again; a checked one held down
starts nothing.

A realistic use resets itself once the work is done, so it can be used again:

```dil
Erase : VerticalLayout {
    property bool busy: false
    spacing: 8

    function eraseAll() { busy = true }

    DelayButton {
        id: erase
        text: erase.checked ? "Erased" : "Hold to erase everything"
        delay: 2000
        enabled: !busy
        onActivated: { eraseAll() }
    }
    Button {
        text: "Again"
        visible: erase.checked
        onClicked: { busy = false; erase.checked = false }
    }
}
```

| property | default | |
|---|---|---|
| `delay` | 1000 | ms of holding before it is activated |
| `progress` | 0 | 0 to 1, how far along; read it, or bind a progress display of your own to it |
| `checked` | false | set by the release after an activation |
| everything else a Button has | | it is a Button (`DelayButton : Button`): `text`, `icon.*`, `display`, `font.*`, the paddings and insets, the `background:` and `contentItem:` slots, the states |
| `mirrored` | | right to left the progress runs from the right |

Callbacks: `activated`, `clicked`, `toggled` (a click changed `checked`),
`released`, `canceled`, `doubleClicked`, `pressAndHold` (heard, a hold is not
a click, and nothing toggles). `click()` does what a tap does -- it checks
only a button whose progress is full -- and `toggle()` turns `checked` over.

## AbstractButton

All of a button's behaviour and **none of its look**: `contentItem:` and
`background:` are empty until you fill them. Use it when what you want to press
is not shaped like a button -- a colour swatch, a card, an avatar -- and you
still want taps, holds, keys, checking, groups and accessibility to work as
they do everywhere else.

```dil
Swatches : HorizontalLayout {
    property list<color> colors: ["#673ab7", "#e91e63", "#009688", "#ff9800"]
    property color picked: "#673ab7"
    spacing: 8

    for c in colors {
        AbstractButton {
            id: swatch
            width: 36
            height: 36
            Accessible.name: "{c}"
            onClicked: { picked = c }
            contentItem: Rectangle {
                radius: 18
                color: c
                border.width: picked == c ? 3 : (swatch.visualFocus ? 2 : 0)
                border.color: Theme.onSurface
                opacity: swatch.down ? 0.7 : 1
            }
        }
    }
}
```

Each swatch is one copy of the `for` block; its `contentItem` reads the loop's
`c`, the screen's `picked` and the swatch's own state. The same thing as
checkable buttons in a set -- the set keeps exactly one checked:

```dil
Sizes : HorizontalLayout {
    property string size: "M"
    spacing: 4

    for s in ["S", "M", "L", "XL"] {
        AbstractButton {
            id: chip
            width: 48
            height: 36
            checkable: true
            autoExclusive: true
            checked: s == size
            onToggled: { if chip.checked { size = s } }
            background: Rectangle {
                radius: 8
                color: chip.checked ? Theme.primary : Theme.surfaceContainerHigh
            }
            contentItem: Text {
                text: s
                color: chip.checked ? Theme.onPrimary : Theme.onSurface
                horizontalAlignment: "center"
                verticalAlignment: "center"
            }
        }
    }
}
```

Its properties are a Button's behaviour without the look: `text`, `checkable`,
`checked`, `autoRepeat`, `autoRepeatDelay`, `autoRepeatInterval`,
`autoExclusive`, `group`, `icon.*` and `display` (for your content item to
read), `font.*`, the paddings, `hoverEnabled`, and the states. It also reports
**`pressX`** and **`pressY`**, where the press landed -- what a ripple of your
own grows from. Left to itself it is as big as its content item plus the
padding.

## Across the styles

| | material | materialyou | material2 | fluent | cupertino | simple |
|---|---|---|---|---|---|---|
| default Button | tonal container | filled tonal (secondary container) | raised, grey | rim + darker bottom edge | tinted (15%) | filled with the accent |
| `highlighted` | filled primary | filled primary | raised accent | accent button | filled tint | a lighter fill |
| `flat` | text button | text button | flat | subtle button | plain | text |
| shape | pill | 40 dp pill whose corners **morph** to 0.7 under the finger | pill (full round); a DelayButton keeps small corners and its bottom track | 4 dp corners | 12 dp corners, 44 dp tall | 8 dp corners |
| press | ripple | ripple + shape morph | ripple, shadow 2 to 8 | fill change | dims | veil |
| focus | veil | 3 dp ring in `secondary` | veil | WinUI's two-tone ring | soft tint outline | veil |

![Buttons in cupertino](images/buttons-cupertino.png)

Next: [Checkable controls](03-checkables.md) -- CheckBox, RadioButton, Switch
and ButtonGroup.
