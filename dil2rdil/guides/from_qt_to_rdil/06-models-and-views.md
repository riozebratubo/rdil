# 6. Models and views

In Qt the model story is: `QAbstractItemModel` subclass (C++) or `ListModel`
(QML), consumed through `model:` by a `Repeater`/`ListView`/`TableView`, with
role names as `model.<role>`. rdil keeps the QML side and replaces the C++ side with Rust.

## The consuming side is QML's

```qml
struct City { name: string, country: string }

Views : VerticalLayout {
    id: root
    property list<City> cities: [{ name: "Lisbon", country: "Portugal" },
                                 { name: "Porto",  country: "Portugal" }]

    ListView {
        id: cityList
        height: 400
        model: root.cities                       // int, list, ListModel, model<T>
        reuseItems: true
        currentIndex: 0
        highlight: Rectangle { color: "#2f2f3c" }
        header: Rectangle { height: 24 }
        section.property: "country"
        section.delegate: Rectangle { height: 28; Text { text: section } }
        add:       Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 150 } }
        displaced: Transition { NumberAnimation { properties: "x,y"; duration: 150 } }
        delegate: Item {
            height: 44
            width: ListView.view.width
            Text { text: model.name; color: ListView.isCurrentItem ? "#f0c040" : "#e8e8ee" }
            onClicked: cityList.currentIndex = index
        }
    }
}
```

A `ListView`/`GridView` is a Flickable with an element only for the rows in view
plus `cacheBuffer`. `reuseItems`, `highlight*`, `header/footer`, `section.*`,
`add/remove/move/displaced` transitions all exist.

Views available: `ListView`, `GridView`, `MasonryView`, `PathView`, `TableView` (+
`HorizontalHeaderView`/`VerticalHeaderView`), `TreeView`, `Repeater`,
`DelegateChooser`, `ObjectModel`, `DelegateModel`, `SortFilterModel`.

### MasonryView (rdil's own; QML has none)

A staggered grid of cards, like Google Keep's: `columns` columns of equal width,
each row placed under whichever column is shortest when its turn comes, at its
own height. The delegate is given the column's width (`columnWidth` reads it).
It is a ListView underneath — model, delegate, `header`/`footer`, `reuseItems`,
`cacheBuffer` and the Flickable signals all work — but vertical only, with no
sections.

```qml
MasonryView {
    model: notes
    columns: width < 600 ? 2 : width < 1024 ? 3 : 4
    columnSpacing: 8
    rowSpacing: 8
    endReachedThreshold: 600          // px before the end
    onEndReached: loadMore()          // again only once rows were added, or the end left reach
    delegate: NoteCard { }
}
```

Rows above the window are measured (and their copies dropped again) before
anything is placed, so a row's column never changes as the view scrolls back
over it; a change of `columns` or width measures everything again.

## What a `model:` can be

| model | what a change does |
| --- | --- |
| an `int` | copies made/removed at the end; `modelData` is the index |
| a `list<T>` property | `append`, `removeAt`, `xs[i] = v`, `xs[i].f = v`, `clear` change exactly that row; **assigning the whole list starts copies again** |
| any other list expression | recomputed like a binding; copies restart when it comes out different |
| a `ListModel` | its methods add/remove/move/change exactly those rows |
| a `model<T>` property | whatever its Rust says, row by row (see below) |

**Copies follow their rows.** A row inserted or removed makes or drops one copy;
others keep theirs and `index` is renumbered; a moved row's copy moves with it; a
changed row recomputes only the bindings that read the changed fields. So a
delegate's own state (a running animation, a pressed button, text being edited)
stays with its row.

A block's model is followed through a queue applied at the start of the next
recompute, when no handler is running. That's what lets a delegate's handler
remove its own row.

### Delegate details

- `model.name` reads a role; `model.index` and `index` the index; `modelData`
  the whole row (plain-valued models).
- Qt 6 style `required property string name` / `required property int index`
  fills from the row, in a Repeater/ListView delegate. Outside a delegate a
  `required property` with nothing to fill it is an error.
- A delegate can declare its own properties (`property bool open: false`), one
  per copy. **Any element may declare properties**, as in QML.
- `ListView.isCurrentItem`, `ListView.view`, `ListView.onRemove` (with
  `delayRemove`) work.
- A Repeater with an id has `count`; **no `itemAt`**. `onItemAdded` gets `item`;
  `onItemRemoved` only sees the index.
- A `ListModel` cannot be written inside a repeated block.
- `popup`s inside a `ListView` delegate are moved to the root for you.

