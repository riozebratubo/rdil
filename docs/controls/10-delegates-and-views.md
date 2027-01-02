# 10. Delegates and views

A **delegate** is a row of a list: as wide as it is given, a touch target tall,
with the style's background under it and a label at its left. **ItemDelegate**
is the plain row, **CheckDelegate** a row with a check box, **SwipeDelegate** a
row that slides aside to show what can be done with it. They work as rows of a
`ListView`, a `GridView`, a `Repeater` or a `for` block -- which are built into
the language -- and just as well written one under another in a column.

![Delegates in material](images/delegates-material.png)

## ItemDelegate

```dil
Settings : VerticalLayout {
    property int opened: -1
    width: fill

    ItemDelegate { text: "Account"; icon.source: "icons/settings.svg"; onClicked: { opened = 0 } }
    ItemDelegate { text: "Notifications"; onClicked: { opened = 1 } }
    ItemDelegate { text: "About"; onClicked: { opened = 2 } }
}
```

A row's label is an IconLabel, like a Button's: `text`, `icon.source`,
`icon.color`, `icon.width`, `icon.height`, `display`. It fills the width it is
given and is at least a touch target tall (`Theme.touchTarget`), taller when
its label asks for more.

### As a list

```dil
struct Contact {
    name: string
    phone: string
}

ContactList : Item {
    id: root
    property list<Contact> contacts: [
        Contact { name: "Ada Lovelace", phone: "+44 20 7946 0001" },
        Contact { name: "Grace Hopper", phone: "+1 202 555 0143" },
        Contact { name: "Linus Torvalds", phone: "+358 9 4245 0000" }
    ]
    property int current: -1

    ListView {
        anchors.fill: parent
        model: root.contacts
        delegate: ItemDelegate {
            text: model.name
            highlighted: index == root.current
            onClicked: { root.current = index }
        }
    }
}
```

In a delegate, `model.<field>` reads the row's fields (`modelData` is the
whole row, for a list of strings), and `index` is the row. A ListView makes an
element only for the rows in view, so a list of ten thousand contacts costs a
screenful.

`highlighted` is what a view's **current** row sets; a highlighted row is drawn
on `Theme.delegateHighlight` with `delegateHighlightText`.

### Two lines, and things at the end

`contentItem:` replaces the label; what is written **inside** the delegate
sits over the row, placed with anchors -- a divider, a badge:

```dil
struct Message {
    sender: string
    subject: string
    unread: bool
}

Inbox : Item {
    id: root
    property list<Message> messages: [
        Message { sender: "Ada", subject: "Notes on the engine", unread: true },
        Message { sender: "Grace", subject: "Re: compilers", unread: false }
    ]

    ListView {
        anchors.fill: parent
        model: root.messages
        delegate: ItemDelegate {
            id: row
            contentItem: VerticalLayout {
                spacing: 2
                Label { text: model.sender; font.weight: model.unread ? 700 : 400 }
                Label { text: model.subject; color: Theme.onSurfaceVariant; elide: "ElideRight"; width: fill }
            }
            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 16
                anchors.verticalCenter: parent.verticalCenter
                width: 8; height: 8; radius: 4
                color: Theme.primary
                visible: model.unread
            }
            Rectangle {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                height: 1
                color: Theme.outlineVariant
            }
        }
    }
}
```

### Checkable rows

`checkable: true` makes a tap turn `checked` over and say `toggled` -- the long name
AbstractButton -- and a checked row is drawn like a highlighted one. With
`autoExclusive: true` the rows are a **single-choice list**:

```dil
Ringtones : VerticalLayout {
    property list<string> tones: ["Chime", "Marimba", "Harp"]
    property int tone: 0
    width: fill

    for name[i] in tones {
        ItemDelegate {
            text: name
            checkable: true
            autoExclusive: true
            checked: i == tone
            onToggled: { if checked { tone = i } }
        }
    }
}
```

### Elision

A row's label is cut short with an ellipsis to the row's width.
`elideText: false` -- rdil's own name -- leaves it whole, for a delegate that is
as wide as its label, as one in a horizontal ListView is.

### ItemDelegate reference

| property | default | |
|---|---|---|
| `text`, `icon.*`, `display` | | the label |
| `highlighted` | false | the view's current row |
| `checkable`, `checked`, `autoExclusive`, `group` | false | |
| `elideText` | true | |
| `background` | highlight fill or none | a colour, or the slot |
| `textColor`, `Material.foreground` | the style's | |
| `fontSize`, `font.*` | `Theme.delegateFontSize`, `delegateFontWeight` | |
| `padding`, `horizontalPadding`, `verticalPadding`, `leftPadding`... | `Theme.delegatePadding`, `delegateVerticalPadding` | |
| `spacing` | `Theme.delegateSpacing` | icon to text |
| `cornerRadius` | 0 | the background's corners |
| `pressX`, `pressY` | | where the press landed |
| `pressed`, `down`, `hovered`, `visualFocus`, `hoverEnabled` | | |

