# Adding an arrangeable toolbar to your app

This guide takes an app with an ordinary `ToolBar` and, step by step, gives
its users a bar they can arrange themselves: move buttons, delete the ones they
never use, put them back, add dividers -- with what does not fit going into a
⋯ menu, and the arrangement kept across restarts.

It uses `EditableToolBar`. Every property, callback and limit is in the
reference, [EditableToolBar](controls/editable-toolbar.md); this guide is
the order to do things in, and why.

The example is an editor's toolbar. The finished screen is compiled as
DIL's `tools/editable-toolbar/guide-example/main.dil`; each step below is a piece of
it.

## Step 1 -- start from the bar you have

```dil fragment
header: ToolBar {
    ToolButton { text: "Undo"; enabled: win.modified; onClicked: { win.undo() } }
    ToolButton { text: "Redo"; onClicked: { win.redo() } }
    ToolButton { text: "Cut"; enabled: win.selected > 0; onClicked: { win.cut() } }
    ToolButton { text: "Copy"; enabled: win.selected > 0; onClicked: { win.copy() } }
    ToolButton { text: "Paste"; onClicked: { win.paste() } }
}
```

Nothing about the buttons has to change: they keep their bindings, their
handlers and their look. The arrangeable bar only decides **where** each one is
and **whether** it is shown.

## Step 2 -- give every button a key

Swap `ToolBar` for `EditableToolBar` and tag each button with
`EditableToolBar.key`. The key is what the saved arrangement is made of, so
pick names that will not change between versions (`"copy"`, not `"button3"`):

```dil fragment
header: EditableToolBar {
    id: bar
    ToolButton { EditableToolBar.key: "undo"; text: "Undo"; enabled: win.modified; onClicked: { win.undo() } }
    ToolButton { EditableToolBar.key: "redo"; text: "Redo"; onClicked: { win.redo() } }
    ToolButton { EditableToolBar.key: "cut"; text: "Cut"; enabled: win.selected > 0; onClicked: { win.cut() } }
    ToolButton { EditableToolBar.key: "copy"; text: "Copy"; enabled: win.selected > 0; onClicked: { win.copy() } }
    ToolButton { EditableToolBar.key: "paste"; text: "Paste"; onClicked: { win.paste() } }
}
```

The bar looks the same as before: an `EditableToolBar` draws as a `ToolBar`
(same background, padding and height), and **the order you write is the
default order**.

Give each piece a name with `EditableToolBar.text` when it shows an icon or a
glyph rather than words -- it is what the menus call it. Without one the bar
uses the button's `ToolTip.text`, then the key.

## Step 3 -- dividers, and pieces that must stay

Put an `EditableToolBarDivider {}` wherever the **default** bar has a divider.
It draws nothing itself; the bar draws its own dividers wherever the order --
the default one, or the user's -- has one, and the user can add or delete
them:

```dil fragment
    ToolButton { EditableToolBar.key: "redo"; ... }
    EditableToolBarDivider {}
    ToolButton { EditableToolBar.key: "cut"; ... }
```

A piece that must never be deleted -- a search field, a path box -- says
`EditableToolBar.deletable: false`. It can still be moved. A piece that takes
the room left over (`stretch: 1`) never goes into ⋯; it shrinks to its
`minWidth` first:

```dil fragment
    TextField {
        EditableToolBar.key: "find"
        EditableToolBar.deletable: false
        stretch: 1
        minWidth: 120
        placeholderText: bar.editing ? "Find (move me)" : "Find"
    }
```

`bar.editing` is true while the user arranges the bar: use it to show a
placeholder instead of live content.

## Step 4 -- a way in and out of arranging

Arranging starts with `bar.startEdit()` and ends with `bar.save()` or
`bar.discard()`; `bar.reset()` puts the bar being arranged back to the default.
Pick one of two ways to offer them.

**The bar's own ☰.** `menuButton: true` puts a menu button at the right-hand
end with *Edit buttons* -- and, while arranging, *Save changes*, *Discard
changes* and *Reset to default*. Your own rows go under them:

```dil fragment
    menuButton: true
    menuRows: ["Settings"]
    onMenuRowTriggered: (i) => { win.run("settings") }
```