The rdil-native loop `for c[i] in contacts { Text { text: c.name } }` is the same
block written as syntax; use whichever reads better (or matches your QML).

## `ListModel`

```qml
ListModel {
    id: basket
    ListElement { name: "Apples"; amount: 3; tint: "#e05a5a" }
    ListElement { name: "Kiwis";  amount: 5; tint: "#5ae07a" }
}
```

`rdilc` derives a **row struct** from the roles: whole numbers are `int` unless
some row writes a real; a string is a `color` when every row writes it as
`#rgb`; `true`/`false` are `bool`; `Mood.Calm` is that enum. A role a row leaves
out is the type's default. Limits vs. Qt:

- ListElements hold **literals only**, and **at least one** is needed to say
  what the rows are (a `ListModel` with none takes its row type from the object
  literals in `append`/`insert` if those are written).
- Role values cannot be lists.
- Methods: `count`, `get(i)`, `append`, `insert`, `remove(i[, n])`, `move`,
  `set(i, {...})`, `setProperty(i, "role", v)`, `clear()`. Everything but
  `count`/`get` is a write: only handlers (or functions only handlers call).
- `setProperty` names the role with a **literal**.
- A model nothing changes is compiled as a constant table; one that's changed is
  a row model in the context.

Rows that only arrive at run time belong in a `list<T>` property or a
`model<T>`.

## Your Rust model: `model<T>` instead of `QAbstractListModel`

Rows are an rdil `struct` (the "roles"); the Rust side keeps them in a row model of the
context, reached through a thread-local slot (`rdil_ui::model::app_model`):

```dil as=screen.dil
// screen.dil
struct Contact { name: string, phone: string, star: bool }

Screen : VerticalLayout {
    property model<Contact> contacts bind "(crate::book::contacts(cx))"     // Rust owns the rows
    for c[i] in contacts {
        Text { text: "{i + 1}. {c.name}"; color: c.star ? "#f0c040" : "#e8e8ee" }
    }
    Text { text: "{contacts.count} contacts, first {contacts.get(0).name}" }
}
```

```rust file=book.rs
// book.rs
use crate::screen::Contact; // the struct screen.dil declares
use rdil_ui::model::{AppModelSlot, ModelId, app_model};

thread_local! {
    static BOOK: AppModelSlot<Contact> = const { std::cell::Cell::new(None) };
}

pub fn contacts(cx: &mut rdil_ui::Cx) -> Option<ModelId<Contact>> {
    app_model(cx, &BOOK).id()
}

pub fn edits(cx: &mut rdil_ui::Cx, c: Contact) {
    let mut book = app_model(cx, &BOOK);
    book.insert(0, c);                                  // ~ beginInsertRows/endInsertRows
    book.edit_row(2, Contact::F_name, |r| r.name = "Ada".into()); // ~ dataChanged(index, index, {NameRole})
    book.move_rows(4, 0, 1);                            // ~ rowsMoved
    book.assign(Vec::new());                            // ~ modelReset
}
```

| Qt | rdil |
| --- | --- |
| `rowCount()` | `count()` |
| `data(index, role)` | `row(i)` returns the struct; roles are its fields |
| `roleNames()` | the struct's field names |
| `beginInsertRows`/`endInsertRows` | `insert(at, row)` / `append(row)` — the model announces it |
| `dataChanged(top, bottom, {roles})` | `edit_row(i, T::F_field \| ..., \|r\| ..)` or `changed(first, last, fields)` — flags say which fields |
| `beginRemoveRows` / `rowsMoved` / `modelReset` | `remove(at, n)` / `move_rows(from, to, n)` / `assign(rows)` |
| `QSortFilterProxyModel` | `SortFilterModel { model; sortBy; ascending; filter }` |

Semantics worth knowing:

- Notices can come **at any time** (between frames or in a handler); they ask
  for a frame.
- **Bursts merge**: rows inserted one at a time at the same place are one
  insert; touching changes are one change. Only >4,096 scattered notices in one
  frame are taken as a reset.
- Screen destroyed/model destroyed: a model destroyed while a screen follows it
  tells the screen, which then has no rows.
- `model<T>` **cannot be written in the `.dil`**, nor held in a list, struct,
  `let`, signal or function, nor changed from rdil: Rust owns it.
- The context's row model announces its own changes (`append`, `insert`, `remove`,
  `move_rows`, `set`, `edit_row`, `changed`, `clear`, `assign`). `rdil_ui::model::row_at(rows, i)`
  reads a row safely.
