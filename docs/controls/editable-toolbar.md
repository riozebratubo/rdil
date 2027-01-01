# EditableToolBar

A toolbar the **user** arranges: they put its buttons in an order of their own,
delete the ones they never use, put them back, and add dividers where they want
them. What does not fit the window goes into a **⋯** menu, rightmost first.

![An EditableToolBar while it is being arranged: every piece outlined, the dividers as handles](images/editable-toolbar-arranging.png)

![The same bar in a narrow window: the last pieces went into ⋯](images/editable-toolbar-overflow.png)

Two controls ship:

| control | the pieces are | use it when |
|---|---|---|
| `EditableToolBar` | the children you write inside it, each tagged with a key | the buttons are different from each other, bind to your state, or are not buttons at all (a search field, a path box) |
| `EditableToolBarModel` | the rows of a list, one `ToolButton` each | every button is a glyph or an icon with a name and an action |

`EditableToolBarDivider` marks where the default bar has a divider.

For a walk-through that adds one to an app step by step, read
[the EditableToolBar guide](../EDITABLE_TOOLBAR_GUIDE.md). This page is the
reference.

## Quick start

```dil fragment
header: EditableToolBar {
    id: bar
    order: win.barOrder                     // what was saved (empty: the default)
    known: win.barKnown
    onSaved: (o, k) => { win.barOrder = o; win.barKnown = k }
    onTriggered: (action) => { win.run(action) }   // a row of ⋯
    menuButton: true                        // a ☰ with Edit / Save / Discard / Reset

    ToolButton { EditableToolBar.key: "undo"; text: "Undo"; onClicked: { win.run("undo") } }
    ToolButton { EditableToolBar.key: "redo"; text: "Redo"; onClicked: { win.run("redo") } }
    EditableToolBarDivider {}
    ToolButton { EditableToolBar.key: "copy"; text: "Copy"; onClicked: { win.run("copy") } }
}
```

`persist property list<string> barOrder: []` and `barKnown` on the window keep
the arrangement across restarts.

## Pieces

Every child of the bar is one of these:

