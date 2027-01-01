# Custom controls and styles

This guide covers making things look and behave the way **your** app needs:

1. **Your own components**: a reusable `TagChip`, built in five steps from a
   rounded box into a proper control with keyboard focus, accessibility,
   states and a list that keeps itself in sync.
2. **Customising the controls rdil ships**: one property, then a slot, then a
   component of your own based on `Button`, and finally swapping a control out
   completely.
3. **Theming**: the `Theme` every style declares, dark mode, your brand
   colour, and design tokens of your own next to the style's.
4. **A mini-style of your own**: keep a shipped style and redraw some of its
   parts (the state layer, the button art, the switch, the check box) inside
   your app.
5. **A complete new style** in `controls/<style>/`, for rdil itself.
6. **Packaging** components so several apps can share them.

Every example in this guide comes from (or was checked against) the sample
[`samples/customstyleguide`](../samples/customstyleguide). It has four pages,
one for each of the first parts, and it builds in every style:

```powershell
.\build.ps1 samples\customstyleguide -Variant material                    # Android
.\tools\preview.ps1 -App samples\customstyleguide -Style material
.\tools\preview.ps1 -App samples\customstyleguide -Style fluent
.\build.ps1 samples\customstyleguide -Variant brand -Platform windows     # the mini-style (part 4)
.\tools\preview.ps1 -App samples\customstyleguide -Style material --set page=2   # open on page 3
```

The smaller steps that don't fit in the sample, such as the first versions of
the chip, are in DIL's `tools/docs-guides/custom-controls/steps/`. Each one passes
`rdilc --check`.

**What you need first:** the basics of a rdil component (properties, bindings,
handlers). [Creating an app](CREATING_AN_APP.md)
covers them. For what each shipped control offers (every property, callback
and per-style difference), see [the controls guide](controls/README.md).
This guide is about going beyond those options.

---

## Contents