- Bindings on `contacts.count`/`contacts.get(i)` follow the model's revision.
- In the preview, the panel can't edit a model; the harness supplies what a
  `bind` names.

### `table<T>` and `tree<T>`

`TableView` → `rdil_ui::tablemodel` (`count()` rows, `column_count()`,
`cell(row, column)`); `TreeView` → `rdil_ui::treemodel`'s `TreeModel<T>`
(`child_count(TreePath)`, `node(TreePath)`, `inserted({2}, 0, 1)`,
`removed({}, 4, 4)`, `changed({2,0}, T::F_name)`,
`moved({2}, 0, 1, {5}, 0)` — as Qt's `moveRows`, coordinates before the move).

### TableView and TreeView: selection, editing, headers

Qt keeps the current cell and the selection in an `ItemSelectionModel` the app
makes and hands to `selectionModel:`. rdil's view holds them itself, so there is
nothing to make or pass:

| Qt | rdil |
| --- | --- |
| `selectionBehavior: TableView.SelectRows` (and `SelectCells`, `SelectColumns`, `SelectionDisabled`) | same names |
| `selectionMode: TableView.ExtendedSelection` (and `SingleSelection`, `ContiguousSelection`) | same names; Shift extends, Ctrl toggles, Ctrl+A selects all |
| `selectionModel.currentIndex` | `currentRow`, `currentColumn` (read in bindings), `setCurrentCell(row, column)` |
| `selectionModel.select(index, ...)`, `clearSelection()`, `isSelected(index)` | `select(row, column)`, `toggleSelected`, `extendSelection`, `selectRange(r0, c0, r1, c1)`, `selectAll()`, `clearSelection()`, `isSelected(row, column)`, `isRowSelected(row)`, `isColumnSelected(column)`; `selectionCount` in bindings |
| `currentChanged`, `selectionChanged` on the model | `onCurrentChanged(row, column, previousRow, previousColumn)` and `onSelectionChanged` on the view |
| `required property bool selected / current / editing` in the delegate | the bare names `selected`, `current`, `editing` |
| `alternatingRows` (the delegate paints it) | `alternatingRows: true` makes `alternate` true on every second row; the view paints nothing |
| `editTriggers: TableView.DoubleTapped \| TableView.EditKeyPressed` | same names (`NoEditTriggers`, `SingleTapped`, `DoubleTapped`, `SelectedTapped`, `EditKeyPressed`, `AnyKeyPressed`), joined with `\|` |
| `TableView.editDelegate: TextField { ... TableView.onCommit: ... }` | the same, written in the delegate; `display`, `row`, `column` read as in the rest of it |
| `edit(index)`, `closeEditor()`, `commit` | `edit(row, column)`, `closeEditor()`, `commit()`; `onEditStarted(row, column)` and `onEditFinished(row, column, committed)` on the view |
| `HorizontalHeaderView { resizableColumns: true }` | same (`VerticalHeaderView` and `resizableRows`); dragging a column edge resizes the column of the `syncView` |

```qml
TableView {
    id: table
    model: root.people
    columns: ["name", "age"]
    selectionBehavior: TableView.SelectRows
    delegate: Rectangle {
        implicitWidth: 100; implicitHeight: 30
        color: selected ? "#2a5fd0" : (alternate ? "#26262e" : "#1c1c24")
        Text { text: display }
        TableView.editDelegate: TextField {
            text: display
            TableView.onCommit: { root.rename(row, text) }
        }
    }
    onCurrentChanged: { status = "row {row}" }
}
```

Differences from Qt worth knowing:

- A tap on a cell selects it and gives the table the keys; a `MouseArea` in the
  delegate that takes the press keeps it.
- Arrow keys move the current cell and select it (Shift extends, Ctrl moves
  without selecting); Home and End, PageUp and PageDown work; Enter or F2 edits
  the current cell with `EditKeyPressed`.
- **Return commits and Escape gives up** an edit, taken by the table before the
  editor sees them, so a TextField's own `onAccepted` does not run. A tap on
  another cell commits, as does the editor losing focus. `AnyKeyPressed` opens
  the editor but the key is not typed into it.
- A row inserted or removed moves the current cell and the selection with it; a
  model reset empties them. A TreeView keeps the selection by row, so
  collapsing over a selected child loses it.
- The `TableView.editDelegate` element is an ordinary child of the delegate's
  root, shown while the cell is edited and filling it; give the delegate an
  `Item` or `Rectangle` root.

A TreeView's delegate reads `selected` and `current` too, and the view adds:

| Qt | rdil |
| --- | --- |
| `expanded(row, depth)`, `collapsed(row, recursively)` | `onExpanded`, `onCollapsed`, said by `expand`, `collapse`, `toggleExpanded`, the recursive forms and the keys |
| Left / Right | Left closes the current row or goes to its parent; Right opens it or goes to its first child |
| `expandToIndex(index)` | `expandToPath([2, 0])` — a path of child indexes from the top, not a model index |
| `rootIndex` | `rootPath: [2]` — that node's children are the top level; `[]` is the whole tree |
| persistent indexes keep a node open when the model moves it | a `tree<T>`'s app says `moved(...)`; for a `list<Node>` replaced whole, `expandKey: "name"` names the field that says which node is which |

## SortFilterModel and DelegateModel

```qml
SortFilterModel {
    id: grownUps
    model: root.people
    sortBy: root.key           // a field name; "" keeps source order
    ascending: root.up
    filter: adult              // a function of this component taking a row
}
```

Filtering follows what the filter reads. Has `count`, `get(i)`,
`mapToSource(i)`, `mapFromSource(i)`. `DelegateModel` with
`DelegateModelGroup`s, `filterOnGroup`, `DelegateModel.inSelected` works;
missing: `parts`, `rootIndex`, `persistedItems`, groups' `onChanged`, `insert`,
`move`, `create`, `resolve`.

## Objects created at run time

`Qt.createComponent(...).createObject(parent, {...})` becomes a typed call:

```dil fragment
last = Card.create(board, { serial: made, title: "new" })   // at end
Card.create(board, { serial: 0 }, 0)                         // at index 0
last.closed.connect(onClosed)
```

- The handle is typed (`Card`) or an `Item` handle; it is a slot + a generation,
  so a handle kept past its instance is `valid == false`, reads default values
  and ignores writes.
- Created from a handler (never a binding). The container owns it afterward.
- `h.destroy()`, `h.parent = other`, `h as Card` casts.
- Instances come from a per-type pool; churn allocates nothing after the first
  time.
- From Rust: `Card::create(cx, None)` makes one in the context's store (a
  `Handle<Card>`), and a creator's `dil_created.add(..)` puts it in a container.