| child | written | what the bar does with it |
|---|---|---|
| a **piece** | `EditableToolBar.key: "copy"` | placed where the order says; the user can move it, delete it, put it back |
| a **group** | the same key on several children | one piece: they move, get deleted and go into ⋯ together. Each shows or hides by its own `visible` (an app's Delete and the Recycle Bin buttons that stand in its place) |
| an **end item** | `EditableToolBar.pinned: true` | outside the order, at the right-hand end, never moved or deleted |
| a **default divider** | `EditableToolBarDivider {}` | not drawn itself: a `"div"` in the default order |
| anything else | no key | laid out after the pieces, before the end items |

The order the children are **written** in is the default order. A `Repeater`
among the children works: each of its delegates is a piece (or a group) by
the key it writes, as `EditableToolBar.key: "cmd:" + modelData.id` does for a
list of user commands.

### `EditableToolBar.*` on a child

| attached property | type | default | |
|---|---|---|---|
| `key` | string | `""` | the piece it belongs to; empty: not a piece |
| `action` | string | the key | what `triggered()` says for its row of ⋯ (a group's members tell themselves apart by it) |
| `text` | string | its `ToolTip.text`, else the key | its name in ⋯, in the Delete row, in Insert button ▸ and in the tip shown while arranging |
| `groupText` | string | its items' `text`s, joined with ", " | a group's name in the Delete row and Insert button ▸; written on any one of its items |
| `glyph` | string | `""` | a glyph for those rows and for the dragged piece |
| `family` | string | the bar's `iconFamily` | the font the glyph is in |
| `icon` | string | `""` | a picture, when there is no glyph |
| `deletable` | bool | `true` | false: it can be moved, never deleted (a group is fixed if any member is) |
| `pinned` | bool | `false` | an end item |
| `enabled` | bool | `true` | its row of ⋯ is enabled only when this **and** the item's own `enabled` are true |
| `overflow` | bool | `true` | false: it never goes into ⋯ (a piece that stretches never does) |

These are written, never read back: `other.EditableToolBar.key` is not an
expression (as `ToolTip.*` is not).

## The order, and saving it

The arrangement is a list of keys, `"div"` for each divider, in the order they
are shown: `["undo", "redo", "div", "copy"]`. The bar does not store it -- the
app does, through two lists:

| property | type | |
|---|---|---|
| `order` | `list<string>` | the saved order; **empty: the default bar** |
| `known` | `list<string>` | every key the saved order was made against |

and one callback:

| callback | |
|---|---|
| `saved(order: list<string>, known: list<string>)` | the user saved. Both lists are **empty when the bar is the default one**, so a later version's new default (a button added, moved) is followed rather than frozen |

What the bar shows is `order` merged with what it has now:

- a key it has no piece for any more is dropped;
- a key in `known` but not in `order` was **deleted by the user**: it stays out;
- a key in **neither** is new (a later version's button, a command the user
  added): it goes in right after the piece before it in the default order
  (first, when none of those is there);
- a piece that may not be deleted always comes back, the same way.

So saving only the order would be wrong: without `known`, the bar cannot tell
"the user deleted it" from "it did not exist yet".

## Properties

**The arrangement**

| property | type | default | |
|---|---|---|---|
| `order`, `known` | `list<string>` | `[]` | see above |
| `overflow` | bool | `true` | what has no room goes into ⋯; false: the end items stay pinned at the end and the pieces past them are cut at the bar's edge |
| `editShortcuts` | bool | `true` | Escape discards and Ctrl+S saves while arranging |
| `menuButton` | bool | `false` | a ☰ at the end: Edit buttons -- or, while arranging, Save changes / Discard changes / Reset to default -- then `menuRows` |
| `menuRows` | `list<string>` | `[]` | the app's own rows under the ☰ menu's |
| `menuGlyphs` | `list<string>` | `[]` | a glyph for each of them (in `iconFamily`) |
| `pieceMenuRows` | `list<string>` | `[]` | the app's own rows under the piece menu's (right click while arranging) |
| `pieceMenuGlyphs` | `list<string>` | `[]` | |

**Read-only**

| property | type | |
|---|---|---|
| `editing` | bool | the bar is being arranged |
| `keys` | `list<string>` | the order shown now: the copy being arranged, or `order` merged |
| `defaultOrder` | `list<string>` | the written order |
| `deletedKeys` | `list<string>` | the pieces that could be put back now, in default order |
| `overflowActions` | `list<string>` | the rows ⋯ has now, by action |

**The look** -- a ToolBar's, so it can replace one:

| property | default | |
|---|---|---|
| `color`, `Material.background` | `Theme.toolBarColor` | the bar's surface (and the backdrop behind pinned end items) |
| `Material.elevation` | `Theme.toolBarElevation` | |
| `padding`, `leftPadding`... | `Theme.toolBarPadding` (none above and below) | |
| `spacing` | `Theme.spacing` | between pieces |
| `barHeight` | `Theme.toolBarHeight` | the least height |
| `background` | a `ToolBarBackground` | slot |
| `outlineColor` | `Theme.outline` | the box round each piece while arranging |
| `outlineRadius` | 4 | |
| `ghostColor`, `ghostBorderColor` | `Theme.base`, `Theme.accent` | the piece under the pointer while it is dragged |
| `ghostTextColor` | `Theme.onSurface` | its glyph or name |
| `dividerColor` | `Theme.outlineVariant` | |
| `dividerHeight` | 18 | |
| `dividerEditWidth` | 10 | a divider's handle while arranging |
| `dividerEditHeight` | -1 | the handle's height; below 0, the row's |
| `iconFamily` | `""` | the font of every glyph below and of the pieces' `EditableToolBar.glyph` |
| `glyphSize`, `glyphColor` | 16, `Theme.toolBarButtonColor` | the ⋯ and ☰ buttons: the bar's button ink |
| `moreGlyph`, `menuGlyph` | `""` | the ⋯ and ☰ buttons; empty: three dots / three bars, drawn |
| `editGlyph`, `saveGlyph`, `discardGlyph`, `resetGlyph`, `deleteGlyph`, `insertGlyph`, `dividerGlyph` | `""` | the built-in menu rows; empty: no glyph |
| `menuWidth` | 260 | every built-in menu |
| `moreText`, `menuText`, `editText`, `saveText`, `discardText`, `resetText`, `deleteText`, `insertText`, `insertDividerText`, `dividerText`, `noneDeletedText` | English, through `dTr()` | the built-in words: translate them in the app's catalog, or write your own |

## Callbacks and functions

| | |
|---|---|
| `triggered(action: string)` | a row of ⋯ was picked. The button it stands for is hidden, so the bar cannot click it: run the action yourself (route the button's `onClicked` and this to one function) |
| `saved(order, known)` | see above |
| `menuRowTriggered(index: int)` | one of `menuRows` |
| `pieceMenuTriggered(index: int, key: string)` | one of `pieceMenuRows`, about the piece `key` (empty: no piece) |
| `startEdit()` | arranging begins on a copy of `keys` |
| `save()` | `saved(...)`, then arranging ends |
| `discard()` | arranging ends, nothing kept |
| `reset()` | while arranging: the copy goes back to the written order (still to be saved) |
| `pieceText(key: string) -> string` | a piece's name, as the menus show it |

## Arranging

While `editing`:

- every piece shown has an outline, every divider is a handle (`dividerEditWidth`
  wide) -- the bar draws them; the pieces need nothing of their own. Use
  `bar.editing` to show something else in a piece while it is moved (a
  placeholder in a path box);
- clicks reach no piece: a press and a move of 5 dp picks a piece up; it
  follows the pointer, the others jump aside as it passes their middle, and it
  stays where it is let go. The piece's own place is drawn faint;
- a **right click** -- or a **long press** on a touch screen -- opens the
  piece menu: **Delete "name"** (off for a piece that may not be deleted),
  **Insert button ▸** (the deleted pieces, each with its glyph), **Insert
  divider**, then `pieceMenuRows`. What is inserted goes right after the
  piece clicked, or between the two pieces around the click when it was on
  none (first, before them all; last, past them);
- from the **keyboard** the pieces are one Tab stop: Left and Right, Home and
  End go from piece to piece, with Ctrl they move the piece, Delete takes it
  out, and Return, Space, the Menu key or Shift+F10 opens the piece menu;
- every piece is shown and ⋯ is not. In a window too narrow for them, the end
  items stay pinned at the right-hand edge over the pieces, on a backdrop of
  the bar's `color`, and what is past them is cut at the edge;
- tooltips still show, keyboard shortcuts still run;
- Escape discards and Ctrl+S saves (`editShortcuts`). Your window's
  `onClosing` can call `discard()` too, as an app's does.

## Overflow

Not arranging, when the pieces and end items do not fit, ⋯ appears before the
end items and pieces go into it from the **right-hand end** of the order, one at
a time, until the rest fits. A piece that stretches (`stretch`, or
`Layout.fillWidth`) and one with `EditableToolBar.overflow: false` never go; a
stretching piece shrinks to its `minWidth` first. ⋯ lists what it took **in bar
order**, each item of a group as a row of its own (once each: a group whose
items give no `action` is one row, by its key), with its text, glyph or icon,
and enabled as `EditableToolBar.enabled` and the item's `enabled` say (read when
⋯ opens).

A divider is shown only between two pieces that are shown, never next to
another divider: one at either end, or left with nothing after it when its
neighbour went into ⋯ or was hidden, is not drawn.

## EditableToolBarModel

```dil fragment
EditableToolBarModel {
    order: win.barOrder
    known: win.barKnown
    onSaved: (o, k) => { win.barOrder = o; win.barKnown = k }
    onTriggered: (action) => { win.run(action) }     // a click, or a row of ⋯
    iconFamily: "Segoe Fluent Icons"
    model: [
        { key: "back", text: dTr("Back"), glyph: "" },
        { key: "div" },
        { key: "copy", text: dTr("Copy"), glyph: "", disabled: win.selected == 0 },
        { key: "zoomIn",  text: dTr("Zoom in"),  glyph: "", group: "zoom" },
        { key: "zoomOut", text: dTr("Zoom out"), glyph: "", group: "zoom", fixed: true },
    ]
}
```

Everything above is the same; the pieces are the rows of `model`, a
`list<EditableToolBarItem>`:

| role | type | |
|---|---|---|
| `key` | string | the row's action: `triggered()` says it on a click and from ⋯. `"div"`: a divider of the default bar |
| `text` | string | its tip, its row in ⋯, and its label when it has no glyph or icon |
| `glyph` | string | a glyph in `iconFamily` |
| `icon` | string | a picture, when there is no glyph |
| `disabled` | bool | greys the button and its row in ⋯ |
| `fixed` | bool | it can be moved, never deleted |
| `group` | string | rows with one group are one piece, saved under the group's name |
| `groupText` | string | the group's name in Delete and Insert button ▸ (any one of its rows); empty: its rows' texts, joined |

**Why `disabled` and `fixed`, not `enabled` and `deletable`.** A rdil struct
field that is not written is `false` -- rdil has no default values for fields.
With `enabled` and `deletable`, every row would have had to write
`enabled: true, deletable: true`, and a row that forgot would come out grey and
stuck. Named the other way round, the usual row writes neither.
(`EditableToolBar.enabled` and `.deletable` on children keep the positive names:
attached properties do have defaults.)

`delegate:` replaces the `ToolButton` of each row with an element of your own;
`index` is its row, and its `clicked` triggers the row:

```dil fragment
EditableToolBarModel {
    model: win.tools
    delegate: Button { text: win.tools[index].text; flat: true }
}
```

## How it works, and what it costs

- The pieces are the children you wrote, put in the order **natively**: the
  bar's row is a `HorizontalLayout` whose `order_fn` sorts its children and
  whose `fit_fn` takes out (and floats) what the width does not allow. Nothing
  is built again when the order changes, so moving a piece is a re-layout of
  the bar, not of the screen.
- `EditableToolBar.*` is kept in a small struct beside each element that
  writes it, found through a side table: an item has no field for it, and
  an app with no such bar pays nothing.
- The dividers, the outlines and the backdrop are the bar's own native items,
  kept in the row by the order hook.
- DIL's `dil/runtime/dil_toolbar.h` is the runtime (header-only), and
  `controls/common/editable_tool_bar*.dil` the controls.

## Limits

- Right to left (`LayoutMirroring`, or a right-to-left locale), the end items
  are at the left-hand end and the pieces run from the right; this is covered
  by the probe only, not yet looked at in an app.
- ⋯ and ☰ are the style's `ToolButton`s: in a bar of smaller custom buttons
  (an app's 32 dp ones) they are a little wider than the rest.
- An app that works out sizes of its own from the bar's (an app's path width)
  has to count ⋯ and ☰ at their real width.
