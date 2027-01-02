# 9. Popups, dialogs and menus

Everything that is drawn **over** the screen: **Popup**, the general one;
**Dialog**, a popup that asks something; **MessageDialog**, **FileDialog** and
**ColorDialog**, the ready-made dialogs; **Menu** with its
**MenuItem**s and **MenuSeparator**s; and **ComboBox**, whose list opens over
the screen.

| a Popup | a Dialog | a Menu | a ComboBox's list |
|---|---|---|---|
| ![](images/popups-popup-material.png) | ![](images/popups-dialog-material.png) | ![](images/popups-menu-material.png) | ![](images/popups-combo-material.png) |

## How anything gets over the screen

Each of these is **written where it belongs** -- inside the button that opens
it, inside the page it goes with -- and **drawn over everything**, because its
root says `overlay: true`. No parent places or paints it, so the layout it is
written in is as if it were not there, and nothing it sits inside can clip it.
It remembers where it was written, which is what it opens against: a Menu
written inside a button opens under that button.

All of them share this behaviour:

- `open()` and `close()`; `opened` says whether it is up.
- A press **outside** closes it, and so do **Back** on a phone and **Escape**
  on a keyboard; the press or the key is spent on closing it and goes no
  further. `closePolicy` is: `Popup.CloseOnEscape |
  Popup.CloseOnPressOutside` (the default), or `Popup.NoAutoClose` for
  neither. `closeOnPressOutside` and `closeOnEscape` are rdil's older spelling
  of the two bits.
- `modal: true` keeps every press from what is under it, and `dim` paints the
  scrim (`scrimOpacity`, `scrimColor`); `dim` follows `modal` unless written.
- Callbacks `aboutToShow` and `aboutToHide` run before it goes up and before it
  goes away, whatever closed it; `opened` and `closed` (`opened()` and
  `closed()`) when it has.
- It comes and goes as the style does (`enter` and
  `exit` transitions): `enterDuration` and `exitDuration` in ms, and
  `enterScale`, the scale it grows from. The Material styles grow from 0.9
  over 220 ms while fading in and fade out over 150 ms; Fluent fades in 83 ms,
  Cupertino in 200 and out in 150; Simple, being plain, comes and
  goes at once. A ToolTip fades by `Theme.toolTipFadeDuration` (material2's
  500 ms in material2). `0` is at once. `opened` and the callbacks still come
  at once: a popup that is going takes no press and no key. One shown in a
  window of its own on a desktop goes at once, with its window.
- What is typed into a field inside one goes to the popup's own tree, Tab
  included; a popup that centres itself moves up to sit above the phone's
  keyboard. When it closes, its fields let go of the keyboard.

Underneath, all of it is rdil-ui's popup (`rdil_ui::popup`): a screen
with none of these links none of it.

## Popup

```dil
Saved : Item {
    Button {
        text: "Save"
        onClicked: { done.open() }

        Popup {
            id: done
            modal: true
            width: 280
            VerticalLayout {
                width: fill
                spacing: Theme.spacing
                Label { text: "Saved to your library."; width: fill; wrapMode: "WordWrap" }
                Button { text: "OK"; flat: true; alignment: "end"; onClicked: { done.close() } }
            }
        }
    }
}
```

What is written inside goes in a column, as in a Pane. A Popup is as wide as
it is given (`width`) -- or as the screen allows -- and as tall as what is in
it, **centred** on the screen; `x` and `y`, written on it, open it at
that point instead, in dp from the element it is written in:

```dil
Hint : Item {
    property string hint: "Long-press a row to rename it"

    ToolButton {
        id: help
        text: "?"
        onClicked: { bubble.open() }
        Popup {
            id: bubble
            x: 0
            y: help.height
            padding: 12
            Label { text: hint }
        }
    }
}
```

| property | default | |
|---|---|---|
| `modal`, `dim`, `closePolicy`, `closeOnPressOutside`, `closeOnEscape` | not modal, `dim: modal`, both closings on | above |
| `padding`, `spacing`, `margin` | `Theme.popupPadding`, `spacing`, `popupMargin` | `margin`: how close to the screen's edges |
| `color`, `cornerRadius` | `Theme.popupColor`, `popupRadius` | |
| `scrimOpacity`, `scrimColor` | `Theme.scrimOpacity`, `scrim` | |
| `Material.elevation` | `Theme.popupElevation` | a shadow in material2 |
| `opened` | | |