**Your own button.** A child with `EditableToolBar.pinned: true` stays at the
right-hand end, outside the order, never moved or deleted -- the place for a
menu, an avatar, an "Edit" button:

```dil fragment
    ToolButton {
        EditableToolBar.pinned: true
        text: bar.editing ? "Done" : "Edit"
        onClicked: { if bar.editing { bar.save() } else { bar.startEdit() } }
    }
```

End items stay reachable while arranging: in a window too narrow for every
piece, they are pinned at the right-hand edge over the pieces. Escape discards
and Ctrl+S saves by default (`editShortcuts: false` turns that off, if your
window has its own).

## Step 5 -- keep the arrangement

The bar does not store anything. It takes two lists and hands them back when
the user saves:

```dil fragment
    persist property list<string> barOrder: []
    persist property list<string> barKnown: []

    header: EditableToolBar {
        order: win.barOrder
        known: win.barKnown
        onSaved: (o, k) => {
            win.barOrder = o
            win.barKnown = k
        }
        ...
    }
```

Save **both**. `order` is the user's order; `known` is every key that order
was made against. Together they tell the bar what to do with a key that is not
in the order:

| the key is | the bar |
|---|---|
| in `known`, not in `order` | leaves it out: the user deleted it |
| in neither | puts it in after its default neighbour: it is new (your next version's button) |
| not deletable | always puts it back |

When the user saves the **default** arrangement (or resets and saves), both
lists come back **empty**. Store them as they are: an empty order means "the
default", so the bar follows your written order as it changes in later
versions instead of freezing today's.

Anywhere works for the lists -- a `persist property`, a `Settings` element, or
your C++ config (an app keeps them as two comma-joined strings in its
settings.json).

## Step 6 -- one place that runs an action

When the window is narrow, pieces go into the ⋯ menu from the right-hand end.
The buttons they stand for are hidden, so the bar cannot click them: it calls
`triggered(action)` and **you** run it. The tidy way is one function that both
the buttons and ⋯ call:

```dil fragment
    function run(action: string) {
        if action == "undo" { win.undo() }
        else if action == "cut" { win.cut() }
        ...
    }

    header: EditableToolBar {
        onTriggered: (a) => { win.run(a) }
        ToolButton { EditableToolBar.key: "undo"; text: "Undo"; onClicked: { win.run("undo") } }
        ...
    }
```

A row of ⋯ is enabled when the button would be: it reads the button's own
`enabled` (and `EditableToolBar.enabled`, for a button that greys itself some
other way -- an app's draw their own "off" look and say it there). Give pieces a
glyph or an icon (`EditableToolBar.glyph` with `iconFamily`, or
`EditableToolBar.icon`) and ⋯ shows it beside the name.

## Step 7 -- buttons that belong together

Some buttons should move and go into ⋯ as one: zoom out and zoom in, or a
button that is replaced by others in some state (an app shows *Restore*, *Empty
Recycle Bin* and *Delete permanently* where *Delete* was, inside the Recycle
Bin). Give them **the same key** and tell them apart with
`EditableToolBar.action`:

```dil fragment
    ToolButton {
        EditableToolBar.key: "zoom"
        EditableToolBar.action: "zoomOut"
        EditableToolBar.text: "Zoom out"
        text: "-"
        onClicked: { win.run("zoomOut") }
    }
    ToolButton {
        EditableToolBar.key: "zoom"
        EditableToolBar.action: "zoomIn"
        EditableToolBar.text: "Zoom in"
        text: "+"
        onClicked: { win.run("zoomIn") }
    }
```

They are one piece in the order (`"zoom"`). Each shows or hides by its own
`visible`, and in ⋯ each is a row of its own, triggered by its action.

In the menus that list pieces (Delete, Insert button ▸) the group is named by
its items' texts joined -- "Zoom out, Zoom in". Give it a name of its own with
`EditableToolBar.groupText: "Zoom"` on any one of its items (a model row:
`groupText: "Zoom"`).

## Step 8 -- pieces from a list

A `Repeater` among the children makes pieces too -- each delegate keys itself.
This is how user-defined commands (an app's) become pieces the user arranges
like the built-in ones:

```dil fragment
    Repeater {
        model: win.commands
        delegate: ToolButton {
            EditableToolBar.key: "cmd:" + modelData.id     // a stable id, not the index
            EditableToolBar.text: modelData.name
            text: modelData.name
            onClicked: { win.runCommand(modelData.id) }
        }
    }
```

Key by something **stable** -- an id you store with the command -- never by the
row's index or its name, or the saved order points at the wrong command after
the list changes. A command added later is new to the saved arrangement and
goes in after its neighbour; one removed simply drops out.

## Step 9 -- make it look like your app

The bar is drawn with the Theme by default. An app with its own look sets the
colours and sizes of what the bar draws itself (these are the Fluent style's
colour names, as an app uses them):

```dil fragment
    color: Theme.window
    outlineColor: Theme.controlStroke
    dividerColor: Theme.dividerStroke
    dividerEditHeight: 28
    iconFamily: "Segoe Fluent Icons"
    moreGlyph: ""
    menuGlyph: ""
```

and translates its words (`editText: dTr("Edit buttons")`, `saveText`,
`deleteText`... -- the reference lists them all). Your pieces keep whatever
look they have; the outlines and the dragged ghost are the bar's.

## Step 10 -- or: the bar from a list

If every button is just a glyph with a name and an action, skip the children
and give the rows to `EditableToolBarModel`:

```dil fragment
    header: EditableToolBarModel {
        order: win.barOrder
        known: win.barKnown
        onSaved: (o, k) => { win.barOrder = o; win.barKnown = k }
        onTriggered: (action) => { win.run(action) }    // clicks and ⋯ alike
        iconFamily: "Segoe Fluent Icons"
        model: [
            { key: "undo", text: "Undo", glyph: "", disabled: !win.modified },
            { key: "redo", text: "Redo", glyph: "" },
            { key: "div" },
            { key: "copy", text: "Copy", glyph: "", disabled: win.selected == 0 },
            { key: "zoomOut", text: "Zoom out", glyph: "", group: "zoom" },
            { key: "zoomIn", text: "Zoom in", glyph: "", group: "zoom", fixed: true },
        ]
    }
```

Note the two flags: **`disabled`** and **`fixed`**, not `enabled` and
`deletable`. A rdil struct field you do not write is `false` -- there are no
field defaults -- so positive names would have made every row write
`enabled: true, deletable: true`, and a row that forgot would come out grey
and undeletable. Named this way, the usual row writes neither.

`delegate:` swaps the ToolButton for an element of your own (`index` is its
row; its `clicked` triggers the row).

## Step 11 -- test it

An `rdil_test` screen drives the bar without a window. The probes in
`tests/controls/screens/editable-toolbar-1121-probe.dil` (driven by
`tests/controls/editable_toolbar_test.rs`) show the pattern:
`bar.startEdit()`, change `bar.dil_editKeys` with the bar's own `dil_moved` /
`dil_removed` / `dil_inserted`, `bar.save()`, and read back what `saved()`
handed your properties -- and narrow the bar to see what went into ⋯
(`bar.overflowActions`).

What to try by hand, once:

1. Arrange: drag a piece, delete one, insert it back, insert a divider. Save.
2. Restart: the arrangement is back.
3. Make the window narrow: the rightmost pieces go into ⋯, in bar order; each
   row works and greys like its button.
4. Arrange in the narrow window: the end items stay at the edge, Save is
   reachable.
5. Reset to default and save: the stored lists are empty.
6. Add a button in code: it appears after its neighbour in an arranged bar.

## Checklist

- [ ] every piece has a stable `EditableToolBar.key`
- [ ] `EditableToolBarDivider {}` where the default bar has dividers
- [ ] `deletable: false` on what must stay; `pinned: true` on end items
- [ ] a way in (`menuButton: true` or your own `startEdit()` button)
- [ ] `order` **and** `known` stored, empty lists stored as empty
- [ ] `onTriggered` runs the same actions as the buttons
- [ ] a name (`EditableToolBar.text`) and a glyph or icon for icon-only pieces
- [ ] the built-in words translated, if your app is
