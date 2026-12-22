# 7. Input, animation and states

## Pointer input

rdil routes raw events (each Android finger; mouse in the preview) through the
element tree the way QML does:

- A press is offered to handlers from the top down: children before parents,
  higher `z` before lower, later siblings before earlier ones.
- **`onClicked` on any element** is a tap handler; it takes the press, so a tap
  where items overlap reaches only the top one. It fires on lift inside the
  element without exceeding the drag threshold (8 dp).
- `enabled: false` keeps every pointer out of the element and its subtree
  (the press goes to what lies beneath). Read back, `enabled` and `visible` are
  QML's *effective* values (false inside anything disabled/hidden, or a page
  its StackLayout/SwipeView/StackView isn't showing) — polled once a frame.

| Qt | rdil |
| --- | --- |
| `MouseArea` (`onClicked`, `onPressed`, `drag.*`, `hoverEnabled`, `containsMouse`, `acceptedButtons`) | same, incl. `drag.target/axis/minimum*/threshold/active`; plus rdil's own `hovered`: `containsMouse` for a mouse only, false through a finger's press (what a control's `hovered` reads) |
| `TapHandler` (`onTapped`, `onDoubleTapped`, `onLongPressed`, `gesturePolicy`) | same (a hold past the threshold is a long press, not a tap); **`longPressThreshold` is in ms**, not seconds (qt2dil multiplies by 1000) |
| `DragHandler` | same, **no `target`** (bind geometry to `translation`) |
| `PinchHandler` | same, **no `target`**; two fingers only; `acceptedDevices`, `onScaleChanged` |
| `WheelHandler` | same, incl. `target`, `event.angleDelta`, `point.position` |
| `HoverHandler` | same |
| `MultiPointTouchArea` | same, up to `maximumTouchPoints` |
| `Drag.active`, `DropArea` | same; a DropArea with no `keys` also takes files and text dragged in from other apps (`onDroppedFiles` with `paths`, `onDroppedText` with `text`, instead of `drop.urls` / `drop.text`); `Drag.Automatic` (dragging out) is not there |
| `Flickable` (+ handlers) | same, Android fling |
| `Keys.forwardTo`, `Keys.priority`, `Keys.onShortcutOverride` | same (see Keyboard and focus) |

A press on a `ScrollView` is heard by it even if a child took it; it takes the
gesture over once the finger travels past the threshold along its axis. A finger
on coasting content stops it and taps nothing.

Handlers aren't part of the picture: no room, nothing painted, hearing presses on
the element's rectangle grown by `margin`. They can be inside anything, even a
Text or an Image.

Where the pointer differs from Qt Quick, on purpose (each was checked against
Qt 6.12 with the same random trees and gestures run through both):

- `enabled: false` on a `MouseArea` takes its children out too, like any
  element's (Qt's `MouseArea.enabled` is the area's own: what is inside it still
  hears presses).
- A child with a negative `z` is drawn under its parent and is pressed after it;
  in Qt it is drawn under it but still hears the press first.
- A `Flickable` or a list takes no press for itself until it is dragged, so a
  press on a bare part of it reaches a MouseArea drawn behind it (Qt's Flickable
  takes the press, and what is behind it hears nothing).
- A `TapHandler` beside a `MouseArea` under the same point: both hear a tap, as
  Qt does with a finger (with a mouse Qt 6.12 gives it to the TapHandler alone).
- `onExited` is said before the next `onEntered` (Qt mostly enters first), and an
  area is hovered again at once when a button is let go over it (Qt waits for
  the mouse to move).
- An area inside something with `enabled: false` is not hovered (in Qt it is).

## Keyboard and focus

- `focus`, `activeFocus`, `FocusScope`, the tab chain, `Keys.onPressed`,
  `Shortcut` — supported.
- `Keys.forwardTo: [a, b]` offers a key to those items in turn, before the
  handlers written beside it (each hears it through its own `Keys`, its own
  handling and KeyNavigation, and what holds it does not).
  `Keys.priority: Keys.AfterItem` lets the item's own handling — a field's
  typing — go first; `Keys.BeforeItem` is the default.
- A key is heard in Qt's order: `Keys`, then the item itself, then
  `KeyNavigation` — so a text field with `KeyNavigation.left` still moves its
  cursor, and focus moves on once the cursor is at the edge. A link works both
  ways unless the other end says otherwise (`KeyNavigation.right: b` makes Left
  on `b` come back), as in Qt. `KeyNavigation.priority` is not there.
- Shift+Tab passes over a `FocusScope` that is a tab stop itself and holds the
  focus, as Qt's chain does. One difference kept on purpose: a hidden item
  loses active focus (Qt lets an invisible item keep it).
  `Keys.onShortcutOverride: { accepted = true }` keeps the key from the
  Shortcuts and lets it through as an ordinary press.
- `Shortcut { sequence: "Ctrl+K, Ctrl+C" }` fires on the last of up to four
  presses, each within 1.5 s of the one before; a press that does not carry it on
  gives it up (and is an ordinary press), as does Escape (which is taken). A
  modifier pressed on its way is not a press. `context: Qt.ApplicationShortcut`
  hears it in any window; `Qt.WindowShortcut` is the default. There is no widget
  or item context.
