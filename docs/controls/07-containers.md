# 7. Containers and windows

Controls that hold other controls: **ApplicationWindow** is the whole screen,
**Page** one screen among several, **Pane**, **Frame** and **GroupBox** are
surfaces to put things on, **ToolBar** is the row of a screen's own actions,
**SplitView** puts panes side by side with a handle between them, and
**Window** is a second window. **ScrollView**, built into the language, is
covered where it meets them.

![Containers in material](images/containers-material.png)

One rule covers all of them: **what is written inside goes into the
container's content**, which is a column (Pane, Frame, GroupBox, Page, Popup) or
a row (ToolBar, MenuBar, TabBar) laid out for you, inside the container's
padding. Several children are stacked by that layout; a child that wants
`anchors` or `x`/`y` is placed against the content area instead.

## ApplicationWindow

The whole screen, with a menu bar, a header and a footer round what is shown.
Most apps' root component is one.

```dil
Inbox : ApplicationWindow {
    id: app
    property int unread: 3

    header: ToolBar {
        ToolButton { icon.source: "icons/menu.svg"; Accessible.name: "Menu" }
        Label { text: "Inbox ({unread})"; stretch: 1; fontSize: Theme.titleFontSize }
        ToolButton { icon.source: "icons/search.svg"; Accessible.name: "Search" }
    }

    footer: TabBar {
        TabButton { text: "All" }
        TabButton { text: "Unread" }
    }

    Label { anchors.centerIn: parent; text: "No mail" }
}
```

`header`, `footer` and `menuBar` are **slots**: a window that writes none of
them has none of them and pays for none. What is written inside fills what the
bars leave. A ToolBar or TabBar given to the `footer` is a footer bar
automatically (it pads itself clear of the navigation bar, and a TabBar draws
its line along the top).

What the root window does besides:

