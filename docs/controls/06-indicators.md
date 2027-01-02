# 6. Indicators and messages

Controls that tell the person something rather than take input from them:
**ProgressBar**, **BusyIndicator** and **LoadingIndicator** for work under
way, **PageIndicator** for where they are among pages, **ToolTip** for what
something does, and **toasts** for what just happened.

![Indicators in material](images/indicators-material.png)

## ProgressBar

How far along something is.

```dil
Download : VerticalLayout {
    property real received: 3.2
    property real total: 12.8
    width: fill
    spacing: 4

    ProgressBar { from: 0; to: total; value: received }
    Label { text: "{received.toFixed(1)} of {total.toFixed(1)} MB"; color: Theme.onSurfaceVariant }
}
```

When the length of the work is unknown, `indeterminate: true` runs a stripe
along it instead -- and only while someone can see it: a bar on a page that is
not showing asks for no frames.

```dil
Sync : VerticalLayout {
    property bool syncing: true
    property real done: -1         // -1 until the server says how much there is
    width: fill

    ProgressBar {
        visible: syncing
        indeterminate: done < 0
        from: 0
        to: 1
        value: done < 0 ? 0 : done
    }
}
```

`position` is the value as 0 to 1 (what the style draws); `visualPosition` is
that mirrored right to left, where the bar fills from the right. `value` is
kept in range. The bar fills the width it is given (`width: fill`).

`wavy: true` -- or `Theme.progressWavy` for every bar -- is Material 3
Expressive's wavy indicator, drawn by `materialyou`
(`Theme.progressAmplitude`, `progressWavelength`); the other styles draw their
plain bar. The `contentItem:` slot replaces the bar.

| style | the bar |
|---|---|
| material | a 4 dp track with the done part in the accent |
| materialyou | 4 dp, a 4 dp gap between the done part and the rest, a stop dot at the end; wavy when asked |
| material2 | the accent over the accent at 24% |
| fluent, cupertino, simple | each design system's thin bar |

`color` is the filled part's colour for one bar (a warning's red, say); left alone, it is the style's.

## BusyIndicator

Something is happening, and how long it will take is not known: a ring with a
gap, turning.

```dil
Loading : Item {
    property bool loading: true

    BusyIndicator { anchors.centerIn: parent; running: loading }
}
```

Stopped (`running: false`), it is not drawn and **asks for no frames**: an
idle screen with a stopped indicator costs nothing. The same goes for one
nobody can see: hidden, scrolled out of a view that clips, on a `SwipeView`
page that is not the one up, or in something faded to `opacity: 0`. It
starts again when it comes into sight (so do `LoadingIndicator`, an
indeterminate `ProgressBar` and a `Skeleton`). `size` is the ring's
diameter (`Theme.busySize`), `color` its ink (`Material.accent`, on it or
on anything it is written inside), `wavy` the Material You wave. Given a box
smaller than its size -- a tool bar's height -- the ring is centred and scaled
to fit.

## LoadingIndicator

Material 3 Expressive's loading indicator: a shape that **morphs through
seven** -- a soft burst, a nine-sided cookie, a pentagon, a pill, a sunny, a
four-sided cookie, an oval -- as it turns. For a wait too short to show
progress for. Every style has it.

```dil
Refresh : HorizontalLayout {
    property bool refreshing: true
    spacing: 24

    LoadingIndicator { running: refreshing }
    LoadingIndicator { running: refreshing; contained: true }
}
```