Callbacks `clicked`, `toggled`, `pressAndHold` (heard, a hold is not a click),
`released`, `canceled`, `doubleClicked`; functions `click()`, `toggle()`; slots
`background`, `contentItem`. Space clicks it.

## CheckDelegate

An ItemDelegate that checks: the box sits at the row's **right-hand end**,
where a list puts it, and the whole row is what is tapped.

```dil
Sync : VerticalLayout {
    property bool photos: true
    property bool contacts: false
    property bool calendar: true
    width: fill

    CheckDelegate { text: "Photos";   checked: photos;   onToggled: { photos = checked } }
    CheckDelegate { text: "Contacts"; checked: contacts; onToggled: { contacts = checked } }
    CheckDelegate { text: "Calendar"; checked: calendar; onToggled: { calendar = checked } }
}
```

Its properties are an ItemDelegate's (without `checkable`, which it always
is, and with `checked`, `checkState`, `tristate`, `autoExclusive` and
`group` doing what a CheckBox's do); its font is the list font (`Theme.listFontSize` -- ListView font, 16
regular in Material, where an ItemDelegate's is 14 medium). Slot `indicator`
replaces the box, `background` the row. What is written inside it lies over
the row, as in an ItemDelegate: a Button there takes its own taps.

## SwipeDelegate

A row that **slides aside** to show what can be done with it -- delete,
archive, flag.

| closed | swiped open |
|---|---|
| ![](images/delegates-material.png) | ![](images/delegates-swiped-material.png) |

```dil
Mail : Item {
    id: root
    property list<string> subjects: ["Lunch on Friday?", "Your order shipped", "Meeting notes"]
    property int deleted: 0

    ListView {
        anchors.fill: parent
        model: root.subjects
        delegate: SwipeDelegate {
            id: row
            text: modelData
            swipe.right: Rectangle {
                color: Theme.error
                Label {
                    anchors.right: parent.right
                    anchors.rightMargin: 16
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Delete"
                    color: Theme.onError
                }
            }
            onOpened: { root.deleted += 1; row.swipeClose() }
        }
    }
}
```

Dragging the row sideways moves it and shows what is behind: **`swipe.left`**
at the left-hand end (uncovered by a swipe to the right), **`swipe.right`** at
the right (a swipe to the left). A side nobody wrote is not there, and the row
does not move that way.

