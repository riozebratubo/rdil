# 13. Mobile patterns

Six controls for the shapes a phone app is made of: a **NavigationBar** (or
**NavigationRail**, or a **NavigationSuite** that picks between them) to move
between top-level destinations, a **LargeTopAppBar** that shrinks as its list
scrolls, **pull to refresh** on any list, a **BottomSheet** with detents, an
**AutocompleteField** that suggests as you type, and **Skeleton** stand-ins
while data loads.

Every style draws them its own way; the knobs are in the [Theme
reference](theme-reference.md) under `nav*`, `appBar*`, `pull*`, `sheet*` and
`skeleton*`.

| | Material / Material You / Simple | Material 2 (material2) | Fluent | Cupertino |
|---|---|---|---|---|
| navigation mark | pill behind the icon | colour only | short accent line | colour only |
| app bar title | big title fades into the small one | same, on the tool bar colour | same | big title slides under, small one centred |
| pull to refresh | a disc comes down over the list | same | the list is pulled down, spinner in the gap | same as Fluent |
| bottom sheet | 28 dp corners, 32x4 handle | 8 dp corners | 8 dp corners | 14 dp corners, 36x5 grabber |
| skeleton | pulse | pulse | shimmer sweep | pulse |

## NavigationBar, NavigationRail and NavigationSuite

Three to five destinations, each a **NavigationItem** with an icon, a label and
an optional badge.

```dil fragment
ApplicationWindow {
    footer: NavigationBar {
        id: nav
        NavigationItem { icon.glyph: ""; text: "Home" }
        NavigationItem { icon.glyph: ""; text: "Mail"; badge: "3" }
        NavigationItem { icon.glyph: ""; text: "Alerts"; badgeDot: true }
    }
    StackLayout {
        anchors.fill: parent
        currentIndex: nav.currentIndex
        HomePage { }
        MailPage { }
        AlertsPage { }
    }
}
```

- `currentIndex` moves when an item is tapped; writing it moves the mark. `count`
  says how many items there are, and items added or removed at run time are
  counted again.