48 dp, the shape 38 dp across; `contained: true` puts it in a round
container, centred in whatever box it is given. `color` and `containerColor` default to the Theme's
`loadingColor`, `loadingContainedColor` and `loadingContainerColor`
(Material You's primary, on-primary-container in a primary-container circle;
the other styles' accent). Stopped, it draws nothing and asks for no frames. With `Theme.reduceMotion` it
changes shape without turning or morphing.

## PageIndicator

One dot per page, the current one filled in. It knows nothing about the view
beside it: the screen tells it how many pages there are and which is on, which
is how the two are wired too.

```dil
Onboarding : VerticalLayout {
    width: fill
    height: fill

    SwipeView {
        id: pages
        width: fill
        stretch: 1
        Page { Label { anchors.centerIn: parent; text: "Welcome" } }
        Page { Label { anchors.centerIn: parent; text: "Your data stays on the phone" } }
        Page { Label { anchors.centerIn: parent; text: "Let's start" } }
    }
    PageIndicator {
        id: dots
        alignment: "center"
        count: pages.count
        currentIndex: pages.currentIndex
        interactive: true
        onTapped: { pages.setCurrentIndex(index) }
    }
}
```

`interactive: true` makes the dots answer a press: while the finger is down the
dot under it shows pressed (the finger may slide along the row), and the
**release** commits -- `currentIndex` moves to that dot and `tapped(index)`
says which. A press belongs to the nearest dot.

The wiring here goes one way: the dots **bind** to the view (`currentIndex:
pages.currentIndex`), and a tap **asks** the view to move (`onTapped`). Two
plain bindings, each to the other, would be a binding cycle, which rdilc refuses
at build time (`binding cycle: pages.currentIndex -> dots.currentIndex ->
pages.currentIndex`). To link them both ways, write a **two-way binding**
instead of the binding and the handler -- `currentIndex <=> pages.currentIndex`
-- and a tap that moves the dots moves the view too (see `<=>` in the
[reference](../REFERENCE.md#aliases-default-children-connections-binding-and-timer),
and [a TabBar and a SwipeView together](08-navigation.md#tabbar-and-swipeview-together)).

| property | default | |
|---|---|---|
| `count`, `currentIndex` | 0 | |
| `interactive` | false | |
| `maximumDots`, `maximumWidth` | 64, the screen's width less 32 | the most dots it draws: with more pages it shows a run of them round the current one. Tell a row in a card or a narrow column the room it has (`maximumWidth: card.width`) |
| `dotSize`, `spacing`, `padding` | `Theme.pageIndicatorSize`, `pageIndicatorSpacing`, `pageIndicatorPadding` | |
| `color`, `currentColor` | `Theme.pageIndicatorColor`, `pageIndicatorCurrentColor` | |

| `pressedIndex` | -1 | the dot under a finger while one is down |
| `delegate` | a dot | each dot an element of your own, where `index` is its page (`delegate`) |

Callback `tapped(index)`. Right to left the first dot is the rightmost.

A `delegate:` draws each dot as the screen likes; a press still goes to the
nearest one, measured from where the delegates really are. The delegate reads
a `pressed` of its own; here it is `index == dots.pressedIndex`:

```dil fragment
PageIndicator {
    id: dots
    count: pages.count
    currentIndex: pages.currentIndex
    delegate: Rectangle {
        width: 10; height: 10; radius: 5
        color: index == dots.currentIndex ? Theme.accentColor
             : index == dots.pressedIndex ? "#999999" : "#cccccc"
    }
}
```

## ToolTip

A word about what something does, drawn over the screen next to it. It is
written **inside** the control it is about, and opens above it (or below,
when there is no room above):

![A ToolTip](images/tooltip-material.png)

```dil
Share : Item {
    ToolButton {
        icon.source: "icons/share.svg"
        Accessible.name: "Share"
        onPressAndHold: { tip.show() }
        ToolTip { id: tip; text: "Share the page" }
    }
}
```

On a phone there is no hovering, so a **press and hold** is what shows one,
and it goes away by itself after `timeout` ms. With a mouse, show it on hover
after a delay:

```dil
Toolbar : HorizontalLayout {
    ToolButton {
        id: copy
        icon.source: "icons/share.svg"
        onHoveredChanged: { if copy.hovered { copyTip.showDelayed() } else { copyTip.hide() } }
        ToolTip { id: copyTip; text: "Copy" }
    }
}
```

**The attached form.** `ToolTip.text`, `ToolTip.visible`,
`ToolTip.delay` and `ToolTip.timeout`, written on any item, show one shared
tip -- the window's, which `ApplicationWindow` provides
(`ToolTip { shared: true }`):

```dil
Tools : ApplicationWindow {
    ToolButton {
        id: cut
        icon.source: "icons/delete.svg"
        ToolTip.visible: cut.hovered
        ToolTip.text: "Cut"
    }
}
```

From a handler, `ToolTip.show(text, timeout)` and `ToolTip.hide()` say it with
the shared tip, about the element the handler is on.

| property | default | |
|---|---|---|
| `text` | `""` | |
| `delay` | `Theme.toolTipDelay` (500) | ms `showDelayed()` waits |
| `timeout` | `Theme.toolTipTimeout` (3000) | ms it stays |
| `gap` | `Theme.toolTipGap` | between the tip and the item |
| `margin` | `Theme.popupMargin` | how close to the screen's edges |
| `padding`, `horizontalPadding` | the style's | |
| `color`, `textColor`, `cornerRadius`, `fontSize` | the style's (`toolTipColor` -- the inverse surface -- and kin) | |
| `opened` | | read only |
| `shared` | false | the window's tip, which the attached properties speak to |

Functions: `show(text, timeout)` (both may be left out: its own words and
timeout), `showDelayed()`, `open()`, `close()`, `hide()`. Slots `background`,
`contentItem`.

## Toasts

A toast is a short message at the bottom of the screen that goes away by
itself -- Android's `Toast`. rdil has three, from simplest to most specific.

**`Toast.show()`** -- a builtin, no element to write:

```dil
Saver : Item {
    Button {
        text: "Save"
        onClicked: { Toast.show("Saved") }
    }
    Button {
        y: 60
        text: "Sync"
        onClicked: { Toast.show("Syncing in the background", Toast.Long) }
    }
}
```

```rust
rdil_ui::toast::show(cx, "Connection lost", rdil_ui::toast::SHORT);  // from Rust, on the frame thread
rdil_ui::toast::show(cx, "Connection lost", rdil_ui::toast::LONG);
```

They queue as Android's do: one on screen at a time, `Toast.Short` (2 s, the
default) or `Toast.Long` (3.5 s), the next waiting for the last to go. rdil
draws it itself, in the **style's toast look** (`Theme.toast*`: M3's snackbar
colours in `material` and `materialyou`, Android's grey pill in `material2`,
an inverse bubble elsewhere; Android's grey with no Theme at all), over
everything, popups included, taking no touch, and keeping above the navigation
bar on an edge-to-edge screen. A screen reader says each one as it comes, in an
app built with accessibility (see ACCESSIBILITY.md). One raised
between frames, from a network callback say, shows in the next frame. An app
that never shows one links none of it.

**`SystemToast.show()`** -- the platform's own toast, `android.widget.Toast`
itself, which the system draws and which shows over other apps too. It needs
the `system_toast` feature; where there is none (Windows, the preview) it is
rdil's drawn one.

**`ToastManager`** -- toasts inside a box a screen chooses, with a queue of
its own: a pane of a split view, a card.

```dil
Card : VerticalLayout {
    spacing: 8

    Rectangle {
        width: fill
        height: 140
        radius: Theme.radius
        color: Theme.surfaceContainer
        Label { x: 16; y: 16; text: "Profile" }
        ToastManager { id: toasts }          // fills the card; written last, drawn on top
    }
    Button { text: "Save profile"; onClicked: { toasts.show("Profile saved", Toast.Short) } }
}
```

It fills what it is written in, so write it **last** among its siblings, and
it takes no touches. `show(text, duration)` queues one (`duration` left out is
`Toast.Short`), `clear()` drops all of
them; `busy` and `count` say what is showing and waiting. It draws the same
style look as `Toast.show()`; `color`, `textColor`, `fontSize`, `cornerRadius`,
`bottomMargin` and `maximumWidth` change one manager's. Its bubble is an
`Accessible.AlertMessage`, so a screen reader says each toast.

An app with a `Toast` or a `ToastManager` component of its own -- a ported app's
`Toast` -- gets its own, and the builtin and the control give way.

For a message that must outlive the screen, or reach the person when the app
is not in front, see *Notifications and background work* in the reference.

Next: [Containers and windows](07-containers.md).

A ToastManager's toast may carry one thing to do: `toasts.show("Deleted", Toast.Long, "Undo")` draws the word at the toast's end, and `onActionTriggered` (with `action`) hears the tap, which also puts the toast away. `actionColor` is the word's colour.