While the finger is down the row follows it one for one, with no animation
lagging behind; only letting go is animated. It settles **open** past
`swipeThreshold` (half the way, Android's), or at any distance when the finger
lifted faster than `escapeVelocity` (120 dp a second, Android's), and shuts
otherwise. `opened` and `closed` are said at the ends only.

**Inside a list that scrolls**, the gesture goes to whichever of the two the
finger has gone furthest along once it passes the touch slop -- the
`ItemTouchHelper` rule -- and a row that wins holds the point, so the list
cannot take the swipe back halfway through.

**One row open at a time:** opening one closes the last. A tap on an open row
closes it rather than clicking it, and Back closes it too.

What a side holds takes its own presses once it is showing -- buttons behind
the row:

```dil
Tasks : Item {
    id: root
    property list<string> tasks: ["Order beans", "Clean the roaster", "Log batch 12"]
    property int archived: 0
    property int flagged: 0

    ListView {
        anchors.fill: parent
        model: root.tasks
        delegate: SwipeDelegate {
            id: row
            text: modelData
            swipe.left: Rectangle {
                color: Theme.tertiary
                Button {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Flag"
                    flat: true
                    textColor: Theme.onPrimary
                    onClicked: { root.flagged += 1; row.swipeClose() }
                }
            }
            swipe.right: Rectangle {
                color: Theme.error
                Button {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Archive"
                    flat: true
                    textColor: Theme.onError
                    onClicked: { root.archived += 1; row.swipeClose() }
                }
            }
        }
    }
}
```

`swipeOpen(toRight)` and `swipeClose()` -- rdil's names for the
`swipe.open()` and `swipe.close()` -- do it from a handler; `swipeOpen(true)`
slides the row right and shows `swipe.left`. From the keyboard, Left and Right
slide the row that has the focus the way they point, and back; Tab goes on from
an open row to what its side holds.

A control a screen puts in a SwipeDelegate's own `contentItem` -- a CheckBox,
a Button -- or simply writes inside the SwipeDelegate (it lies over the row and
moves with it) takes its own taps; a tap anywhere else on the row
clicks it (both fixed 2026-10-19, with `swipeOpen()` on a row nobody has
touched yet, which used to close it: probes in
DIL's `tests/guide-fixes/runtime/swipe/`).

| property | default | |
|---|---|---|
| `text`, `icon.source`, `icon.color`, `highlighted` | | |
| `swipe.position` | 0 | -1 fully left, 1 fully right |
| `swipeThreshold` | 0.5 | |
| `escapeVelocity` | 120 | dp a second |
| `background` | `Theme.surface` (the row is opaque: it hides what it slides off) | |
| `textColor`, `fontSize`, `horizontalPadding` | the style's, the list font | |
| `pressed`, `down`, `hovered`, `visualFocus`, `hoverEnabled` | | |

Callbacks `clicked`, `pressAndHold`, `released`, `canceled`, `doubleClicked`,
`opened`, `closed`. Slots `swipe.left`, `swipe.right`, `contentItem`. It is a
tab stop: Space clicks a closed row and closes an open one, and `click()`
does the same from code.

A SwipeDelegate in a Frame wants the frame's padding down to its rim
(`padding: Theme.frameOutlineWidth`): an opaque row at the very edge would
cover the rim.

## Grids

The delegates fit a GridView cell as well -- a grid of tiles that can be
picked:

```dil
struct Swatch {
    name: string
    tint: color
}

Palette : Item {
    id: root
    property list<Swatch> swatches: [
        Swatch { name: "Ocean", tint: "#1e88e5" },
        Swatch { name: "Forest", tint: "#2e7d32" },
        Swatch { name: "Sunset", tint: "#ef6c00" },
        Swatch { name: "Berry", tint: "#8e24aa" }
    ]
    property int picked: 0

    GridView {
        anchors.fill: parent
        cellWidth: 120
        cellHeight: 100
        model: root.swatches
        delegate: ItemDelegate {
            id: tile
            width: 112
            height: 92
            highlighted: index == root.picked
            onClicked: { root.picked = index }
            contentItem: VerticalLayout {
                spacing: 6
                Rectangle { width: fill; height: 40; radius: 8; color: model.tint }
                Label { text: model.name; alignment: "center" }
            }
        }
    }
}
```

## Per style

| | material | materialyou | material2 | fluent | cupertino | simple |
|---|---|---|---|---|---|---|
| press | ripple | ripple | ripple | fill change | row turns grey | veil |
| highlighted / checked | secondary container | secondary container | the list highlight, text unchanged | subtle fill, inset, with the accent **pill** | the tertiary system fill | secondary container |
| row padding (`Theme.delegatePadding`) | 12 | 16 | 16, 8 above and below | 14 (12 and 10 above and below when compact) | 16, a hairline separator from 16 dp in | 10 |

## Putting it together: a task list

Tasks a person can check off, swipe to delete, and add to -- a list held in a
property, a delegate per row, and functions that change the list.

```dil
struct Task {
    title: string
    done: bool
}

TaskList : ApplicationWindow {
    id: app
    property list<Task> tasks: [Task { title: "Order beans", done: false }, Task { title: "Descale", done: true }]
    property string draft: ""
    readonly property int left: app.countLeft()

    function countLeft() -> int {
        var n = 0
        for t in tasks { if !t.done { n += 1 } }
        return n
    }
    function add() {
        if draft.trim() == "" { return }
        tasks.append(Task { title: draft.trim(), done: false })
        draft = ""
    }
    function setDone(i: int, d: bool) { tasks[i].done = d }
    function remove(i: int) { tasks.removeAt(i) }

    header: ToolBar {
        Label { text: "Tasks ({left} left)"; stretch: 1; fontSize: Theme.titleFontSize }
    }

    VerticalLayout {
        width: fill
        height: fill

        HorizontalLayout {
            width: fill
            padding: 12
            spacing: 8
            TextField {
                stretch: 1
                placeholderText: "New task"
                text: draft
                onTextEdited: { app.draft = text }
                onAccepted: { app.add() }
            }
            Button { text: "Add"; highlighted: true; enabled: draft.trim() != ""; onClicked: { app.add() } }
        }

        ListView {
            width: fill
            stretch: 1
            model: app.tasks
            delegate: SwipeDelegate {
                id: row
                swipe.right: Rectangle {
                    color: Theme.error
                    Label {
                        anchors.right: parent.right
                        anchors.rightMargin: 16
                        anchors.verticalCenter: parent.verticalCenter
                        text: "Delete"
                        color: Theme.onError
                    }
                }
                onOpened: { app.remove(index) }
                contentItem: HorizontalLayout {
                    spacing: 12
                    CheckBox {
                        checked: model.done
                        onToggled: { app.setDone(index, checked) }
                    }
                    Label {
                        stretch: 1
                        text: model.title
                        font.strikeout: model.done
                        color: model.done ? Theme.onSurfaceVariant : Theme.onSurface
                    }
                }
            }
        }
    }
}
```

`tasks[i].done = d` and `tasks.removeAt(i)` change the list in place; the view
updates the one row that changed (or animates the removal), and `left` -- which
reads the whole list -- is worked out again.

Next: [Elements that draw nothing](11-non-visual.md).
