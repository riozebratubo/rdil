# Animation and motion in rdil

This guide builds one small piece of UI, a workout card, and adds motion to
it one step at a time:

1. **It fades in.** It rises into place when the screen opens, and fades
   when a button hides it.
2. **It springs open.** Tap it and it grows, overshooting a little, while its
   details fade in.
3. **It swipes away.** It follows your finger sideways. When you let go it
   either springs back or flies off, and the next card comes up.
4. **It opens a page.** The new page arrives in stages: first the title,
   then the summary, then the chart, then the button.
5. **Lists move.** Rows cascade into place, new rows grow in, and "back to
   the top" scrolls smoothly.

On the way you meet every animation tool rdil has: `animate`, the element
animation elements, `Behavior`, springs, states and transitions, gestures,
the StackView's transitions, and positioner transitions. You also learn what
an animation costs on a phone, and how to test one so the same frame comes
out every time.

All the code is in **`samples/animationguide`**, one file per step, and every
step compiles exactly as shown here:

```powershell
.\build.ps1 samples\animationguide                          # the APK, out\animationguide.apk
.\tools\preview.ps1 -App samples\animationguide            # the same app on the desktop
.\tools\preview.ps1 -App samples\animationguide --set step=3   # straight to step 3
```

The tests for every step are in `samples/animationguide/tests` (see
[Testing animations](#10-testing-animations)), and the scripts that made the
pictures are in DIL's `tools/docs-guides/animation/`.

The short version is:

- Every animation element is here, spelled the same way.
  `Behavior`, `SpringAnimation`, `SmoothedAnimation`, `states` and
  `transitions` work in every style.
- rdil adds `animate`, a one-line way to animate a property.
- There is no render thread, but `Animator` types are here
  (`RotationAnimator`, `ScaleAnimator`, `OpacityAnimator`, `XAnimator`,
  `YAnimator`). An animation that only turns, scales or fades items, whether
  an Animator or a plain `NumberAnimation` on `rotation`, `scale` or
  `opacity`, runs in **fast frames**: its frames rewrite what those items
  drew last frame instead of building the screen (section 9.1).
- Animations are **compiled**. A typo in a property name is a build error,
  not a warning at run time.

The reference sections behind this guide are in
[`REFERENCE.md`](REFERENCE.md): *Animation and states*, *Animation
elements*, *Behavior, springs and smoothing*, *States as elements*, *Positioner
transitions*, *Opacity and transforms*, *Pointer input*, *Pointer handlers*,
*Flickable*, *Incremental layout*, *Paint caches* and *Frame pacing*.

---

## Contents

0. [How rdil animates](#0-how-rdil-animates)
1. [Step 1 — the card fades in](#1-step-1--the-card-fades-in)
2. [Step 2 — the card springs open](#2-step-2--the-card-springs-open)
3. [The same card with a state](#3-the-same-card-with-a-state)
4. [Step 3 — the card swipes away](#4-step-3--the-card-swipes-away)
5. [Step 4 — a choreographed page transition](#5-step-4--a-choreographed-page-transition)
6. [Step 5 — lists and scrolling](#6-step-5--lists-and-scrolling)
7. [The animation elements, in full](#7-the-animation-elements-in-full)
8. [Scrolling, flinging and the built-in controls](#8-scrolling-flinging-and-the-built-in-controls)
9. [Making it smooth on a phone](#9-making-it-smooth-on-a-phone)
10. [Testing animations](#10-testing-animations)
11. [Common mistakes](#11-common-mistakes)
12. [Known gaps](#12-known-gaps)
13. [Quick reference](#13-quick-reference)

---

## 0. How rdil animates

Read this short section first. Everything later follows from it.

**An animation is just a series of writes.** rdil has no animation engine
running beside your UI. Each running animation is a field of the generated
Rust component. At the start of every frame it moves forward by that frame's `dt`,
writes the new value into the property, and marks dirty whatever reads that
property. Anything bound to an animated property follows it while it moves,
so a label bound to `card.width` counts up along with the width.

**The clock is real time.** `dt` comes from the display's vsync, so a
250 ms animation takes 250 ms at 60 Hz, at 120 Hz, and on a frame that came
late. A frame drawn after a long pause simply gets a long `dt`, and the
animation catches up.

**A screen that is not moving draws nothing.** After each frame the host
asks whether anything wants another one (see *When to draw the next frame*
in the reference). While an animation runs the answer is yes. When the last
one arrives the answer is no, and the app goes back to costing no CPU at
all. Leaving an animation running for ever has a price, which is why the
built-in busy indicators stop when they are not visible (section 9).

**The first value is a jump.** When a property gets its very first value,
as the screen is built, it jumps there and does not animate. Animating
"into" the first frame needs an animation that starts by itself, which is
exactly what step 1 does.

**It is all checked at compile time.** `target: card; property: "widht"` is a
build error. So is a `NumberAnimation` aimed at a string property, a state
name that does not exist, or assigning a state that has a `when`. Typos don't
fail silently.

What can be animated: any `real` or `color`, whether it belongs to an element
(`width`, `opacity`, `x`, `rotation`, a `Translate`'s `y`, ...) or is a
property your component declares itself. An `int` animates too, rounded at
each step. Colours move in premultiplied form, so fading from transparent
does not pass through a dark band.

rdil gives you three ways to say "animate this". All three compile to the
same machinery:

| You want | Write | Section |
|---|---|---|
| every change to a property to glide | `animate width { duration: 250ms }`, or `Behavior on width { ... }` | 1, 2 |
| a motion you start and stop yourself | `NumberAnimation { id: ...; target: ...; property: ... }` with `start()` / `restart()` | 4, 7 |
| properties to change together, with a transition | `states` and `in`/`out`, or `states` and `transitions` | 3 |

---

## 1. Step 1 — the card fades in

![The card fading and rising in, frame by frame](images/animation/fade_in.png)

*Frames 2–45 at a fixed 16 ms per frame: the card rises 40 dp while it fades
in, over 600 ms with `Easing.OutCubic`.*

### 1.1 The card with no motion

Start with a still card and a button. Nothing here is new:

```dil
FadeCard : Item {
    id: root

    property bool shown: true

    Rectangle {
        id: card
        anchors.horizontalCenter: parent.horizontalCenter
        y: 48
        width: 300
        height: 160
        radius: 20
        color: "#2b2540"
        opacity: root.shown ? 1 : 0

        Column {
            anchors.fill: parent
            anchors.margins: 20
            spacing: 6
            Text { text: dTr("Morning run"); color: "#f4f2ff"; font.pixelSize: 22; font.weight: 600 }
            Text { text: dTr("5.2 km - 27 min"); color: "#b9b3d9"; font.pixelSize: 15 }
        }
    }

    Button {
        anchors.horizontalCenter: parent.horizontalCenter
        y: 240
        text: root.shown ? dTr("Hide") : dTr("Show")
        onClicked: { root.shown = !root.shown }
    }
}
```

The button flips `shown`, and the card blinks in and out.

### 1.2 `animate`: every change glides

Add one line inside the Rectangle:

```dil fragment
        opacity: root.shown ? 1 : 0
        animate opacity { duration: 250ms; easing: ease-out }
```

Now every change to `opacity` moves from the value on screen to the new one
over 250 ms. "Every change" means every source of a change: the binding
recomputing, a handler assigning it, a state setting it, or a Rust setter. A
change that arrives mid-animation starts over from wherever the value is
now, with the full duration, so tapping the button quickly never jumps.

`duration` is required and **must have a unit**: `250ms` or `0.25s`. A bare
`250` is an error here, so there is no guessing whether you meant
milliseconds. (The elements do take bare milliseconds, as section 7 shows.
`animate` is rdil's own syntax and is stricter.)

`animate` takes more options:

```dil
animate opacity, scale {        // several properties, one spec
    duration: 400ms
    delay: 150ms                // wait before moving
    easing: ease-in-out
    iteration-count: 3          // -1 for ever
    direction: alternate        // normal, reverse, alternate, alternate-reverse
}
```

### 1.3 Easing curves

`easing` takes a curve by any of three kinds of name:

- **CSS names:** `linear` (the default), `ease`, `ease-in`, `ease-out`,
  `ease-in-out`, and `cubic-bezier(0.68, -0.55, 0.27, 1.55)`.
- **Slint names:** `ease-in-quad` through `ease-in-out-circ`, covering quad,
  cubic, quart, quint, expo, sine, back, elastic, bounce and circ.
- **Names:** `Easing.OutBack`, `Easing.InOutCubic`, and every other
  curve.

rdil draws each curve itself. Its tests compare every curve, at every
setting, against recorded tables, and they
agree to within 2e-4. So `Easing.OutBack` here looks exactly like
`Easing.OutBack` anywhere.

Some rules of thumb for picking a curve:

| motion | curve |
|---|---|
| something arriving (entering, opening) | `ease-out` / `Easing.OutCubic`: fast start, gentle stop |
| something leaving | `ease-in` / `Easing.InCubic`: gentle start, quick exit |
| something moving from A to B on screen | `ease-in-out` / `Easing.InOutCubic` |
| playful arrival with a small overshoot | `Easing.OutBack` |
| a colour or opacity cross-fade | `linear` or `ease-out` |
| anything that follows a finger | none: a spring (section 2) or no animation at all (section 4) |

### 1.4 The entrance: an animation that starts by itself

`animate` reacts to changes, but the card's first opacity is not a change: it
is the first value, so it jumps (section 0). To animate the entrance, use an
animation that **starts on its own**. This is called a *value source*:

```dil
property real appear: 0
NumberAnimation on appear { from: 0; to: 1; duration: 600; easing.type: Easing.OutCubic }
```

`NumberAnimation on appear` runs as soon as the component is built, moving
`appear` from 0 to 1. It is written on a property the component declares
itself, not on the card's opacity, and that choice matters in the next
subsection.

(Elements written as elements take `duration` in bare milliseconds, `600`,
or with a unit, `0.6s`.)

### 1.5 Composing animated numbers

There are now two separate reasons for the card to be see-through: it is
still entering, or it has been hidden. Instead of fighting over one
`opacity`, give each reason its own animated number from 0 to 1 and
**multiply** them:

```dil
FadeCard : Item {
    id: root

    property bool shown: true

    // Runs by itself as the component is built: the entrance.
    property real appear: 0
    NumberAnimation on appear { from: 0; to: 1; duration: 600; easing.type: Easing.OutCubic }

    // Follows `shown` whenever it changes: the button's fade.
    property real vis: shown ? 1 : 0
    animate vis { duration: 250ms; easing: ease-out }

    Rectangle {
        id: card
        anchors.horizontalCenter: parent.horizontalCenter
        y: 48
        width: 300
        height: 160
        radius: 20
        color: "#2b2540"

        opacity: root.appear * root.vis
        // A transform is not layout: moving it costs no layout pass.
        transform: Translate { y: (1 - root.appear) * 40 + (1 - root.vis) * 16 }

        // ... the two Texts as before ...
    }

    // ... the Button as before ...
}
```

This is the full `fade_card.dil`. It shows the most useful habit in rdil
animation:

> **Animate a few plain numbers, and bind everything visible to them.**

Each number has one job and one animation. Everything on screen is an
ordinary binding, so you can read it, test it (section 10), and reuse it.
Steps 2, 3 and 4 all follow the same pattern.

### 1.6 Why `Translate` and not `y`

The card rises with `transform: Translate { y: ... }` instead of animating
`y`. Both look the same, but they cost very different amounts:

- `opacity`, `scale`, `rotation`, `transformOrigin` and `transform`
  (`Translate`, `Rotation`, `Scale`, `Matrix4x4`) **never run layout**.
  They only change how the element is drawn and where a tap has to land on
  it. Changing one every frame costs a repaint and nothing more.
- `x` and `y` are geometry. Writing them marks the element for layout. With
  incremental layout (section 9) a pure move is cheap, but it is still a
  layout pass every frame.
- `width` and `height` lay out the element and everything that depends on
  its size, every frame.

Section 9 has the full cost table. For now: **move things with transforms
when you can.**

---

## 2. Step 2 — the card springs open

![The card springing open: it overshoots, then settles](images/animation/spring_open.png)

*Tap the card and its height follows a spring. In the frames from +192 ms to
+480 ms you can see it go a little past its open height and come back.*

### 2.1 One number, pulled by a spring

As in step 1, the whole motion hangs on one number, `t`: 0 when closed, 1
when open. This time a **spring** pulls it there instead of a timed curve:

```dil
SpringCard : Item {
    id: root

    property bool open: false

    // 0 closed, 1 open, overshooting a little on the way.
    property real t: open ? 1 : 0
    Behavior on t { SpringAnimation { spring: 3; damping: 0.26; epsilon: 0.001 } }

    implicitHeight: card.height

    Rectangle {
        id: card
        width: parent.width
        // Geometry: the screen is laid out on every frame this moves.
        height: 96 + 150 * root.t
        radius: 20
        color: root.open ? "#3b2f6a" : "#2b2540"
        Behavior on color { ColorAnimation { duration: 250 } }
        clip: true
        onClicked: { root.open = !root.open }

        Text { x: 20; y: 20; text: dTr("Morning run"); color: "#f4f2ff"; font.pixelSize: 22; font.weight: 600 }
        Text { x: 20; y: 54; text: dTr("5.2 km - 27 min"); color: "#b9b3d9"; font.pixelSize: 15 }

        // The chevron turns with the card.
        Text {
            anchors.right: parent.right; anchors.rightMargin: 20
            y: 28
            text: "v"
            color: "#f4f2ff"; font.pixelSize: 20
            rotation: 180 * root.t
        }

        // The details come in during the second half of the opening.
        Column {
            x: 20; y: 96
            spacing: 4
            opacity: Math.max(0, root.t * 2 - 1)
            Text { text: dTr("Pace 5:11 /km");      color: "#d9d4f5"; font.pixelSize: 15 }
            Text { text: dTr("Heart rate 148 bpm"); color: "#d9d4f5"; font.pixelSize: 15 }
            Text { text: dTr("Elevation +42 m");    color: "#d9d4f5"; font.pixelSize: 15 }
        }
    }
}
```

A few things to notice:

- **`Behavior on t { ... }` is another spelling of `animate`.** A Behavior
  holding just one `NumberAnimation` or `ColorAnimation` with a constant
  `duration` and `easing` compiles to exactly the same code as `animate`.
  Anything richer, like a spring, a group of animations, or an `enabled`
  binding, runs as that animation instead. A property can have one
  `Behavior` or one `animate`, not both.
- **Height, chevron and details all read `t`.** The details use
  `Math.max(0, t * 2 - 1)`, which stays at 0 for the first half of the
  opening and then reaches 1. That one expression is a small piece of
  choreography: the details wait until there is room for them.
- **The colour does not use the spring.** A colour that overshoots looks
  wrong, so it gets its own 250 ms `ColorAnimation`.
- **The overshoot reaches everything bound to `t`.** The height goes a
  little past 246 and the chevron a little past 180°, which is what makes it
  feel physical. If you don't want a particular property to overshoot, clamp
  it: `Math.min(1, root.t)`.

### 2.2 The spring's settings

`SpringAnimation` pulls the value towards its target:

| setting | meaning | try |
|---|---|---|
| `spring` | how hard it pulls. Higher is faster | 2–6 |
| `damping` | drag, from 0 to at most 1. Lower rings more | 0.2 (bouncy) to 0.6 (firm) |
| `mass` | divides both of the above. Heavier is slower and lazier | 1 |
| `epsilon` | how close counts as "arrived". Use small values for 0..1 numbers and about 0.25 for pixels | 0.001 / 0.25 |
| `velocity` | a speed limit. With no `spring` it moves at this speed in a straight line | — |
| `modulus` | wrap-around. `360` turns an angle the short way round | — |

rdil's spring is its own continuous model, solved exactly for each frame, so
**every frame rate traces the same curve**. The numbers are given per 16 ms
tick. rdil converts them to per-second rates that decay and ring the same
way, so the same numbers overshoot, peak and settle as recorded, to
within a few milliseconds. (They don't match frame for frame, because the
own motion depends on its tick.)

A spring **keeps its speed when its target changes mid-flight**. Tap the
card twice quickly and it reverses smoothly instead of stopping dead. That
is why springs are the right tool for anything a person can interrupt.

### 2.3 SmoothedAnimation: a speed, not a duration

`SmoothedAnimation` is the other "follow a target" animation. Where a spring
has physics, this one has a **speed**: it eases up to `velocity` units per
second, cruises, and eases into the target.

```dil
property real level: 0
Behavior on level { SmoothedAnimation { velocity: 800; maximumEasingTime: 200 } }
```

| setting | meaning |
|---|---|
| `velocity` | units per second while cruising |
| `duration` | a cap on how long any one move may take |
| `maximumEasingTime` | how long easing in and out may take, half each. `0` means a steady speed |
| `reversingMode` | `SmoothedAnimation.Eased` (default), `Immediate` or `Sync`: what happens when the target reverses |

Use it when distance should change how long a move takes: a needle on a
gauge, a highlight sliding along a list, a value that a sensor keeps
updating. A spring and a SmoothedAnimation both also work as stand-alone
elements with a `target` and a `to` (section 4 uses a spring that way).

### 2.4 What `height` costs

Animating `height` is fine here, but it is the expensive kind of animation:
every frame lays out the card and everything around it. In this screen the
second card moves down with it, which is what you want. Often you can get
the same look more cheaply:

- If the content should **reveal** rather than reflow, keep the full height
  and animate a clip, or `scale` the card in from its top edge
  (`transformOrigin: Item.Top`).
- If siblings should **not** move, overlay the expanded card on top of them
  and animate a transform.

Section 9 covers the cost model in more detail.

---

## 3. The same card with a state

The second card on the step 2 page, `StateCard`, opens the same way using a
**state**. States are the right tool when several properties change
together and you want a name for that configuration.

### 3.1 rdil's native form

```dil
// The same card with a state: entering `open` takes 350 ms easing out,
// leaving it 200 ms easing in.
StateCard : Item {
    id: root

    implicitHeight: card.height

    states [
        open : {
            card.height: 246
            card.color: "#3b2f6a"
            details.opacity: 1
            in  { animate card.height, card.color, details.opacity { duration: 350ms; easing: ease-out } }
            out { animate card.height, card.color, details.opacity { duration: 200ms; easing: ease-in } }
        }
    ]

    Rectangle {
        id: card
        width: parent.width
        height: 96
        radius: 20
        color: "#2b2540"
        clip: true
        onClicked: { if root.state == open { root.state = base } else { root.state = open } }

        // ... title and summary Texts ...
        Column {
            id: details
            x: 20; y: 96
            spacing: 4
            opacity: 0
            // ... three Texts ...
        }
    }
}
```

What is going on:

- `states [ ... ]` goes on the component's **root** element. Each state
  names the properties it changes, by element id: `card.height: 246`.
- `state` is a property whose type is an **enum** of the state names plus
  `base`, the state where none of them is active. In Rust it is
  `StateCardState::open` / `::base`.
- **Leaving a state restores exactly.** When `open` is left, `card.height`
  goes back to what the card says itself: its binding, its initial value, or
  whatever a handler wrote since. You never have to write the "closed"
  values twice.
- `in { }` and `out { }` say how properties move when the state is entered
  or left. For that one change they take over from the properties' own
  `animate`. They may name properties the state does not change, which is
  how a glow can pulse along with a state.
- **Assign a state by name.** rdilc has to see which state you mean in order
  to prove it has no `when`, so the value is a state's name, `"open"`, `""`
  (the base state), or a conditional between names:
  `root.state = root.state == open ? base : open` is the same as the
  `if`/`else` shown above (rdilc turns it into one). A state read from a
  property or a function is still an error ("assign a state by name").

A state can also be driven by a condition, and then it may not be assigned
at all:

```dil fragment
states [
    ringing when root.alarm : { pulse.color: "#e05a5a" }
]
```

The first state in written order whose `when` holds is active. When none
holds, the active state is whichever one a handler last assigned. One state
can build on another: `open extends lit : { ... }`.

### 3.2 The element form

The same thing, written as elements, also compiles. Transitions
become animation elements:

```dil fragment
StateCardElements : Item {
    id: root
    states: [
        State {
            name: "open"
            PropertyChanges { target: card; height: 246; color: "#3b2f6a" }
            PropertyChanges { target: details; opacity: 1 }
        }
    ]
    transitions: [
        Transition {
            from: ""; to: "open"; reversible: true
            ParallelAnimation {
                NumberAnimation { properties: "height,opacity"; duration: 350; easing.type: Easing.OutCubic }
                ColorAnimation  { duration: 350 }
            }
        }
    ]
    // ... card and details as before ...
}
```

The element form also offers `extend:`, `explicit: true` (take the value once on
entry instead of following a binding), `restoreEntryValues: false`,
`AnchorChanges`, `ParentChange` and `StateChangeScript`. Transitions are
matched: `from`/`to` take names, lists or `"*"`, and
`reversible: true` plays the transition backwards, groups last to first with
each curve mirrored. To animate those structural changes, put an
`AnchorAnimation` or a `ParentAnimation` (with `via:`) in the transition.
The reference section *States as elements* has it all.

### 3.3 Spring or state?

|  | spring on one number (2.1) | state with `in`/`out` (3.1) |
|---|---|---|
| interruptible mid-way | yes, keeps its speed | yes, restarts from where it is |
| different "in" and "out" timing | no (one spring) | yes |
| overshoot | yes, natural | only through an easing like `OutBack` |
| restores properties on exit | you write both ends in bindings | automatic |
| many properties at once | bind them all to `t` | list them in the state |
| can name what is inside a repeated block | yes (`animate` works per copy) | **no**: a state or transition cannot reach into a `for` block |

A good default: **use states for modes** (editing / viewing, collapsed /
expanded panes, alarm ringing) and **springs for direct manipulation**
(anything a finger touches).

---

## 4. Step 3 — the card swipes away

![Swiping the card away: drag, let go, fly off, next card](images/animation/swipe_away.png)

*Dragged by a finger, let go past the threshold, off the edge, and the next
card comes up from behind. (This strip was drawn headless by rdil Test, frame
by frame. See section 10.)*

This is the step where a gesture drives the animation. The rule is:

> **While the finger is down, nothing animates.** The finger writes the
> value directly. Animations take over only when the finger lets go.

An animation that chases the finger always lags behind it. Smoothing the
finger's position feels like moving through syrup.

### 4.1 State: one offset and a few helpers

```dil fragment
SwipeCard : Item {
    id: root

    property real offset: 0       // dp the top card is dragged sideways
    property real pressX: 0
    property real startOffset: 0
    property real flingTo: 0
    property real enter: 1        // 0 -> 1 as a new top card comes up
    property int  dismissed: 0

    // How far it has to go, or how fast it has to be thrown, to leave.
    property real distanceToLeave: card.width * 0.35
    property real speedToLeave: 900  // dp a second

    // How far towards leaving the top card is, 0 to 1.
    property real progress: Math.min(1, Math.abs(offset) / distanceToLeave)
```

Once again, a few numbers: `offset` is the drag, `progress` is derived from
it, and `enter` drives the next card's arrival.

### 4.2 Two cards bound to those numbers

```dil fragment
    // The card behind: grows towards full size as the top one leaves.
    Rectangle {
        id: behind
        anchors.horizontalCenter: parent.horizontalCenter
        y: 64
        width: 300; height: 180; radius: 20
        color: "#221d36"
        scale: 0.9 + 0.1 * root.progress
        opacity: 0.5 + 0.5 * root.progress
    }

    Rectangle {
        id: card
        anchors.horizontalCenter: parent.horizontalCenter
        y: 64
        width: 300; height: 180; radius: 20
        color: root.dismissed % 2 == 0 ? "#2b2540" : "#24364a"

        // None of this is layout: transforms, rotation, scale and opacity.
        transform: Translate { x: root.offset }
        rotation: root.offset / 18
        transformOrigin: Item.Bottom
        scale: 0.9 + 0.1 * root.enter
        opacity: root.enter * (1 - 0.5 * root.progress)

        Column {
            anchors.fill: parent
            anchors.margins: 20
            spacing: 6
            Text { text: "Card {root.dismissed + 1}"; color: "#f4f2ff"; font.pixelSize: 22; font.weight: 600 }
            Text { text: dTr("Swipe me left or right"); color: "#b9b3d9"; font.pixelSize: 15 }
        }
    }
```

Everything that moves here is a transform, a rotation, a scale or an
opacity. **Dragging this card never runs layout.** The tilt comes from
`rotation: offset / 18` about the card's bottom edge, which makes it look as
if the card is held from below.

### 4.3 The gesture

```dil fragment
    // The gesture: on the page, not on the card, so the area does not move
    // under the finger it is measuring.
    MouseArea {
        id: area
        anchors.fill: parent
        preventStealing: true

        onPressed: {
            back.stop()
            root.pressX = x
            root.startOffset = root.offset
        }
        onPositionChanged: { root.offset = root.startOffset + x - root.pressX }
        onReleased: {
            let v: real = area.velocityX
            let far: bool = Math.abs(root.offset) > root.distanceToLeave
            let fast: bool = Math.abs(v) > root.speedToLeave
            if (far || fast) && !away.running {
                let dir: real = fast ? (v > 0 ? 1 : -1) : (root.offset > 0 ? 1 : -1)
                root.flingTo = dir * (root.width + card.width)
                away.restart()
            } else {
                back.restart()
            }
        }
    }
```

- **The MouseArea fills the page and does not move with the card.** If it
  were inside the card, every move would shift the area under the finger,
  and `x` would measure from a moving origin.
- **`onPressed` stops a spring that is still running**, so grabbing a card
  in mid-bounce catches it where it is. `startOffset` remembers where it was
  grabbed.
- **`velocityX`** is rdil's addition to MouseArea: how fast the pointer was
  moving as it last reported, in dp per second and in the area's own axes
  (inside a turned or scaled item, along what the area calls x). It is fitted the way
  Android's `VelocityTracker` does it (a least-squares fit over the last
  100 ms), so a flick that ends with the finger still moving reads as a
  flick.
- **Distance or speed decides.** A slow drag past 35% of the card's width
  leaves. So does a short, fast throw. That is how every native "swipe to
  dismiss" behaves (Android's `ItemTouchHelper` uses the same two tests).

### 4.4 Handing over to animations

The two animations that take over when the finger lifts are declared at the
top of the component:

```dil fragment
    // Let go short of leaving: a spring pulls it home, from where the finger
    // left it, overshooting a little.
    SpringAnimation {
        id: back
        target: root; property: "offset"; to: 0
        spring: 4; damping: 0.3; epsilon: 0.25
    }

    // Thrown: off the edge, then the card behind it takes its place.
    SequentialAnimation {
        id: away
        NumberAnimation { target: root; property: "offset"; to: root.flingTo; duration: 220; easing.type: Easing.OutCubic }
        ScriptAction    { script: { root.dismissed += 1; root.offset = 0; root.enter = 0 } }
        NumberAnimation { target: root; property: "enter"; from: 0; to: 1; duration: 320; easing.type: Easing.OutBack }
    }
```

- **`SpringAnimation` as a stand-alone element**, with a `target`, a
  `property` and a `to`, started by `restart()`. Leaving out `from` means
  "start from wherever the property is now", which is exactly where the
  finger left it.
- **`SequentialAnimation`** plays its children in order. The `ScriptAction`
  in the middle runs statements at that point in the sequence: count the
  dismissal, snap the (now invisible) card back to the centre, and hide it
  with `enter = 0`. Then `enter` springs back to 1 with `Easing.OutBack`, so
  the next card pops up from behind.
- **`to` can be a binding.** `to: root.flingTo` is read when the pass
  starts, so the handler sets `flingTo` and then calls `restart()`.

`start()`, `stop()`, `restart()`, `pause()`, `resume()` and `complete()` are
called from handlers, on the animation at the top of a group. `running` can
be read (the swipe checks `!away.running`) and also bound.

### 4.5 The same gesture with a DragHandler

The pointer handlers work too. The Drawer control
(`controls/common/drawer.dil`) uses this shape. With `target: null` the
handler moves nothing itself and you bind what it reports:

```dil fragment
DragHandler {
    id: drag
    target: null
    yAxis.enabled: false
    onActiveChanged: {
        if drag.active {
            back.stop()
            root.startOffset = root.offset
        } else {
            let v: real = centroid.velocity.x      // dp/s as the finger left
            // ... same far/fast decision as above ...
        }
    }
    onTranslationChanged: { root.offset = root.startOffset + drag.activeTranslation.x }
}
```

A DragHandler watches a press **passively** and claims it only once the
finger has moved past the drag threshold along an axis it follows. With
`yAxis.enabled: false`, a vertical drag still goes to a list underneath.
Inside the handler, `centroid.velocity.x` is the finger's speed on release.
(The reference's handler table lists `centroid.x/y` but not
`centroid.velocity`. The Drawer relies on it, and this form is checked by
DIL's `tools/docs-guides/animation/probes/draghandler_swipe.dil`.)

For a swipeable **row in a list**, don't build this yourself: `SwipeDelegate`
does it, with Android's arbitration between swipe and scroll (section 8).

### 4.6 Pinch, and dragging the item directly

Two more handlers move items without any code:

```dil
Rectangle {
    width: 80; height: 40
    DragHandler { xAxis.minimum: 0; xAxis.maximum: 200 }       // drags this Rectangle
    Behavior on x { SpringAnimation { spring: 5; damping: 0.4 } }  // ...and springs where it is put
}
Rectangle {
    width: 80; height: 80
    PinchHandler { minimumScale: 0.6; maximumScale: 2.5 }      // scales and turns it
}
```

When a handler has a `target`, each move is an ordinary assignment to the
target's `x`/`y` (or `scale`/`rotation`). A `Behavior` on that property
therefore animates the moves. That suits something that should trail the
finger a little, like a magnetic snap. It does not suit something that
should stick to the finger.

---

## 5. Step 4 — a choreographed page transition

![Pushing the detail page: the page rises, its parts arrive in turn](images/animation/page_transition.png)

*The stack moves the new page up 80 dp, and the title, the summary line,
the chart and the Back button follow in that order, each one 15% of the way
behind the last.*

### 5.1 The StackView's own transitions

A `StackView` slides pages in from the trailing edge by default. The slide
takes `Theme.transitionDuration`, which every style sets: 220 ms in
`material`, 180 in `simple`, 250 in `fluent`, 350 in `cupertino`, and the
motion scheme's value in `materialyou`. You can change how pages move with
The four transition roles:

```dil fragment
StackView {
    id: stack
    anchors.fill: parent
    initialItem: list

    pushEnter: Transition { NumberAnimation { property: "y"; from: 80; to: 0; duration: 380; easing.type: Easing.OutCubic } }
    pushExit:  Transition { NumberAnimation { property: "scale"; from: 1; to: 0.94; duration: 380; easing.type: Easing.OutCubic } }
    popEnter:  Transition { NumberAnimation { property: "scale"; from: 0.94; to: 1; duration: 300; easing.type: Easing.OutCubic } }
    popExit:   Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: 300; easing.type: Easing.InCubic } }

    Page { id: list   /* ... */ }
    Page { id: detail /* ... */ }
}
```

These are deliberately limited. Each role holds **one `NumberAnimation`** on
the page that moves, and it may animate only `opacity`, `x`, `y`, `scale` or
`rotation`. rdilc reduces each role to five numbers (property, from, to,
duration, easing), so the stack carries no animation objects at run time.
Write a group, or a second animation, and rdilc tells you so. As soon as you
write any of the four, the default slide is off. `transition: "none"`
switches page moves off entirely, and `pushImmediate()` / `popImmediate()`
move without a transition for a single call.

### 5.2 `stack.slide`: the stack's clock, for everything else

To animate *more* than the page itself, read **`stack.slide`**. It runs from
0 to 1 through every push and pop, using the stack's own timing. Anything
bound to it moves in step with the page. This is rdil's answer to animations
inside `pushEnter`.

The page in this step stages its parts. First a small reusable component for
"fade and rise 24 dp", driven by a single number:

```dil
// What every piece of the page does on its way in: fade, and rise 24 dp.
// `t` is how far it has got, 0 to 1.
Rise : Item {
    default property alias content: box.children
    property real t: 1
    opacity: t
    transform: Translate { y: (1 - t) * 24 }
    Item { id: box }
}
```

(`default property alias content` is what lets you write children inside a
`Rise { }`. Without it, rdilc reports that `Rise` "says nothing about where
children written inside it should go".)

Next, the page's clock and a helper that turns it into a delayed,
shortened stage:

```dil fragment
PageFlow : Item {
    id: root

    // How far the page's entrance has got: the stack's clock while the page
    // is coming in, 1 otherwise -- so popping it does not replay it.
    property bool entering: false
    property real k: entering ? stack.slide : 1

    // A piece that starts `delay` into the move and takes `span` of it.
    function stage(delay: real, span: real) -> real {
        return Math.max(0, Math.min(1, (root.k - delay) / span))
    }
```

`stage(0.15, 0.5)` stays at 0 until the move is 15% done, rises to 1 by
65%, and stays there. Each part of the page gets its own delay:

```dil fragment
        Page {
            id: detail
            Rectangle {
                anchors.fill: parent
                color: "#1b1728"

                // Each piece: an opacity and a rise, staggered by 0.15 of the move.
                Rise {
                    x: 24; y: 32
                    t: root.stage(0, 0.5)
                    Text { text: dTr("Morning run"); color: "#f4f2ff"; font.pixelSize: 30; font.weight: 700 }
                }
                Rise {
                    x: 24; y: 80
                    t: root.stage(0.15, 0.5)
                    Text { text: dTr("5.2 km - 27 min - 148 bpm"); color: "#b9b3d9"; font.pixelSize: 16 }
                }
                Rectangle {
                    x: 24; y: 124
                    width: parent.width - 48; height: 160; radius: 16
                    color: "#2b2540"
                    opacity: root.stage(0.3, 0.5)
                    scale: 0.92 + 0.08 * root.stage(0.3, 0.5)
                }
                Button {
                    x: 24; y: 308
                    text: dTr("Back")
                    opacity: root.stage(0.45, 0.55)
                    onClicked: { stack.pop() }
                }
            }
        }
```

Finally, the bookkeeping. `slide` runs from 0 to 1 on **every** move,
including the pop. Without a guard, popping would replay the entrance on the
page that is leaving. So `entering` is set just before the push and cleared
when the stack settles:

```dil fragment
        onBusyChanged: { if !stack.busy { root.entering = false } }

        Page {
            id: list
            Rectangle {
                // ... the card ...
                onClicked: {
                    root.entering = true
                    stack.push(detail)
                }
            }
        }
```

`busy` is true while `slide < 1`. While `entering` is false, `k` is 1, so
everything sits in its final place.

This pattern works for any timeline:

1. **One clock** from 0 to 1. Here it is `stack.slide`. It could just as
   well be your own `NumberAnimation` on a `real`.
2. **A `stage(delay, span)` function** that cuts a piece out of it.
3. **Bindings** that turn each piece into opacity, a transform or a scale.

It is easy to read, every frame is predictable, and none of the moving
parts runs layout.

### 5.3 SwipeView, TabBar, Drawer

The other paging controls animate themselves. Their fixed values:

- **`SwipeView`** animates its `position` over `Theme.transitionDuration`
  with `Easing.OutCubic` when `currentIndex` changes. While a finger drags
  it, `position` follows the finger exactly, with no animation. When the
  finger lets go, the fling decides the page and `position` animates from
  where it is. Bind to `position` (0 to `count - 1`) to make headers,
  indicators or parallax backgrounds move with the swipe.
- **`Drawer`** follows the finger along a `dragMargin` strip at its edge,
  then settles in 180 ms (`Easing.OutCubic`). It opens past halfway, or on a
  throw faster than 300 dp/s in the opening direction. `position` (0 to 1)
  can be read for a dimmer or a parallax effect.
- **`TabBar`**'s indicator follows the current tab.

---

## 6. Step 5 — lists and scrolling

![Rows cascading into place on the first layout](images/animation/list_populate.png)

*The `populate` transition: every row starts at the column's top, slides to
its place and fades in. Later rows take longer, so they arrive in a cascade.*

### 6.1 Positioner transitions: `populate`, `add`, `move`

A `Row`, `Column`, `Flow` or `Grid` can animate its items into place instead
of just placing them:

```dil fragment
Column {
    id: column
    x: 24; y: 8
    width: flick.width - 48
    spacing: 10

    // The first layout: every row slides down from the top and fades in,
    // the later ones taking longer, so they arrive in a cascade.
    populate: Transition {
        NumberAnimation { properties: "y"; from: 0; duration: 250 + ViewTransition.index * 60; easing.type: Easing.OutCubic }
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 250 + ViewTransition.index * 60 }
    }
    // A new row grows in at the end.
    add: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 250 }
        NumberAnimation { property: "scale"; from: 0.8; to: 1; duration: 250; easing.type: Easing.OutBack }
    }
    // Rows the others push aside glide there.
    move: Transition {
        NumberAnimation { properties: "y"; duration: 250; easing.type: Easing.OutCubic }
    }

    for i in 0..root.count {
        Rectangle {
            width: column.width
            height: 64
            radius: 14
            color: i % 2 == 0 ? "#2b2540" : "#24364a"
            Text { x: 16; y: 20; text: "Run {i + 1}"; color: "#f4f2ff"; font.pixelSize: 17 }
        }
    }
}
```

- `populate` runs for every item the first time the positioner is laid out.
  `add` runs for an item that appears: a new copy of a `for` block, or a
  child whose `visible` turns true. `move` runs for an item that the others
  push somewhere else.
- The transition plays **separately for each item**, and can move its `x`,
  `y`, `opacity`, `scale` and `rotation`. `x`/`y` with no `to` go to where
  the positioner puts the item. The others go to the item's own value.
- **`ViewTransition.index`**, `ViewTransition.destination` and
  `ViewTransition.targetIndexes` can be read inside, worked out per item.
  That is how the cascade gives each row a longer duration.
- A new item starts at the positioner's corner, so an `add`
  usually says `from`.
- They may hold `NumberAnimation`, `PropertyAnimation`, `RotationAnimation`,
  `PauseAnimation`, `PropertyAction` and the two groups. They have no
  handlers, and you never start or stop them by name.

> **A cascade or a stagger.** Varying the duration by index, as above, is one
> way to get "one after another". The classic stagger works as well -- a
> row waiting out its pause keeps the opacity the `PropertyAction` gave it:
>
> ```dil
> populate: Transition {
>     SequentialAnimation {
>         PropertyAction { property: "opacity"; value: 0 }
>         PauseAnimation { duration: ViewTransition.index * 60 }
>         ParallelAnimation {
>             NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 300 }
>             NumberAnimation { properties: "y"; from: -20; duration: 300; easing.type: Easing.OutCubic }
>         }
>     }
> }
> ```
>
> A row is at the positioner's corner until its own animation of
> `y` begins. If the others push a row aside while it is still fading in, its
> `move` transition takes over its position and the fade carries on (until
> 2026-10-19 the row jumped to fully opaque; on the preview this happened even
> when nothing moved, because the zoom the preview fits to its window moved
> every row by a fraction of a pixel).

`ListView` and `GridView` are views, not positioners. Their rows are
delegates that the view creates, reuses and places. Animate a delegate with
`animate`, which works per copy inside a repeated block. `Behavior`, states
and transitions cannot be written inside one.

### 6.2 "Back to the top": animating a scroll position

A Flickable's `contentY` can be bound as well as scrolled. A binding moves
the content when what it reads changes, a finger moves it in between, and
the finger does not undo the binding. That gives a clean way to animate a
scroll:

```dil
ListMotion : Item {
    id: root

    property int count: 6

    // Where "Top" scrolls the list: contentY is bound to it, so moving it
    // moves the content, and a finger still scrolls freely in between.
    property real scrollTo: 0
    NumberAnimation {
        id: toTop
        target: root; property: "scrollTo"; to: 0
        duration: 450; easing.type: Easing.OutCubic
    }

    Row {
        x: 24; y: 16
        spacing: 12
        Button { text: dTr("Add"); onClicked: { root.count += 1 } }
        Button { text: dTr("Remove"); onClicked: { if root.count > 0 { root.count -= 1 } } }
        Button { text: dTr("Top"); onClicked: { root.scrollTo = flick.contentY; toTop.restart() } }
    }

    Flickable {
        id: flick
        x: 0; y: 76
        width: root.width
        height: root.height - 76
        clip: true
        contentHeight: column.height + 32
        contentY: root.scrollTo

        ScrollBar.vertical: ScrollBar { }

        Column { id: column /* as in 6.1 */ }
    }
}
```

The "Top" button first sets `scrollTo` to where the finger left the content.
That moves nothing, since the content is already there. Then it animates
`scrollTo` to 0. Without that first line, the animation would start from
`scrollTo`'s previous value, which is wherever the *last* animation stopped,
not where the finger has scrolled since.

(The more direct `NumberAnimation { target: flick; property: "contentY" }`
works too: it starts from where the content is now, so it needs no
`scrollTo` dance. A `Behavior on contentY` starts from the previous
*binding* value, so it has the same stale-start problem as above.)

---

## 7. The animation elements, in full

Everything the steps used, plus the rest:

| element | what it does |
|---|---|
| `NumberAnimation` | moves a number (`int`s rounded) from `from` to `to` |
| `ColorAnimation` | moves a colour, premultiplied |
| `PropertyAnimation` | either of the two, picked by the property's type |
| `RotationAnimation` | a NumberAnimation with `direction`: `RotationAnimation.Numerical`, `Clockwise`, `Counterclockwise`, `Shortest` |
| `SpringAnimation` | a spring towards `to` (section 2.2) |
| `SmoothedAnimation` | speed-limited, eased following (section 2.3) |
| `SequentialAnimation` | its children one after another |
| `ParallelAnimation` | its children all at once |
| `PauseAnimation` | waits `duration` |
| `PropertyAction` | sets `value` at its place in a group. Any type |
| `ScriptAction` | runs `script: { ... }` statements at its place in a group |
| `AnchorAnimation`, `ParentAnimation` | inside a state's Transition: animate `AnchorChanges` / `ParentChange` |
| `RotationAnimator`, `ScaleAnimator`, `OpacityAnimator` | Animators: each moves one property of its `target` (or the element it is written `on`), and takes no `property`. A RotationAnimator has `direction` (`RotationAnimator.Clockwise`, ...). They run in fast frames (section 9.1) |
| `XAnimator`, `YAnimator` | the same for `x` and `y`. Layout reads those, so they run as an ordinary NumberAnimation |

**What it moves.** Either `target: x` or `targets: [a, b]`, together with
`property: "p"` or `properties: "x, y"`. These are literal names that rdilc
resolves when it compiles. The property can belong to an element, to an
instance's declared properties, or to the component's own root.

**Values.** `from` and `to` are in the property's own units (dp for a
length) and may be bindings. Leaving out `from` means "wherever it is when
the pass starts". `duration` is bare milliseconds or a unit (`0.3s`).
`loops: 3` or `loops: Animation.Infinite`.

**Control.** `start()`, `stop()`, `restart()`, `pause()`, `resume()` and
`complete()`, from handlers, on the animation at the top of a group.
`running` and `paused` can be bound and read. `alwaysRunToEnd: true` lets a
stopped animation finish the loop it is in. Signals: `onStarted`,
`onStopped`, and `onFinished`, which fires only when it ran to its end by
itself.

**Written `on` a property** (`NumberAnimation on rotation { ... }`), an
animation moves that property of the element it is written in, and starts
by itself as value sources do. A group written `on` a property moves
that property with all its children.

**Timing.** `start()` asks for the next frame. That frame takes the pass's
`from`, emits `started`, and counts its own time. The animation's own
bindings (`to: root.flingTo`, `duration: root.ms`, its children's in a group)
are worked out again as `start()`, `restart()` or `running = true` runs, so a
handler may write what they read just before. Signals are emitted at
the top of a frame, never in the middle of a recompute. An animation
started while its component is being built waits until the bindings have
been computed once.

**Bindings survive.** An animation's writes leave a binding in place, as
elements do. When something the binding reads changes, the binding takes over
again.

### What is not there

| Elements | rdil |
|---|---|
| `UniformAnimator` | *unknown element*. Animate the ShaderEffect's property with a NumberAnimation |
| an Animator's value read back only when it finishes | rdil's reads give the value drawn now; a binding that reads it updates at the next full frame (section 9.1) |
| `PathAnimation`, `PathInterpolator` | not there. Bind `x`/`y` to a function of an animated `t` |
| `FrameAnimation` | not there. Use a `Timer` with `repeat: true`, or Rust's `cx.tree.want_next_frame()` |
| a Behavior or a state/transition inside a `for` block or delegate | not yet. `animate` works there, per copy |
| `Behavior`'s `targetValue` | not yet |
| `AnimatedSprite` | not there. `AnimatedImage` plays GIF / animated WebP / AVIF |

### Animating from Rust

The generated component exposes each property as a getter and a setter
(`s.set_level(0.5)` in a native body). A setter is an ordinary write: it starts the
property's `animate`/`Behavior` like any other change. Code of your own that
changes what is on screen by itself (a custom painted item that runs its own
clock, for example) calls `cx.tree.want_next_frame()` while it is moving, or
`cx.tree.want_frame_at(t)` for a known future time. Otherwise the host is free
to stop drawing.

---

## 8. Scrolling, flinging and the built-in controls

Much of what makes an app feel native is motion you don't write yourself.
This is what rdil does for you, and the settings you can change.

### 8.1 The fling is Android's

Every `Flickable`, and so every `ScrollView`, `ListView` and `GridView`,
coasts along **Android's own fling curve**. It is a port of
`android.widget.OverScroller`'s spline: its friction, its deceleration rate,
its 100-point table, and its physical constant taken from the screen
density. A list thrown in a rdil app stops where a Java list would.

The speed of the throw is measured the way Android's `VelocityTracker`
measures it: a least-squares fit over the last 100 ms of the gesture, and
zero if the finger stood still for 40 ms before lifting.

| Flickable property | default | meaning |
|---|---|---|
| `maximumFlickVelocity` | 8000 dp/s | faster throws are clamped |
| `minimumFlickVelocity` | 50 dp/s | slower lifts don't coast |
| `friction` | 0 | 0 means Android's curve. Above 0, the axis leaves the curve and loses that share of its speed each second |
| `flickDeceleration` | 1500 dp/s² | used only once `friction` has taken an axis off the curve |
| `boundsBehavior` | `DragAndOvershootBounds` | `StopAtBounds`, `DragOverBounds`, `OvershootBounds` |

Pulled past an end, the content follows at half the finger's speed. Thrown
past one, it is braked hard. Either way it springs back once let go, and it
never goes more than 150 dp past the end.

### 8.2 Which way a drag goes

At the touch slop (8 dp), the axis the finger has travelled furthest along
wins, as in `ItemTouchHelper`. A Flickable that can't move along that axis
leaves the gesture alone, which is why a `SwipeDelegate` row inside a
vertical list can be swiped sideways. Of two nested scrollers the inner one
wins, unless it is already at the end it is being dragged towards. Then the
drag passes to the outer one. A finger landing on content that is still
coasting stops it and taps nothing.

### 8.3 Controls that move by themselves

| control | motion | settings |
|---|---|---|
| `SwipeDelegate` | the row follows the finger, then settles over 250 ms | `swipeThreshold` (0.5 of its width), `escapeVelocity` (120 dp/s) |
| `Drawer` | follows the finger, settles in 180 ms | opens past halfway or on a 300 dp/s throw |
| `StackView` | slide, `Theme.transitionDuration` | `pushEnter` / `pushExit` / `popEnter` / `popExit`, `transition: "none"` |
| `SwipeView` | `position` eased OutCubic over `Theme.transitionDuration` | `interactive` |
| `BusyIndicator`, `LoadingIndicator`, indeterminate `ProgressBar` | endless spin or sweep | stop when not visible, and when nothing of them can be seen: scrolled out of a view that clips, on a `SwipeView` page that is not the one up, faded to `opacity: 0` |
| `ScrollBar` (`AsNeeded`) | shows while moving, fades shortly after | `policy` |
| `Switch`, `CheckBox`, `RadioButton`, buttons | per-style state changes and ripples | via the style; see `docs/controls/` |

---

## 9. Making it smooth on a phone

A phone has 8 to 16 ms per frame. This is what an animation costs in rdil,
from cheapest to most expensive, and what to do about it.

### 9.1 The cost of what you animate

| you animate | each frame costs | notes |
|---|---|---|
| `opacity`, `scale`, `rotation`, `transform` (`Translate`/`Rotation`/`Scale`) | a repaint of the item | **no layout, ever**. The reference says it outright: "Nothing here ever runs the box model again" |
| `color`, `border.color`, a gradient stop | a repaint of the item | not geometry, so no layout |
| `x`, `y` of a free child | a layout pass that **shifts** the item and everything it holds, without re-arranging it | cheap with incremental layout |
| `width`, `height`, anchors margins, `Layout.*` | layout of the item and everything its size affects | the expensive kind. Fine for one card, heavy for a whole page |
| `contentY`/`contentX` of a Flickable | re-places the content, no layout pass | that is how scrolling itself works |

**Prefer transforms, opacity and scale for motion, and keep geometry
animations for things that really have to push their neighbours.**

**Fast frames.** Even a repaint means building the frame: every component
synced, the tree ticked and walked, recordings copied. For a big screen
that is milliseconds per frame, at the display's rate, for one spinner
(an app's toolbar spinner cost 37% of a core at 180 Hz). So an
animation that does nothing but turn, scale or fade items runs in fast
frames. While it is the only thing asking for frames, the host does not
build the screen: it takes last frame's draw list, rewrites only the
vertices those items drew (moved by how their transform moved, faded by
how their opacity did), and partial redraw shows only the tiles that
changed. An app's spinner then cost 6% of a core.

rdilc decides which animations qualify when it compiles:

- an Animator (`RotationAnimator`, `ScaleAnimator`, `OpacityAnimator`), or
  a `NumberAnimation`/`RotationAnimation` whose every property is an item's
  `rotation`, `scale` or `opacity`;
- or one hop away: an animated number of the component's own, when every
  binding that reads it is an item's `rotation`, `scale` or `opacity`
  (`rotation: spin`). It needs no `on<Prop>Changed`, no `Behavior`, and no
  other reader;
- not inside a group, a `Behavior` or a `Transition`, and not on something
  a `Behavior` follows.

At run time a fast frame is refused, and the screen built as usual, when the
item clips or opens a layer inside itself, when it is drawn through a layer
of its own, when another moving item is inside it, when it is drawn at
opacity 0, or when the animation is about to start, stop or finish (those
run handlers). When nothing a fast animation moves is on the screen (a
spinner on a page out of view, or drawn wholly outside its clip), its frames
stop: the app sleeps until something else wakes it, or until the animation
is due to end.

Two built-in kinds of motion use the same machinery natively:

- **StackView's slide** (`transition: "slide"`, the default). The page coming
  in or going out is drawn once into a recording, with its own clips, and the
  frames of the slide only move that recording sideways, as `XAnimator`
  moves a page on its render thread. The frame that ends the slide lays the
  pages out as before. A stack with transitions of its own (`pushEnter` and
  the rest) still builds each frame.
- **The Material styles' press ripple and hover veil**: on a square control
  (a list row, a menu item, a tab) the ripple is a circle grown by `scale` and
  faded by `opacity`. A rounded control keeps the rounded-box ripple, which
  builds each frame.

Reading the animated property while it runs gives the value drawn now. A
binding that reads it is recomputed at the next full frame. `DIL_NO_FAST=1`
(Windows, Linux) and `adb shell setprop debug.dil.fast 0` (Android) turn fast
frames off; the `dilframe` log counts them (`fast`).

### 9.2 Incremental layout

When geometry does animate, rdil lays out only what changed. Every generated
write to a layout-affecting property marks that element and everything that
holds it. Elements that nothing marked answer `measure` from the size they
kept. An element that only moved (a sibling above it grew) is shifted, with
everything inside it, instead of being arranged again. Pages a StackLayout
isn't showing cost nothing.

In measured terms, on the test phone, a clock ticking on the demo's
2,500-item screen went from 32–42 ms of CPU per tick to 9.5–12 ms. The worst
frame on the animated controls page went from 22–26 ms to 9–12 ms. The
reference has the full numbers (*Incremental layout*).

If a layout looks wrong *only while animating*, the reference's switches
help: `--no-incremental-layout` in the preview (or
`adb shell setprop debug.dil.layout 0` on the phone) lays out everything
every pass, and `--check-layout` compares the incremental result with a
full one and reports every item that differs.

### 9.3 Paint caches, and what animating does to them

A subtree whose drawing has not changed is not painted again. What it drew
last time is copied into the frame from a recording, moved to wherever the
subtree is now. Two consequences matter for animation:

- **A moving subtree that doesn't change inside still replays.** A card
  sliding or a page scrolling is copied, not repainted, because a pure move
  keeps the recording.
- **A container that changes every frame stops being cached.** After it has
  been recorded four times in a row, rdil lets the cache go, because
  recording costs a copy more than painting. Animate the smallest thing you
  can. A pulsing dot inside a big card should be its own element, not a
  colour the whole card is bound to.

`--check-paint` in the preview repaints every replayed subtree and reports
any mismatch. `--no-dynamic-paint-cache` turns the dynamic caches off for
comparison.

### 9.4 Layers and effects

`layer.enabled: true` draws an element into a texture. That clips a rotated
element exactly, and it is what `layer.effect` / `MultiEffect` (shadows,
blur) need. A layer is redrawn when its contents change, and a recording
that holds a layer is never kept in the paint cache. So **don't animate
inside a layer you can avoid**, and prefer animating the layer's own
`opacity`/`scale`/`transform` to animating its contents.

A `Rotation` about another axis (`axis { x: 0; y: 1; z: 0 }`) gives a
perspective flip. That element is drawn flat into a layer and projected, so
it is a layer too.

### 9.5 Stop what nobody can see

An endless animation keeps the app drawing every frame, even if it is on a
page nobody is looking at. `visible` reads back the *effective* visibility:
false when the element is hidden, when anything holding it is hidden, or
when it is a page a StackLayout, SwipeView or StackView is not showing. The
built-in indicators use it:

```dil fragment
NumberAnimation on sweep { running: art.indeterminate && art.visible }
```

Do the same for your own loops. A screen with nothing moving then draws
**nothing at all**, which matters for battery life.

A fast animation (section 9.1) whose items are not on the screen stops
asking for frames by itself. Any other animation keeps the app building
frames until its `running` turns false.

### 9.6 Frame pacing

An animation is only as smooth as the `dt` it is fed. rdil takes `dt` from
the display, not from its own loop:

- **Android:** from vsync to vsync, using `AChoreographer`'s frame times.
- **Windows:** the wall clock snapped to whole refresh periods, using DWM's
  refresh rate. DWM's vblank *timestamp* is not used: on a 180 Hz monitor it
  was found to be up to ~110 ms stale, which made 43% of frames get
  `dt ≈ 0` followed by a multi-period jump. Animations looked bumpy in every
  rdil Windows app until it was fixed (2026-10-18).
- **Elsewhere:** the wall clock snapped to the nearest whole period when it
  is within a fifth of one, the period being either one the host was told or
  one learned from the frames.

So a loop that starts 2 ms late does not make an animation stutter: it
still advances by exactly one refresh period. You get this for free. It is
described here so that if you write your own host, you feed it the same way
(`rdil_core::pacing::FramePacer`).

### 9.7 Measuring

- **The preview's inspector** (*The desktop preview* in the reference) shows
  what each frame cost: layout passes, flushes, `measure`/`arrange` calls
  and milliseconds. Its *Frames* group shows whether the frame asked for
  another one. A screen left alone should show nothing being asked for.
  Animated geometry shows up there as a layout pass on every frame it runs.
- **On the phone:** `adb shell setprop debug.dil.frames 1` logs partial and
  skipped frames. `docs/debugging/DEBUGGING_A_LAYOUT_BUG.md` shows how to
  build a test copy and drive it with adb.

---

## 10. Testing animations

An animation that can only be checked by eye breaks without anyone
noticing. rdil has two deterministic clocks: one in rdil Test for assertions,
and one in the preview for pictures.

### 10.1 rdil Test: assertions on a virtual clock

`rdil_test::screen::Screen<T>` runs any of your `.dil` components headless, with a
**virtual clock**. `frame()` is one frame of `ScreenOptions::dt` (1/60 s
unless you say otherwise), `advance(ms)` runs frames until that much virtual
time has passed, and `settle()` runs frames until nothing wants another one
(it fails the test if that never happens, so an endless animation can't hang
a suite). Every property is a typed getter on the generated class.

Here are the guide's own tests, from
`samples/animationguide/tests/animation_test.rs` (`settle` there is `s.settle(2000)`):

```rust
rdil_test!(FadeCard, enters_over_600_ms, {
    let mut s: Screen<fade_card::FadeCard> = Screen::new();
    s.frame();
    verify!(s.appear() < 0.2); // just started
    s.advance(300);
    verify!(s.appear() > 0.6); // OutCubic: most of the way at half time
    verify!(s.appear() < 1.0);
    verify!(settle(&mut s));
    compare!(s.appear(), 1.0);
    compare!(s.vis(), 1.0);
});
rdil_test!(FadeCard, the_same_moment_at_60_and_120_hz, {
    let fast = ScreenOptions { dt: 1.0 / 120.0, ..ScreenOptions::default() };
    let mut a: Screen<fade_card::FadeCard> = Screen::new();
    let mut b: Screen<fade_card::FadeCard> = Screen::with(fast);
    a.advance(250);
    b.advance(250);
    // The clock is real time, so the frame rate does not change where it is.
    verify!((a.appear() - b.appear()).abs() < 0.03);
});```

A spring's overshoot can be checked by watching the peak:

```rust
rdil_test!(SpringCard, overshoots_and_settles_open, {
    let mut s: Screen<spring_card::SpringCard> = Screen::new();
    verify!(settle(&mut s));
    s.tap_at(100.0, 40.0); // on the card
    verify!(s.open());
    let mut peak = 0.0f32;
    for _ in 0..240 {
        if s.at_rest() {
            break;
        }
        s.frame();
        peak = peak.max(s.t() as f32);
    }
    verify!(peak > 1.02); // damping 0.26 rings past the target
    verify!((s.t() - 1.0).abs() < 0.01);
});```

And gestures can be driven point by point:

```rust
rdil_test!(SwipeCard, a_fast_flick_dismisses, {
    let mut s: Screen<swipe_card::SwipeCard> = Screen::new();
    verify!(settle(&mut s));
    // 16 dp a frame (960 dp/s), lifted 96 dp out: short of 35% of the card, so only the
    // speed can send it. Written out rather than swipe_at(), which lifts where its last
    // move was -- a sample standing still, which the velocity fit rightly reads as the
    // finger slowing down.
    s.press(1, 200.0, 150.0); // pointer 1, in dp
    for i in 1..=5 {
        s.pointer_move(1, 200.0 + 16.0 * i as f32, 150.0);
    }
    s.release(1, 200.0 + 96.0, 150.0);
    verify!(s.dismissed() == 0 && s.fling_to() > 0.0); // on its way out
    // ...and really going out: the throw animates to the flingTo the handler has just
    // written.
    s.advance(150);
    verify!(s.offset() > 0.5 * s.fling_to());
    verify!(settle(&mut s));
    compare!(s.dismissed(), 1);
    compare!(s.offset(), 0.0);
    compare!(s.enter(), 1.0); // the next card is up
});```

The comment in that test is a real trap. `swipe_at()` releases the pointer
at the spot of its last move, a frame later. The velocity fit sees the
finger standing still and correctly reports a slow throw. **To test a
flick, release at a position that continues the motion.** For a slow drag,
`swipe_at()` is exactly right:

```rust
s.swipe_at(200.0, 150.0, 60.0, 0.0, 600); // 60 dp at 100 dp/s: neither far nor fast
verify!(settle(&mut s));
verify!(s.offset().abs() < 0.5);          // sprang back
```

Build and run the suite like any other rdil Test project:

```powershell
cargo test --manifest-path samples\animationguide\tests\Cargo.toml --target-dir target
```

All nine cases pass: fade timing, frame-rate independence, the hide fade,
spring overshoot, the state toggle, the slow drag springing back, the fast
flick, the long slow drag, and the page's staged clock.

A test can also **draw**: `s.grab()` renders the current frame offscreen
and `matches("golden/x.png")` compares it with a stored picture. That is
how the swipe strip in section 4 was made
(DIL's `tools/docs-guides/animation/frames/capture_frames.cpp` grabs frames
mid-gesture and writes them out).

### 10.2 The preview: pictures at exact frames

`--frame-time 16ms` makes every preview frame claim exactly 16 ms.
Animations, Timers, scroll inertia, `--tap-delay`, `--set-delay`,
`--shot-delay` and `--wait` all run on that clock, so `--frames N --shot x.bmp`
catches an animation at the same instant every time, and a scripted tap
lands on the same frame (the preview prints which: `gestures start on frame
32 (--frame-time clock 0.512 s)` for `--tap-delay 0.5` at 16 ms):

```powershell
# step 1, 14 frames in: the entrance at 224 ms
.\tools\preview.ps1 -App samples\animationguide -NoBuild --frame-time 16ms --frames 14 --shot fade.bmp
# step 2: tap the card at once, then shoot 20 frames after the click
.\tools\preview.ps1 -App samples\animationguide -NoBuild --frame-time 16ms --tap-delay 0 `
    --set step=2 --tap '562,481' --frames 27 --shot spring.bmp
```

One catch, met while making this guide's pictures (the commands above still
pass `--tap-delay 0`, which puts the press two frames in and the release four
after, so the click lands on frame 7):

- **A gesture from frame 1 lands on whatever is on screen at frame 1.** If
  `--set step=3` switches pages, the first gesture may still hit the old
  page. Put a harmless tap first. For gestures you need to pin to exact
  frames, such as a mid-drag picture, use rdil Test (10.1), which steps the
  pointer frame by frame.

DIL's `tools/docs-guides/animation/shots.py` makes every strip in this guide this
way: one preview run per moment, cropped and laid side by side.

---

## 11. Common mistakes

**Expecting the first value to animate.** It jumps, by design. For an
entrance, use a value source (`NumberAnimation on appear { from: 0; to: 1 }`)
or start an animation in `Component.onCompleted`.

**Animating while the finger is down.** A `Behavior` on something the
finger writes makes it lag behind the finger. Write the value directly while
dragging, and animate on release (section 4). The built-in SwipeDelegate
had exactly this bug once: its 140 ms Behavior made rows trail the finger,
and it was replaced with an explicit settle animation.

**Toggling a Behavior's `enabled` and writing the property in the same
handler.** The `enabled` binding is applied when the frame's bindings are
flushed, so a handler that sets the condition and then writes the property
in the same turn still sees last frame's value. Drive an explicit animation
instead (`back.restart()`).

**Animating `width`/`height` when a transform would do.** It looks the same
but costs layout every frame (section 9.1).

**An endless animation on a hidden page.** It keeps the app drawing. Bind
`running` to `visible` (section 9.5).

**`state = someProperty`.** A compile error: assign a state by name, or a
conditional between names (section 3.1).

**A press-and-hold that also clicks.** A MouseArea with an `onPressAndHold`
doesn't also click on release. Without one, a long press clicks when it
lets go. Keep that in mind when a long press starts an animation.

**Testing a flick with `swipe_at()`.** It lifts with the finger standing
still, so the throw reads as slow (section 10.1).

---

## 12. Known gaps

What this guide ran into, as of 2026-10-19. Each has a probe in
DIL's `tools/docs-guides/animation/probes/`, run by
`tools/docs-guides/animation/run-probes.ps1`:

| gap | probe | workaround |
|---|---|---|
| a Behavior, a state or a transition that names something inside a `for` block or delegate | — (reference, *Known limits*) | `animate`, which works per copy |
| `PathAnimation`, `FrameAnimation`, `Behavior.targetValue` | — | section 7 |

---

## 13. Quick reference

```dil
// Every change glides (DIL)
animate opacity, scale { duration: 250ms; easing: ease-out; delay: 0ms }

// Every change glides (elements)
Behavior on x { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }
Behavior on x { SpringAnimation { spring: 3; damping: 0.3; epsilon: 0.25 } }
Behavior on x { SmoothedAnimation { velocity: 800 } }
Behavior on color { ColorAnimation { duration: 200 } }

// Starts by itself
NumberAnimation on appear { from: 0; to: 1; duration: 600; easing.type: Easing.OutCubic }
NumberAnimation on rotation { from: 0; to: 360; duration: 2s; loops: Animation.Infinite; running: visible }

// Started by you
NumberAnimation { id: a; target: root; property: "t"; to: 1; duration: 300 }   // a.restart()
SpringAnimation { id: s; target: root; property: "offset"; to: 0; spring: 4; damping: 0.3 }
SequentialAnimation { id: seq
    NumberAnimation { ... }
    PauseAnimation  { duration: 100 }
    ScriptAction    { script: { count += 1 } }
    PropertyAction  { target: badge; property: "visible"; value: true }
}

// States (DIL)
states [ open : { card.height: 246; in { animate card.height { duration: 350ms } } } ]
onClicked: { if root.state == open { root.state = base } else { root.state = open } }

// Pages
StackView { pushEnter: Transition { NumberAnimation { property: "y"; from: 80; to: 0; duration: 380 } } }
property real k: entering ? stack.slide : 1

// Lists
Column { add: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 250 } } }

// Cheap motion: no layout
opacity, scale, rotation, transformOrigin, transform: [Translate, Rotation, Scale]
```

```powershell
# deterministic pictures
.\tools\preview.ps1 -App samples\animationguide -NoBuild --frame-time 16ms --tap-delay 0 --frames 30 --shot x.bmp
# deterministic assertions
cargo test --manifest-path samples\animationguide\tests\Cargo.toml --target-dir target
```