- `|` and `&` work on whole numbers (32-bit, as JavaScript's), so a Keys handler
  can test `modifiers` with them.
- On Android a hardware key's `text` is what a US keyboard types; an editor with
  focus types through the **input method** instead.
- Typing in a popup: keys go to the popup's own tree while a field in it has
  focus; when the popup closes, editors release the keyboard and handles.
- Invisible items have no `activeFocus`. `Tab` moves focus, from a `TextField`
  or a `TextArea` too (**unlike Qt, a `TextArea`/`TextEdit` doesn't type a tab**).

## Text editing

`TextField`, `TextInput`, `TextEdit`, `TextArea` with selection handles, IME,
`echoMode` names (`Password`, `PasswordEchoOnEdit`, ...), `inputMethodHints`,
`inputMask`, `validator`. `TextEdit { textFormat: Text.MarkdownText / RichText; readOnly: true }`
is drawn with rich layout, supports `onLinkActivated`, selection and copy;
editing stays plain text (an edit by the user makes it plain).

`Text.linkActivated(link)` exists. Rich text: a subset of HTML and Markdown
handled by rdilc for literals and at run time for strings.

## Animation

Three ways to animate. Use the one that matches your QML.

### 1. QML's animation elements

```qml
Pulse : Item {
    property int pulses: 0
    Rectangle { id: dot
        SequentialAnimation on opacity {
            running: true; loops: Animation.Infinite
            NumberAnimation { to: 0.2; duration: 400; easing.type: Easing.InOutQuad }
            NumberAnimation { to: 1.0; duration: 400 }
        }
    }
}
```

`NumberAnimation`, `ColorAnimation`, `PropertyAnimation`, `SequentialAnimation`,
`ParallelAnimation`, `PauseAnimation`, `ScriptAction`, `PropertyAction`,
`SpringAnimation`, `SmoothedAnimation` and `Behavior on x { ... }` are present
with their Qt names; the reference's *Animation elements* section lists the
rest, so check it for `AnchorAnimation`, `ParentAnimation` and path animations
before relying on one. Easing: QML's `Easing.*` names, plus Slint/CSS names, `cubic-bezier(...)`.
`SpringAnimation` and `SmoothedAnimation` take QML's `spring`/`damping`/`mass`
and `velocity`/`duration` and feel like QML's, but run rdil's own physics (since
2026-10-16: a continuous damped oscillator and a speed-profile planner, with no
Qt code; the easing curves were rewritten from their definitions too). Their
tests compare against tables recorded from real Qt: a spring
lands within about 1% of QML's trace. See
[`docs/ANIMATION.md`](../../../docs/ANIMATION.md) for the guide.

### 2. rdil's `animate`

```dil
Rectangle {
    property bool open: false
    width: open ? 240 : 64
    color: open ? "#7a5af0" : "#2a2a34"
    animate width, color { duration: 250ms; easing: ease-out }
    onClicked: open = !open
}
```

Any change to an animated property — a binding recomputing, a handler
assignment, a state, a Rust setter — moves from the value on screen to the new
one. A change mid-animation restarts from where the value is. **Nothing animates
into the first frame.** `real` and `color` only; colours move premultiplied.
`duration` is required and takes a unit. `delay`, `iteration-count`, `direction`
exist.

### 3. Behavior

`Behavior on width { NumberAnimation { duration: 200 } }` is supported and is
the QML spelling of `animate`.

### Cost and time

- Animated geometry lays the screen out every frame it runs (the inspector
  shows it). Prefer `x/y/opacity/scale/rotation` for cheap motion, `width/height`
  only where needed.
- The clock is real time advanced by each frame's `dt`; 120 Hz animates as long
  as 60 Hz.
- A running animation is a slot that re-dirties itself until it arrives, so the
  dependency graph is unchanged. An app with nothing animating draws nothing.

## States and transitions

Both spellings work on a component's **root**, and `states` on any element is
lowered to a `StateGroup`.

QML's:

```qml
states: [
    State { name: "lit"; PropertyChanges { target: band; color: "#7a5af0" } },
    State { name: "open"; extend: "lit"
            PropertyChanges { target: band; width: root.wide }
            AnchorChanges { target: tag; anchors.left: undefined; anchors.right: parent.right }
            ParentChange { target: chip; parent: dock }
            StateChangeScript { name: "count"; script: { root.opened += 1 } } },
    State { name: "ringing"; when: root.alarm; PropertyChanges { target: band; opacity: 0.25 } }
]
transitions: [ Transition { from: "*"; to: "open"; reversible: true
                            NumberAnimation { properties: "width"; duration: 300 } } ]
```

Native:

```dil fragment
states [
    open : { drawer.height: 72; in { animate drawer.height { duration: 350ms } } }
    ringing when root.alarm : { pulse.color: "#e05a5a" }
]
Rectangle { id: drawer; onClicked: state = open }
```

- `state` is an enum property of the component (`MainScreenState` in Rust) of the
  state names plus `base`. The first state whose `when` holds is active;
  otherwise the state last assigned. `state = "open"` and `state = ""` work.
- Assigning a state that has `when` is a compile error (its condition decides it).
- **Leaving a state restores exactly**: each changed property gets one slot which
  writes the active state's value, or what the element says for itself.
- `PropertyChanges { explicit: true; restoreEntryValues: false }` work.
- **Not yet:** a `when` state can't be assigned; a state reads as an enum, not a
  string; inside a repeated block an `animate` works (per copy) but a state or
  transition cannot name what's in one; a base with states and a derived one that
  adds some is an error (a component has one set).

## Timing

`Timer` is a tree element (no room, no paint); `interval` is ms; it is driven by
the frame clock and **drops missed ticks** rather than firing a burst. `start()`,
`stop()`, `restart()`; `triggeredOnStart`, as Qt's: `start()` on a running Timer
does nothing, `restart()` starts the count over, and a new `interval` or `repeat`
while it runs starts it over too. A Timer on a hidden StackLayout page keeps
ticking, and a Request's, Query's or Loader's handlers there still run.

From Rust, see `rdil_core::timer::after` / `every` in chapter 8.
