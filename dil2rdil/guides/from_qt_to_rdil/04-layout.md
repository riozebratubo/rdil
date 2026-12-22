# 4. Layout

Layout in rdil is deliberately close to Qt Quick's, so most screens port with
few changes. This chapter lists what is the same, what is a rdil extra, and the
handful of places where rdil is stricter.

## Sizes: `width`, `implicitWidth`, and what "reading" means

In QML, `width` is the size input *and* what you read. In rdil, **reading
`width`/`height` (and `x`/`y`) gives what layout worked out**; the size input is
what you wrote. Consequences:

- `x`, `y`, `width`, `height` in an `alias` are **read-only** (layout decides them).
- A read of `x.width` is: the bound value where `x` has a plain binding and
  nothing sizes it from outside; its implicit size for a Text, Image or
  positioner with no binding; layout geometry otherwise. This matches how Qt
  code usually reads.
- A component's **root may read `parent`** (`parent.width`, anchors to its holder).
- An item's size may come from its own children's laid-out size (a Row's
  width) — rdil measures it, instead of reporting a binding loop.
- `implicitWidth`/`implicitHeight` are measured on demand and can't be aliased.
- Reading geometry costs a layout pass, and `rdilc` **counts passes** per screen.
  A binding that changes an element's size lays the whole screen out again
  (every page of a StackLayout, shown or not). Keep size-changing bindings to
  what needs them. A label that counts rows and changes width every time costs
  a full layout each change.

## Anchors

Same as QML — lines (`left right top bottom horizontalCenter verticalCenter
baseline`), `fill`, `centerIn`, margins, offsets, with QML's precedence. Differences:

- The set of lines an element follows is **fixed when built**; use a state's
  `AnchorChanges` to change them, or give an anchor by a condition
  (`anchors.right: send.visible ? send.left : parent.right`).
- A line can't be read or assigned.
- Anchors in a **layout** child are a compile error, as QML says they should
  be — with the Qt-style exceptions covered when a port needs them: in a
  ToolBar/Pane content `anchors.fill: parent` becomes `Layout.fillWidth/Height`;
  `anchors.centerIn: parent` becomes centred alignment.
- `rdilc` warns when an anchor makes `width` ignored, and reports **anchor
  cycles** by name.
- Anchors on an element inside a repeated block may follow its parent.

## Positioners and layouts

| Qt | rdil |
| --- | --- |
| `Row`, `Column`, `Flow`, `Grid` | same; children keep the size they measure to |
| `RowLayout`, `ColumnLayout`, `GridLayout` | same names, `Layout.*` attached |
| `StackLayout` | same; hidden pages still have geometry to read |
| `Layout.fillWidth/Height`, `preferred*`, `minimum*`, `maximum*`, `margins`, `alignment`, `row/column/rowSpan/columnSpan`, `horizontalStretchFactor/verticalStretchFactor` | same, with QML's sharing rules |
| `Layout.fillWidth` (read back) | **cannot be read** (it can also be "not written") |
| `LayoutMirroring.enabled/childrenInherit`, `layoutDirection` | same; cannot be read back |
| — | `stretch`, `alignment`, `width: fill` — rdil-native ways to say the same |

Details:

- `RowLayout`/`ColumnLayout` space children **5 dp** apart by default (as Qt);
  rdil's own `HorizontalLayout`/`VerticalLayout` put none.
- A layout **clips nothing** by default, as Qt's never do: a TextField's
  floating label rides above the layout's top edge. Write `clip: true` on a
  layout to cut what reaches past it. A `ScrollView` always clips.
- In a `Row` or `Column`, `stretch`, `Layout.*`, anchors and `x/y` on a child are
  compile errors (each would do nothing). An `alignment` inside a Flow or Grid,
  or `"stretch"` in a Row/Column, too.
- A `Row` child's `y` and a `Column` child's `x` are honoured.
- A `RowLayout`'s implicit height is measured at the width it has, so a wrapping
  `Text` with `Layout.fillWidth` makes the row as many lines tall as it wraps to.