- **The Theme's inputs.** `Material.theme`, `Material.primary` and
  `Material.accent` written on it set the Theme for the whole app
  ([chapter 1](01-styles-and-theme.md#dark-mode)), and in a style that follows
  the system's dark mode it keeps `Theme.dark` in step.
- **Full screen.** `visibility: Window.FullScreen` hides the status and
  navigation bars (sticky immersive mode); `Window.Windowed`, the default, is
  the ordinary window. `hideNavigationBar: true` hides only the navigation bar.
  While either is on, `topGapColor` paints the band a camera cutout leaves
  (set it to the header's colour and the bar seems to reach the top edge); the
  status bar icons over it go black or white to contrast.
- **Edge to edge.** `edgeToEdge: true` lays the screen out under the system
  bars, as a window on a phone is, and a ToolBar at the top or bottom pads
  itself by the safe area so its colour reaches the edge and its content stays
  clear. On Android the status bar icons go black or white to contrast with
  what the app paints under them (the header, usually), read from the frame
  itself, so no `topGapColor` is needed.
- **The shared tip.** It holds the `ToolTip { shared: true }` the attached
  `ToolTip.*` properties speak to.

```dil
Reader : ApplicationWindow {
    id: app
    property bool reading: false

    visibility: reading ? Window.FullScreen : Window.Windowed
    color: reading ? "#000000" : Theme.pageColor

    header: ToolBar {
        visible: !reading
        Label { text: "Book"; stretch: 1 }
        ToolButton { text: "Read"; onClicked: { app.reading = true } }
    }

    MouseArea {
        anchors.fill: parent
        enabled: reading
        onClicked: { app.reading = false }
    }
}
```

`title` and `visible` are taken and do nothing -- there is one window on a
phone and it is always up; the launcher names it, from the app's manifest. `minimumWidth`, `minimumHeight`,
`maximumWidth` and `maximumHeight` (dp) limit how far the user may drag the
window on a desktop, on top of the manifest's `min_size`; on a phone they are
only read by whoever wants them (a layout that switches at a width). Windows
is checked; the Linux and macOS hosts apply them too but are not yet compiled
or run. `screen` is the monitor it is on, on a desktop; assigning one moves it.

| property | default | |
|---|---|---|
| `color` | `Theme.pageColor` | what is behind everything |
| `visibility` | `Window.Windowed` (2) | `Window.FullScreen` (5) |
| `edgeToEdge`, `hideNavigationBar` | false | |
| `topGapColor` | transparent ("not set") | |
| `Material.theme`, `Material.primary`, `Material.accent` | not written | the Theme's inputs |
| `minimumWidth`, `minimumHeight`, `maximumWidth`, `maximumHeight` | 0, 0, 16777215, 16777215 | the desktop window's size limits (Windows; Linux and macOS uncompiled) |
| `title`, `flags` | | accepted |
| `screen` | | a `screeninfo`, on a desktop |

Slots `background`, `menuBar`, `header`, `footer`.

## Page

One screen of several -- what a StackView pushes and a SwipeView swipes -- with
a header and a footer of its own:

```dil
Detail : Page {
    property string name: "Ada Lovelace"
    title: name

    header: ToolBar {
        Label { text: name; stretch: 1; fontSize: Theme.titleFontSize }
    }

    VerticalLayout {
        width: fill
        padding: 16
        spacing: 8
        Label { text: "Born 1815, London" }
        Label { text: "Wrote the first published program"; wrapMode: "WordWrap"; width: fill }
    }

    footer: ToolBar {
        Button { text: "Edit"; flat: true }
        Item { stretch: 1 }
        Button { text: "Share"; highlighted: true }
    }
}
```

A Page **fills** what holds it -- a StackView, a SwipeView, an
ApplicationWindow -- and its content is given the room the bars leave, so a
page longer than the screen is the content's to scroll (put a ScrollView in
it), never something that pushes the footer off the bottom.

`title` is kept: nothing draws it; a header reads it
(`text: stack.currentItem.title`). `background` (a colour, `Theme.pageColor`,
or the slot) and `padding` round it off; `spacing` (0, ) is the room
between a shown header and the content and between the content and a shown
footer, as a Page puts it. Slots `background`, `header`, `footer`.

## Pane

A surface to put things on: the Theme's surface colour, rounded, with padding.
It is solid to a press, as a Frame, a GroupBox, a Page, a ToolBar, a MenuBar
and a TabBar are: a click on an empty part of one is not passed to what lies
under it. (A Label is not: it is text.)

```dil
Summary : Pane {
    VerticalLayout {
        width: fill
        spacing: 4
        Label { text: "Today"; fontSize: Theme.titleFontSize }
        Label { text: "3 roasts, 1.2 kg"; color: Theme.onSurfaceVariant }
    }
}
```

A Pane fills the width it is given and is as tall as what it holds plus the
padding.

| property | default | |
|---|---|---|
| `background` | `Theme.paneColor` | the fill -- or the slot |
| `outline`, `outlineWidth` | none | a rim |
| `cornerRadius` | `Theme.radius` | |
| `padding`, `horizontalPadding`, `verticalPadding`, `leftPadding`... | `Theme.framePadding` | |
| `spacing` | `Theme.spacing` | between children |
| `Material.background` | `background` | the long spelling of the fill |
| `Material.elevation` | `Theme.paneElevation` (0) | `material2` throws a shadow for it |

## Frame

A Pane with a rim and no fill:

```dil
Notice : Frame {
    Label { text: "Your trial ends in 3 days"; width: fill; wrapMode: "WordWrap" }
}
```

Its properties are a Pane's, with `background` transparent and the rim
`Theme.frameOutline` at `Theme.frameOutlineWidth`.

A Frame round a list wants its rows to reach the rim; give it `padding:
Theme.frameOutlineWidth` (just enough not to be drawn over) instead of the
usual padding -- [chapter 10](10-delegates-and-views.md) does.

## GroupBox

A Frame with a title over it:

```dil
Network : GroupBox {
    property bool wifi: true
    property bool bluetooth: false
    title: "Network"

    VerticalLayout {
        width: fill
        Switch { text: "Wi-Fi"; checked: wifi; onToggled: { wifi = checked } }
        Switch { text: "Bluetooth"; checked: bluetooth; onToggled: { bluetooth = checked } }
    }
}
```

The `label:` slot replaces the title with an element of your own, shown
whatever `title` says -- the *checkable group box*, where a check box in the
title turns the group on:

```dil
Sync : GroupBox {
    readonly property bool sync: syncBox.checked
    property int changes: 0
    onSyncChanged: { changes += 1 }

    label: CheckBox { id: syncBox; text: "Sync automatically"; checked: true }

    VerticalLayout {
        width: fill
        enabled: sync
        RadioButton { text: "Over Wi-Fi only"; checked: true }
        RadioButton { text: "Over any network" }
    }
}
```

`enabled: sync` on the layout greys out and silences everything in it at once.

Notice how the state gets out of the check box: `checked: sync` binds it,
and the group could read it back by its id. The element given to a slot
takes handlers like any other element (since 2026-10-19; rdilc refused them
before), so the simplest way to send the change back is a handler on the
check box itself:

```dil
Sync2 : GroupBox {
    property bool sync: true

    label: CheckBox { text: "Sync automatically"; checked: sync; onToggled: { sync = checked } }

    VerticalLayout {
        width: fill
        enabled: sync
        RadioButton { text: "Over Wi-Fi only"; checked: true }
        RadioButton { text: "Over any network" }
    }
}
```

Anything that must *happen* when the setting changes can then hang on
`onSyncChanged`, on the component's own property. A control named only inside
a slot (`Item { GroupBox { label: CheckBox { } } }`) is found like any other;
before 2026-10-19 that was reported as `unknown element 'CheckBox'` unless
the file named the control somewhere else too.

Its properties are a Frame's plus `title`, `titleColor`
(`Theme.titleColor`), `titleFontSize` (`Theme.labelFontSize`) and `spacing`
between the title and the frame (`Theme.groupBoxSpacing`). Slots `label` and
`background` (an element drawn behind the content, under the title). Given a
height -- or `Layout.fillHeight` -- the frame and its content stretch to it.

A disabled Pane, Frame or GroupBox keeps its background: what is
inside shows that it is off.

## ToolBar

The row of a screen's own controls, at the top of a page or at its foot. What
is written inside goes in a **row**, so `stretch: 1` on one child gives it the
room that is left:

```dil
EditorBar : ToolBar {
    property bool modified: true

    ToolButton { text: "<"; Accessible.name: "Back" }
    Label { text: modified ? "Draft *" : "Draft"; stretch: 1; fontSize: Theme.titleFontSize }
    ToolButton { icon.source: "icons/share.svg"; Accessible.name: "Share" }
    ToolButton { icon.source: "icons/more_vert.svg"; Accessible.name: "More" }
}
```

A **Label** and a **ToolButton** on a bar are drawn in the bar's own inks,
`Theme.toolBarLabelColor` and `Theme.toolBarButtonColor`: the page's where the
bar is the page's colour, what reads on the bar where it is not (white on
materialp's indigo). A Label at either end keeps `Theme.toolBarLabelInset`
clear of the bar's edge, and a **Button** stands at its own height in the
middle of the bar instead of filling it, and as clear of the bar's edge as a
Label when it is the first or the last thing on it. A Label that takes the
room the buttons leave (`stretch`) is cut with an ellipsis where that room
ends, so a long title never pushes the buttons after it off the bar. Each of
these gives way to what the element says itself (`Material.foreground`, a
padding, `alignment` or a `height`, a `Layout.*` margin, an `elide` or a
`wrapMode`).

On a bar of a colour of your own, write `Material.background` (its colour) and
`Material.foreground` (what everything on it is drawn in) on the bar:

```dil
BrandBar : ToolBar {
    Material.background: "#1565c0"
    Material.foreground: "#ffffff"
    ToolButton { icon.source: "icons/menu.svg"; Accessible.name: "Menu" }
    Label { text: "Roaster"; stretch: 1; fontSize: Theme.titleFontSize }
}
```

| property | default | |
|---|---|---|
| `color` | `Material.background` = `Theme.toolBarColor` | |
| `barHeight` | `Theme.toolBarHeight` | at least this tall |
| `padding`, `spacing` | `Theme.toolBarPadding`, `spacing` | |
| `position` | `ToolBar.Header` | `ToolBar.Footer` pads for the navigation bar in an edge-to-edge window; set by itself when given to a `footer:` |
| `safeTop`, `safeBottom`, `safeLeft`, `safeRight` | the safe area, edge to edge only | what it pads by |
| `Material.elevation` | `Theme.toolBarElevation` | flat by default; raised, a shadow in the styles that draw one (material2, materialp) |

Slot `background`.

## SplitView

Two or more panes side by side, with a handle between each pair, dragged to
give one pane room and take it from the other.

![SplitView](images/split-material.png)

```dil
Mail : SplitView {
    Pane {
        implicitWidth: 160
        minWidth: 100
        Label { text: "Folders" }
    }
    Pane {
        Label { text: "Messages" }
    }
}
```

Each pane's `implicitWidth` is the room it would like and `minWidth` the least
it will take; what asks for nothing shares what is left. The attached
`SplitView.preferredWidth`, `SplitView.minimumWidth`,
`SplitView.maximumWidth` and `SplitView.fillWidth` are taken too, and a handler
may write them at any time -- the panes are placed again the next frame. A drag
moves the boundary between two panes and nothing else, and writes the sizes
back into `preferredWidth`, so a screen can keep them:

```dil
Workbench : Item {
    persist property real editorHeight: 240

    SplitView {
        orientation: Dil.Vertical
        Pane {
            id: editor
            SplitView.preferredHeight: editorHeight
            SplitView.minimumHeight: 80
            onHeightChanged: { editorHeight = editor.height }
            Label { text: "Editor" }
        }
        Pane {
            SplitView.fillHeight: true
            Label { text: "Console" }
        }
    }
}
```

The attached `SplitView.*` properties need the SplitView to be an element
written in the screen: on the children of a component whose *root* is the
SplitView (`Workbench : SplitView { Pane { SplitView.preferredHeight: ... } }`)
rdilc does not see a SplitView parent and refuses them, so the root here is a
plain Item.

From the keyboard each handle is a Tab stop (unless `interactive` is false):
the arrows along the split move it 16 dp, Home and End as far as the panes on
its two sides let it.

`orientation` is `Dil.Horizontal` (panes across, the default) or
`Dil.Vertical`. Changed at run time, the panes are shared out again along the
new axis from what they ask for.
The panes are the screen's own elements, written inside, not a repeated
block.

`handle:` element is not taken; what it would draw is these properties:
`handleWidth`, `handleColor`, `handleHoverColor`, `handlePressedColor`, the grip
across its middle (`gripColor`, `gripLength`, `gripThickness`,
`gripPressedLength`, `gripPressedThickness`) and `handleGrabMargin`, how far
past the drawn line a finger still grabs it (unset, a handle thinner than 8 is
grabbed as if it were 8). `interactive: false` freezes the panes. `hoveredHandle`, `draggedHandle` and `count` read back what is
happening.

## ScrollView

Built into the language rather than `controls/`, but it is what a long
screen of controls goes in:

```dil
LongForm : ScrollView {
    VerticalLayout {
        width: fill
        padding: 16
        spacing: 12
        TextField { placeholderText: "Name"; topInset: 0 }
        TextArea { placeholderText: "Address"; height: 120 }
        Switch { text: "Subscribe" }
    }
}
```

A ScrollView always clips, sizes its one child to its width (a one-axis view),
and draws the Theme's scroll bar colours (`Theme.scrollBarColor`,
`scrollBarPressedColor`, `scrollBarTrackColor`). A TextArea in a ScrollView is
scrolled by the view. A TextField with a floating label first in one writes
`topInset: field.labelOverhang` so the label is not clipped. See *ScrollView*
and *ScrollBar and ScrollIndicator* in the reference.

A Pane, a Frame, a GroupBox and a Page take their fill as `color` as well as `background`, the name a Dialog, a ToolBar and a Drawer have it under; a Label takes its ink as `textColor` as well as `color`, the name the buttons and the fields have it under. The older name follows the newer until it is written itself.

## Window

A second window. On a desktop it is a real window of its own -- titled, sized,
movable, with its own keys and pointer -- owned by the app's window; on a
phone, where there is one window, it is drawn over the whole screen, modal.

```dil
Main : ApplicationWindow {
    id: app
    property bool exporting: false

    Button { text: "Export..."; onClicked: { exportWindow.show() } }

    Window {
        id: exportWindow
        title: "Export"
        width: 420
        height: 240
        modality: Dil.ApplicationModal
        onClosing: (close) => { if exporting { close.accepted = false } }

        VerticalLayout {
            width: fill
            padding: 16
            spacing: 12
            Label { text: exporting ? "Exporting, please wait" : "Ready to export" }
            HorizontalLayout {
                spacing: 8
                Button { text: "Start"; highlighted: true; enabled: !exporting; onClicked: { app.exporting = true } }
                Button { text: "Close"; onClicked: { exportWindow.close() } }
            }
        }
    }
}
```

It stays hidden until `show()` (or `showNormal()`, `showMaximized()`,
`showFullScreen()`, `showMinimized()`). `close()` asks `onClosing` first, as
is usual -- `close.accepted = false` keeps it up -- and so does the user
closing it, by the window's close button or Back. `hide()` takes it down
without asking. `raise()`, `lower()` and `requestActivate()` do what they say on a
desktop.

| property | | |
|---|---|---|
| `title` | string | the desktop window's title |
| `modality` | int | `Dil.NonModal`, `Dil.WindowModal`, `Dil.ApplicationModal` (always modal on a phone) |
| `flags` | int | `Dil.Dialog`, `Dil.Tool`, `Dil.FramelessWindowHint`, `Dil.WindowStaysOnTopHint`; read when it is shown |
| `x`, `y`, `width`, `height` | | where and how big on a desktop (dp); centred over the app's window when x and y are not written |
| `minimumWidth`, `minimumHeight`, `maximumWidth`, `maximumHeight` | 0, 0, 16777215, 16777215 | the desktop window's size limits, as ApplicationWindow's: the user's drags stop there, and a window outside them is brought into them (Windows; Linux and macOS written, not yet compiled). Nothing on a phone |
| `color` | `Theme.pageColor` | |
| `shown` | bool | up or not |
| `screen` | | the monitor it is on |

Each Window may have a `Navigator` of its own
([chapter 8](08-navigation.md#navigator-and-routes)). `samples/multiwin` shows
all of it.

## Putting it together: a two-pane app

A shell that is a list beside a detail on a wide screen and a single column on
a phone -- ApplicationWindow, ToolBar, SplitView, Pane and Frame together, the
layout switched by one binding on the window's width.

```dil
Shell : ApplicationWindow {
    id: app
    readonly property bool wide: app.width > 700
    property int selected: 0
    property list<string> folders: ["Inbox", "Sent", "Drafts", "Trash"]

    header: ToolBar {
        Label { text: folders[selected]; stretch: 1; fontSize: Theme.titleFontSize }
    }

    SplitView {
        visible: wide
        Pane {
            implicitWidth: 220
            minWidth: 160
            VerticalLayout {
                width: fill
                for name[i] in folders {
                    ItemDelegate {
                        text: name
                        highlighted: i == selected
                        onClicked: { app.selected = i }
                    }
                }
            }
        }
        Pane {
            Label { text: "Messages in {folders[selected]}" }
        }
    }

    VerticalLayout {
        visible: !wide
        width: fill
        padding: 16
        spacing: 12
        Frame {
            padding: Theme.frameOutlineWidth
            VerticalLayout {
                width: fill
                for name[i] in folders {
                    ItemDelegate {
                        text: name
                        highlighted: i == selected
                        onClicked: { app.selected = i }
                    }
                }
            }
        }
    }
}
```

A real app pushes the message list as a page on a phone; that is the next
chapter.

Next: [Navigation](08-navigation.md).