- `labelVisibility`: `"always"`, `"selected"` (only the current item's label) or
  `"never"`. The style picks the default; a NavigationItem's own
  `labelVisibility` overrides the bar's.
- NavigationItem: `icon.glyph` / `icon.source` / `icon.family` as any button,
  `selectedIcon.glyph` / `selectedIcon.source` drawn while it is current
  (Material's filled icon), `badge: "12"` for a large badge, `badgeDot: true` for
  a small one.

A **NavigationRail** holds the same items in a column down the start edge, with
a `header:` slot above them (a menu button, a floating action button) and
`railAlignment: "top"` or `"center"`.

A **NavigationSuite** shows a bar on a narrow screen and a rail on a wide one,
with the page beside it:

```dil fragment
NavigationSuite {
    id: suite
    anchors.fill: parent
    NavigationItem { icon.glyph: ""; text: "Home" }
    NavigationItem { icon.glyph: ""; text: "Mail" }
    content: StackLayout {
        currentIndex: suite.currentIndex
        HomePage { }
        MailPage { }
    }
}
```

`layoutType` is `"auto"` (a rail from `breakpoint` dp wide: the style's
`navSuiteBreakpoint`, 600), `"bar"` or `"rail"`; `isRail` says which shows.

## LargeTopAppBar

A top bar that collapses, hides or pins as its list scrolls.

```dil fragment
Page {
    header: LargeTopAppBar {
        title: "Inbox"
        scrollTarget: list
        scrollBehavior: "exitUntilCollapsed"
        navigationIcon: ToolButton { text: "☰" }
        ToolButton { text: "⌕" }          // actions go at the end
    }
    ListView { id: list; ... }
}
```

- `scrollTarget`: any ListView, GridView, ScrollView or Flickable.
- `scrollBehavior`:
  - `"exitUntilCollapsed"` (default): scrolling up shrinks the bar to its
    collapsed height before the list moves; it grows back once the list is at
    its top and is pulled further.
  - `"enterAlways"`: the whole bar slides away on the way up and comes back on
    any scroll down, wherever the list is.
  - `"pinned"`: it never moves; it only changes colour once content is under it.
- `size: "large"` (default) or `"medium"`.
- Read `collapsedFraction` (0 expanded, 1 collapsed), `barHeight`, `scrolled`;
  call `expand()` or `collapse()`.
- Let go part way, it settles to the nearer end (enterAlways anywhere;
  exitUntilCollapsed while the list is at its top).
- The mouse wheel moves it as a finger does; the app scrolling the list itself
  (`positionViewAtIndex`, the list's keys) does not.

The bar takes the part of the scroll it uses, as Android's nested scrolling
does, so rows follow the finger exactly while the bar changes height above
them.

## Pull to refresh

On the list itself:

```dil fragment
ListView {
    model: vm.rows
    pullToRefresh: true
    refreshing: vm.loading
    onRefresh: { vm.reload() }
}
```

or around it, which also lets you draw your own indicator:

```dil fragment
PullToRefresh {
    anchors.fill: parent
    refreshing: vm.loading
    onRefresh: { vm.reload() }
    ListView { model: vm.rows }
}
```

- A drag down at the list's top pulls; let go past the style's `pullThreshold`
  (Material: 80 dp) and `onRefresh` runs.
- `refreshing` is yours: set it true while the refresh runs (the indicator holds
  out), false when it is done (the indicator goes). If it never turns true, the
  indicator goes back by itself after half a second.
- `pullToRefresh`, `refreshing`, `pullDistance` (dp) and `refreshCount` work on
  Flickable, ListView, GridView and ScrollView.
- PullToRefresh adds `pullDistance`, `progress` (1 at the threshold) and an
  `indicator:` slot. Without an `indicator:` the style draws its own.

## BottomSheet

A panel that rises from the bottom and rests at its detents.

```dil fragment
BottomSheet {
    id: sheet
    detents: [0.5, 1.0]            // half the room, then all of it
    ListView { anchors.fill: parent; model: 50; ... }
}
Button { text: "Details"; onClicked: { sheet.open() } }

// Persistent: always there, peeking 96 dp, never dismissed.
BottomSheet { modal: false; detents: [96, 0.5, 1.0]; ... }
```

- `detents`, lowest first: above 1 is dp, 1 or below a share of the room (the
  screen less `Theme.sheetTopInset`).
- `currentDetent` (-1 shut) can be read or written; `snapTo(i)`, `open()`
  (the first detent), `close()`. `sheetHeight` is how tall it shows.
- `modal` (default true): a scrim, every press taken, shut by a tap on the scrim
  or Back. Not modal: the screen beside it keeps working and it starts at its
  first detent.
- `dismissible` (modal sheets' default): a drag down past the lowest detent
  shuts it.
- `dragHandle` (default true): the style's handle at the top. Dragging it moves
  the sheet, and tapping it steps through the detents.
- A list inside hands the drag over: dragging up raises the sheet to its top
  detent before the list scrolls, and pulling down at the list's top lowers it.
  With no list inside, the whole sheet can be dragged.
- `opened()` and `closed()` callbacks.

## AutocompleteField

A text field with suggestions underneath.

```dil fragment
AutocompleteField {
    placeholderText: "Country"
    model: ["Argentina", "Brazil", "Chile", "Colombia"]
    onActivated: (index) => { pick(model[index]) }
}

// The app supplies the rows (a server lookup, say)
AutocompleteField {
    filtering: false
    model: vm.hits
    onTextEdited: { vm.lookup(text) }
}
```

- With `filtering` (default), the rows are the `model` entries matching the
  text: `filterMode: "contains"` (default) or `"prefix"`, case-insensitive unless
  `caseSensitive`, at most `maxSuggestions` (0: all), none until
  `minimumLength` characters (1) are typed.
- The list opens as you type and on Down. Up and Down move through it, Return or
  a tap takes the row, Escape shuts it; it also shuts when the field loses focus.
- Taking a row writes it into the field and says `activated(index)`, where the
  index is into `model`. Return with no row highlighted says `accepted()`.
- `suggestions`, `count`, `highlightedIndex` and `opened` can be read; `open()`,
  `close()` and `pick(i)` can be called. A `delegate:` draws each row your way.
- The list looks like a ComboBox's in the same style.

## Skeleton

Placeholder shapes while content loads.

```dil fragment
RowLayout {
    spacing: 12
    Skeleton { shape: "circle"; width: 40; height: 40 }
    Skeleton { shape: "text"; lines: 2; Layout.fillWidth: true }
}
Skeleton { width: fill; height: 160 }     // a card's picture
```

- `shape`: `"rect"` (the style's small corner, or `radius`), `"circle"`, or
  `"text"`: `lines` bars of `lineHeight` with `lineSpacing` between them, the
  last one `lastLineWidth` (0.6) of the width.
- `animation`: `"pulse"`, `"shimmer"` or `"none"`; the style chooses by default.
  Every skeleton on screen runs on the same clock, so a list of them pulses (or
  shimmers) together. `running: false` holds them still, and one that is not
  visible requests no frames.
- `color`, `highlightColor`, `period` (ms).