- **A layout has no background of its own**; put a `Rectangle` behind it. (Qt
  layouts don't either — but `VerticalLayout` here is a container that "takes a
  background" in native syntax. Use a `Rectangle` in ported code.)
- A **`Flow` whose height feeds its own width** is a real layout cycle. Anchor it
  to its parent's edges (`anchors.left/right: parent.left/right`) instead of
  binding `width` through the same root.
- `GridLayout` is modelled coarsely: a chain through a grid can be charged more
  layout passes than strictly needed.
- `SplitView` panes aren't layout children: `Layout.preferredWidth` does nothing
  there; use `implicitWidth`/`implicitHeight`, or `SplitView.preferredWidth`.

## Text sizing and wrapping

- `Text` sizes to its content; `wrapMode: Text.WordWrap` wraps at the width it
  gets; `elide: Text.ElideRight` truncates. `Text.WrapAtWordBoundaryOrAnywhere`
  is accepted.
- Text `clip` works. `horizontalAlignment`/`verticalAlignment` take the Qt
  constants or `"start"/"center"/"end"`.
- `TextInput`/`TextEdit` whose size follows their content is **not laid out
  again as you type**. Give them a size or bind to `contentWidth/contentHeight`.
- A `Text`'s written `AlignLeft` is mirrored with the layout, as in QML; left unwritten it follows each
  paragraph's direction. Reordering a line that mixes directions needs `TEXT bidi` (chapter 9).

## Scrolling: `Flickable`, `ScrollView`

- `Flickable` with `contentWidth/contentHeight`, `boundsBehavior`, `flickableDirection`,
  `flickDeceleration`, `maximumFlickVelocity`, `interactive`, `clip` — as Qt.
- The fling curve is **Android's `OverScroller`** with least-squares velocity,
  so it feels native (not Qt's). This is deliberate.
- Every `Flickable`, `ScrollView`, `ListView`, `GridView` and `TableView` is
  **elastic** by default (`DragAndOvershootBounds`, Qt's default — rdil's
  `ScrollView` used to stop at its ends): a finger pulls the content past an
  end and a flick throws it past, and it springs back — a mouse drag and its
  throw too; **the wheel never goes past an end**. `boundsBehavior: Flickable.StopAtBounds` turns it
  off for a view; a `TextArea` scrolling its own text takes `bounce: false`.
  `SwipeView` stops at its first and last page, as Qt's does.
- **`contentX`/`contentY` are set from handlers and cannot be bound.** In a
  `ScrollView`, `offset` is the scroll position.
- `ScrollView` takes exactly one child in native syntax; in QML-style ports a
  `ScrollView { TextArea {...} }` fills it. A standalone `ScrollBar` may be given
  to a view by id (`ScrollBar.vertical: bar`) and customised. A view has no bar
  unless one is written -- except a bare `ScrollView { TextArea {} }`, which the
  TextArea hands its own, themed, auto-hiding bar.
- Nested scroll views follow Android's arbitration: the inner one keeps the
  gesture, unless it's already at the end it's dragged toward and may not be
  pulled past it (`StopAtBounds`) — then the outer one scrolls. An elastic inner
  view keeps the drag and bounces, as in Qt. A `TextArea`'s own text is the
  exception: at its ends it hands the drag to a page around it that scrolls the
  same way, so it never traps a form.
- A view's content size is an estimate until every row has been measured, and
  rows are measured along the view only.

## Safe area, keyboard, edge-to-edge

Not layout in Qt Quick's sense, but you'll need them on Android:

- `Screen.safeTop/Bottom/Left/Right` are what the system bars and cutout cover
  (in dp). `Screen.keyboardHeight` and `Screen.visibleHeight` cover the soft keyboard.
- The default is a **safe-area layout**. `ApplicationWindow { edgeToEdge: true }`
  is Qt's model of a full-bleed window: a `ToolBar` that is the window's
  `header` pads its content by `safeTop`, a footer by `safeBottom`, and what the
  window shows between the bars is inset by whatever the bars don't cover.
- A ToolBar that is neither top nor bottom of the window says
  `position: ToolBar.Footer` and is not padded.
- Popups and Dialogs that centre themselves lay out in what the soft keyboard
  leaves ("keyboard avoidance"); tap-to-focus and IME are supported.
- `Screen.orientation`, `Screen.width/height`, `Screen.darkMode`,
  `Screen.fontScale` are readable in bindings and recompute exactly when they change.

```dil
GridLayout { columns: Screen.orientation == "landscape" ? 4 : 2 }
```

## Porting notes for layout

- A `parent.width`-based QML idiom usually works as is; check with the preview's
  inspector for measure/arrange counts if a screen feels slow.
- If you had a wrapper `Item` around an `Image`, it can go: `Image` holds
  children and anchors inside it.
- QML `Item` sized by `childrenRect` → `childrenRect` reads as the implicit size.
- rdil flags **binding-loop-like** layout cycles at build time; treat them as
  bugs to restructure (compute from inputs, not from the laid-out result).
