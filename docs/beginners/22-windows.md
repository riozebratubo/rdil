# 22. More than one window: Window and Windows

**Module:** `rdil-ui` (`rdil_ui::window`) and the
`Window` element and `Windows` global in `controls/common`. **Switch it
on:** nothing to switch on.

A desktop app often has more than one window: a document per window, a
settings window, a floating tool palette. In rdil each is a `Window` element.
On Windows, Linux and macOS it is a real window; on a phone it is a layer that
covers the screen.

## A second window

A `Window` is written where it belongs and stays hidden until you call
`show()`:

```dil
Main : ApplicationWindow {
    Window {
        id: about
        title: "About"
        width: 320; height: 200
        Label { anchors.centerIn: parent; text: "My App, version 1.0" }
    }

    Button { text: "About…"; onClicked: { about.show() } }
}
```

`hide()` hides it, `close()` asks it to close (its `onClosing` may refuse).

## Windows made while running: one per document

Declare the window as a component of its own, then **create** one each time
it is needed:

```dil
DocWindow : Window {
    id: doc
    required property string file
    property bool edited: false

    title: edited ? file + " •" : file
    width: 480; height: 360
    destroyOnClose: true                       // gone for good once closed
    onClosing: (close) => { if doc.edited { close.accepted = false } }

    TextArea { anchors.fill: parent; onTextChanged: { doc.edited = true } }
}

Editor : ApplicationWindow {
    Item { id: docs }

    Column {
        Button { text: "New document"; onClicked: { DocWindow.create(docs, { file: "untitled.txt" }).show() } }
        Text { text: "{Windows.count} windows open" }
        Button { text: "Close all"; onClicked: { Windows.closeAll() } }
    }
}
```

- `DocWindow.create(container, { ... })` builds a new window, setting the
  properties you list (`required property` must be given).
- `destroyOnClose: true` frees it when it closes.
- `onClosing` can keep it open: here, while there are unsaved edits.

## The Windows global

`Windows` knows every window, however it was made:

| | |
| --- | --- |
| `Windows.count` | how many are showing |
| `Windows.active()` | the one with the keyboard |
| `Windows.find(title)` | the first with that title |
| `Windows.raise(w)`, `Windows.activate(w)` | bring one to the front |
| `Windows.closeAll()`, `Windows.hideAll()` | every one at once |
| `Windows.cascade(step)` | arrange them in a staircase |

## Useful window settings

| | |
| --- | --- |
| `modality: Dil.ApplicationModal` | blocks every other window until closed (a dialog) |
| `rememberAs: "settings"` | remembers its place and size between runs |
| `independent: true` | its own taskbar button; does not minimise with the main window |
| `transientParent: other` | stays above `other` and goes with it |

## Going further

- [More than one window reference](../REFERENCE.md#more-than-one-window-window-and-windows)
- `samples/multiwin` — several windows on every desktop
- [Targets](../TARGETS.md) — what each desktop does with a window

## Next

[23. The system tray](23-system-tray.md)
