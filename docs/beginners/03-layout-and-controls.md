# 3. Layout and controls

**Modules:** `rdil-ui` (layout: rows, columns, anchors) and `controls`
(buttons, fields, sliders and the rest, in six styles).

Two questions every screen answers: **where** does each thing go, and **what**
is it. This page covers both.

## Rows and columns

The easiest way to place things is to stack them. `Column` puts its children
one under the other; `Row` puts them side by side. `spacing` is the gap
between them:

```dil
Stacks : Column {
    spacing: 12
    padding: 16

    Text { text: "Shopping list" }

    Row {
        spacing: 8
        Rectangle { width: 40; height: 40; color: "tomato" }
        Rectangle { width: 40; height: 40; color: "gold" }
        Rectangle { width: 40; height: 40; color: "seagreen" }
    }

    Text { text: "Three colours above" }
}
```

`padding` is the empty space inside the column's edges.

## Filling the room: layouts

A `Row` or `Column` gives each child the size the child asks for. When you want
children to **share** the room — a text field that takes whatever a button
leaves — use `RowLayout` and `ColumnLayout`, and say who stretches with
`Layout.fillWidth` or `Layout.fillHeight`:

```dil
Search : ColumnLayout {
    spacing: 8

    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        TextField {
            Layout.fillWidth: true       // takes every dp the button does not
            placeholderText: "Search"
        }
        Button { text: "Go" }
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.fillHeight: true          // everything below the row
        color: "#eeeeee"
    }
}
```

rdil also has a shorter way to say "as wide as my parent": `width: fill`.

## Anchors: pinning to edges

**Anchors** pin an element to another one's edges or centre. They are the tool
for "in the middle", "in the bottom-right corner", "below that, 8 dp down":

```dil
Corners : Item {
    width: 300
    height: 200

    Text {
        anchors.centerIn: parent
        text: "middle"
    }
    Text {
        id: corner
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 8
        text: "bottom right"
    }
    Text {
        anchors.bottom: corner.top
        anchors.right: corner.right
        text: "just above it"
    }
    Rectangle {
        anchors.fill: parent             // the same size and place as the parent
        color: "transparent"
        border.color: "gray"
    }
}
```

`parent` is the element this one is inside. Any element with an `id` can be an
anchor too, as `corner` is here.

Which to use? Rows, columns and layouts for lists of things; anchors for
"stick this to that". Most screens mix both.

## Controls

Controls are ready-made, interactive elements. The ones you will use first:

```dil
Form : ColumnLayout {
    spacing: 12

    property string name: ""
    property bool subscribed: false
    property real volume: 50
    property int size: 1

    Label { text: "Your name" }
    TextField {
        Layout.fillWidth: true
        placeholderText: "Ada Lovelace"
        onTextChanged: { name = text }
    }

    CheckBox {
        text: "Send me the newsletter"
        checked: subscribed
        onToggled: { subscribed = checked }
    }

    Switch { text: "Dark mode" }

    Label { text: "Volume: {Math.round(volume)}" }
    Slider {
        Layout.fillWidth: true
        from: 0; to: 100
        value: volume
        onMoved: { volume = value }
    }

    ComboBox {
        model: ["Small", "Medium", "Large"]
        currentIndex: size
        onActivated: (index) => { size = index }
    }

    Button {
        text: "Save"
        highlighted: true
        enabled: name != ""
        onClicked: { console.log("saved {name}") }
    }
}
```

The pattern is always the same: a control **shows** a value you give it
(`checked: subscribed`, `value: volume`), and **tells** you when the person
changed it (`onToggled`, `onMoved`), so you can store the new value.

Every control and every option, with pictures in every style, is in
[rdil controls](../controls/README.md).

## A whole screen: ApplicationWindow

A full app screen is usually an `ApplicationWindow` with a `header` (a
`ToolBar`) and the content below it:

```dil
Notes : Item {
    property int count: 0

    ApplicationWindow {
        anchors.fill: parent

        header: ToolBar {
            Label { stretch: 1; text: "Notes" }
            ToolButton { text: "+"; onClicked: { count += 1 } }
        }

        Label {
            anchors.centerIn: parent
            text: count == 0 ? "No notes yet" : "{count} notes"
        }
    }
}
```

## Styles and the Theme

Controls come in six **styles**: `material` (the default), `simple`,
`material2`, `fluent` (Windows 11), `cupertino` (iOS) and `materialyou`. You
pick one for the whole app in `build.rs`:

```rust
// build.rs
rdilc::build::app(&["hello.dil"], &rdilc::build::Options { style: "fluent".to_string(), ..Default::default() });
```

Every style has a `Theme` with the same names — colours, sizes and font
sizes — so your own elements can match the controls whatever the style:

```dil
Themed : Rectangle {
    color: Theme.window
    radius: Theme.radius

    Column {
        anchors.centerIn: parent
        spacing: Theme.spacing
        Text { text: "Matches the controls"; color: Theme.windowText; font.pixelSize: Theme.titleFontSize }
        Button {
            text: Theme.dark ? "Light mode" : "Dark mode"
            onClicked: { Theme.dark = !Theme.dark }
        }
    }
}
```

Pressing the button recolours every control at once.

## Common mistakes

- **Nothing shows.** An `Item` or `Rectangle` with no `width`/`height` and no
  anchors is 0 by 0. Give it a size, `anchors.fill: parent`, or put it in a
  layout with `Layout.fillWidth`.
- **`anchors` inside a `Row`/`Column`.** Those place their children
  themselves; anchoring a child of a Row fights it. Use anchors only on
  elements their parent does not arrange.
- **A control "ignores" the value.** `value: volume` shows `volume`; to keep
  what the person did, store it in the handler (`onMoved: { volume = value }`).

## Going further

- [rdil controls](../controls/README.md) — every control, with pictures
- [Custom controls and styles](../CUSTOM_CONTROLS_AND_STYLES.md) — your own
  controls and your own look
- [Graphics](../GRAPHICS.md) — shapes, gradients, images, shadows

## Next

[4. Lists and models](04-lists-and-models.md) — showing many rows of data.