Functions `open()`, `close()`. Callbacks `aboutToShow`, `aboutToHide`,
`opened`, `closed`. Slots `background`, `contentItem`.

`opened` may be written, or bound -- `opened: model.busy` -- on everything that opens: a Popup, a Dialog and the dialogs built on it (MessageDialog, ColorDialog, DatePickerDialog, TimePickerDialog), a Menu, a ComboBox, a ToolTip, a Drawer and a BottomSheet. True opens it and false closes it, as `open()` and `close()` do; closed by the person, it is false again (and a binding on it is replaced, as a choice replaces one on `currentIndex`). All of them say `opened()` and `closed()`; a BottomSheet says `aboutToShow()` and `aboutToHide()` too. A modal Popup or Dialog that opens while a finger or the mouse is down ends that press: the button under it says `canceled`, not `clicked`. A menu or a list that hangs from an element closes when that element is hidden (its page turned), and a ComboBox's list when the box is disabled.

## Dialog

A Popup that asks something: a `title` over what it holds and the **buttons**
under it.

On a phone a Dialog fills the screen's width less its margins, up to
`maximumWidth` (560). On a desktop it is as wide as what it holds, and at least
`minimumWidth` (280), so a short title over a field that fills its row is not
the width of its buttons; a `width` of its own overrides both.

```dil
DeleteNote : Item {
    property string note: "Shopping list"
    property int deleted: 0

    Button {
        text: "Delete"
        onClicked: { ask.open() }

        Dialog {
            id: ask
            title: "Delete \"{note}\"?"
            standardButtons: Dialog.Ok | Dialog.Cancel
            okText: "Delete"
            onAccepted: { deleted += 1 }
            Label { text: "It cannot be brought back."; width: fill; wrapMode: "WordWrap" }
        }
    }
}
```

**Standard buttons** are flags -- `Dialog.Ok`, `Save`, `SaveAll`,
`Open`, `Yes`, `YesToAll`, `No`, `NoToAll`, `Abort`, `Retry`, `Ignore`,
`Close`, `Cancel`, `Discard`, `Help`, `Apply`, `Reset`, `RestoreDefaults` --
laid out as the platform does: on Android, iOS and the Mac,
Help, Reset and Apply at the left end, then the dismissive buttons, then the
affirmative ones at the right ("Cancel OK"); on Windows and Linux the
affirmative ones first ("OK Cancel"), as WinLayout and KdeLayout have
them. `acceptText` and `rejectText`, and ColorDialog's buttons, follow the
same order. Each one's
text is English through `dTr` (`dTr("OK")`, `dTr("Cancel")`...): an app
whose catalog translates "Cancel" has every dialog's Cancel translated, and
`dilc --extract-strings` puts these words in the app's template with the
controls it uses. A property (`okText`, `cancelText`, `saveText`...) still
gives one dialog its own words.

What a button does is its **role**:

| buttons | role | says, and |
|---|---|---|
| Ok, Save, SaveAll, Open, Yes, YesToAll, Retry, Ignore | accept | `accepted`, closes |
| Cancel, Close, No, NoToAll, Abort | reject | `rejected`, closes |
| Discard | | `discarded`, closes |
| Apply, Reset, Help | | `applied`, `reset`, `helpRequested`; **stays open** |

Before any of that, `standardButtonClicked(button)` says which flag was
pressed. **Back, Escape and a press outside reject** the dialog, as
closeOrReject does -- so `onRejected` is where "the person said no" goes,
whichever way they said it. `accept()` and `reject()` do the same from code.

**Where the keyboard starts.** On a desktop a dialog opens with the keyboard
on its accepting button -- unless it is a form: one with a field that can be
typed in opens with the keyboard in its **first field** (a "Rename" is opened
to type the name), and Enter from the field still presses the accepting
button. A field that asks for the focus itself (`focus: true`) keeps it, and
`fieldFocus: false` leaves the keyboard on the button whatever the dialog
holds. A phone shows no focus until something is tapped.