## Layouts from data

QML can load a `.qml` file by URL or build an object from a string
(`Qt.createQmlObject`) — code arriving while running. rdil has no such thing, by
design. What it has for a server-driven screen is a **data layout**: a JSON
document naming the runtime primitives (`Rectangle`, `Text`, `Column`, …) and the
compiled components you opt in, shown in a `Host` in a compiled screen.

```rust
// build.rs: the components a document may name
rdilc::build::app(&["main.dil", "stat_tile.dil"], &rdilc::build::Options {
    modules: vec!["dynamic".to_string()],
    dyn_components: vec!["StatTile".to_string(), "Button".to_string()],
    ..Default::default()
});
```

```dil
Host {
    id: board
    width: fill
    source: "layouts/home.json"            // an asset, or an https address
    onAction: (name, nodeId) => { if (name == "refresh") board.source = "layouts/home.json" }
}
```

```json
{ "type": "Column", "spacing": 8, "children": [
    { "type": "Text", "text": "{@count} new" },
    { "repeat": "@people", "template": { "type": "Text", "text": "@.name" } },
    { "type": "Button", "text": "Refresh", "onClicked": "refresh" } ] }
```

| Qt | rdil |
| --- | --- |
| `Loader { source: url }` of a `.qml` | `Host { source: url }` of a JSON document |
| `Qt.createQmlObject(text, parent)` | `rdil_ui::dynamic::build(text, ..)` then `cx.tree.set_host_content(host, ..)` |
| a binding to a context property | `"@key"` / `"{@key} text"` over `rdil_ui::dynamic::store()` |
| a `Repeater` over a model | `{ "repeat": "@list", "template": {...} }` over a store list |
| a handler's JavaScript | an action name: `"onClicked": "save"` → `onAction` / `rdil_ui::dynamic::set_action` |

There are no expressions: anything clever is a compiled component the document
places. Network documents can be required to carry an Ed25519 signature
(`rdil_dyn::set_trusted_key`). A document that is wrong somewhere still shows,
with placeholders and a report naming each mistake's path. See the reference's
"Layouts from data".

## Performance rule of thumb

Copies are the **one thing in rdil that is allocated** (per repeated block;
pooled). Prefer `ListView` (only visible rows exist) over `Repeater` for long
lists; give delegates `sourceSize` for images (chapter 9). The preview's
inspector lists every block with its copies, pool size and per-copy weight.