- [The ladder: six ways to change a look](#the-ladder-six-ways-to-change-a-look)
- [Part 1: A component of your own](#part-1-a-component-of-your-own)
  - [Step 1: a component is its root element](#step-1-a-component-is-its-root-element)
  - [Step 2: an API](#step-2-an-api)
  - [Step 3: a real control, based on AbstractButton](#step-3-a-real-control-based-on-abstractbutton)
  - [Step 4: composition, the InputChip](#step-4-composition-the-inputchip)
  - [Step 5: a list of chips, the TagCloud](#step-5-a-list-of-chips-the-tagcloud)
  - [States and transitions instead of ternaries](#states-and-transitions-instead-of-ternaries)
  - [Slots and default children in your own components](#slots-and-default-children-in-your-own-components)
  - [Keyboard and accessibility](#keyboard-and-accessibility)
  - [Your component from Rust](#your-component-from-rust)
  - [API design rules of thumb](#api-design-rules-of-thumb)
- [Part 2: Customising the shipped controls](#part-2-customising-the-shipped-controls)
- [Part 3: Theming](#part-3-theming)
- [Part 4: A mini-style inside your app](#part-4-a-mini-style-inside-your-app)
- [Part 5: A new style for rdil](#part-5-a-new-style-for-rdil)
- [Part 6: Sharing components between apps](#part-6-sharing-components-between-apps)
- [Pitfalls](#pitfalls)
- [Where to look next](#where-to-look-next)

---

## The ladder: six ways to change a look

Each rung costs more than the one below it, so start at the bottom and climb
only as far as you need:

| | you write | it changes | example |
|---|---|---|---|
| 1 | a **property** on one control | that one control | `Button { background: "#2e7d32" }` |
| 2 | a **slot** on one control | that control's artwork | `Button { background: Rectangle { ... } }` |
| 3 | a **component based on a control** | every place you use the new name | `DangerButton : Button { ... }` |
| 4 | the **Theme** (or `Material.*` on the window) | every control, live | `Theme.dark = true` |
| 5 | a **style part** in your app (`ButtonBackground`, `StateLayer`, ...) | every control that draws with that part | `ui/brand/button_background.dil` |
| 6 | a **style** in `controls/<name>/` | every app that picks `STYLE <name>` | `controls/cupertino/` |

A component of your own (part 1) sits beside the ladder: it's for something
the shipped controls don't have at all, such as a chip, a rating bar or a
gauge.

Under all of this is one fact about rdil: **controls are ordinary `.dil`
files**. `Button` is `controls/common/button.dil`, compiled by the same
`rdilc` that compiles your screens. Nothing is hidden, and every rung above is
a .dil technique you can also use in your own components. When this guide says
"read the control's source", it means open that file. The comment at the top
of each one is written for you.

---

## Part 1: A component of your own

The running example is a **tag chip**: a small rounded label you tap to turn
on or off, as a filter in a list of notes would use. By the end of part 1 there
are three components, all in [`samples/customstyleguide/ui/tag_chip.dil`](../samples/customstyleguide/ui/tag_chip.dil):

![Chips page: filter chips, a cloud of tags, input chips](images/custom-controls/chips-material.png)

### Step 1: a component is its root element

```dil
// tools/docs-guides/custom-controls/steps/chip_v1.dil
TagChip : Rectangle {
    id: chip

    property string text: ""
    property bool   selected: false

    width: label.implicitWidth + 24
    height: 32
    radius: 16
    color: chip.selected ? Theme.primary : Theme.surfaceContainerHigh
    border.width: chip.selected ? 0 : 1
    border.color: Theme.outline

    Text {
        id: label
        anchors.centerIn: parent
        text: chip.text
        color: chip.selected ? Theme.onPrimary : Theme.onSurface
        font.pixelSize: Theme.labelFontSize
    }

    onClicked: { chip.selected = !chip.selected }
}
```

What this shows:

- **`Name : Base { ... }` declares a component.** The component *is* its root
  element, here a `Rectangle`, so everything a Rectangle has (`color`,
  `radius`, `border.*`, `onClicked`) is the component's too. `TagChip { }` on
  its own means `TagChip : Item { }`.
- **`id: chip` on the root** names the component inside itself. Use it when
  you read your own properties (`chip.selected`). A bare `selected` works too,
  but inside nested elements the id says exactly whose property you mean.
- **Colours come from `Theme`.** Every style declares a global called `Theme`
  with the same palette roles (`primary`, `onPrimary`, `surfaceContainerHigh`,
  `outline`, ...). A component that reads them follows the style and dark mode
  for free. Hard-coded colours stay hard-coded. More in [part 3](#part-3-theming).
- **`width: label.implicitWidth + 24`**: the chip is as wide as its word plus
  padding. A binding reads another element's size like any property, and rdilc
  knows that this costs a layout pass.
- **A Rectangle can be clicked directly** (`onClicked` on a Rectangle or Text
  is rdil shorthand for a MouseArea that fills it).
- `Text` takes `font.pixelSize`, while the `Label` control takes `fontSize`.
  `Text` is the built-in element and `Label` is a control (a `Text` on the
  Theme's colour and size). Writing `fontSize` on a `Text` is a compile error:
  `'Text' has no property 'fontSize'`.

To use it from a screen in another file, import the file and list it in the
build:

```dil fragment
import "tag_chip.dil"

Screen : Item {
    Row {
        spacing: 8
        TagChip { text: "work" }
        TagChip { text: "home"; selected: true }
    }
}
```

```rust
// build.rs: every .dil, imported or not
rdilc::build::app(&["ui/main.dil", "ui/tag_chip.dil"], &rdilc::build::Options::default());
```

The import's path is relative to the importing file. The import tells rdilc
what a TagChip *is* (its properties, and what can change its size). The listing
gets it compiled. Each instance becomes a member of the class that holds it:
nothing is allocated, and the TagChip code exists once however many chips you
write.

### Step 2: an API

Version 1 decides for itself whether it's selected. That's fine for a demo,
but in a real app the *screen* knows which tags are on (they come from a
database or a filter), so the chip must be told, and must say what the finger
asked for:

```dil
// tools/docs-guides/custom-controls/steps/chip_v2.dil
TagChip : Rectangle {
    id: chip

    required property string text
    property bool   selected: false
    property bool   removable: false
    property color  tint: Theme.primary

    signal toggled(on: bool)
    signal removed()

    readonly property real pad: 12

    width: row.implicitWidth + chip.pad * 2
    height: 32
    radius: height / 2
    color: chip.selected ? chip.tint : Theme.surfaceContainerHigh
    border.width: chip.selected ? 0 : 1
    border.color: Theme.outline

    onClicked: { chip.toggled(!chip.selected) }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 6
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: chip.text
            color: chip.selected ? Theme.onPrimary : Theme.onSurface
            font.pixelSize: Theme.labelFontSize
        }
        Text {
            visible: chip.removable
            anchors.verticalCenter: parent.verticalCenter
            text: "×"
            color: chip.selected ? Theme.onPrimary : Theme.onSurfaceVariant
            font.pixelSize: Theme.labelFontSize + 4
            onClicked: { chip.removed() }
        }
    }
}
```

and the screen that owns the state:

```dil fragment
ChipStep2 : Item {
    id: root
    property bool work: false
    property bool home: true
    property int  removals: 0

    Row {
        spacing: 8
        TagChip { text: "work"; selected: root.work; onToggled: { root.work = on } }
        TagChip { text: "home"; selected: root.home; removable: true
                  onToggled: { root.home = on }
                  onRemoved: { root.removals += 1 } }
        TagChip { text: "urgent"; tint: "#c62828"; selected: true; onToggled: { } }
    }
}
```

The pieces of a component's API:

| declaration | meaning |
|---|---|
| `required property string text` | every `TagChip { }` must set it, or the build fails: `TagChip requires 'text' to be set wherever it is used` |
| `property color tint: Theme.primary` | a **default bound to the Theme**. A screen that writes `tint: "#c62828"` *replaces the binding* for that chip, and every other chip keeps following the Theme |
| `readonly property real pad: 12` | the component's own. A screen can read it but not set it |
| `signal toggled(on: bool)` | an event the screen handles with `onToggled`. The parameters are in scope by name (`on`). `callback toggled(on: bool)` is the same thing under rdil's name |

**Who owns the state?** In step 2 the chip only *asks*: `toggled(on)` says
what the finger wanted, and the screen decides whether `selected` changes.
This is the controlled pattern, and it's the right default whenever the value
lives somewhere else (a model row, a setting, a query). The third chip shows
the cost: with an empty `onToggled` it never changes. In step 3 we get the
other pattern (the control flips its own `checked`) and then a two-way binding
`<=>` that gives you both at once.

> **Naming trap: don't start a property name with `on` + a capital letter.**
> `property color onTint` reads to rdilc as a handler for a signal called
> `tint`, and using it fails with `'onTint' is not a signal of TagChip`. The
> sample calls it `tintInk`. (The Theme's own `onPrimary` is fine to *read*,
> but you could not set it on an instance either.)

**Grouped properties.** If an API has several related settings, group them
the way of `font.pixelSize`:

```dil
Gauge : Rectangle {
    property real  needle.value: 0
    property color needle.color: "#ff0000"
}
// used as  Gauge { needle.value: 4; needle { color: "#00ff00" } }
```

Underneath it is one flat property (`needle_value`, set from Rust with
`set_needle_value()`).

### Step 3: a real control, based on AbstractButton

The step-2 chip works with a finger, but it isn't a *control*: Tab doesn't
reach it, Space doesn't press it, there's no hover or pressed look, and a
screen reader doesn't know it is a toggle. All of that already exists in
`AbstractButton`, a button with no look of its own. Base the chip on it and
draw through its two slots:

```dil
// samples/customstyleguide/ui/tag_chip.dil (abridged)
TagChip : AbstractButton {
    id: chip

    property color tint: Theme.primary
    property color tintInk: Theme.onPrimary
    property color fill: Theme.surfaceContainerHigh
    property color ink: chip.checked ? chip.tintInk : Theme.onSurface
    property color rim: Theme.outline
    property real  cornerRadius: Theme.buttonFullRound ? height / 2 : Theme.buttonRadius
    property bool  showCheck: true

    checkable: true
    padding: 12
    verticalPadding: 6
    font.pixelSize: Theme.labelFontSize
    minHeight: 32
    opacity: chip.enabled ? 1 : 0.38

    background: Rectangle {
        radius: chip.cornerRadius
        color: chip.checked ? chip.tint : chip.fill
        border.width: chip.visualFocus ? 2 : (chip.checked ? 0 : 1)
        border.color: chip.visualFocus ? Theme.onSurface : chip.rim
        Behavior on color { ColorAnimation { duration: 120 } }

        // The state layer: a veil of the ink while pressed or hovered.
        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: chip.down ? Dil.alpha(chip.ink, Theme.pressedOpacity)
                 : chip.hovered ? Dil.alpha(chip.ink, Theme.hoveredOpacity)
                 : "#00000000"
        }
    }
    contentItem: Text {
        text: chip.checked && chip.showCheck ? "✓ " + chip.text : chip.text
        color: chip.ink
        font.pixelSize: chip.font.pixelSize
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
    }
}
```

What `AbstractButton` gives the chip, without a line of code:

| inherited | what it is |
|---|---|
| `text`, `checkable`, `checked`, `autoExclusive`, `group` | the button model; with `checkable: true` a tap flips `checked` and then says `toggled()` |
| `pressed`, `down`, `hovered`, `visualFocus` | the states every control reports; `down` follows `pressed` unless you give it a value |
| `clicked`, `toggled`, `pressAndHold`, `doubleClicked`, `released`, `canceled` | the signals; `pressAndHold` is only said when someone listens |
| `click()`, `toggle()` | for a screen to call: `chip.click()` |
| `activeFocusOnTab: true` | it's in the Tab chain |
| Space | holds it down, and the release clicks it |
| `Accessible.role` / `name` / `checkable` / `checked` | `CheckBox` when checkable, else `Button`; the name is `text` |
| `padding` and the four sides | room between the box and the content item |
| `font.*`, `icon.*`, `display` | for your content item to read |

How the slots work: AbstractButton's `background:` fills the whole button,
and its `contentItem:` fills the button less the padding. The button is as big
as the content plus the padding (its `implicitWidth`), at least `minHeight`.
The elements you put into a slot **belong to the component that wrote them**:
they read `chip.checked` through the id, exactly as if they were written
directly inside `TagChip`.

`Name : Base` where `Base` is a control (or any component) is rdil's
*component based on a component*. It is resolved when the file is compiled,
with no second object and no virtual calls:

- The base's properties, signals, functions and slots become yours; declaring
  one the base already has is an error. That's why this chip no longer has
  `required property string text`: `text` is AbstractButton's.
- A value written on your root (`checkable: true`, `padding: 12`) replaces the
  base's value.
- A handler on your root for a signal the base declares (`onToggled: { ... }`)
  runs *after* the base's own handler.
- Both names of the root work: AbstractButton calls its root `control`, yours
  is `chip`.

Now the screen can choose either pattern per chip, and `<=>` (a two-way
binding) combines them:

```dil fragment
Row {
    spacing: 8
    TagChip { text: "work"; checked <=> root.work }                 // both ways
    TagChip { text: "home"; checked: true; onToggled: { root.flips += 1 } }
    TagChip { text: "urgent"; tint: Theme.error; tintInk: Theme.onError }
    TagChip { text: "later"; enabled: false }
}
```

`checked <=> root.work` starts the chip as `root.work` is. A tap that flips
the chip writes `root.work`, and a change of `root.work` from anywhere else
(another chip, Rust, a query) flips the chip. One value, one owner per frame.

> **`Theme.buttonFullRound ? height / 2 : Theme.buttonRadius`** is how the
> chip follows each style's *shape*, not only its colours: a pill in
> material, materialyou and material2 (whose buttons are pills), 8 dp in
> simple, 4 dp in fluent and 12 dp in cupertino. Reading the style's own
> per-control Theme values is the cheap way to make your control feel at home
> in every style. There's more in [part 3](#per-style-differences-in-your-own-components).

### Step 4: composition, the InputChip

An *input chip* (a person in a "to:" field) has a little × that removes it.
The tempting move is to put a second button inside TagChip's `contentItem`,
but that doesn't work: in every button rdil ships, the MouseArea that makes it
a button lies **over** the content, so a press on the × would toggle the chip.
This holds for AbstractButton, Button and the rest; check the order of
elements in `abstract_button.dil`. The answer is *composition*: two controls
side by side in one Item.

```dil fragment
InputChip : Item {
    id: chip

    property string text: ""
    property bool   removable: true
    property alias  checked: body.checked

    signal toggled()
    signal removed()

    width: body.width
    height: body.height

    TagChip {
        id: body
        text: chip.text
        showCheck: false
        rightPadding: chip.removable ? 34 : 12     // room for the x
        onToggled: { chip.toggled() }
    }

    AbstractButton {
        id: close
        visible: chip.removable
        anchors.right: body.right
        anchors.rightMargin: 4
        anchors.verticalCenter: body.verticalCenter
        width: 26
        height: 26
        Accessible.name: dTr("Remove %1").arg(chip.text)
        onClicked: { chip.removed() }

        background: Rectangle {
            radius: 13
            color: close.down ? Dil.alpha(body.ink, 0.24)
                 : close.hovered || close.visualFocus ? Dil.alpha(body.ink, 0.12)
                 : "#00000000"
        }
        contentItem: Text {
            text: "×"
            color: body.ink
            font.pixelSize: 18
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }
    }
}
```

New here:

- **`property alias checked: body.checked`** gives the outside a name for a
  property inside. An alias has no storage of its own: reading it reads
  `body.checked`, and writing it writes straight through. Aliasing `x`, `y`,
  `width` or `height` is read-only, because layout decides those.
- **The × is a separate control** with its own Tab stop and its own name for
  a screen reader ("Remove Ana"). That's the accessible design anyway: two
  actions should be two targets.
- **`dTr("Remove %1").arg(chip.text)`**, not `dTr("Remove {chip.text}")`.
  rdilc warns about the second form, because the translation catalog would need
  the already-formatted text.
- **Signals are re-said, not forwarded.** `onToggled: { chip.toggled() }`
  passes the inner chip's event out under the outer component's name.

When should you base and when should you compose? **Base on a control when
your component is one of it** (a TagChip *is* a button), so it inherits every
behaviour and every property. **Compose when it holds several**: you choose
exactly what the outside sees (`text`, `removable`, `checked`, two signals)
and nothing else leaks.

Using it with a list that the screen owns:

```dil fragment
property list<string> people: ["Ana", "Bruno", "Chen", "Dara"]

Flow {
    width: parent.width
    spacing: 8
    for p[i] in app.people {
        InputChip { text: p; onRemoved: { app.people.removeAt(i) } }
    }
}
```

`for p[i] in list { ... }` repeats one element per row, with `p` the row and
`i` its index. When the list shrinks, the copy for that row is destroyed and
the rest move up.

### Step 5: a list of chips, the TagCloud

The last component takes a whole list of tags and keeps it in step with its
chips, so a screen gets every pick without handling a signal:

```dil fragment
struct Tag {
    name: string
    on: bool
}

TagCloud : Flow {
    id: cloud

    property list<Tag> tags: []
    readonly property int picked: cloud.countPicked()

    function countPicked() -> int {
        let n = 0
        for t in cloud.tags { if t.on { n += 1 } }
        return n
    }

    spacing: 8

    for t[i] in cloud.tags {
        TagChip { text: t.name; checked <=> t.on }
    }
}
```

```dil fragment
// the screen
property list<Tag> tags: [
    { name: "work", on: true }, { name: "home", on: false }, { name: "reading", on: true }
]
TagCloud { id: cloud; width: parent.width; tags <=> app.tags }
Label { text: "{cloud.picked} picked" }
```

- **A `struct` is a value type**, declared at file scope and shared by every
  component in the file (and every file that imports it). In Rust it's a plain
  `struct Tag` with `PartialEq`.
- **`checked <=> t.on` links a chip to its row.** A tap writes
  `cloud.tags[i].on`, so the list changes, and `tags <=> app.tags` carries the
  change to the screen. Everyone who reads either list sees the pick.
- **`readonly property int picked: cloud.countPicked()`** is a *derived*
  property. rdilc works out that `countPicked()` reads `tags`, so `picked` is
  recomputed when (and only when) the list changes.
- Two-way linking a row writes back by the row's index. `for t in ...` and
  `for t[i] in ...` both work (before 2026-10-19 the short form failed with
  `unknown name 'index'`); name the index when you also want to read it.

### States and transitions instead of ternaries

TagChip picks its colours with `?:` and animates them with a `Behavior`. When
a look has several properties that change together, element-style `states` read
better:

```dil
// tools/docs-guides/custom-controls/steps/chip_states.dil
StateChip : AbstractButton {
    id: chip
    checkable: true
    padding: 12
    verticalPadding: 6

    background: Rectangle {
        id: face
        radius: height / 2
        color: Theme.surfaceContainerHigh
        border.width: 1
        border.color: Theme.outline
    }
    contentItem: Text {
        id: words
        text: chip.text
        color: Theme.onSurface
        verticalAlignment: Text.AlignVCenter
    }

    states: [
        State {
            name: "on"
            when: chip.checked
            PropertyChanges { target: face; color: Theme.primary; border.width: 0 }
            PropertyChanges { target: words; color: Theme.onPrimary }
        },
        State {
            name: "off"
            when: !chip.enabled
            PropertyChanges { target: chip; opacity: 0.38 }
        }
    ]
    transitions: [
        Transition { from: "*"; to: "*"; ColorAnimation { duration: 150 } }
    ]
}
```

States are compiled, not interpreted. Each changed property gets one slot, so
leaving a state restores exactly what was there, and state names are checked
at build time. A component has one set of states: if the base you derive from
already has states, adding more is an error. In that case use a `StateGroup`
with an id. See *States as elements* in the [reference](REFERENCE.md#states-as-elements).

**Ternary or state?** Use a ternary plus `Behavior` for one or two properties
following one condition. Use states when a condition changes several elements
at once, or when the transition into a state differs from the one out of it.

### Slots and default children in your own components

AbstractButton's `background:` and `contentItem:` are **slots**, and your own
components can declare them the same way:

```dil fragment
Card : Rectangle {
    id: card
    radius: 12
    color: Theme.surfaceContainer
    height: content

    // A slot: an element given as `header:` takes the place of what the
    // StackLayout holds by default.
    slot header: top
    // What is written inside a Card goes into `body`.
    default property alias content: body.children

    Column {
        width: card.width
        StackLayout {
            id: top
            width: parent.width
            height: 40
            Text { text: "Untitled"; color: Theme.onSurfaceVariant }   // the default header
        }
        Column { id: body; width: parent.width; spacing: 8 }
    }
}

// used as
Card {
    header: Label { text: "Today"; fontSize: Theme.titleFontSize }
    Label { text: "Three tasks" }
    Button { text: "Open" }
}
```

- **`slot <name>: <holder id>`** names a container inside the component (a
  StackLayout is the usual holder, since it sizes its child to itself). An
  instance gives each slot at most one element, and the default children stay,
  unused.
- **`default property alias content: body.children`** says where children
  written inside an instance go. They still belong to the screen that wrote
  them: they read the screen's properties and write them back.

Without a default property, writing children inside an instance is an error.
That's deliberate: a component decides where its children go.

`Button` declares exactly this (`default property alias data:
overlay.children`), which is how [`BadgeToolButton`](#children-inside-a-control)
in part 2 puts a badge over a ToolButton.

### Keyboard and accessibility

Basing a control on AbstractButton gives you Tab, Space and the accessible
role. For components that aren't buttons, here is the toolkit:

```dil
Rating : Row {
    id: rating
    property int value: 0
    property int stars: 5
    signal rated(value: int)

    activeFocusOnTab: true                     // in the Tab chain
    Accessible.role: Accessible.Slider
    Accessible.name: dTr("Rating")
    Accessible.description: "{rating.value} of {rating.stars}"

    Keys.onPressed: {
        if key == Dil.Key_Right && rating.value < rating.stars {
            rating.rated(rating.value + 1)
            accepted = true
        } else if key == Dil.Key_Left && rating.value > 0 {
            rating.rated(rating.value - 1)
            accepted = true
        }
    }

    for s in 0..rating.stars {
        Text {
            text: s < rating.value ? "★" : "☆"
            color: rating.activeFocus ? Theme.primary : Theme.onSurface
            font.pixelSize: 28
            onClicked: { rating.forceActiveFocus(); rating.rated(s + 1) }
        }
    }
}
```

- **`activeFocusOnTab: true`** puts the element in the Tab chain, which
  follows tree order. `forceActiveFocus()` takes focus on a tap, so the
  keyboard picks up where the finger left off.
- **Show focus.** A control reads `activeFocus` (AbstractButton's
  `visualFocus` is the same) and draws a ring or a tint. Without a visible
  focus, keyboard users are lost.
- **`Keys.onPressed`** sees `key`, `modifiers`, `text`, `isAutoRepeat`.
  Set `accepted = true` for what you handle, so the key doesn't travel on to
  the parent. `KeyNavigation.left/right/up/down` moves focus between elements
  without code.
- **`Accessible.*`** feeds TalkBack, Narrator and VoiceOver. It's
  **opt-in per app**: without the `accessibility` feature rdilc leaves
  every `Accessible.*` out and warns once per file:

  ```toml
  # Cargo.toml
  [features]
  default = ["accessibility"]
  accessibility = ["rdil/accessibility"]
  ```

  `Accessible.role` must be the whole value when written as a literal
  (`Accessible.role: Accessible.Slider`). Inside a ternary, use plain strings,
  as the controls do: `Accessible.role: checkable ? "CheckBox" : "Button"`.
  See the reference's [Accessible](REFERENCE.md#accessible) and
  [Keyboard and focus](REFERENCE.md#keyboard-and-focus).

### Your component from Rust

Every component is a Rust type in the module of its `.dil` file (`crate::tag_chip`). Its
native bodies reach it through `self` (properties by `x()` / `set_x()`), and an instance
with an id through `self.<id>_with(..)`:

```dil
struct Tag { name: string, on: bool }

TagCloud : Flow {
    property list<Tag> tags
    property int picked: -1
}

TagScreen : Column {
    id: page
    property list<Tag> tags

    TagCloud { id: cloud; tags: page.tags }

    // the tags from storage, once: a setter is set_<name>, a getter the .dil's name
    Component.onCompleted: native {
        self.set_tags(vec![Tag { name: "work".into(), on: true }, Tag { name: "home".into(), on: false }]);
    }

    // read what the user did, on the instance whose id is `cloud`
    function lastPicked() -> int native {
        self.cloud_with(|k, _cx, _c| k.picked()).unwrap_or(-1) // None: the instance is gone
    }
}
```

rdilc writes `struct Tag { pub name: String, pub on: bool }` in the file's module, and
`cloud_with` reaches the instance whose id is `cloud` with its own native view. Rust hears
an instance's signal through a native handler on it:

```dil fragment
InputChip { onRemoved: native { crate::people::drop_one(self.cx()); } }
```

A required property has to be set in the .dil wherever the component
is used. A Rust setter doesn't count, because it runs after construction.

### API design rules of thumb

These come from the controls rdil ships, which follow them throughout:

1. **Default every colour and size to the Theme**, as
   `property color tint: Theme.primary`. A screen can override one instance,
   and everything else keeps following the style and dark mode.
2. **Offer the state as a property and the event as a signal**:
   `checked` + `toggled()`, `value` + `moved()`. Then a screen can bind
   (`checked: model.on`), link (`checked <=> model.on`) or listen
   (`onToggled`), whichever fits.
3. **Use the usual names** where a common control has the same idea (`checked`,
   `highlighted`, `flat`, `text`, `icon.source`). People port screens, and
   rdilc takes those spellings.
4. **Mark what's computed `readonly`.** Otherwise a screen can set it and
   silently cut the binding.
5. **Keep behaviour and artwork apart.** TagChip draws inline because it's
   small. The shipped controls put their artwork in small separate components
   (`ButtonBackground`), so a style can redraw them. Do the same if your
   control will be restyled ([part 4](#part-4-a-mini-style-inside-your-app)).
6. **Write the comment at the top**: what it is, a two-line example, its
   states. Every file in `controls/common/` starts that way, and it's what
   the next person reads.
7. **No `dil_` prefix.** Every name an app declares that starts with `dil_`
   (property, id, type, global) is refused, because that prefix belongs to
   rdilc. The shipped controls use it for their internals, and you shouldn't
   read those from a screen.

---

## Part 2: Customising the shipped controls

The "Buttons" page of the sample ([`ui/buttons.dil`](../samples/customstyleguide/ui/buttons.dil))
climbs the first three rungs of the ladder:

![Buttons page: properties, slots, components based on Button](images/custom-controls/buttons-material.png)

### How a shipped control is put together

```
dil/controls/common/button.dil              dil/controls/<style>/button_background.dil
+--------------------------------------+    +-------------------------------------+
| Button : ButtonBase                  |    | ButtonBackground : Rectangle        |
|   behaviour: press, hold, Space,     |    |   draws: fill, corners, rim,        |
|   autoRepeat, checkable, group       |    |   progress, the StateLayer          |
|   state: pressed, down, hovered,     |    |   (ripple or veil, focus)           |
|   visualFocus, checked               |    +-------------------------------------+
|   colours/sizes: properties that     |              ^ fill, ink, cornerRadius,
|   default to Theme.*                 |              | pressed, hovered, focused ...
|   slot background --> [holder]-------+--------------+
|   slot contentItem --> [IconLabel]   |
|   default children --> [overlay]     |    dil/controls/<style>/theme.dil
+--------------------------------------+    global Theme { colours, sizes, type }
```

The control's file decides *what* is drawn (`shownBackground` is the
background when enabled, `disabledBackground` otherwise) and hands the
decision to the style's artwork through plain properties. The style decides
*how* it looks. This split is what each rung of the ladder hooks into.

### Rung 1: a property

Every colour and size a control draws with is a property that defaults to a
Theme value. Give it a value and that one control changes:

```dil
Row {
    spacing: 8
    Button { text: "Plain" }
    Button { text: "Green"; background: "#2e7d32"; textColor: "#ffffff" }
    Button { text: "Square"; cornerRadius: 4 }
    Button { text: "Big"; fontSize: 18; contentPadding: 14 }
}
```

To find what you can set, open the control's file, `controls/common/button.dil`,
and read the section headed `what a style sets, and a screen may`. For Button
that's `background`, `textColor`, `disabledBackground`, `disabledTextColor`,
`outline`, `outlineWidth`, `cornerRadius`, `contentPadding`, `fontSize`, plus
`Material.background` / `Material.foreground`, `font.*`, `padding`,
the four insets and `icon.*`. The [controls guide](controls/02-buttons.md)
lists them for every control.

A value given at the use site **replaces the binding**. `background: "#2e7d32"`
stays green when the button is checked or highlighted, because the
`checked ? ... : highlighted ? ...` logic that chose the colour was the
binding you replaced. To keep that logic, bind your own condition:

```dil
Button {
    id: b
    text: "Save"
    background: b.down ? Dil.darker("#2e7d32", 1.2) : "#2e7d32"
}
```

`background` given a *colour* is Button's colour property. Given an
*element* it's the slot (rung 2). rdilc tells them apart by what you write.

### Rung 2: a slot

`background:` and `contentItem:` take an element, which is drawn instead of
the style's art and label:

```dil fragment
Button {
    id: own
    text: "Own art"
    background: Rectangle {
        radius: 4
        color: own.down ? "#333333" : "#555555"
        border.width: own.visualFocus ? 2 : 0
        border.color: "#ffffff"
    }
    contentItem: Text {
        text: own.text.toUpperCase()
        color: "#ffffff"
        font.pixelSize: 13
        font.weight: 600
        verticalAlignment: Text.AlignVCenter
    }
}
```

Your element replaces *all* of the style's drawing for that slot: the state
layer, the ripple and the focus ring go too. That's why the example draws its
own pressed colour and focus rim. If you only want a different colour, stay on
rung 1.

The checkable controls lay out their `contentItem` the usual way: it spans
the box less the padding, with the indicator over its leading edge. A
replacement leaves room for the indicator itself:

```dil fragment
CheckBox {
    id: star
    text: "Starred"
    contentItem: Text {
        leftPadding: star.mirrored ? 0 : star.indicator.width + star.spacing
        rightPadding: star.mirrored ? star.indicator.width + star.spacing : 0
        text: star.checked ? "★ " + star.text : "☆ " + star.text
        color: Theme.onSurface
        font.pixelSize: Theme.fontSize
        verticalAlignment: Text.AlignVCenter
    }
}
```

### Rung 3: a component based on a control

When the same customisation appears more than twice, give it a name:

```dil
// A button for what cannot be undone.
DangerButton : Button {
    id: control
    highlighted: true
    background: control.down ? Dil.darker(Theme.error, 1.2) : Theme.error
    textColor: Theme.onError
}

// A button whose artwork is the app's own: a gradient pill that sinks a
// little under the finger. Based on AbstractButton (see the warning below).
GradientButton : AbstractButton {
    id: control

    property color from: "#7a5af0"
    property color to: "#2bd6c0"

    horizontalPadding: 24
    verticalPadding: 10
    minHeight: 40
    font.pixelSize: Theme.buttonFontSize

    contentItem: Text {
        text: control.text
        color: "#ffffff"
        opacity: control.enabled ? 1 : 0.6
        font.pixelSize: control.font.pixelSize
        font.weight: 500
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
    }
    background: Rectangle {
        radius: height / 2
        scale: control.down ? 0.97 : 1
        opacity: control.enabled ? 1 : 0.38
        gradient: Gradient {
            angle: 90
            GradientStop { position: 0; color: control.from }
            GradientStop { position: 1; color: control.to }
        }
        border.width: control.visualFocus ? 2 : 0
        border.color: Theme.onSurface
        Behavior on scale { NumberAnimation { duration: 90 } }
    }
}
```

```dil fragment
DangerButton { text: "Delete"; onClicked: { confirm.open() } }
GradientButton { text: "Save {page.saves}"; onClicked: { page.saves += 1 } }
GradientButton { text: "Off"; enabled: false; from: "#555"; to: "#999" }
```

DangerButton is still a full Button: `onClicked`, `enabled`, `icon.source`,
`checkable`, keyboard focus. A screen can still override what you set:
`DangerButton { background: "#880000" }` wins over your binding, because
it's a use-site value.

> **Fixed 2026-10-19:** a `background:` *element* on the root of a
> component based on `Button` is drawn, as it is on a Button instance. Before
> that fix DIL's `fill_slot` (`dil/compiler/dil_inherit.cpp`) put the element after
> Button's hidden default art in its StackLayout holder, which kept showing
> the art; the element now goes first. Basing an art-replacing component on
> **AbstractButton**, as GradientButton does above, is still the choice when
> you draw the label yourself too. The old repro is
> DIL's `tools/docs-guides/custom-controls/steps/derived_slot_bug.dil`.

A component based on a component based on a control works too, to any depth
(`ConfirmDangerButton : DangerButton { ... }`). Handlers you write on the root
for a base signal run after the base's own, even when the base's returns early,
and either may be native Rust. `Component.onDestruction` is the exception to the
order: yours runs first, then the base's. The reference's "A handler on the root" has
the rules for `onBackPressed`, `onClosing` and `Keys`.

### Children inside a control

Button has a `default property alias` (`data: overlay.children`). Anything
you write inside a Button is drawn over its art and label, the size of the
button. Anchor it where you want it:

```dil fragment
// A ToolButton with a count over its corner.
BadgeToolButton : ToolButton {
    id: control
    property int count: 0

    Rectangle {
        visible: control.count > 0
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: 4
        anchors.rightMargin: 2
        width: Math.max(18, badgeText.implicitWidth + 8)
        height: 18
        radius: 9
        color: Theme.error
        Text {
            id: badgeText
            anchors.centerIn: parent
            text: control.count > 99 ? "99+" : "{control.count}"
            color: Theme.onError
            font.pixelSize: 11
            font.weight: 600
        }
    }
}

BadgeToolButton { icon.source: "icons/history.svg"; count: page.inbox }
```

`ToolButton : Button`, so it inherits the default children. A ToolButton's
`icon.source` names an SVG that must be compiled into the app, so the sample
lists its icons folder with `icons = ["ui/icons"]` in `[package.metadata.rdil]`.

### Rung 3 and a half: replacing a control outright

If you declare a component whose name is a shipped control's, **yours wins**
and the shipped one is left out of the build entirely. Your component is then
what every `Button { }` in the app means:

```dil fragment
// ui/button.dil -- this app's Button. The shipped one is no longer built.
Button : AbstractButton {
    id: control
    ...
}
```

The build matches on file names: your `button.dil` (Button in the file name's CamelCase)
is compiled in place of the shipped `button.dil`, wherever the controls ask for it, and
the shipped file is not compiled. (DIL's build matches on the declared name, and its
generated headers need the same file name anyway: name the file as the shipped one is.)
Two rules follow:

- **Keep the API of the one you replace** if anything else uses it. Other
  shipped controls are built on Button (`ToolButton`, `RoundButton`,
  `DelayButton` and `MenuBarItem` are each `: Button`; the SpinBox's and the
  dialogs' buttons are Buttons). If your Button lacks a property they set,
  they fail to compile.
- The desktop preview builds an app that replaces a shipped control, and draws its own
  panel with your replacement too (see [the preview in part 4](#the-preview-and-replaced-parts)).
- Replacing a control is rarely the right rung. To change how Buttons *look*
  everywhere, replace the style's `ButtonBackground` instead
  ([part 4](#part-4-a-mini-style-inside-your-app)) and keep the behaviour,
  with its years of edge cases.

---

## Part 3: Theming

The "Theme" page ([`ui/theme_page.dil`](../samples/customstyleguide/ui/theme_page.dil))
shows the palette roles, a dark switch, an accent picker and a card drawn
from the app's own tokens:

| light | dark |
|---|---|
| ![Theme page in light mode](images/custom-controls/theme-light.png) | ![Theme page in dark mode, purple accent](images/custom-controls/theme-dark.png) |

### The Theme global

Each style declares one `global Theme` in `controls/<style>/theme.dil`. A
screen reads it without importing anything. It holds four kinds of thing:

| kind | examples | |
|---|---|---|
| **settings** (plain values) | `dark`, `followSystemDark`, `desktopScale`, `accentLight`/`accentDark` (some styles), `primaryColor`+`customPrimary`, `accentColor`+`customAccent` | assign them: `Theme.dark = true`, or from Rust `crate::theme::Theme::set_dark(cx, true)` |
| **palette roles** (computed) | Material 3's `primary`, `onPrimary`, `primaryContainer`, `surface`, `surfaceContainerHigh`, `outline`, `error` ... and `window`, `text`, `button`, `highlight`, `link`, `mid` ... | read them; they recompute from the settings |
| **sizes and type** | `spacing`, `padding`, `radius`, `touchTarget`, `fontSize`, `labelFontSize`, `titleFontSize` ... | read them, to line your components up with the controls |
| **per-control defaults** | `buttonColor`, `buttonRadius`, `buttonFullRound`, `switchWidth`, `indicatorSize`, `pressedOpacity` ... | what each control's properties default to |

A global property bound to others has **no setter**. That's how you can tell a
setting from a role: rdilc refuses an assignment to a computed one with
`'Theme.accentLight' is computed from other global properties, so it cannot
be assigned`. The [Theme reference](controls/theme-reference.md) lists
every property with its value in each style.

A component reads a global property by comparing a version counter once a
frame, and only the bindings that read a property that changed are recomputed.
So switching `Theme.dark` recolours every control and every component of yours
**in the same frame**, at the cost of one comparison per Theme property you
actually read.

### Dark mode

```dil
Switch {
    text: "Dark"
    checked: Theme.dark
    onToggled: { Theme.dark = checked }
}
```

Each style starts out differently:

| style | starts | follows the system |
|---|---|---|
| `material`, `material2` | light | no |
| `simple` | dark | no |
| `fluent`, `cupertino`, `materialyou`, `neu` | the system's | yes: `Theme.followSystemDark` is true and the root ApplicationWindow keeps `Theme.dark = Screen.darkMode` |

To follow the system in any style, put `Material.theme: Material.System` on
the root `ApplicationWindow`. To pin a mode, use `Material.Light` /
`Material.Dark`, or set `Theme.followSystemDark = false` and assign
`Theme.dark` yourself. If the app's root isn't an ApplicationWindow, nobody
keeps `Theme.dark` in step, so read `Screen.darkMode` and set it from a
watcher.

### Your brand colour

This is the one place where the styles really differ. Each one takes its accent
from a different setting:

| style | controls are coloured by | set it with |
|---|---|---|
| `material`, `simple` | `accent` = `accentColor` when `customAccent`, else `primary` (= `dark ? accentDark : accentLight`, or `primaryColor` when `customPrimary`) | `Material.accent` on the window (the controls), `Material.primary` (the tonal button's text, page dots; the accent too while no accent is set), or `Theme.accentLight` / `accentDark` |
| `material2` | `primary` = `accentColor` (material2's accent) | `Material.accent` on the window; `accentLight`/`accentDark` follow `accentColor` and can't be assigned |
| `fluent` | `accentFill`, shaded from `accentBase`: `accentColor` when `customAccent`, else the Windows accent | `Material.accent` or `Material.primary` on the window; `accentLight`/`accentDark` are computed shades and can't be assigned |
| `cupertino` | `tint`: `accentColor` when `customAccent`, else `systemBlue` | `Material.accent`/`primary` on the window, or `Theme.accentLight`/`accentDark` |
| `materialyou` | a whole scheme made from `seed`: `seedColor`, else `Material.primary`/`accent`, else the wallpaper | `Theme.seedColor`, or `Material.primary`/`accent` on the window; `accentLight`/`accentDark` are computed |
| `neu` | `accent` = `accentColor` when `customAccent`, else `primary` (= `dark ? accentDark : accentLight`, or `primaryColor` when `customPrimary`), as material; everything else is worked out from the surface | `Material.accent` / `Material.primary` on the window, or `Theme.accentLight` / `accentDark`; `Theme.surfaceLight` / `surfaceDark` for the surface itself |

Every style follows the Material controls' split. `Material.accent` is
what the controls are drawn in: highlighted buttons, check boxes, radio
buttons, switches, sliders, the dial, progress and busy indicators, the text
field's focus line, cursor and selection, the tab underline and the selected
tab's text, `highlight` and `link`. `Material.primary` is the primary colour: what
`material2` paints tool bars in, and in material and simple the few roles
draws in neither (the tonal button's text, the current page dot, a pressed
split handle). The accent falls back to the primary, so an app that sets only
`Material.primary` gets it everywhere, as before.

A **brand colour** that should reach everything in every style is therefore
written as both, which is what the sample does:

```dil fragment
// samples/customstyleguide/ui/main.dil
ApplicationWindow {
    anchors.fill: parent

    // The accent colours the controls in every style; the primary is the
    // tool bar (material2) and the tonal button's text (material, simple);
    // materialyou makes its scheme from either. One brand colour: both.
    Material.primary: Brand.seed
    Material.accent: Brand.seed
    ...
}
```

The window holds `Material.primary` and `Material.accent` as properties with
change handlers that write `Theme.primaryColor`/`customPrimary` and
`Theme.accentColor`/`customAccent`, so a *binding* works: when `Brand.seed`
changes (the user picks another accent, or the mode flips) the window writes
the Theme again. Writing only `Material.accent` recolours the controls and
leaves the primary roles at the style's own colour; the text on an
accent fill (`Theme.onAccent`) is then black or white, whichever reads on it.

What a brand colour reaches depends on the style. In material and simple the
accent reaches the controls (filled buttons, switches, sliders, check boxes,
the tab underline) and the primary the rest, but the *container* roles (`primaryContainer`,
`secondaryContainer`, which the tonal Button is filled with) are the style's
fixed baseline colours. The Theme page screenshot above shows this: a teal
`primary` next to lilac containers. For a whole palette made from your
colour, build in `materialyou`, which makes every role from the seed.

The *ink on* your colour follows it too. What is drawn on the accent -- the
label of a filled Button, the switch thumb, a check box's tick -- reads
`Theme.onAccent`, which is the style's `onPrimary` until an app sets
`Material.accent`, and then black or white, whichever reads on that colour.
The dark screenshot above shows white on teal. (Until 2026-10-19 it stayed the
style's deep purple, meant for a lilac primary.) The *primary*'s ink,
`onPrimary`, is still the style's: in material, simple and cupertino a single-
style app can set it with `Theme.onAccentLight` / `Theme.onAccentDark` (plain
settings there):

```dil
Component.onCompleted: { Theme.onAccentDark = "#00201c" }
```

That line doesn't compile in fluent, materialyou or material2 (computed
there), which is why the multi-style sample leaves it out.

If the app is built in one style only, set the style's own knobs instead. They
give you more control, such as a separate light and dark accent in material:

```dil
Component.onCompleted: {       // material / simple / cupertino only
    Theme.accentLight = "#00796b"
    Theme.accentDark  = "#4db6ac"
    Theme.onAccentLight = "#ffffff"
    Theme.onAccentDark  = "#00201c"
}
```

or for materialyou, `Theme.seedColor = "#00796b"`, `Theme.variant = "vibrant"`,
`Theme.contrastLevel = 0.5`.

### Tokens of your own: a Brand global

You **can't declare your own `global Theme`** while you use the controls.
The controls read the style's, and rdilc says `'Theme' is already declared`.
What's your app's (its brand colours, the corner of its cards, the gap
between sections) goes in a global with your own name:

```dil
// samples/customstyleguide/ui/brand.dil
global Brand {
    // The brand's colour, one for each mode: what the accent is set to.
    property color seedLight: "#00796b"
    property color seedDark:  "#4db6ac"
    property color onSeedLight: "#ffffff"
    property color onSeedDark:  "#00201c"

    // Derived: worked out again whenever Theme.dark or a seed changes.
    property color seed:   Theme.dark ? seedDark : seedLight
    property color onSeed: Theme.dark ? onSeedDark : onSeedLight
    property color card:   Theme.dark ? "#1f2a28" : "#e8f3f1"
    property color cardInk: Theme.dark ? "#dcefeb" : "#123a34"

    property real cardRadius: 16
    property real gap: 12
}
```

```dil fragment
import "brand.dil"

BrandCard : Rectangle {
    id: card
    property string title: ""
    property string body: ""
    radius: Brand.cardRadius
    color: Brand.card
    height: content
    Column {
        x: 16
        width: card.width - 32
        topPadding: 14
        bottomPadding: 14
        spacing: 6
        Text { text: card.title; color: Brand.cardInk; font.pixelSize: 16; font.weight: 600 }
        Text { width: parent.width; text: card.body; color: Brand.cardInk
               wrapMode: Text.WordWrap; font.pixelSize: 13 }
    }
}
```

The rules for globals that matter here:

- **A global's property is a constant or bound to other globals' properties.**
  `seed` is bound to `Theme.dark` and `seedLight`/`seedDark`, so it follows
  both, and a bound property has no setter.
- **Plain ones are settable** from a handler (`Brand.seedLight = "#6750a4"`)
  or from Rust (`crate::brand::Brand::set_seed_light(cx, ..)`). The sample's accent picker
  writes `Brand.seedLight`/`seedDark`. `Brand.seed` recomputes, the
  window's `Material.*` binding sees it, the Theme recolours, and so do all
  the controls and the BrandCard, in one frame.
- **A global's functions must be `native`** (Rust). A global is a bridge to a
  Rust service, not a place for rdil logic, so put helpers like "apply the
  brand" in a component.
- **Every file that reads `Brand` imports `brand.dil`.** Unlike `Theme`, an
  app's global isn't found without an import.

### `Material.*` attached properties

`Material.theme`, `Material.primary`, `Material.accent`,
`Material.foreground`, `Material.background` and `Material.elevation` are
accepted on any element, in every style. rdilc works them out **at compile
time, in the file that writes them**: a write passes down to the elements
beneath it in that file, and a read gives the nearest write above. On the root
ApplicationWindow the write becomes the Theme's own, which reaches every
control. Elsewhere it only touches the controls written below it in that file:

```dil
Pane {
    Material.background: "#202020"
    Material.foreground: "#ffffff"
    Label { text: "white on near-black" }
}
```

`Material.hintTextColor`, `dividerColor`, `secondaryTextColor` and friends read
as the Theme properties of the same names, which every style lays on its own
roles. So a screen written for `material2` builds in any style.

### Per-style differences in your own components

There are three tools, cheapest first:

1. **Read the style's per-control Theme values.** TagChip's corner is
   `Theme.buttonFullRound ? height / 2 : Theme.buttonRadius`, so it's a pill
   wherever buttons are. `Theme.buttonHeight`, `Theme.touchTarget`,
   `Theme.indicatorSize`, `Theme.pressedOpacity`/`hoveredOpacity` work the
   same way.
2. **Read a property only some styles have**, for an app built in one style.
   fluent's WinUI tokens (`controlFill`, `accentText`, `cardFill`,
   `controlRadius`, ...), cupertino's UIKit colours (`tint`, `label`,
   `systemFill`, ...), materialyou's whole M3 role set and `Theme.m3("name")`.
   Those names exist only in that style, so a screen that reads them builds only
   there.
3. **Make the variants the build's business.** `samples/calculatortheme` and
   this sample build one project per style (`variants = ["${DIL_STYLES}"]` in
   `[package.metadata.rdil]`, then `rdilc::build::variant()` as the style in `build.rs`).
   `build.rs` can list different `.dil` files per variant, which is how part 4 adds the brand
   art. One catch: an `import` names a single file, so swap whole components
   or globals by listing a different file under the *same component name*,
   not by importing a different one.

To compare the Theme of every style, run
`python tools/docs-guides/custom-controls/theme_parity.py` in DIL's repository. It prints which
settings each style declares as plain (assignable) or computed, and every
property that isn't in all six. At the time of writing material and simple have
315 properties, and the others add their own on top (fluent 367, materialyou
371). No base property is missing anywhere; `accentLight`/`accentDark`/`onAccentLight`/`onAccentDark` are
computed (read-only) in fluent, materialyou and material2.

### Fonts

A theme's type is sizes, which the Theme declares (`fontSize`, `titleFontSize`,
...), plus a face. Bundle the face with `FONTS` and name it:

```toml
# Cargo.toml
[package.metadata.rdil]
fonts = ["ui/fonts/Inter.ttf"]
```

```dil
Label { text: "Brand face"; font.family: "Inter" }
```

`rdil_render::font::set_app_font()` from Rust changes the face of every `Text` in your
own files. A face whose file name isn't its family is listed as
`file=family`. See *Fonts, wrapping and elision* in the reference.

An icon font drawn by DirectWrite on Windows can come out with uneven strokes,
some lines one pixel thick and others two, when the font has no hinting (Segoe
Fluent Icons has none). The `glyph_smoothing_unhinted` feature smooths such
faces both ways; see *Glyph smoothing* in the same reference section.

---

## Part 4: A mini-style inside your app

Rungs 1–3 change one control at a time. The Theme changes colours and sizes
everywhere, but not *shapes*. To give every Button a different silhouette, or
every Switch a different thumb, without touching behaviour, redraw a **style
part**.

The "Controls" page ([`ui/controls_page.dil`](../samples/customstyleguide/ui/controls_page.dil))
is just the stock controls. Here it is in three of the shipped styles:

| material | fluent | cupertino |
|---|---|---|
| ![Controls page, material](images/custom-controls/controls-material.png) | ![Controls page, fluent](images/custom-controls/controls-fluent.png) | ![Controls page, cupertino](images/custom-controls/controls-cupertino.png) |

And here it is in the sample's `brand` variant: the simple style (dark by
default) with four of its parts redrawn by the app. The buttons have a lip
they sink onto, the switch is squared, and the check box is round. The chips
page next to it shows TagChip following simple's 8 dp button corner instead
of material's pill. These were taken from the Windows build (the preview draws the same;
see [the preview](#the-preview-and-replaced-parts) below):

| brand: controls | brand: chips |
|---|---|
| ![Controls page, brand mini-style](images/custom-controls/controls-brand.png) | ![Chips page, brand mini-style](images/custom-controls/chips-brand.png) |

### The parts

A style folder holds the Theme plus small art components that the controls in
`common/` draw with. Every style has these:

| part | drawn by | what it draws |
|---|---|---|
| `StateLayer` | almost every part below | hover/press/focus feedback: Material's ripple, Simple's veil, WinUI's fill change |
| `ButtonBackground` | Button, ToolButton, RoundButton, DelayButton, TabButton, the SpinBox buttons | a button's fill, corners, rim, DelayButton progress |
| `CheckIndicator` | CheckBox, CheckDelegate, MenuItem (checkable) | the box and tick |
| `RadioIndicator` | RadioButton | the ring and dot |
| `SwitchIndicator` | Switch | the track and thumb |
| `SliderGroove` | Slider | the track, fill, ticks and handle |
| `RangeGroove` | RangeSlider | two handles on one track |
| `TextFieldBox` | TextField, TextArea, SpinBox, ComboBox | the field's box, line or outline, the floating-label gap |
| `DelegateBackground` | ItemDelegate, CheckDelegate, SwipeDelegate, MenuItem, ComboBox rows | a list row's fill and highlight |
| `PopupBackground` | Popup, Menu, Dialog, Drawer, ComboBox list, ToolTip | the card a popup sits on, with its shadow |
| `FrameBackground` | Frame, GroupBox | the frame's fill and rim; in `common/`, redrawn by neu as a raised slab |
| `SegmentBackground` | SegmentedButton | the row's fill and the chosen segment's; in `common/`, redrawn by neu |
| `TumblerBackground` | Tumbler | what is behind the rows, and the keyboard's focus mark; in `common/`, redrawn by neu |
| `DialFace` | Dial | the track, the fill up to the value and the needle; in `common/`, redrawn by neu |
| `Theme` | everything | the global |

Some styles replace more of `common/`: `FocusRing` (fluent, cupertino,
materialyou), `BusySpinner` and `ProgressTrack` (materialyou),
`ElevationShadow`, `PaneBackground` and `ToolBarBackground` (material2). A
file in the style folder wins over the `common/` file of the same name.

**The contract is the property list.** A control sets every property its part
declares (`button.dil` hands `ButtonBackground` fill, ink, cornerRadius,
outline, outlineWidth, flat, highlighted, pressed, hovered, focused, active,
pressX, pressY, progress, delayBar, checked, elevation), so a replacement must
declare **all of them**, with the same names and types, even the ones it
doesn't draw. Copy the property block from the style you're starting from.

### Replacing a part from the app

The same rule that lets you replace `Button` works for a part: declare
`ButtonBackground : ...` in one of your app's `.dil` files and the style's file
is left out. Every control that draws a ButtonBackground draws yours. The
sample's brand parts live in `ui/brand/`:

```dil fragment
// samples/customstyleguide/ui/brand/state_layer.dil
// The same properties as the style's own StateLayer; what it draws is the app's:
// a stronger veil, and a focus ring of the brand colour just outside the control.

import "../brand.dil"

StateLayer : Item {
    id: layer

    property color ink: Theme.onSurface
    property real  cornerRadius: 0
    property bool  pressed: false
    property bool  hovered: false
    property bool  focused: false
    property bool  active: true
    property real  pressX: 0
    property real  pressY: 0

    Rectangle {
        anchors.fill: parent
        radius: layer.cornerRadius
        color: !layer.active ? "#00000000"
             : layer.pressed ? Dil.alpha(layer.ink, 0.22)
             : layer.hovered ? Dil.alpha(layer.ink, 0.10)
             : "#00000000"
    }

    Rectangle {
        visible: layer.focused && layer.active
        anchors.fill: parent
        anchors.margins: -3
        radius: layer.cornerRadius + 3
        color: "#00000000"
        border.width: 2
        border.color: Brand.seed
    }
}
```

```dil fragment
// samples/customstyleguide/ui/brand/button_background.dil
// A soft key with a darker lip along its foot that the key sinks onto while pressed.

import "state_layer.dil"

ButtonBackground : Item {
    id: art

    // Every property the style's ButtonBackground declares: Button sets them all.
    property color fill: "#00000000"
    property color ink: "#ffffff"
    property real  cornerRadius: 8
    property color outline: "#00000000"
    property real  outlineWidth: 0
    property bool  flat: false
    property bool  highlighted: false
    property bool  pressed: false
    property bool  hovered: false
    property bool  focused: false
    property bool  active: true
    property real  pressX: 0
    property real  pressY: 0
    property real  progress: 0
    property bool  delayBar: false
    property bool  checked: false
    property real  elevation: 0

    // How tall the lip is: none on a flat button, none while pressed.
    readonly property real lip: art.flat || !art.active ? 0 : (art.pressed ? 1 : 3)

    Rectangle {                          // the lip: the key's colour, darker
        visible: art.lip > 0
        anchors.fill: parent
        radius: art.cornerRadius
        color: Dil.darker(art.fill, 1.35)
    }

    Rectangle {                          // the face, lifted by the lip
        id: face
        anchors.fill: parent
        anchors.topMargin: 3 - art.lip
        anchors.bottomMargin: art.lip
        radius: art.cornerRadius
        color: art.fill
        border.width: art.outlineWidth
        border.color: art.outline
        Behavior on anchors.bottomMargin { NumberAnimation { duration: 60 } }

        Rectangle {                      // a DelayButton's progress
            visible: art.progress > 0
            width: face.width * art.progress
            height: face.height
            radius: art.cornerRadius
            color: Dil.alpha(art.ink, 0.24)
        }

        StateLayer {
            anchors.fill: parent
            ink: art.ink
            cornerRadius: art.cornerRadius
            pressed: art.pressed
            hovered: art.hovered
            focused: art.focused
            active: art.active
            pressX: art.pressX
            pressY: art.pressY
        }
    }
}
```

`SwitchIndicator` (a squared track and thumb in the brand colour) and
`CheckIndicator` (a round box) follow the same pattern. See
[`ui/brand/`](../samples/customstyleguide/ui/brand). Points worth copying:

- **`import "state_layer.dil"`** inside `ui/brand/` finds the app's own
  StateLayer, in the same folder. The shipped controls that import nothing
  find yours as well, because the shipped one is no longer in the build.
- **Keep the outer size the style asks for.** SwitchIndicator is
  `Theme.switchWidth` × `Theme.switchHeight` and CheckIndicator is
  `Theme.indicatorSize`. The controls lay out their labels against those
  numbers, so draw inside them. To change a size, it has to change in the
  Theme, which you can't redeclare, so pick a base style whose metrics suit you.
- **Read the colours the control hands in** (`fill`, `ink`) rather than the
  Theme where you can. That way a screen's `Button { background: "#2e7d32" }`
  still works on top of your art.
- **Draw your own focus.** In the base styles, focus is drawn by the state
  layer or a FocusRing. If you replace those, make sure `focused` still shows.

### Wiring it as a build variant

The parts are only listed for the `brand` variant, so the same project builds
plain styles too:

```toml
# samples/customstyleguide/Cargo.toml: every style, and the brand
[package.metadata.rdil]
variants = ["${DIL_STYLES}", "brand"]
```

```rust
// samples/customstyleguide/build.rs
let mut files = vec!["ui/main.dil", "ui/brand.dil", "ui/tag_chip.dil" /* , ... */];
let style = match rdilc::build::variant().as_deref() {
    Some("brand") => {
        // the base: Theme and the parts not replaced
        files.extend(["ui/brand/state_layer.dil", "ui/brand/button_background.dil", "ui/brand/switch_indicator.dil", "ui/brand/check_indicator.dil"]);
        "simple".to_string()
    }
    Some(v) => v.to_string(),
    None => "material".to_string(),
};
rdilc::build::app(&files, &rdilc::build::Options { style, accessibility: true, ..Default::default() });
```

```powershell
.\build.ps1 samples\customstyleguide -Variant brand                      # Android
.\build.ps1 samples\customstyleguide -Variant brand -Platform windows    # Windows
```

An app with one look just lists its parts unconditionally.

#### The preview and replaced parts

The preview builds an app that replaces a control or a style part like any
other: `.\tools\preview.ps1 -App samples\customstyleguide -Style simple -Files ...` with the
brand's files listed. Unlike DIL's, rdil's preview compiles its own side panel together
with the app, so the panel is drawn with the app's replaced parts too.

A Windows build shows the same variant as a desktop app:

```powershell
.\build.ps1 samples\customstyleguide -Variant brand -Platform windows
.\out\customstyleguide-brand-win64\customstyleguide-brand.exe --click 875,22 --shot brand.bmp --shot-frames 40
```

(`--click x,y` presses there in window pixels a few frames in, here the
Controls tab, and `--shot` writes the window after `--shot-frames` frames.)

### What a mini-style can't do

- **Redeclare `Theme`.** Every colour your parts don't hand in yourself
  comes from the base style's Theme. Settings (`dark`, the accent) can be
  changed, and computed roles can't. Pick the base style whose palette is
  closest, set its accent, and draw the rest from a `Brand` global.
- **Change a part for one control only.** A part is replaced everywhere it's
  used, so your ButtonBackground is also the ToolButton's, the TabButton's
  and the dialog buttons'. Branch on the properties it's given
  (`flat`, `highlighted`) or customise one control at rung 2.
- **Change behaviour.** Parts only draw. Timing, gestures and keys belong to
  the control in `common/`.

When those limits bite, you've outgrown a mini-style: write a style.

---

## Part 5: A new style for rdil

A style is a folder in `controls` and one word in the build. Nothing in
rdilc or the runtime knows the shipped styles by name: `rdilc --style <name>`
just searches `controls/<name>/` before `controls/common/`. The
shipped styles are worked examples: **simple** is the smallest (eleven files,
489-line Theme), **cupertino** and **fluent** were each built in a day from it.

### 1. The folder

```
dil/controls/brand/
    theme.dil                 global Theme -- start from simple/theme.dil
    state_layer.dil           StateLayer
    button_background.dil     ButtonBackground
    check_indicator.dil       CheckIndicator
    radio_indicator.dil       RadioIndicator
    switch_indicator.dil      SwitchIndicator
    slider_groove.dil         SliderGroove
    range_groove.dil          RangeGroove
    text_field_box.dil        TextFieldBox
    delegate_background.dil   DelegateBackground
    popup_background.dil      PopupBackground
    focus_ring.dil            (optional) FocusRing
    ...                       (optional) any common/ file to override wholesale
```

Copy `controls/simple/` and change it piece by piece. Each part keeps its
property list (the contract), and only the drawing inside changes.

A style that is another one with a few parts changed need not copy it: a
`base.txt` in its folder naming the other style (one word, `material2`) has
every file the folder lacks taken from that style, before `common/`. The
folder then holds its `theme.dil` and only the parts it draws differently --
**materialp** is material2 with a Theme and a switch of its own.

### 2. The Theme: keep every property

The Theme is the style's biggest file and its one hard rule: **declare every
property the base styles declare**, so a screen that reads `Theme.x` builds in
your style too. The shared base is the 315 properties of `simple/theme.dil`
(material has the same set). Run
`python tools/docs-guides/custom-controls/theme_parity.py` (in DIL's repository) after editing. It
lists every property missing from some style, and your new folder appears
once it's in `STYLES` in the script. Then:

- Keep **settings plain** where the base styles have them plain (`dark`,
  `accentLight`, `accentDark`, `onAccentLight`, `onAccentDark`,
  `primaryColor`/`customPrimary`, `accentColor`/`customAccent`,
  `followSystemDark`, `desktopScale`). That way apps can set them in every
  style. (fluent, materialyou and material2 each break this a little, which is
  why [part 3](#your-brand-colour) needs a table. A new style needn't.)
- Make every **role** a binding on the settings, so `Theme.dark = true`
  recolours everything in one frame.
- Add **your own tokens** freely (fluent's `controlFill`, cupertino's
  `systemFill`). They exist only in your style.
- Set `followSystemDark` and `desktopScale` deliberately. `desktopScale` is
  the size of a dp on a Windows display: 0.8 for touch-sized metrics, fluent
  uses 0.95.

### 3. Register it

- Add the name to `STYLES` in `rdilc/src/build.rs`. That list is what
  `"${DIL_STYLES}"` in `variants` stands for, and what `-Variant all` builds iterate.
- Add it to `rdilc --help`'s `--style` text in `rdilc/src/main.rs`.
- Document it: the style table and a section in `docs/REFERENCE.md` (see *The
  cupertino style*), the per-style notes in `docs/controls/`.

### 4. A gallery, shots and checks

- Make a sample that shows every control, as `samples/cupertino` and
  `samples/fluent` do (both reuse `samples/demo/controls_gallery.dil`), and
  a shots script like DIL's `tools/cupertino/cupertino-shots.ps1`, which takes
  `--shot`s light, dark and scrolled through the gallery into PNGs.
- Build an existing multi-style app in it. `samples/calculatortheme` and this
  sample take every style in `DIL_STYLES` as a variant, so
  `.\build.ps1 samples\calculatortheme -Variant brand` works once the name is
  registered.
- Look at every control in light and dark, enabled and disabled, with focus
  (Tab through the gallery in the preview), pressed, and right to left.

---

## Part 6: Sharing components between apps

rdil has no package manager. A shared component library is a folder of `.dil`
files that each app lists in its `build.rs`:

```
shared/chips/
    tag_chip.dil         TagChip, InputChip, TagCloud, struct Tag
    README.md            the API, with a two-line example per component
```

```rust
// an app's build.rs: the shared chips beside its own files
rdilc::build::app(&["ui/main.dil", "../../shared/chips/chip.dil", "../../shared/chips/chip_row.dil"], &rdilc::build::Options::default());
```

```dil fragment
// ui/main.dil
import "../../../shared/chips/tag_chip.dil"
```

Rules that keep a shared component portable:

- **Depend only on `Theme` and the shipped controls.** Theme properties in the
  shared base (part 5) exist in every style, while fluent's or cupertino's
  tokens tie the component to one style. If it needs app tokens, take them as
  properties with Theme defaults (`property color tint: Theme.primary`), not
  by reading an app's `Brand` global.
- **Unique names.** Components, structs, enums and globals share one
  namespace per app, and a name that matches a shipped control *replaces* it
  (part 2). Prefix if in doubt (`AcmeChip`), but never with `dil_`.
- **No `Accessible.*` surprises.** Write the roles and names. They cost
  nothing in an app built without the `accessibility` feature (rdilc drops them, with a
  warning per file).
- **List every file.** An `import` only tells rdilc what a component is.
  The file must also be in the app's `build.rs` list.
- Native Rust in a shared component (a `native { }` block or a `native`
  function) can only name what every app has: rdil's crates, or a module each app
  declares under the same name.

---

## Pitfalls

| symptom | cause | fix |
|---|---|---|
| `'Text' has no property 'fontSize'` | `fontSize` is Label's (a control) | `font.pixelSize` on a Text |
| `'onTint' is not a signal of TagChip` | a property named `on` + capital reads as a handler | rename it (`tintInk`) |
| `'Theme' is already declared` | your own `global Theme` | a global of your own name (`Brand`) |
| `'Theme.accentLight' is computed ..., so it cannot be assigned` | that style derives it (fluent, materialyou, material2) | `Material.primary` + `Material.accent` on the window |
| `a global's function must be native` | rdil logic in a global | put it in a component |
| `TagChip requires 'text' to be set` | a `required property` left out | set it, or give it a default |
| `dTr over a string with { } holes cannot be translated` (warning) | interpolation inside `dTr` | `dTr("Remove %1").arg(x)` |
| your Button colour no longer changes when checked | a use-site value replaced the binding | bind your own condition |
| a press on a button inside `contentItem` toggles the outer control | the outer button's MouseArea lies over its content | compose (InputChip), don't nest |
| `Accessible.*` warnings, nothing read aloud | the app lacks the `accessibility` feature | turn it on in `Cargo.toml` |
| a part you replaced breaks other controls | a missing property of the part's contract | copy the whole property block from the style's file |
| `unknown name 'Brand'` | an app global needs an import | `import "brand.dil"` in every file that reads it |

---

## Where to look next

- [`docs/controls/`](controls/README.md): every shipped control,
  property by property, per style, with screenshots. Its chapter 1 covers
  styles and the Theme from the user's side.
- [`docs/controls/theme-reference.md`](controls/theme-reference.md):
  every Theme property with its value in each style.
- The reference, [`REFERENCE.md`](REFERENCE.md): *Components*,
  *Declarations, signals and lifecycle*, *Aliases, default children,
  Connections, Binding and Timer*, *A component that is another component*,
  *Globals*, *Controls* (Styles, Theme, Customizing), *States as elements*,
  *Keyboard and focus*, *Accessible*.
- The shipped styles themselves: `controls/simple/` (the smallest),
  `controls/cupertino/`, `controls/fluent/`,
  `controls/materialyou/` (springs, shape morphing, dynamic colour),
  `controls/neu/` (every colour from one surface, shadows that follow a lamp).
- Samples: `samples/customstyleguide` (this guide), `samples/calculatortheme`
  (one app in every style), `samples/materialyou` (live seed, variant and
  contrast), `samples/fluent`, `samples/cupertino`.