**Greying a button out.** `standardButton(Dialog.Save).enabled = ...`
is `disabledButtons`, a flag set of the buttons to grey out -- and, being a
property, it can be a binding:

```dil
Rename : Item {
    property string name: "Morning roast"
    property string draft: ""

    Button {
        text: "Rename"
        onClicked: { draft = name; dlg.open() }

        Dialog {
            id: dlg
            title: "Rename"
            standardButtons: Dialog.Save | Dialog.Cancel
            disabledButtons: draft.trim() == "" ? Dialog.Save : Dialog.NoButton
            onAccepted: { name = draft.trim() }

            TextField {
                text: draft
                placeholderText: "Name"
                onTextEdited: { draft = text }
                onAccepted: { if draft.trim() != "" { dlg.accept() } }
            }
        }
    }
}
```

The dialog edits a **draft**, not the real `name`: Cancel leaves `name` as it
was, Save copies the draft in. That is the usual shape of an editing dialog.

**rdil's older two buttons.** `acceptText` and `rejectText` add two buttons
after the standard ones, either one left out when `""`:
`Dialog { title: "Leave?"; acceptText: "Leave"; rejectText: "Stay" }`.

**A tall dialog.** Given a `height` of its own, a Dialog does not stretch its
content between the title and the buttons; the content asks for the
room, from `implicitHeaderHeight` and `implicitFooterHeight`:

```dil fragment
Dialog {
    id: dlg
    height: 480
    contentItem: ScrollView {
        height: dlg.height - dlg.implicitHeaderHeight - dlg.implicitFooterHeight - dlg.topPadding - dlg.padding
        Label { width: fill; wrapMode: "WordWrap"; text: licence }
    }
}
```

| property | default | |
|---|---|---|
| `title` | `""` | |
| `standardButtons`, `disabledButtons` | `Dialog.NoButton` | flag sets |
| `okText` ... `restoreDefaultsText` | English | a button's words |
| `acceptText`, `rejectText` | `""` | rdil's two extra buttons |
| `dil_shiftEnter` | `false` | Shift+Enter answers as Enter does (a delete asked by Shift+Delete) |
| `modal`, `dim` | `Theme.dialogModal` (true in material2, fluent, cupertino) | |
| `padding`, `topPadding`, `headerPadding`, `footerPadding`, `spacing`, `margin` | the style's (24, 16 at the top) | |
| `color`, `cornerRadius`, `scrimOpacity`, `scrimColor`, `Material.elevation` | the style's | |
| `implicitHeaderHeight`, `implicitFooterHeight`, `leftButtons`, `rightButtons`, `hasButtons` | | read only |

Functions `open()`, `close()`, `accept()`, `reject()`. Callbacks `accepted`,
`rejected`, `applied`, `discarded`, `reset`, `helpRequested`,
`standardButtonClicked(button)`, `aboutToShow`, `aboutToHide`, `opened`,
`closed`. Slots `background`, `header`, `footer`, `contentItem` (a `footer:`
of your own replaces the button row; a layout that should fill it says
`stretch: 1`).

What a Dialog holds scrolls, between the title and the buttons, once it is taller than the window leaves for it; the buttons stay in sight. A content that fits is not moved, and one that scrolls itself (a ScrollView given a height) still does.

## MessageDialog

A message box: a title, a message, an optional second
paragraph, and a row of standard buttons -- no layout to write.

![A MessageDialog](images/popups-message-material.png)

```dil
Profiles : Item {
    property int removed: 0

    Button {
        text: "Delete profile"
        onClicked: { confirm.open() }
    }
    MessageDialog {
        id: confirm
        title: "an app"
        text: "Delete this profile?"
        informativeText: "Its roasts stay in the log."
        buttons: MessageDialog.Yes | MessageDialog.No
        onAccepted: { removed += 1 }
    }
}
```

