# 4. Lists and models

**Module:** `rdil-ui` (structs, lists, models and the views that show them).

Most apps show a list of something: messages, songs, tasks. This page shows
how to describe one row of data, keep many of them, and show them in a list
that scrolls.

## Describing a row: struct

A `struct` is a small record with named fields. You declare it at the top of a
file, outside any component:

```dil
struct Task { title: string, done: bool }

Tasks : Column {
    property list<Task> tasks: [
        { title: "Buy milk", done: false },
        { title: "Call Ana", done: true }
    ]

    for t in tasks {
        Text { text: (t.done ? "✓ " : "○ ") + t.title }
    }
}
```

`list<Task>` is "a list of Tasks". `for t in tasks { ... }` makes one `Text`
per task, and keeps the texts in step with the list: add a task and a text
appears.

## Changing the list

A list has methods to change it. They can only be called from a handler:

```dil
struct Task { title: string, done: bool }

Todo : ColumnLayout {
    property list<Task> tasks: []

    RowLayout {
        Layout.fillWidth: true
        TextField { id: entry; Layout.fillWidth: true; placeholderText: "New task" }
        Button {
            text: "Add"
            enabled: entry.text != ""
            onClicked: {
                tasks.append(Task { title: entry.text, done: false })
                entry.text = ""
            }
        }
    }

    for t[i] in tasks {
        RowLayout {
            Layout.fillWidth: true
            CheckBox {
                checked: t.done
                onToggled: { tasks[i].done = checked }
            }
            Label { text: t.title; Layout.fillWidth: true }
            Button { text: "Delete"; flat: true; onClicked: { tasks.removeAt(i) } }
        }
    }

    Label { text: "{tasks.length} tasks" }
}
```

- `for t[i] in tasks` names each row `t` and its position `i` (0 for the
  first).
- `tasks.append(x)` adds at the end, `tasks.removeAt(i)` removes one,
  `tasks.clear()` empties it, `tasks.length` is how many there are.
- `tasks[i].done = checked` changes one field of one row.

## Long lists: ListView

`for` builds every row. For a list that may be long — hundreds of rows — use a
`ListView`: it only builds the rows you can see, and scrolls.

```dil
struct Song { title: string, artist: string }

Playlist : Item {
    property list<Song> songs: [
        { title: "Blue", artist: "Ana" },
        { title: "Green", artist: "Bo" },
        { title: "Red", artist: "Cy" }
    ]
    property string playing: ""

    ListView {
        id: view
        anchors.fill: parent
        model: songs
        delegate: ItemDelegate {
            width: view.width
            text: "{model.title} — {model.artist}"
            onClicked: { playing = model.title }
        }
    }
}
```

- `model:` is where the rows come from.
- `delegate:` is what one row looks like. Inside it, `model.<field>` reads that
  row's field and `index` is its position.
- `ItemDelegate` is a control made to be a list row: it has a pressed look and
  a `text`.

## ListModel: rows written in place

When the rows are fixed, or you want to write them inline, use a
`ListModel`:

```dil
Fruit : Item {
    ListModel {
        id: fruit
        ListElement { name: "Apple"; price: 3 }
        ListElement { name: "Kiwi"; price: 5 }
    }

    ListView {
        id: list
        anchors.fill: parent
        model: fruit
        delegate: ItemDelegate {
            width: list.width
            text: "{model.name}: {model.price} €"
            onClicked: { fruit.remove(index) }
        }
    }
}
```

## Where the data really lives

In a real app the rows usually come from the app's Rust (a database, the network). The
screen then binds a `model<T>` property to the app's model, and its Rust adds and
removes rows; the list follows. [The app's own models](../FROM_DIL_TO_RDIL.md#45-the-apps-own-models)
shows how, and [State and data flow](../STATE_AND_DATA_FLOW.md) shows the
patterns for master/detail screens, loading states and undo.

## Common mistakes

- **The ListView is empty.** It needs a size: `anchors.fill: parent`, or a
  `height`, or `Layout.fillHeight: true` in a layout.
- **Rows have no width.** Give the delegate `width: view.width` (with the
  ListView's id).
- **In a handler, a `for x in tasks { }` loop that changes `tasks`** is refused by rdilc;
  collect what to change first, then change it.

## Next

[5. The platform](05-the-platform.md) — the screen size, dark mode, saving
settings, files and links.