Pressing a button says `buttonClicked(button, role)` -- the button's flag and
ButtonRole (`MessageDialog.AcceptRole`, `RejectRole`, `DestructiveRole`,
`ActionRole`, `HelpRole`, `YesRole`, `NoRole`, `ResetRole`, `ApplyRole`) --
then, by that role, `accepted` (Accept, Yes) or `rejected` (Reject, No), and
the dialog closes. A press outside or Back says `rejected`. With no `buttons`,
it has OK alone. `detailedText` is shown under the rest (the Android dialog has
no "details" toggle).

It is a **0 by 0 element** that opens a Dialog over the screen: written
anywhere, it takes no room.

| property | |
|---|---|
| `title`, `text`, `informativeText`, `detailedText` | the words |
| `buttons` | `MessageDialog.Ok`, `Cancel`, `Yes`, `No`... (Dialog's numbers) |
| `modal` | true |
| `opened` | read only |

Functions `open()`, `close()`, `accept()`, `reject()`, `roleOf(button)`.
Callbacks `buttonClicked(button, role)`, `accepted`, `rejected`, `opened`,
`closed`.

## FileDialog

A file dialog, on the **platform's own**: the system document
picker on Android, the common Open/Save dialog on Windows. It is a 0 by 0
element.

```dil
Restore : Item {
    property string restoring: ""

    FileDialog {
        id: pick
        title: "Restore a backup"
        nameFilters: ["Zip files (*.zip)", "All files (*)"]
        onAccepted: { restoring = pick.selectedFile }
    }
    Button { text: "Restore..."; onClicked: { pick.open() } }
}
```

**Opening** (`fileMode: FileDialog.OpenFile`, the default): once `accepted`
says so, `selectedFile` is a **local path** -- on Android a copy of the chosen
document in the app's cache, since a `content://` URI is no use to the Rust
that reads it; on a desktop the file itself. `fileMode: FileDialog.OpenFiles`
picks several: `selectedFiles` holds them all (on Android copies in the cache,
each under its own name) and `selectedFile` the first.

**Saving**, two ways. With `sourceFile` set -- the one way that works on
Android, which has no path to give -- that file is **copied** to where the
person chose, and `selectedFile` is then that place. Without it: on a
desktop nothing is copied and `selectedFile` is the place, for the app to
write; Android says `rejected`, `errorString` saying why. What `selectedFile`
holds when `open()` is called is the suggestion: a name, or on a desktop a
whole path, whose folder the dialog opens in.

`defaultSuffix` is handled by one rule: a name typed with no extension gets the
chosen filter's (`*.csv`: `.csv`), or `defaultSuffix` itself under a filter
with none to give (`All files (*)`). Unset, nothing is added; a leading `.` is
dropped:

```dil
Export : Item {
    property string exportedTo: ""

    FileDialog {
        id: save
        fileMode: FileDialog.SaveFile
        title: "Export the log"
        nameFilters: ["CSV files (*.csv)"]
        defaultSuffix: "csv"
        onAccepted: { exportedTo = save.selectedFile }
    }
    Button {
        text: "Export..."
        onClicked: {
            save.sourceFile = "log.csv"          // written by the app beforehand
            save.selectedFile = "roasts.csv"     // the suggested name
            save.open()
        }
    }
}
```

| property | |
|---|---|
| `fileMode` | `FileDialog.OpenFile`, `OpenFiles`, `SaveFile` |
| `title`, `nameFilters` | |
| `defaultSuffix` | the extension a bare name gets (above) |
| `selectedFile`, `selectedFiles` | the file; every file an `OpenFiles` picked |
| `sourceFile` | what a save copies; empty: the desktop hands back the place |
| `errorString` | why the last answer was `rejected` when it was not a cancel; empty otherwise (rdil's own) |
| `options` | `FileDialog.DontConfirmOverwrite` drops the desktop save prompt; the rest are taken and change nothing |
| `currentFolder` | where the dialog opens, a path or a `file:` URL, on Windows, Linux and macOS (a suggested `selectedFile` that is a whole path opens in its own folder instead); Android's picker starts where the system says |

Callbacks `accepted`, `rejected`. A failure (a copy that could not be written,
no dialog on the platform) is a `rejected` with `errorString` set. Picking files, the camera and what an app may
do with what it got are in the reference's *Picking files, FileDialog and the
camera*.

## FolderDialog

A folder picker, on the platform's own: the document-tree picker
on Android, the folder dialog on Windows, the portal's directory mode on Linux.
A 0 by 0 element, as FileDialog is.

```dil
Import : Item {
    property string from: ""

    FolderDialog {
        id: pick
        title: "Import a folder"
        onAccepted: { from = pick.selectedFolder }
    }
    Button { text: "Import..."; onClicked: { pick.open() } }
}
```

Once `accepted` says so, `selectedFolder` is a **local path**: on a desktop the
folder itself; on Android, whose picker hands back a document tree and not a
path, a **copy** of that tree in the app's cache -- so it suits reading a
folder in, not writing out to it (save a file at a time with FileDialog's
`SaveFile` for that). A host with no folder picker says `rejected` at once.

| property | |
|---|---|
| `title` | |
| `selectedFolder` | the folder picked (elsewhere often a URL; this is a path) |
| `currentFolder` | where the picker opens, a path or a `file:` URL, on Windows, Linux and macOS; Android's starts where the system says |
| `acceptLabel` | the word on the button that takes the folder, on Windows, Linux and macOS |
| `options`, `rejectLabel` | accepted and ignored: no platform's picker has a place for them |
| `errorString` | why the last answer was `rejected` when it was not a cancel, as FileDialog's |

Callbacks `accepted`, `rejected`.

`acceptText` and `rejectText` are `acceptLabel` and `rejectLabel` by the names a Dialog has them under; either may be written.

## ColorDialog

A colour picker in the Material way -- the one
Android gets, there being no native colour dialog there: a saturation and
lightness square, a hue strip, an alpha strip when asked for, the colour typed
as Hex, RGB, HSV or HSL, and a swatch with Cancel and OK.

![A ColorDialog](images/color-dialog-material.png)

```dil
Accent : Item {
    property color accent: "#1e88e5"

    Rectangle { width: 48; height: 48; radius: 24; color: accent }
    Button {
        x: 64
        text: "Change colour"
        onClicked: { pick.selectedColor = accent; pick.open() }
    }
    ColorDialog {
        id: pick
        title: "Accent"
        options: ColorDialog.ShowAlphaChannel
        onAccepted: { accent = pick.selectedColor }
    }
}
```

`selectedColor` follows what is picked **while the dialog is open**, and is
what it opens on -- so write it before `open()`, and read it in `onAccepted`.
`options` takes `ColorDialog.ShowAlphaChannel` adds the alpha strip and a
field for it; `ColorDialog.NoButtons` leaves Cancel and OK out (the dialog is
then closed by the app or by a press outside). Enter is OK, as in any dialog
(not with `NoButtons`). The colour is kept as hue,
saturation, lightness and alpha (`hue`, `saturation`, `lightness`, `alpha`),
as is kept, so a grey does not send the hue strip back to red. There is no
eye-dropper: Android has none.

It is a 0 by 0 element. `title`, `okText`, `cancelText`, `modal`, `opened`;
`open()`, `close()`, `accept()`, `reject()`; `accepted`, `rejected`. Its parts
can be used on their own: [chapter 5](05-sliders-and-pickers.md#the-colour-pickers-parts).

## Menu

A list of things to do, drawn over the screen.

```dil
NoteActions : Item {
    property bool pinned: false
    property int shares: 0

    ToolButton {
        icon.source: "icons/more_vert.svg"
        Accessible.name: "More"
        onClicked: { more.open() }

        Menu {
            id: more
            MenuItem { text: "Share"; icon.source: "icons/share.svg"; onTriggered: { shares += 1 } }
            MenuItem { text: "Pinned"; checkable: true; checked: pinned; onToggled: { pinned = checked } }
            MenuSeparator { }
            MenuItem { text: "Delete"; enabled: false }
        }
    }
}
```

`open()` puts it **under** whatever it is written inside -- the button -- and
over it when there is no room below. A Menu written in a screen's root, with
nothing to sit under, opens in the middle.

**Picking an item closes the menu** -- before `triggered` is said, so a dialog
the handler opens is not taken down with it -- whatever the menu's
`closePolicy`. That is why a MenuItem belongs in a Menu; a row of a plain list
is an ItemDelegate.

### At a point: context menus

`popup(x, y)` opens it at a point in the coordinates of the element it is
written in -- what a long press wants:

```dil
Board : Item {
    property int pasted: 0

    MouseArea {
        id: area
        anchors.fill: parent
        onPressAndHold: { context.popup(area.mouseX, area.mouseY) }

        Menu {
            id: context
            MenuItem { text: "Paste"; onTriggered: { pasted += 1 } }
            MenuItem { text: "Select all" }
        }
    }
}
```

`popup(item, x, y)` takes a point in another item's coordinates. `popup()` with
no point opens as `open()` does.

### Checkable items, as a set

```dil
SortMenu : Item {
    property int sortBy: 0

    ToolButton {
        text: "Sort"
        onClicked: { sort.open() }
        Menu {
            id: sort
            ButtonGroup { id: sortGroup }
            MenuItem { text: "By name"; checkable: true; checked: sortBy == 0; ButtonGroup.group: sortGroup; onTriggered: { sortBy = 0 } }
            MenuItem { text: "By date"; checkable: true; checked: sortBy == 1; ButtonGroup.group: sortGroup; onTriggered: { sortBy = 1 } }
            MenuItem { text: "By size"; checkable: true; checked: sortBy == 2; ButtonGroup.group: sortGroup; onTriggered: { sortBy = 2 } }
        }
    }
}
```

In a group (or with `autoExclusive`), the checked one stays checked when it is
picked again.

### Submenus

A Menu with a `title`, written inside a Menu, is a **submenu**: rdilc turns it
into a row of the outer menu with the title and an arrow, whose tap opens it.
On a phone there is no cascading of submenus -- the outer menu closes and the
submenu opens centred over where it was -- and neither does rdil:

```dil
FormatMenu : Item {
    ToolButton {
        text: "Format"
        onClicked: { fmt.open() }
        Menu {
            id: fmt
            MenuItem { text: "Bold" }
            MenuItem { text: "Italic" }
            Menu {
                title: "Size"
                MenuItem { text: "Small" }
                MenuItem { text: "Large" }
            }
        }
    }
}
```

A component based on Menu is a Menu here too, as the submenu (`PowerMenu {
title: "Power" }`, with `PowerMenu : Menu { }`) or as the menu that holds it.
The `title` is written where the submenu is used: one set only inside the
component makes no row.

### Keyboard

The menu takes the keyboard as it opens. Nothing is highlighted until a key
moves: Up and Down walk the rows (round the ends, skipping separators and
disabled rows), Home and End go to the first and last, Return, Enter and Space
pick, Escape closes. On a submenu's row Right opens it (as Return does), its
first row highlighted; Left in a submenu closes it and reopens the menu it came
from on that row. Right to left, the two swap. The pointer resting on a row
highlights it. `currentIndex` is the row the keyboard is on.

A letter picks the item whose mnemonic it is (`"&Copy"`: C; not on the Mac or
iOS). When several items mark it, or none does and some start with it, it moves
the highlight to the next of them.

| Menu property | default | |
|---|---|---|
| `menuWidth` | `Theme.menuWidth` | |
| `fixedWidth` | `Theme.menuFixedWidth` | exactly `menuWidth`, long items elided (material2), or at least it, growing (the others) |
| `padding`, `margin`, `topMargin`, `bottomMargin`, `leftMargin`, `rightMargin` | the style's | |
| `color`, `cornerRadius`, `Material.elevation` | the style's | |
| `modal`, `dim`, `closePolicy`, `scrimOpacity`, `scrimColor` | not modal | |
| `currentIndex` | -1 | the keyboard's row |
| `title` | `""` | a submenu's row |

Functions `open()`, `popup(x, y)`, `popup(item, x, y)`, `close()`. Callbacks
`opened`, `closed`, `aboutToShow`, `aboutToHide`. Slots `background`,
`contentItem`.

| MenuItem | |
|---|---|
| `text`, `icon.source`, `icon.color`, `icon.width`, `icon.height`, `display` | as a Button's |
| `checkable`, `checked`, `autoExclusive`, `group` | |
| `highlighted` | drawn as the keyboard's row |
| `pressed`, `down`, `hovered`, `visualFocus`, `hoverEnabled` | |
| `textColor`, `fontSize`, `font.*` | |
| `padding` and family | the leading side takes the check's room where the check leads (`Theme.menuCheckLeading`: material2 and fluent put it in front of the text) |
| `indicatorWidth`, `indicatorHeight` | the room an `indicator:` gets |

MenuItem callbacks: `clicked` and then `triggered` (two names for a
pick: `onClicked` written the long way works as it is), `toggled`, `released`,
`canceled`, `doubleClicked`, `pressAndHold` (heard, a hold is not a pick);
`click()` picks it from code and `toggle()` turns its check over. Its
`indicator:` slot replaces the check box. What is written inside a MenuItem
sits over the row from its top left.

MenuSeparator takes `color`, `thickness` and `padding`.

## ComboBox

One of a list, picked from a list that opens over the screen.

```dil
Size : VerticalLayout {
    property string size: "Medium"
    spacing: 8

    ComboBox {
        id: box
        model: ["Small", "Medium", "Large"]
        currentIndex: 1
        onActivated: { size = box.currentText }
    }
    Label { text: "Picked: {size}" }
}
```

Tapping it opens the list under the box (over it when there is no room
below); tapping a row picks it; tapping anywhere else, the box itself, or Back
closes it without picking. **`activated(index)`** is said for every pick --
even of the row already current -- after the screen has recomputed, so the
handler reads the new `currentText` and `currentValue`.

### Text and value

A list of structs, with roles: `textRole` names the field each row
shows, `valueRole` the one it stands for. Both are string literals, read where
the model is written:

```dil
struct Unit {
    label: string
    code: string
}

Units : VerticalLayout {
    property list<Unit> units: [Unit { label: "Grams", code: "g" }, Unit { label: "Ounces", code: "oz" }]
    property string unit: "g"

    function unitIndex(code: string) -> int {
        for i in 0..units.length {
            if units[i].code == code { return i }
        }
        return -1
    }

    ComboBox {
        id: unitBox
        model: units
        textRole: "label"
        valueRole: "code"
        currentIndex: unitIndex(unit)
        onActivated: { unit = unitBox.currentValue }
    }
}
```

`currentIndex: unitIndex(unit)` shows the state; the pick writes the state.
The screen's own function does the lookup because a binding may call only
functions that say what they read: the ComboBox's own `indexOfValue()` is for
handlers (`currentIndex: box.indexOfValue(unit)` is refused with "a binding
cannot call ..."), while a function of the screen's that reads only properties
is fine in a binding. A new `model` keeps `currentIndex` while it still names a row, and goes
to the first row when it falls off the end (-1 when the model is empty), so a
binding like this one is never overridden.

### Editable

`editable: true` makes the box a text field. `editText` is what it holds -- the
current row's text until something is typed -- and Return makes current a row
whose text is the one typed (ignoring case) and says `accepted`; text that no
row has sets `currentIndex` to -1 and keeps what was typed. The chevron still
opens the list. With it open, Return picks the highlighted row, unless
something was typed since a row was last gone to: then it takes the typing.

```dil
City : VerticalLayout {
    property list<string> cities: ["Lisbon", "Porto", "Coimbra"]
    property string city: ""

    ComboBox {
        id: cityBox
        model: cities
        editable: true
        onAccepted: { city = cityBox.editText }
        onActivated: { city = cityBox.currentText }
    }
}
```

### Rows of your own

`delegate:` gives each row an element of the screen's own, where `index`
is the row; its `clicked` picks the row:

```dil
ThemePicker : HorizontalLayout {
    property list<string> names: ["Ocean", "Forest", "Sunset"]
    property list<color> swatches: ["#1e88e5", "#2e7d32", "#ef6c00"]

    ComboBox {
        id: theme
        model: names
        delegate: ItemDelegate {
            highlighted: theme.highlightedIndex == index
            contentItem: HorizontalLayout {
                stretch: 1
                spacing: 12
                Rectangle { width: 16; height: 16; radius: 8; color: swatches[index]; alignment: "center" }
                Label { stretch: 1; text: names[index] }
            }
        }
    }
}
```

That is a **repeated slot** (see [chapter 12](12-your-own-controls.md)): the
instance must sit in a layout of its own, not be a block's only element.

### Keyboard and look

Closed, Up and Down walk the list itself (`currentIndex` moves and
`activated` says so); Space opens and closes it. Open, the arrows move the
highlight and nothing is picked until Return; Escape closes it. The style
decides the list: rdil's styles put a tinted card of inset rounded rows under
the box, the current one tinted; `material2` a raised card of full-width rows under it.
A ComboBox fills the width it is given in every style but `material2`, which
sizes it to its widest row (`Theme.comboBoxFillsWidth`). Given less room than
the choice it shows, it cuts the choice with an ellipsis and keeps its arrow;
in a row that is only as wide as what it holds, the box is as wide as its
choice up to 112 dp.

| property | default | |
|---|---|---|
| `model` | `[]` | a list of strings, or of structs with `textRole` |
| `currentIndex` | 0 | |
| `textRole`, `valueRole`, `values` | | |
| `displayText` | `currentText` | what the box shows; settable |
| `editable`, `editText` | false, | |
| `placeholderText` | `""` | what it asks for, while nothing is picked; its name to a screen reader, the pick being its value |
| `floatingLabel` | `Theme.textFieldFloatingLabel` | the placeholder floats up as the box's label once something is picked, as a TextField's |
| `invalid` | false | what is picked is wrong: the box and its label in the style's error colour |
| `rowHeight` | `Theme.menuItemHeight` | |
| `maxPopupHeight` | `Theme.comboPopupMaxRows` rows (5) | 0: every row the screen has room for |
| `textColor`, `fontSize`, `padding` | the style's | |
| read only | | `count`, `currentText`, `currentValue`, `highlightedIndex`, `opened`, `pressed`, `hovered`, `visualFocus`, `mirrored` |

Functions `open()`, `close()`, `pick(index)` (as the user picks a row:
`activated` is said), `step(by)` (the row before or after; nothing is said),
`textAt(index)`, `valueAt(index)`, `indexOfValue(value)`, `find(text)`. Callbacks
`activated(index)`, `accepted`. Slots `background`, `delegate`.

## Putting it together: a confirm-before-leave editor

A page whose Back asks first when there are unsaved changes, with a menu, a
dialog and a message, wired so that each piece owns one thing.

```dil
Editor : Page {
    id: page
    property string saved: "Hello"
    property string draft: "Hello"
    readonly property bool edited: draft != saved
    property bool leaving: false

    function save() { saved = draft }

    onBackPressed: {
        if edited { askLeave.open(); return true }
        return false
    }

    header: ToolBar {
        Label { text: edited ? "Note *" : "Note"; stretch: 1; fontSize: Theme.titleFontSize }
        ToolButton {
            icon.source: "icons/more_vert.svg"
            Accessible.name: "More"
            onClicked: { more.open() }
            Menu {
                id: more
                MenuItem { text: "Save"; enabled: edited; onTriggered: { save() } }
                MenuItem { text: "Revert"; enabled: edited; onTriggered: { draft = saved } }
            }
        }
    }

    TextArea {
        anchors.fill: parent
        anchors.margins: 16
        text: draft
        onTextChanged: { draft = text }
    }

    MessageDialog {
        id: askLeave
        title: "Unsaved changes"
        text: "Save your changes before leaving?"
        buttons: MessageDialog.Save | MessageDialog.Discard | MessageDialog.Cancel
        onButtonClicked: {
            if button == MessageDialog.Save { save(); leaving = true }
            if button == MessageDialog.Discard { draft = saved; leaving = true }
        }
    }
}
```

`onBackPressed` returning `true` keeps the key: the page stays and the question
goes up. (With a Navigator, the routed page's `onBackPressed` is asked the same
way before its stack pops.) A real app would then pop the page where `leaving`
is set.

Next: [Delegates and views](10-delegates-and-views.md).
