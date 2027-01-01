# Accessibility in rdil

A guide to making a rdil app usable by everyone: people who listen to the screen
through TalkBack, Narrator or VoiceOver, people who drive it from a keyboard or a
switch, people who read with large text, who cannot hit small targets, who need
strong contrast or are made unwell by motion.

It is written for someone who knows a little rdil (enough to read a component)
and nothing about accessibility. It works through **one screen** from
"looks fine, and is unusable" to "accessible", one concern at a time, so each
step's code is the previous step's plus what that concern needs. Every step is
real, compiled code in [`samples/a11yguide`](../samples/a11yguide), with its
screenshot and the accessibility tree the preview reports for it.

The reference for everything here is [`REFERENCE.md`](REFERENCE.md),
section [Accessible](REFERENCE.md#accessible); where this guide and the
compiler disagree, the compiler wins.

## Contents

1. [How accessibility works in rdil](#1-how-accessibility-works-in-rdil)
2. [The example, and how to run it](#2-the-example-and-how-to-run-it)
3. [Step 1 — a screen drawn by hand](#3-step-1--a-screen-drawn-by-hand)
4. [Turning accessibility on](#4-turning-accessibility-on)
5. [Step 2 — roles, names and states](#5-step-2--roles-names-and-states)
6. [Step 3 — grouping, reading order, and what a double tap can do](#6-step-3--grouping-reading-order-and-what-a-double-tap-can-do)
7. [What the shipped controls already do](#7-what-the-shipped-controls-already-do)
8. [Step 4 — the keyboard](#8-step-4--the-keyboard)
9. [Step 5 — text size and touch targets](#9-step-5--text-size-and-touch-targets)
10. [Step 6 — colour, contrast, dark mode and motion](#10-step-6--colour-contrast-dark-mode-and-motion)
11. [Step 7 — the same screen from the controls](#11-step-7--the-same-screen-from-the-controls)
12. [Popups, dialogs, menus and drawers](#12-popups-dialogs-menus-and-drawers)
13. [Testing and debugging accessibility](#13-testing-and-debugging-accessibility)
14. [Platform by platform](#14-platform-by-platform)
15. [Known gaps](#15-known-gaps)
16. [A checklist](#16-a-checklist)

---

## 1. How accessibility works in rdil

A screen reader does not look at pixels. It asks the app for a **tree of
nodes**, each with a *role* (button, check box, slider, text...), a *name*
("Play"), a *state* (checked, disabled), a *box* on the screen, and the
*actions* it accepts (tap it, focus it). It then reads the nodes aloud as the
person swipes from one to the next, and acts on them when the person double-taps.

rdil builds that tree from one thing only: the **`Accessible.*` attached
properties** written on elements.

```dil fragment
Rectangle {
    width: 48; height: 48
    Accessible.role: Accessible.Button      // what it is
    Accessible.name: dTr("Play")           // what it is called
    MouseArea { anchors.fill: parent; onClicked: { player.play() } }
}
```

Five facts shape everything else in this guide:

1. **Only an element that writes `Accessible.*` is in the tree.** Everything
   else is transparent: a `Rectangle` around a `Button` adds no node of its own
   but does not hide the Button inside it. A plain `Text`, `Image` or
   `MouseArea` is *not* in the tree at all — unlike a native Android view, which
   is readable by default.
2. **The shipped controls write it for you.** A `Button`, `CheckBox`, `Switch`,
   `Slider`, `TextField`, `Label`, `ItemDelegate`... already say what they are
   ([section 7](#7-what-the-shipped-controls-already-do)). A screen made of
   controls is mostly accessible already; a screen drawn by hand is not
   accessible at all until it says so.
3. **It is opt-in.** The app crate's `accessibility` feature turns it on. Without it
   `rdilc` drops every `Accessible.*` (the controls' too) and no screen reader
   bridge is compiled in: the app is lighter and *invisible* to a screen reader
   ([section 4](#4-turning-accessibility-on)).
4. **It costs nothing until someone listens.** With the flag on, the tree is
   only walked while a screen reader is running: Android waits for an
   accessibility service to switch on, Windows, macOS and iOS for a client to
   ask. Writing an `Accessible.*` property never causes a layout pass. On
   Android, `Accessible.name` and `Accessible.description` bindings are not
   even worked out until a service runs (a list's delegates rebuilt their
   names for every row scrolled in, for nobody); when one starts, every name
   is worked out in the next frame (`A11yTree::names_wanted()`). Other
   platforms work them out always.
5. **One tree, every platform.** The same `rdil_ui::a11y::tree()` feeds TalkBack
   (Android), UI Automation (Windows: Narrator, NVDA, JAWS), NSAccessibility
   (macOS: VoiceOver) and AT-SPI (Linux: Orca), and the preview's inspector (DIL also
   feeds UIAccessibility on iOS, where rdil has no host yet). Write `Accessible.*` once.

What a node carries (`rdil_ui::a11y::Node`):

| field | from |
|---|---|
| `role` | `Accessible.role` |
| `name`, `description` | `Accessible.name`, `Accessible.description` |
| `checkable`, `checked` | `Accessible.checkable`, `Accessible.checked` |
| `enabled` | the element's own `enabled`, inherited |
| `clickable` | true when `checkable`, or when the role is Button, CheckBox, RadioButton, Switch, ComboBox or Link |
| `adjustable` | true when the role is Slider (since 2026-10-21): stepped by the screen reader's adjust, not clicked |
| `focused` | the element has keyboard (active) focus |
| `bounds` | where the element is on screen |
| `parent`, `children` | the nearest enclosing node, and the nodes it holds |

and a screen reader can do three things to a node: **move its own focus there**,
**click it** — which rdil turns into a real tap in the middle of the node's
box, so a screen-reader click behaves exactly like a finger — and, on a
`Slider` node, **adjust it**: TalkBack's swipe up or down, VoiceOver's
increment and decrement. rdil gives the element focus and sends it the keys it
already takes: `+` (or `-`), then Up (Down), then Right (Left; mirrored right
to left), to the element alone, stopping at the first one taken. A Slider node is not
clickable: a tap in its middle would set it to half. On Windows, Narrator
moving onto a slider gives it the keyboard focus, and the arrow keys step it.
There is no "scroll forward" on a list yet (see [Known gaps](#15-known-gaps)).

Beyond the screen reader, accessibility in rdil is the ordinary language and
controls used well:

| need | rdil's tools |
|---|---|
| keyboard and switch access | `activeFocusOnTab`, `focus`, `FocusScope`, `Keys.*`, `KeyNavigation.*`, `Shortcut` |
| large text | the `sp` unit, `Screen.fontScale`, `rdil_ui::screen::set_app_font_scale()` |
| touch targets | `Theme.touchTarget` (48 dp), a `MouseArea` bigger than what it draws |
| contrast and dark mode | the `Theme` palette roles, `Screen.darkMode`, `Theme.followSystemDark` |
| motion | `Behavior { enabled: ... }`, `animate`, an app setting |
| finding mistakes | `rdilc --lint` (`a11y-no-name`, `font-size-dp`), the preview's inspector and `--dump-a11y`, `rdil-test`'s `role:`/`name:` selectors |

---

## 2. The example, and how to run it

[`samples/a11yguide`](../samples/a11yguide) is a small music player — a cover,
the track and artist, previous / play / next / favourite buttons, a volume bar,
and an "Up next" list — written seven times:

| step | file | what it adds |
|---|---|---|
| 1 | [`step1_bare.dil`](../samples/a11yguide/step1_bare.dil) | nothing: drawn by hand, invisible to a screen reader |
| 2 | [`step2_named.dil`](../samples/a11yguide/step2_named.dil) | roles, names, states, `ignored` |
| 3 | [`step3_grouped.dil`](../samples/a11yguide/step3_grouped.dil) | grouping, reading order, headings, adjustable volume |
| 4 | [`step4_keyboard.dil`](../samples/a11yguide/step4_keyboard.dil) + [`player_button.dil`](../samples/a11yguide/player_button.dil), [`volume_bar.dil`](../samples/a11yguide/volume_bar.dil) | Tab, focus rings, keys, `FocusScope`, `KeyNavigation`, `Shortcut` |
| 5 | [`step5_sizes.dil`](../samples/a11yguide/step5_sizes.dil) | `sp` text, layouts that grow, 48 dp targets, scrolling |
| 6 | [`step6_colour.dil`](../samples/a11yguide/step6_colour.dil) | Theme colours, contrast, dark mode, not colour alone, reduced motion |
| 7 | [`step7_controls.dil`](../samples/a11yguide/step7_controls.dil) | the same screen from the shipped controls, with a modal Dialog |

The toolbar steps between them. To build and look:

```powershell
.\build.ps1 samples\a11yguide                       # the APK
.\tools\preview.ps1 -App samples\a11yguide         # the desktop preview, with the inspector
.\tools\preview.ps1 -App samples\a11yguide --set step=3
```

and to see what a screen reader would be told, without a phone:

```powershell
.\tools\preview.ps1 -App samples\a11yguide -NoBuild --set step=3 --shot s3.bmp --dump-a11y s3.txt
```

`--dump-a11y` writes the tree, one node a line — depth, role, box in dp, name.
The trees quoted below are exactly that output.

---

## 3. Step 1 — a screen drawn by hand

<img src="images/accessibility/step1.png" width="300" align="right" alt="Step 1: the player drawn by hand">

Here is the player as it is often first written: rectangles, images and mouse
areas, sized and coloured by eye.

```dil
Step1Bare : Item {
    id: root

    property bool  playing:   false
    property bool  favourite: false
    property real  volume:    0.6
    property int   track:     0

    property list<string> titles:  ["Blue in Green", "So What", "Flamenco Sketches"]
    property list<string> artists: ["Miles Davis", "Miles Davis", "Miles Davis"]

    width: fill
    height: fill

    Rectangle { anchors.fill: parent; color: "#ffffff" }

    Column {
        width: fill
        padding: 16
        spacing: 12

        Rectangle { width: 120; height: 120; radius: 8; color: "#5b6ee1" }   // the cover

        Text { text: root.titles[root.track];  font.pixelSize: 16; color: "#222222" }
        Text { text: root.artists[root.track]; font.pixelSize: 11; color: "#b0b0b0" }

        Row {
            spacing: 6

            Rectangle {
                width: 28; height: 28; radius: 14
                color: "#5b6ee1"
                Image {
                    anchors.centerIn: parent; width: 18; height: 18
                    source: root.playing ? "icons/pause.svg" : "icons/play.svg"
                    tint: "#ffffff"
                }
                MouseArea { anchors.fill: parent; onClicked: { root.playing = !root.playing } }
            }
            // ...previous, next and favourite, the same way. Favourite is on
            // when its star is yellow, off when it is grey.
        }

        Rectangle {                                    // the volume bar
            id: volumeBar
            width: 200; height: 6; radius: 3
            color: "#e4e4e4"
            Rectangle { width: volumeBar.width * root.volume; height: volumeBar.height; radius: 3; color: "#5b6ee1" }
            MouseArea {
                anchors.fill: parent
                onPressed:         { root.volume = Math.max(0, Math.min(1, x / volumeBar.width)) }
                onPositionChanged: { root.volume = Math.max(0, Math.min(1, x / volumeBar.width)) }
            }
        }

        for t[i] in root.titles {                      // up next
            Rectangle {
                width: 280; height: 36
                color: i == root.track ? "#f0f2ff" : "#ffffff"
                Text { x: 8; anchors.verticalCenter: parent.verticalCenter; text: t; font.pixelSize: 12; color: "#444444" }
                MouseArea { anchors.fill: parent; onClicked: { root.track = i; root.playing = true } }
            }
        }
    }
}
```

It works with a finger and looks reasonable. Now ask what a screen reader finds:

```
# depth role x y w h (dp) name
0 Button 16.5 56.9 42.0 56.0 Previous step
0 Header 66.5 56.9 325.8 56.0 1. Drawn by hand
0 Button 400.3 56.9 42.0 56.0 Next step
```

Only the app's toolbar (built from controls) is there. The player itself — ten
things a person can act on or read — contributes **nothing**. On a phone with
TalkBack on, swiping goes from "Next step" straight off the end of the screen.

That is not all that is wrong with it:

- **Small targets.** The buttons are 28 dp circles; Android and Material ask for
  48 dp. A person with a tremor, or anyone on a bus, misses them.
- **Fixed text.** Sizes are in dp (`font.pixelSize: 16`), so the phone's
  *Font size* setting does nothing. The picture on the right of
  [step 5](#9-step-5--text-size-and-touch-targets) shows the difference.
- **Low contrast.** The artist line, `#b0b0b0` on white, is **2.17:1**; WCAG asks
  for 4.5:1 for body text.
- **State by colour alone.** "Favourite" is a star that turns from grey to
  yellow: 1.44:1 against 1.74:1 on its grey circle — next to invisible, and
  meaningless to anyone who cannot tell the two apart.
- **No keyboard.** Nothing is in the tab chain; no key does anything. On a
  Chromebook, a desktop build, or a phone with a Bluetooth keyboard or switch
  device, the player cannot be used.
- **Fixed colours.** It ignores dark mode.

The linter already knows about most of it. `rdilc --lint` (or `lint = true` in
`[package.metadata.rdil]`, which the sample turns on) says:

```
step1_bare.dil:52:13: warning: 'font.pixelSize: 16' stays the same size whatever text size the person chose; 16sp follows it [font-size-dp]
step1_bare.dil:57:13: warning: 'font.pixelSize: 11' stays the same size whatever text size the person chose; 11sp follows it [font-size-dp]
step1_bare.dil:68:17: warning: a tap target that a screen reader cannot name; give the Rectangle it is in `Accessible.role` and `Accessible.name` [a11y-no-name]
step1_bare.dil:78:17: warning: a tap target that a screen reader cannot name; give the Rectangle it is in `Accessible.role` and `Accessible.name` [a11y-no-name]
...
step1_bare.dil:126:17: warning: a tap target that a screen reader cannot name; give the Rectangle it is in `Accessible.role` and `Accessible.name` [a11y-no-name]
```

Every later step fixes part of this list.

<br clear="right">

---

## 4. Turning accessibility on

Accessibility is a feature of the app's crate:

```toml
# Cargo.toml
[features]
default = ["accessibility", "lint"]
accessibility = ["rdil/accessibility"]   # TalkBack, Narrator and VoiceOver read the screen
lint = ["rdil/lint"]                     # optional: lint the app's .dil files as they compile

[package.metadata.rdil]
lint = true
```

What the feature changes:

| | without `accessibility` | with it |
|---|---|---|
| `Accessible.*` in the app's `.dil` | left out, with **one warning per file** | compiled in |
| `Accessible.*` in the shipped controls | left out silently | compiled in |
| platform bridges | not built: no `DilAccessView` in the Android dex, no UI Automation provider, no NSAccessibility classes | built, and idle until a screen reader asks |
| `rdil_ui::a11y::tree()`, the preview's `--dump-a11y`, `rdil-test`'s `role:`/`name:` selectors | find nothing | find the tree |
| size (blank app) | | a few tens of KB ([SIZES.md](SIZES.md)) |

The warning you get when a file writes `Accessible.*` in an app that did not ask:

```
step2_named.dil:39:13: warning: 'Accessible.ignored' and the file's other Accessible.* are left out: the app does not ask for accessibility (the `accessibility` feature, DIL's ACCESSIBILITY)
```

Three rules follow:

- **A shipped app should ask for it.** Without it the app is invisible to screen
  readers, and app stores' reviews and laws such as the EU Accessibility Act may
  require that it is not. The flag is off by default only so that a tool or a
  kiosk app that will never meet a screen reader pays nothing for it.
- **Tests follow the app.** A test of a screen that should be accessible says
  so too: its `build.rs` passes `accessibility: true` to `rdilc::build::app` (as
  `samples/a11yguide/tests/build.rs` does). If you call `rdilc` by hand, pass
  `--accessibility`: the screen *and* the controls it reaches are compiled together, and an
  instance's `Accessible.name` is written into the control's own field, so both sides must
  be compiled the same way.
- **The preview follows the app**, so what its inspector shows is what the app
  will ship.

---

## 5. Step 2 — roles, names and states

<img src="images/accessibility/step2.png" width="300" align="right" alt="Step 2: same look, now with roles and names">

Step 2 looks exactly like step 1. The difference is all in `Accessible.*`:

```dil fragment
// The play button: a Button, named for what a tap will do now.
Rectangle {
    width: 28; height: 28; radius: 14
    color: "#5b6ee1"
    Accessible.role: Accessible.Button
    Accessible.name: root.playing ? dTr("Pause") : dTr("Play")
    Image { ... }
    MouseArea { anchors.fill: parent; onClicked: { root.playing = !root.playing } }
}

// Favourite: a toggle. A check box whose name stays put, and whose state
// carries the on/off.
Rectangle {
    width: 28; height: 28; radius: 14
    color: "#eeeeee"
    Accessible.role: Accessible.CheckBox
    Accessible.name: dTr("Favourite")
    Accessible.checkable: true
    Accessible.checked: root.favourite
    Image { ... }
    MouseArea { anchors.fill: parent; onClicked: { root.favourite = !root.favourite } }
}

// A value: the role says slider, the description carries the number.
Rectangle {
    id: volumeBar
    width: 200; height: 6; radius: 3
    Accessible.role: Accessible.Slider
    Accessible.name: dTr("Volume")
    Accessible.description: "{Math.round(root.volume * 100)}%"
    ...
}

// Decoration: nothing to say. Out of the tree, with everything inside it.
Rectangle {
    width: 120; height: 120; radius: 8; color: "#5b6ee1"
    Accessible.ignored: true
}

// A plain Text is not in the tree: it has to say that it is text.
Text {
    text: root.titles[root.track]
    Accessible.role: Accessible.Header
    Accessible.name: text
}
```

and the tree now reads:

```
0 Button 16.5 56.9 42.0 56.0 Previous step
0 Header 66.5 56.9 325.8 56.0 2. Roles and names
0 Button 400.3 56.9 42.0 56.0 Next step
0 Header 28.5 260.9 80.2 16.0 Blue in Green
0 StaticText 28.5 288.9 47.8 11.0 Miles Davis
0 Button 28.5 311.9 28.0 28.0 Previous track
0 Button 62.5 311.9 28.0 28.0 Play
0 Button 96.5 311.9 28.0 28.0 Next track
0 CheckBox 130.5 311.9 28.0 28.0 Favourite
0 Slider 28.5 351.9 200.0 6.0 Volume
0 Button 28.5 369.9 280.0 36.0 Blue in Green
0 Button 28.5 417.9 280.0 36.0 So What
0 Button 28.5 465.9 280.0 36.0 Flamenco Sketches
```

<br clear="right">

### The six properties

| property | type | meaning |
|---|---|---|
| `Accessible.role` | role | what the element is (table below) |
| `Accessible.name` | string | what it is called: the words read first |
| `Accessible.description` | string | more about it: a value, a hint, a position |
| `Accessible.checkable` | bool | it has an on/off state |
| `Accessible.checked` | bool | that state |
| `Accessible.ignored` | bool | leave this element **and everything inside it** out of the tree |

All six may be bindings, and usually are: `Accessible.name: root.playing ?
dTr("Pause") : dTr("Play")` is re-evaluated, like any binding, only when
`playing` changes. A change rebuilds the tree, never the layout.

There is no `Accessible.value`, `Accessible.focusable`, `Accessible.onPressAction`
or `Accessible.announce()`: those are not in rdil. `rdilc` rejects them,
with or without `accessibility`: "Accessible has no property 'focusable'; it has
role, name, description, checkable, checked, ignored".
A node is focusable for a screen reader simply by being in the tree.

### Roles

| `Accessible.role` | Android (TalkBack hears) | Windows (UIA control type) | clickable |
|---|---|---|---|
| `Button` | `android.widget.Button` | Button (Invoke) | yes |
| `CheckBox` | `android.widget.CheckBox` | CheckBox (Toggle) | yes |
| `RadioButton` | `android.widget.RadioButton` | RadioButton (SelectionItem) | yes |
| `Switch` | `android.widget.Switch` | Button (Toggle) | yes |
| `Slider` | `android.widget.SeekBar` | Slider | no -- adjustable: swipe up or down (`ACTION_SCROLL_FORWARD`/`BACKWARD`), VoiceOver's increment; Narrator gives it focus for the arrows |
| `ComboBox` | `android.widget.Spinner` | ComboBox | yes |
| `Link` | `android.widget.TextView` | Hyperlink | yes |
| `StaticText` | `android.widget.TextView` | Text | no |
| `EditableText` | `android.widget.EditText` | Edit | no |
| `Image` | `android.widget.ImageView` | Image | no |
| `ProgressBar` | `android.widget.ProgressBar` | ProgressBar | no |
| `Header` | `android.widget.TextView` | Header | no |
| `ListItem` | `android.widget.TextView` | ListItem | no |
| `AlertMessage` | `android.widget.TextView` | Text | no -- said when it appears or its text changes |
| *(none written)* | `android.view.View` | Group | only if `checkable` |

"Clickable" is decided by the role (and `checkable`), **not** by whether the
element holds a `MouseArea`: a node a screen reader cannot click is one a blind
person cannot use, however many mouse areas it has. Pick a clickable role for
anything that reacts to a tap — which is why step 3 makes the list rows Buttons
rather than ListItems.

**Writing a role.** The literal form, `Accessible.role: Accessible.CheckBox`,
must be the *whole* value. To choose between roles, write the names as strings:

```dil fragment
Accessible.role: pb.checkable ? "CheckBox" : "Button"         // works
Accessible.role: pb.checkable ? Accessible.CheckBox : Accessible.Button   // does not compile
```

This is what the shipped `Button` does (`controls/common/button.dil`).

### Naming well

- **Name the action or the thing, not the look.** "Play", not "Triangle" or
  "Blue circle". "Next track", not "Arrow".
- **Do not put the role in the name.** The screen reader says the role: a
  Button named "Play button" is read "Play button, button".
- **A toggle keeps its name; its state changes.** "Favourite, check box,
  checked" / "not checked". A button whose *action* changes (Play/Pause) changes
  its name instead — it is not a toggle to the person, it is a different button.
- **Translate it.** Names are text a person hears: write them through `dTr()`,
  and DIL's `dilc --extract-strings` puts them in the catalogue with the rest.
- **Keep it short.** The name is read every time focus lands; put the extra in
  `description`, which is read after it (and, on Apple platforms and Windows, as
  a hint the person can turn off).

`description` is for what changes or explains: a slider's value ("60%"), a row's
place ("Track 2 of 3"), a state that is not on/off ("now playing").

How the two strings reach each platform:

| | name | description |
|---|---|---|
| Android | `AccessibilityNodeInfo.setText` | `setContentDescription` |
| Windows | UIA `Name` (the description when the name is empty) | UIA `HelpText` |
| macOS | `accessibilityLabel` (also the value of static text) | `accessibilityHelp` |
| iOS | `accessibilityLabel` | `accessibilityHint` |

On Android, TalkBack normally reads a node's content description *instead of*
its text when both are set; how rdil's slider and row nodes sound with both is
part of the TalkBack listening pass that is still owed
([section 14](#14-platform-by-platform)). Until it is done, check a node that
has both on a real phone.

### Leaving things out

`Accessible.ignored: true` drops the element and everything it holds. Use it for:

- decoration — the cover art, dividers, background shapes;
- text that a parent node already says (step 3's row `Text`s);
- an icon inside a button whose name already says what it is — though an
  `Image` writes no `Accessible.*`, so it is not in the tree in the first place.

Do not ignore something the person needs: an icon-only status ("offline") must
get a role and a name instead.

---

## 6. Step 3 — grouping, reading order, and what a double tap can do

<img src="images/accessibility/step3.png" width="300" align="right" alt="Step 3: quieter and louder buttons beside the volume">

Step 2 gave everything a name. That is not the same as a screen that reads
well. Listening to it shows three problems:

- the title and the artist are two separate stops ("Blue in Green, heading" —
  swipe — "Miles Davis");
- the rows say only their title, not which one is playing or how many there are;
- **the volume cannot be changed.** A hand-made bar that is a `Button` (or
  anything clickable) is clicked in its middle: that sets the volume to 50%,
  every time. A `Slider` node is adjusted instead (swipe up or down), through
  the arrow keys the element takes -- this bar takes none, so step 3 gives it
  buttons.

Step 3 fixes each. **One node for a group** — write the `Accessible.*` on the
element that holds the pieces, and nothing on the pieces:

```dil fragment
// One node for the pair. The Texts inside write no Accessible.*, so they add
// nothing of their own: the Column speaks for both.
Column {
    spacing: 2
    Accessible.role: Accessible.StaticText
    Accessible.name: dTr("%1, by %2").arg(root.titles[root.track]).arg(root.artists[root.track])
    Text { text: root.titles[root.track];  font.pixelSize: 16; color: "#222222" }
    Text { text: root.artists[root.track]; font.pixelSize: 11; color: "#b0b0b0" }
}
```

Note `dTr("%1, by %2").arg(...)`, not `dTr("{title}, by {artist}")`: a
translator needs the sentence with its holes, and the compiler says so —
`'dTr' over a string with { } holes cannot be translated: the catalog would need
the formatted text; translate the pieces or pass the values as arguments`.

**Rows that say where they are**, and stay clickable:

```dil fragment
for t[i] in root.titles {
    Rectangle {
        width: 280; height: 36
        color: i == root.track ? "#f0f2ff" : "#ffffff"
        // A tappable row is a Button to a screen reader (ItemDelegate is one
        // too): a ListItem is not offered a double tap.
        Accessible.role: Accessible.Button
        Accessible.name: dTr("%1, by %2").arg(t).arg(root.artists[i])
        Accessible.description: i == root.track ? dTr("Track %1 of %2, now playing").arg(i + 1).arg(root.titles.length)
                                                : dTr("Track %1 of %2").arg(i + 1).arg(root.titles.length)
        Text { ...; text: t }
        MouseArea { anchors.fill: parent; onClicked: { root.track = i; root.playing = true } }
    }
}
```

**A value with buttons beside it**, so it can be changed one step at a time
without sight:

```dil fragment
function setVolume(v: real) { volume = Math.max(0, Math.min(1, v)) }

Row {
    spacing: 6
    Rectangle {
        width: 28; height: 28; radius: 14
        Accessible.role: Accessible.Button
        Accessible.name: dTr("Quieter")
        Text { anchors.centerIn: parent; text: "-"; Accessible.ignored: true }
        MouseArea { anchors.fill: parent; onClicked: { root.setVolume(root.volume - 0.1) } }
    }
    Rectangle { id: volumeBar; ...  Accessible.role: Accessible.Slider; Accessible.name: dTr("Volume") ... }
    Rectangle {
        ...
        Accessible.name: dTr("Louder")
        MouseArea { anchors.fill: parent; onClicked: { root.setVolume(root.volume + 0.1) } }
    }
}
```

The same goes for anything whose only input is a gesture — a drag, a swipe, a
pinch, a long press: give it a second way in that is a plain button (or a
menu item). That second way is also what a switch-access user and a keyboard
user will use.

**Headings** let a screen-reader user jump between sections (TalkBack's
"headings" reading control, VoiceOver's rotor):

```dil
Text {
    text: dTr("Up next")
    font.bold: true
    Accessible.role: Accessible.Header
    Accessible.name: text
}
```

<br clear="right">

The tree now:

```
0 StaticText 28.5 260.9 80.2 29.0 Blue in Green, by Miles Davis
0 Button 28.5 301.9 28.0 28.0 Previous track
0 Button 62.5 301.9 28.0 28.0 Play
0 Button 96.5 301.9 28.0 28.0 Next track
0 CheckBox 130.5 301.9 28.0 28.0 Favourite
0 Button 28.5 341.9 28.0 28.0 Quieter
0 Slider 62.5 352.9 140.0 6.0 Volume
0 Button 208.5 341.9 28.0 28.0 Louder
0 Header 28.5 381.9 41.0 13.0 Up next
0 Button 28.5 406.9 280.0 36.0 Blue in Green, by Miles Davis
0 Button 28.5 454.9 280.0 36.0 So What, by Miles Davis
0 Button 28.5 502.9 280.0 36.0 Flamenco Sketches, by Miles Davis
```

### Reading order

The tree is built **in child order**: each element's children in the order the
layout holds them, depth first — the same order the Tab key follows. It is *not*
sorted by position on the screen. So:

- write a screen in the order it should be read — top to bottom, start to end;
- an element moved with `x`, `y`, anchors or `z` to somewhere else on screen is
  still read where it is *written*. A badge written last but anchored to the top
  corner is read last; move its declaration if it should be read first;
- in a right-to-left language the layout mirrors, but the child order — and so
  the reading order — stays the written one, which for a row of controls is
  what RTL readers expect (start first).

### Nesting

A node inside another node is its child in the tree (`--dump-a11y`'s depth
column, and the indentation in the preview's inspector). Platforms differ in
what they do with a parent that has a name *and* children with names: TalkBack
may read the parent as a group, VoiceOver steps into it. The simple rule that
works everywhere: **either the container speaks for its content (and the
content says nothing), or the content speaks for itself (and the container
writes no `Accessible.*`).** Step 3's title Column is the first kind; the
transport Row, which writes nothing, is the second.

---

## 7. What the shipped controls already do

Every control in `controls/common` that a person reads or acts on writes its
own `Accessible.*` (all styles share them). From the sources:

| control | role | name | description | state |
|---|---|---|---|---|
| `Button`, `ToolButton`, `AbstractButton` | `Button`, or `CheckBox` when `checkable` | `text` | | `checkable`, `checked` |
| `CheckBox`, `CheckDelegate` | `CheckBox` | `text` | "Partially checked" (translated) while `checkState` is `Dil.PartiallyChecked` | checked |
| `RadioButton` | `RadioButton` | `text` | | checked |
| `Switch` | `Switch` | `text` | | checked |
| `TabButton` | `Button` | `text` | | checkable, checked |
| `ItemDelegate` | `Button` | `text` | | `checkable`, `checked` |
| `SwipeDelegate` | `Button` (one node: the row drawn inside it is not read again) | `text` | | |
| `MenuItem` | `Button`, or `CheckBox` when `checkable` | `text` | | `checkable`, `checked` |
| `Label` | `StaticText` | `text` | | |
| `ToolTip` | `StaticText` | `text` | | |
| `TextField` | `EditableText` | `placeholderText`; "Password" (translated) for a masked field with none | the text (empty with a password `echoMode`); "Read only" before it while `readOnly` | |
| `TextArea` | `EditableText` | `placeholderText` | the text; "Read only" before it while `readOnly` | |
| `ComboBox` | `ComboBox`; the rows of its open list are `MenuItem`s | `placeholderText`, or `currentText` with none | `currentText`; "Invalid entry" before it while `invalid` | a row: checkable, checked on the current one |
| `Slider` | `Slider` | *(none)* | the value | |
| `RangeSlider` | two `Slider`s, one a handle, adjusted each on its own | "Range start", "Range end" (translated) | each handle's value | |
| `Dial` | `Slider` | *(none)* | the value | |
| `SpinBox` | `Slider` | *(none)* | `displayText`; its −/+ buttons are named "Decrease" and "Increase" (translated) | |
| `Tumbler` | `Slider` (adjust: the next or previous item) | *(none)* | `currentText` | |
| `TimePicker` | `Slider` (adjust: the hour or minute the dial shows), with Hour/Minute sliders and AM/PM radio buttons | | the time | |
| `ProgressBar` | `ProgressBar` | *(none)* | the position as a percentage, "42%" (empty when indeterminate) | |
| `LoadingIndicator` | `ProgressBar` | "Loading" (translated); not in the tree while stopped | | |
| `BusyIndicator` | `ProgressBar` | "Loading" (translated); not in the tree while stopped | | |
| `PageIndicator` | `StaticText` | *(none)* | "2 / 5" | |
| `ColorDialog` | a `Dialog` named by its `title`, or "Select color"; its pickers are Sliders named "Hue", "Alpha", and in the square "Saturation" and "Lightness" (one slider each); the typed fields are named for what they hold ("Hex", "Red", "Hue", "Alpha"…) | | | |
| `DatePickerDialog`, `DateRangePickerDialog`, `TimePickerDialog` | `Dialog` | `title` ("Select date", "Select dates", "Select time") | | |
| `DatePicker` | each day a `Button` | the date in full ("Friday, September 11, 2026") | | checkable, checked on the day picked |
| `TimeSpinner` | Hour, Minute and Second `Slider`s, and a `Button` "AM or PM" | | the button's: "AM" or "PM", whichever is set | |
| `BottomSheet` | its handle a `Button`, read before the sheet's content | "Sheet handle" (translated) | | |
| `PianoKeyboard` | each key a `Button` | the note ("C4", "C#4") | "Pressed" while the key is | |

So with controls, what is left to the screen is:

- **a name for every icon-only button.** `ToolButton { icon.source: "..." }` has
  no `text`, so no name; `rdilc --lint` reports it (`a11y-no-name`). Give it one:
  `Accessible.name: dTr("Next track")`.
- **a name for value controls.** A `Slider` says "60" but not *what* is 60.
  Write `Accessible.name: dTr("Volume")` on it.
- **a label for a field.** A `TextField` uses its `placeholderText` as its name,
  which disappears visually as soon as the person types. Keep the placeholder
  meaningful, or set `Accessible.name` to the label you show beside it.
- **grouping and wording**, which no control can guess.

Writing `Accessible.*` on an instance overrides the control's own value for
that one property and leaves the rest to the control, its role included
(since 2026-10-19; see [Known gaps](#15-known-gaps) for the old behaviour).

---

## 8. Step 4 — the keyboard

<img src="images/accessibility/step4-keys.png" width="300" align="right" alt="Step 4: a focus ring on the Next track button after Tab, Tab, Tab, Right">

A keyboard is how many people use a computer, and some use a phone: with a
Bluetooth keyboard, a switch device (which presents itself as keys), or a
Chromebook. rdil's focus model is the usual desktop one (reference:
[Keyboard and focus](REFERENCE.md#keyboard-and-focus)):

- one item has **active focus**; a key goes to it, then to each item holding it,
  until a handler accepts it;
- `activeFocusOnTab: true` puts an element in the **tab chain**, which is tree
  order — the same order as the accessibility tree. Tab and Shift+Tab move along
  it, skipping what is hidden or disabled, and wrap round;
- `focus: true` asks for focus inside the nearest `FocusScope`;
  `forceActiveFocus()` takes it outright;
- `activeFocus` is true on the focused item (and each FocusScope it was found
  through) — the thing to draw a focus ring from.

The shipped controls do all of it: buttons, check boxes, switches, sliders,
combo boxes and fields are in the tab chain, draw a focus ring (Material: a 3 dp
ring in `secondary`), press on Space (held down while Space is, clicking on the
release — Return is not a click for a plain Button), and
step on the arrow keys.
Their `visualFocus` property is the focus state their artwork draws from.

A hand-drawn control has to do it itself, and that is the moment to stop
copying four Rectangles and make a component. Step 4 introduces two:

```dil
// player_button.dil
PlayerButton : Item {
    id: pb

    property string iconSource: ""
    property string label: ""            // what a screen reader says
    property bool   checkable: false
    property bool   checked: false

    property real   visualSize: 28       // the circle you see
    property real   targetSize: visualSize   // the square a tap lands in

    property color  fill: "#eeeeee"
    property color  ink: "#000000"
    property color  ring: "#1a56db"

    signal activated()

    width: targetSize
    height: targetSize

    activeFocusOnTab: true
    Accessible.role: pb.checkable ? "CheckBox" : "Button"
    Accessible.name: pb.label
    Accessible.checkable: pb.checkable
    Accessible.checked: pb.checked

    Keys.onSpacePressed:  { pb.activated() }
    Keys.onReturnPressed: { pb.activated() }
    Keys.onEnterPressed:  { pb.activated() }

    // The keyboard focus ring: outside the circle, so it never hides the icon.
    Rectangle {
        anchors.centerIn: parent
        width: pb.visualSize + 8
        height: pb.visualSize + 8
        radius: width / 2
        color: "#00000000"
        border.width: 2
        border.color: pb.ring
        visible: pb.activeFocus
    }

    Rectangle {
        anchors.centerIn: parent
        width: pb.visualSize
        height: pb.visualSize
        radius: width / 2
        color: area.pressed ? Dil.darker(pb.fill, 1.15) : pb.fill
        Image {
            anchors.centerIn: parent
            width: pb.visualSize * 0.64
            height: pb.visualSize * 0.64
            source: pb.iconSource
            tint: pb.ink
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        onClicked: { pb.activated() }
    }
}
```

> **Why `pb` and not `button`?** Inside a MouseArea's handler, `button` is the
> mouse button that was pressed (`Dil.LeftButton`), and it hides an id of that
> name: `onClicked: { button.activated() }` fails with *a number has no function
> 'activated'*. The same goes for `x` and `y`.

The volume bar becomes `VolumeBar` ([`volume_bar.dil`](../samples/a11yguide/volume_bar.dil)):
a Slider to a screen reader, in the tab chain with a ring, stepping on the arrow
keys and jumping on Home and End. Home and End have no `Keys.onHomePressed` (the usual
has none either), so `Keys.onPressed` hears them:

```dil fragment
Keys.onLeftPressed:  { bar.ask(bar.value - bar.step) }
Keys.onRightPressed: { bar.ask(bar.value + bar.step) }
Keys.onDownPressed:  { bar.ask(bar.value - bar.step) }
Keys.onUpPressed:    { bar.ask(bar.value + bar.step) }
Keys.onPressed: {
    if (key == Dil.Key_Home) { bar.ask(0); accepted = true }
    else if (key == Dil.Key_End) { bar.ask(1); accepted = true }
}
```

The bar does not change the value itself; it says what was asked
(`signal moved(real level)`), and the screen, which owns the value, writes it:
`VolumeBar { value: root.volume; onMoved: { root.volume = level } }`. That keeps
one owner for the state, which matters more as the screen grows.

<br clear="right">

### One Tab stop for a group

Four buttons in a row are four Tab presses to get past. A toolbar-like group
should be **one** stop, with the arrow keys moving inside it. A `FocusScope`
remembers which of its children had focus; `KeyNavigation` moves between them:

```dil fragment
FocusScope {
    id: transport
    width: row.width
    height: row.height
    activeFocusOnTab: true                 // the scope is the Tab stop

    Row {
        id: row
        PlayerButton {
            id: prevButton
            activeFocusOnTab: false        // not separately
            KeyNavigation.right: playButton
            ...
        }
        PlayerButton {
            id: playButton
            focus: true                    // the scope's first choice
            activeFocusOnTab: false
            KeyNavigation.left: prevButton
            KeyNavigation.right: nextButton
            ...
        }
        // next and favourite likewise
    }
}
```

Tab lands on the scope, active focus goes on down to `playButton`, Left/Right
move along the row, and the next Tab leaves the row. `KeyNavigation` mirrors in
a right-to-left layout. It names elements by id, so it cannot
reach between copies of a repeated block — the queue rows below each take a Tab
stop instead.

The rows take Return and Space:

```dil fragment
Rectangle {
    ...
    border.width: activeFocus ? 2 : 0      // the ring
    border.color: "#1a56db"
    activeFocusOnTab: true
    Keys.onReturnPressed: { root.track = i; root.playing = true }
    Keys.onSpacePressed:  { root.track = i; root.playing = true }
}
```

### Shortcuts

A `Shortcut` works wherever focus is, and is heard before any item hears the key:

```dil fragment
Shortcut { sequence: "Ctrl+P";     onActivated: { root.playing = !root.playing } }
Shortcut { sequence: "Ctrl+Left";  onActivated: { root.previous() } }
Shortcut { sequence: "Ctrl+Right"; onActivated: { root.next() } }
Shortcut { sequence: "Ctrl+D";     onActivated: { root.favourite = !root.favourite } }
```

- Do not bind a bare letter or Space as a Shortcut: it would be taken from every
  text field. Use a modifier, or `Keys.priority: Keys.AfterItem` and
  `Keys.onShortcutOverride` where a field must win.
- A `Shortcut` answers to **its own `enabled` only**, not to whether the page
  holding it is on screen. A page of a `StackLayout` or `SwipeView` that is not
  showing still hears its Shortcuts. Either create the page only while it is
  shown (an `if` block, as `samples/a11yguide`'s root does), or write
  `enabled: <this page is the current one>`.
- `StandardKey.*` (`StandardKey.Save`, `StandardKey.Find`...) gives the
  platform's usual combination.

The preview's keyboard is the phone's, so all of this can be checked without a
device — and scripted. This is how the picture above was made, and how the
sample was checked:

```powershell
# Tab x3 (toolbar prev, toolbar next, the transport row), then Right: the ring is on "Next track"
.\tools\preview.ps1 -App samples\a11yguide --set step=4 --key Tab --key Tab --key Tab --key Right --frames 60 --shot keys.bmp

# Ctrl+Right moves to "So What"; Tab x3 + Space presses Play: the tree says "Pause"
.\tools\preview.ps1 -App samples\a11yguide --set step=4 --key Ctrl+Right --key Tab --key Tab --key Tab --key Space --frames 60 --shot k.bmp --dump-a11y k.txt
```

### Keyboard focus is not screen-reader focus

A screen reader keeps its **own** focus (TalkBack's green rectangle, VoiceOver's
cursor), which moves by swiping and does not move the keyboard focus. Nothing
in rdil ties them together, and nothing should: write `Accessible.*` for the
screen reader and the tab chain for the keyboard, and both work. The node's
`focused` flag tells a screen reader which element has keyboard focus.

On Android, hardware keys reach rdil through the same path (`Keys.onBackPressed`,
`Keys.onVolumeUpPressed`...). A handler that accepts Back keeps the app open;
leave Back unaccepted unless the screen has something to close, so TalkBack's
and the system's Back keep working.

---

## 9. Step 5 — text size and touch targets

<p>
<img src="images/accessibility/step1-font16.png" width="260" alt="Step 1 at font scale 1.6: only the toolbar grew">
<img src="images/accessibility/step5-font16.png" width="260" alt="Step 5 at font scale 1.6: the text grew and wrapped">
</p>

*Both at the phone's font size ×1.6 (`--font-scale 1.6`): step 1 on the left —
only the toolbar, which uses controls, followed the setting — and step 5 on the
right.*

### Text that follows the setting: `sp`

A size written in **`sp`** follows the system's font-size setting, as Android's
`sp` does: `16sp` is 16 dp times `Screen.fontScale`. A size written as a bare
number is dp and does not.

```dil
Text { text: "Follows the setting"; font.pixelSize: 16sp }
Text { text: "Does not";            font.pixelSize: 16 }
```

The controls' `Theme` writes every type size in sp (`property real fontSize:
textSize(16sp)`), so `Label`, `Button` and friends follow it already; text you
size yourself must say sp. `rdilc --lint`'s `font-size-dp` rule finds every dp
font size. Step 5 keeps the type scale in one place:

```dil
readonly property real titleSize: 18sp
readonly property real bodySize:  14sp
readonly property real smallSize: 13sp
```

What drives `Screen.fontScale`:

| platform | source |
|---|---|
| Android | Settings → Display → Font size (`Configuration.fontScale`, live — keep `fontScale` in the activity's `configChanges`) |
| Windows | Settings → Accessibility → Text size (`TextScaleFactor`, 100–225 %) |
| iOS | Dynamic Type: 0.82–1.35, and up to 2.0 with the accessibility sizes |
| the preview | `--font-scale <f>` |

An app can add its own text-size setting on top with Rust:
`rdil_ui::screen::set_app_font_scale(cx, 1.2)` multiplies the system's (0.5–3 kept), so
`Screen.fontScale` and every sp size follow it in the next frame.

### Layouts that grow with their text

Bigger text needs room. A screen survives large text when:

- **nothing that holds text has a fixed height.** Let it be as tall as its
  text, with a minimum:
  ```dil fragment
  Rectangle {
      width: fill
      height: Math.max(root.target, rowText.implicitHeight + 16)   // never under 48 dp
      Text {
          id: rowText
          anchors.left: parent.left; anchors.right: parent.right
          anchors.leftMargin: 12; anchors.rightMargin: 12
          anchors.verticalCenter: parent.verticalCenter
          text: t
          font.pixelSize: root.bodySize
          wrapMode: Text.Wrap
      }
  }
  ```
- **text wraps rather than running off or being cut.** `wrapMode: Text.Wrap`
  with a width; prefer wrapping to `elide` for anything a person must read in
  full. (When you do elide, the accessible name should still be the full text.)
- **the page scrolls.** At ×2 text, a screen that fitted no longer does. Step 5
  puts its content in a `ScrollView`:
  ```dil fragment
  ScrollView {
      width: fill
      height: fill
      VerticalLayout { width: fill; padding: 16; spacing: 12; ... }
  }
  ```
- **dp layout, sp text.** Keep margins, icons and targets in dp: when only the
  text grows, the screen keeps its shape. That is what `sp` is for.

`Screen.fontScale` can be read in a binding too, for the rare layout that must
change shape — a row of four buttons that becomes two rows above ×1.5, say.

### Touch targets

48 × 48 dp is the minimum for anything a finger taps (Android, Material; Apple
asks for 44 pt). The control styles keep to it — `Theme.touchTarget` is 48 —
and a Fluent or desktop-compact build that draws 32 dp controls is meant for a
mouse.

A target can be bigger than what it draws. `PlayerButton` already separated the
two; step 5 just sets the target:

```dil fragment
readonly property real target: 48

PlayerButton {
    targetSize: root.target        // the tap lands anywhere in 48 x 48 dp
    // visualSize stays 28: the circle you see
    ...
}
```

and the volume bar is 48 dp tall around its 6 dp line. The accessible node's
box is the element's box, so the screen reader's highlight is the target too:

```
0 Button 28.5 306.9 48.0 48.0 Previous track
0 Button 76.5 306.9 48.0 48.0 Play
0 Button 124.5 306.9 48.0 48.0 Next track
0 CheckBox 172.5 306.9 48.0 48.0 Favourite
0 Slider 28.5 366.9 200.0 48.0 Volume
```

Targets next to each other need no gap between them if each is 48 dp; what is
drawn inside can have one. A target smaller than 48 dp should at least be 48 dp
apart from the next.

---

## 10. Step 6 — colour, contrast, dark mode and motion

<p>
<img src="images/accessibility/step6.png" width="260" alt="Step 6 in light mode">
<img src="images/accessibility/step6-dark.png" width="260" alt="Step 6 in dark mode (--dark)">
</p>

### Contrast

WCAG 2's minimums: **4.5:1** for normal text, **3:1** for large text (18 pt, or
14 pt bold) and for icons and the parts of a control a person needs to see.
The step-1 colours against those, and the Material theme's roles that replace
them (DIL's `tools/docs-guides/accessibility/contrast.py` computes them):

| pair | ratio | |
|---|---|---|
| step 1 artist `#b0b0b0` on white | 2.17:1 | fails |
| step 1 favourite star off `#c8c8c8` on `#eeeeee` | 1.44:1 | fails |
| step 1 favourite star on `#e0b000` on `#eeeeee` | 1.74:1 | fails |
| step 1 white play icon on `#5b6ee1` | 4.41:1 | passes for an icon |
| Material light `onSurface` on `surface` | 16.23:1 | |
| Material light `onSurfaceVariant` on `surface` | 8.88:1 | |
| Material dark `onSurface` on `surface` | 14.35:1 | |
| Material dark `onSurfaceVariant` on `surface` | 10.91:1 | |
| Material light `onPrimary` on `primary` | 6.44:1 | |
| Material light `outline` on `surface` | 4.33:1 | for borders and dividers, not text |

The rule of thumb: **draw text and icons with an `on…` role on the surface role
it names** — `onSurface` / `onSurfaceVariant` on `surface`, `onPrimary` on
`primary`, `onSecondaryContainer` on `secondaryContainer` — and let the style
keep them readable in light and in dark. Step 6 has no colour literal left:

```dil fragment
Rectangle { anchors.fill: parent; color: Theme.surface }

Text { text: root.titles[root.track];  color: Theme.onSurface }
Text { text: root.artists[root.track]; color: Theme.onSurfaceVariant }

PlayerButton {
    fill: Theme.primary
    ink: Theme.onPrimary
    ring: Theme.primary
    ...
}
```

(The Theme's role names are the same in every style, so this screen builds and
reads well under material, materialyou, fluent, cupertino, material2 and simple.)

### Dark mode

`Screen.darkMode` is the system's setting. The controls draw from `Theme.dark`;
`Theme.followSystemDark: true` makes the `ApplicationWindow` keep the two in
step while the app runs (Fluent starts out following; the other styles do not).
The sample sets it once at the root:

```dil
Component.onCompleted: { Theme.followSystemDark = true }
```

and step 6 adds a switch so a person can override it — built from the shipped
`Switch`, which is already a named switch to every screen reader:

```dil
Switch {
    text: dTr("Dark theme")
    checked: Theme.dark
    onToggled: { Theme.dark = checked }
}
```

`--dark` in the preview turns `Screen.darkMode` on; the right-hand picture above
is `--dark --set step=6`.

### Never by colour alone

A state shown only by colour is lost on a person who cannot tell the colours
apart, on a grey-scale display, and to a screen reader. Show it a second way:

- **shape:** the favourite star is an outline when off and **filled** when on
  (`star.svg` / `star_filled.svg`), not grey and yellow;
- **words:** the playing row says "Playing", with a play icon, besides being
  tinted;
- **the tree:** the checked state is `Accessible.checked`, the playing row says
  "now playing" in its description.

```dil fragment
PlayerButton {
    iconSource: root.favourite ? "icons/star_filled.svg" : "icons/star.svg"
    ink: root.favourite ? Theme.primary : Theme.onSurface
    label: dTr("Favourite")
    checkable: true
    checked: root.favourite
    ...
}

Row {
    Image { source: "icons/play.svg"; tint: Theme.onSecondaryContainer; visible: i == root.track }
    Text  { text: t; color: i == root.track ? Theme.onSecondaryContainer : Theme.onSurface }
    Text  { text: dTr("Playing"); font.bold: true; visible: i == root.track }
}
```

Disabled controls are the one accepted exception to the contrast rule (WCAG
exempts them), and the styles draw them faded; still say *why* something is
disabled somewhere a person can read it.

### Motion

Animation helps many people follow what changed, and makes some people ill
(vestibular disorders), distracts others, and costs battery. Every animation
should be optional, and none should be the only way information is shown.

`Screen.reduceMotion` is the system's own setting (since 2027-01-01): Windows'
"Animation effects" off, Android's "Remove animations" (the animator duration
scale at 0), reduce motion on macOS, GNOME's `enable-animations` off.
The controls follow it by themselves: `Theme.followSystemMotion` is true in
every style, and the root `ApplicationWindow` turns `Theme.reduceMotion` on
when the system says so and keeps the two in step at every change (on
macOS the setting is read with the rest of the system's look: a change shows
when the app next reads that). A screen's own animations read
`Screen.reduceMotion`, an app setting, or both. A `Behavior` has an `enabled`:

```dil fragment
persist property bool reduceMotion: false      // kept across runs

Rectangle {
    color: Theme.primary
    scale: root.playing ? 1.0 : 0.92
    Behavior on scale {
        enabled: !root.reduceMotion            // off: the change is instant
        NumberAnimation { duration: 300; easing.type: Easing.OutCubic }
    }
}

Switch {
    text: dTr("Reduce motion")
    checked: root.reduceMotion
    onToggled: { root.reduceMotion = checked }
}
```

`samples/calculator` goes further, with one `lively` property every effect
reads (`readonly property bool lively: !reduceMotion`). Things worth turning
off with it: anything that moves by itself, parallax, large slides and zooms,
springs that overshoot, and anything that flashes (never more than three
flashes a second, setting or not).

---

## 11. Step 7 — the same screen from the controls

<img src="images/accessibility/step7.png" width="300" align="right" alt="Step 7: the player built from ToolButtons, a Slider, ItemDelegates">

Everything steps 2 to 6 did by hand, the shipped controls do. Step 7 is the
player rebuilt from `ToolButton`, `Slider`, `Button`, `ItemDelegate`, `Label`
and a `Dialog`. What the screen still writes is exactly what section 7 said:

```dil fragment
HorizontalLayout {
    spacing: 4
    ToolButton {
        icon.source: "icons/skip_prev.svg"
        Accessible.name: dTr("Previous track")          // icon only: name it
        onClicked: { root.previous() }
    }
    ToolButton {
        icon.source: root.playing ? "icons/pause.svg" : "icons/play.svg"
        highlighted: true
        Accessible.name: root.playing ? dTr("Pause") : dTr("Play")
        onClicked: { root.playing = !root.playing }
    }
    ToolButton { icon.source: "icons/skip_next.svg"; Accessible.name: dTr("Next track"); onClicked: { root.next() } }
    ToolButton {
        icon.source: root.favourite ? "icons/star_filled.svg" : "icons/star.svg"
        checkable: true                                  // -> a CheckBox, with its state
        checked: root.favourite
        Accessible.name: dTr("Favourite")
        onToggled: { root.favourite = checked }
    }
}

Slider {
    width: fill
    from: 0; to: 100; stepSize: 5
    value: root.volume
    Accessible.role: Accessible.Slider                   // the Slider's own; restating it is harmless
    Accessible.name: dTr("Volume")                      // a slider says its value, not what it is
    onMoved: { root.volume = value }
}

for t[i] in root.titles {
    ItemDelegate {
        width: fill
        text: t
        highlighted: i == root.track
        Accessible.role: Accessible.Button               // a row you activate, read as a button
        Accessible.name: dTr("%1, by %2").arg(t).arg(root.artists[i])
        Accessible.description: ...
        onClicked: { root.track = i; root.playing = true }
    }
}
```

What it did *not* have to write: a role, a focus ring, Space/Return handling,
arrow keys on the slider, 48 dp targets, sp text, Theme colours, dark mode, or a
checked state. The tree:

```
0 StaticText 28.5 260.9 401.8 44.2 Blue in Green, by Miles Davis
0 Button 28.5 317.1 42.0 38.0 Previous track
0 Button 74.5 317.1 42.0 38.0 Play
0 Button 120.5 317.1 42.0 38.0 Next track
0 CheckBox 166.5 317.1 42.0 38.0 Favourite
0 Slider 28.5 367.1 401.8 48.0 Volume
0 Button 28.5 427.1 401.8 40.0 Sleep timer: off
0 Header 28.5 479.1 401.8 16.4 Up next
0 Button 28.5 507.5 401.8 48.0 Blue in Green, by Miles Davis
0 Button 28.5 567.5 401.8 48.0 So What, by Miles Davis
0 Button 28.5 627.5 401.8 48.0 Flamenco Sketches, by Miles Davis
```

**The lesson of the whole guide is this step:** use the controls, and write
`Accessible.*` only for what they cannot know. Draw by hand when you must, and
then do everything steps 2 to 6 did.

<br clear="right">

---

## 12. Popups, dialogs, menus and drawers

What is open over the page — a `Popup`, `Menu`, `Drawer`, `Dialog`, `ToolTip`,
a `ComboBox`'s list — is drawn through the overlay (`rdil_ui::popup::overlay`) rather than by the element
that wrote it, but the accessibility tree reaches it anyway. The rules
(`rdil_ui::a11y::tree()`):

- each open layer is read **after the page, topmost last**, its items as roots
  of their own;
- while a **modal** one is up (a `Dialog`, a `Popup { modal: true }`, a modal
  Drawer) the page and every layer under it are **left out**, so swiping cannot
  wander behind the dialog;
- a non-modal one (a `ToolTip`, a non-modal Drawer) is simply added after the page;
- when a pane opens, **accessibility focus moves to its first element** and the
  pane is announced (TalkBack: a window-state event with the first item's name;
  VoiceOver: "screen changed"; Narrator: a focus change); when it closes, focus
  **goes back to the control that opened it**;
- a Menu's `MenuItem`s read as buttons, or as check boxes when `checkable`; a
  `ToolTip` as its text.

Step 7's sleep-timer `Dialog` shows it. While it is open, the whole tree is the
dialog:

```dil fragment
Dialog {
    id: sleep
    title: dTr("Sleep timer")
    modal: true
    standardButtons: Dialog.Ok | Dialog.Cancel
    property int choice: root.sleepMinutes
    onAccepted: { root.sleepMinutes = choice }

    VerticalLayout {
        RadioButton { text: dTr("Off");        checked: sleep.choice == 0;  onClicked: { sleep.choice = 0 } }
        RadioButton { text: dTr("15 minutes"); checked: sleep.choice == 15; onClicked: { sleep.choice = 15 } }
        RadioButton { text: dTr("30 minutes"); checked: sleep.choice == 30; onClicked: { sleep.choice = 30 } }
        RadioButton { text: dTr("1 hour");     checked: sleep.choice == 60; onClicked: { sleep.choice = 60 } }
    }
}
```

The tree while it is open (from the test in section 13) — the page is gone, and
the title comes first, which is what is announced:

```
StaticText:Sleep timer | RadioButton:Off | RadioButton:15 minutes | RadioButton:30 minutes | RadioButton:1 hour | Button:Cancel | Button:OK
```

What to do yourself:

- **Use a modal pane for anything that needs an answer.** A hand-made overlay
  (a Rectangle shown over the page with `visible: open`) is *not* a layer: the
  screen reader can still swipe to everything behind it. Use `Popup { modal:
  true }` instead.
- **Give the pane a first element that says what it is** — a Dialog's `title`
  is one; for a Popup, put a heading first — because that is what is announced.
- **Back and Escape close** a Dialog, Popup and Drawer (they reject a Dialog),
  which is what a screen-reader user expects; do not take that away with a
  `closePolicy` unless the pane really must be answered.
- **Toasts.** rdil's drawn toasts are said as they come, where the screen
  reader's focus is: `Toast.show()`'s by the runtime, a `ToastManager`'s because
  its bubble is an `Accessible.AlertMessage` (TalkBack's
  announceForAccessibility, VoiceOver's announcement, Narrator's UIA
  notification). Any element of an app's can be one: a node with
  `Accessible.role: Accessible.AlertMessage` is said when it appears and again
  whenever its `Accessible.name` changes. `SystemToast.show()` is
  `android.widget.Toast` itself, read as Android's own are. Still, do not put
  anything the person must know only in a toast.

---

## 13. Testing and debugging accessibility

### The linter

`rdilc --lint` (and `lint = true`, and an editor using `rdilc --lsp`) has
two accessibility rules on by default:

| rule | finds |
|---|---|
| `a11y-no-name` | a `Button` with no text and no `Accessible.name`; a `Slider`, `Dial`, `Tumbler` or `SpinBox` with no `Accessible.name` (it says its value, not what the value is of); a `MouseArea` or `TapHandler` that taps in an element no screen reader can name |
| `font-size-dp` | a font size in dp, which ignores the text-size setting |

and `i18n-untranslated` (off by default) for text not passed through `dTr`. A
`.dillint` file sets levels — making them errors in a project that has been
cleaned up keeps it clean:

```json
{ "rules": { "a11y-no-name": "error", "font-size-dp": "error" } }
```

and `// dil-lint: disable-next-line a11y-no-name` silences one place (a
decorative tap target, say, that has a named twin elsewhere).

### The preview

- **The inspector's accessibility list** (the side panel, "accessibility (N)")
  shows the tree for the screen as it is now, indented, with each node's role,
  name and state — the same `rdil_ui::a11y::tree()` a phone's TalkBack reads, and
  updated as you tap and type.
- **`--dump-a11y <file>`**, with `--shot`, writes it to a file: one line a node,
  depth, role, box in dp, name. Diff two of them to see what a change did to the
  tree; `--set`, `--tap`, `--key` and `--swipe` put the screen in the state you
  want first.
- **`--font-scale <f>`** and **`--dark`** set the two platform facts most often
  broken; `--zoom` lets you look at a phone-sized screen at full size.
- **`--key`** drives the keyboard: `Tab`, `Shift+Tab`, `Right`, `Space`,
  `Ctrl+S`...

```powershell
.\tools\preview.ps1 -App samples\a11yguide -NoBuild --font-scale 2 --dark --set step=6 --shot big-dark.bmp --dump-a11y big-dark.txt
```

### `rdil-test`

A `Screen<T>` test drives a screen headless, and its selectors find elements as
a screen reader does:

| selector | finds |
|---|---|
| `role:Button` | elements whose `Accessible.role` is Button |
| `name:'Play'` | elements whose `Accessible.name` is exactly "Play" |
| `text:'Up next'` | a Text showing exactly that |
| `#id` | the element with that id |

Tapping by name is a test that fails when the name goes missing — a cheap way to
keep a screen accessible. And `rdil_ui::a11y::tree(..)` returns the very nodes
the platform bridges get, so a test can check reading order, names, states and
what is clickable.
[`samples/a11yguide/tests/a11yguide_test.rs`](../samples/a11yguide/tests/a11yguide_test.rs)
tests the sample this way (`cargo test --manifest-path samples/a11yguide/tests/Cargo.toml`
builds and runs it):

```rust
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_ui::a11y::{self, Node, Role};
use rdil_ui::generated::NoUp;
use rdil_ui::popup::overlay::a11y_layers;

fn tree<T: rdil_ui::Component>(s: &mut Screen<T>) -> Vec<Node> {
    let root = s.root();
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    a11y::tree(&cx.tree, root, &layers)
}

fn find<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Node> {
    nodes.iter().find(|n| n.name == name)
}

fn screen<T: rdil_ui::Component>(height: f32) -> Screen<T> {
    Screen::with(ScreenOptions { width: 400.0, height, ..ScreenOptions::default() })
}

// Step 1 is drawn by hand: a screen reader finds nothing at all.
rdil_test!(A11yGuide, step1_has_no_tree, {
    let mut s: Screen<step1_bare::Step1Bare> = screen(800.0);
    s.settle(2000);
    compare!(tree(&mut s).len(), 0);
});

// The selectors find what a screen reader would: by name.
rdil_test!(A11yGuide, step3_tap_by_name, {
    let mut s: Screen<step3_grouped::Step3Grouped> = screen(800.0);
    s.settle(2000);
    s.tap("name:'Play'");
    s.settle(2000);
    verify!(s.playing());
    verify!(find(&tree(&mut s), "Pause").is_some()); // the name follows the action

    s.tap("name:'Louder'");
    s.settle(2000);
    let nodes = tree(&mut s);
    let Some(volume) = find(&nodes, "Volume") else { return verify!(false) };
    compare!(volume.description.as_str(), "70%");
});

// Every Button can be clicked by a screen reader.
rdil_test!(A11yGuide, step3_buttons_are_clickable, {
    let mut s: Screen<step3_grouped::Step3Grouped> = screen(800.0);
    s.settle(2000);
    for n in tree(&mut s) {
        if n.role == Role::Button {
            verify2!(n.clickable, n.name);
        }
    }
});

// A modal Dialog hides the page while it is up.
rdil_test!(A11yGuide, step7_dialog_is_modal, {
    let mut s: Screen<step7_controls::Step7Controls> = screen(900.0);
    s.settle(2000);
    s.call_with(|k, cx, c| k.fn_open_sleep(cx, c, &mut NoUp));
    s.settle(2000);
    let open = tree(&mut s);
    verify!(find(&open, "Play").is_none()); // the page is out of reach
    verify!(find(&open, "30 minutes").is_some());
    verify!(find(&open, "OK").is_some());
});

rdil_test_main!();
```

Two things to know when writing such tests:

- compile the test **with accessibility**: `accessibility: true` in its `build.rs`, or
  `--accessibility` when calling rdilc by hand — without it the tree is empty and
  `role:`/`name:` find nothing; and `hooks: true`, for `call_with`;
- open a popup through `s.call_with(|k, cx, c| k.fn_open...(cx, c, &mut NoUp))`, which
  runs the function in a real frame.

`A11yTree::rebuild(tree, root, layers)` also reports which pane opened or
closed and where accessibility focus belongs (`Change::opened`, `closed`,
`focus`, `pane`) — `tests/controls/a11y_test.rs` tests the
focus-moves-into-a-pane-and-back behaviour with it.

### On Windows, through UI Automation

The Windows build is a real UI Automation provider, so Windows' own client can
inspect it without a screen reader. DIL's `tests/controls-a11y/uia-window-probe.ps1`,
`uia-list-windows.ps1` and `uia-invoke-count.ps1` (run with Windows PowerShell
5.1, `powershell.exe`, which has the managed UIA client) list an app's UIA tree,
its windows, and invoke elements through UIA alone. Accessibility Insights for
Windows and Narrator itself work on a rdil app the same way.

### On the phone

Nothing replaces listening. A short pass, with TalkBack on (Settings →
Accessibility → TalkBack, or hold both volume keys):

1. Swipe right through the whole screen. Is every control reached? In a sensible
   order? Is anything read twice, or anything decorative read at all?
2. Is every name what the control *does*? Is every toggle's state read?
3. Double-tap each control. Does it do what a tap does?
4. Open every popup, menu and dialog. Is it announced? Can you get behind a
   modal one? When it closes, are you back where you were?
5. Turn the font size to the largest and Display size up. Is anything cut off,
   overlapping, or unreachable?
6. Dark mode on. Is everything readable?
7. With a keyboard attached (or in the desktop build): Tab through everything,
   press everything.

---

## 14. Platform by platform

| platform | screen reader bridge | what it supports | verified |
|---|---|---|---|
| **Android** | `DilAccessView` (DIL's `dil/support/android/dil/DilAccessView.java`), an `AccessibilityNodeProvider` over the tree, carried in `libmain.so` | roles as widget class names, text (name), content description, checkable/checked, enabled, clickable, accessibility focus; click (a real tap at the node's centre); adjust on sliders (scroll forward/backward); pane open/close announcements; pushed only while a service is on | builds and loads; the TalkBack listening pass is **owed** |
| **Windows** | UI Automation provider (`crates/rdil-host-windows/src/uia.rs`) | control types, Name, HelpText, Invoke on clickable nodes, Toggle on check boxes and switches, SelectionItem on radio buttons, focus (a slider's moves the keyboard focus to it, for the arrows); every `Window` its own UIA root | UIA probes driven (DIL's `tests/controls-a11y/uia-*.ps1`); Narrator listening pass **owed** |
| **macOS** | NSAccessibility (`crates/rdil-host-macos/src/a11y.rs`) | roles, labels, help, frames, focus, check state, press; increment/decrement and value on sliders; switch subrole | compile and VoiceOver pass **owed** |
| **iOS** | DIL's UIAccessibility (`dil/support/ios/dil_a11y_uikit.mm`); rdil has no iOS host yet | roles to traits, labels, hints, frames, check state, activate, two-finger Z (Back), three-finger scroll; sliders adjustable (increment/decrement, their value); editors' values not in the tree yet | VoiceOver pass **owed** |
| **Linux** | AT-SPI2 on the desktop's accessibility bus (`crates/rdil-dbus/src/atspi.rs` for the objects, `crates/rdil-host-linux/src/a11y.rs` for the connection), over rdil's own D-Bus client: no libatspi, no ATK | roles, names, descriptions, states (enabled, focused, checked, selected), frames and the node at a point; `click` on clickable nodes, `increment` and `decrement` on sliders, the keyboard's focus; events for focus, checks, names, children that come and go, the window activated, and announcements (a toast). Walked only once something reads: the desktop says a screen reader runs, or a client has asked. The main window only; no Text or Value interface (an editor's text and a slider's number are not in the tree, as elsewhere); an Orca before 46 on X11 does not hear its own key commands inside the window | the objects' unit tests pass (`cargo test -p rdil-dbus --features atspi`) and the host type-checks for Linux; **not run on Linux yet** (2026-12-29): DIL's `tools/linux/atspi-smoke.py --exe` and the Orca listening pass are **owed** |
| **the preview** | its inspector reads `rdil_ui::a11y::tree()` directly | everything the tree carries | yes |

Text size: Android `Configuration.fontScale`, Windows' *Text size*, iOS Dynamic
Type all reach `Screen.fontScale`. Dark mode: all platforms reach
`Screen.darkMode`.

---

## 15. Known gaps

These were found while writing this guide (probes and dumps in
DIL's `tools/docs-guides/accessibility/`, in DIL's repository), or
are documented as not done. Each says what to do meanwhile.

### Hidden pages of a StackLayout were in the tree (fixed 2026-10-19)

Until 2026-10-19 DIL's `dil::a11y::tree()` read every page a `StackLayout` (or
`SwipeView`) held, the hidden ones with an empty box: a first version of the
sample, a `StackLayout` of the seven steps, read all seven players at once
(`stacklayout-hidden-pages-in-tree.txt`). The walk now asks the parent whether
it shows the child (a StackLayout shows only its current page), and leaves out
whatever a clipping parent cuts off whole -- a SwipeView's other pages, the
rows a list has scrolled away -- as Android leaves out views that are not
visible to the user. The probe is
DIL's `tests/guide-fixes/runtime/a11y/`. The sample still builds only the
step on screen, but for its Shortcuts' sake (see "Keyboard"), not the tree's.

### An instance's `Accessible.*` keeps the control's role (fixed 2026-10-19)

Writing an `Accessible.*` on an *instance* of a control used to give the
instance an `AccessibleAttached` of its own, which replaced the control's, so a
role the control writes as a constant -- `Slider`, `ItemDelegate`, `CheckBox`
and others -- was lost (`instance-drops-constant-role.txt` is the tree from
then). rdilc now writes the instance's values into the control's own attached
object: `Slider { Accessible.name: "Volume" }` is a slider named "Volume".
Restating the role, as step 7 does, is harmless and no longer needed.

### Click, focus and a slider's adjust only

The Android bridge offers `ACTION_CLICK`, accessibility focus and, on a
`Slider` node, `ACTION_SCROLL_FORWARD`/`BACKWARD` (since 2026-10-21: the
element's own keys step it, see section 1). Lists still have no scroll actions
(a TalkBack user cannot scroll a `ScrollView` or `ListView` with the
two-finger gesture; TalkBack's linear navigation still reaches nodes that are
off-screen, but does not bring them into view), and there is no
`ACTION_SET_PROGRESS`, no `ACTION_SET_TEXT` for fields, no long click. Windows
offers Invoke, Toggle and SelectionItem, but not RangeValue, Value or Scroll: a
slider is stepped with the arrow keys once Narrator is on it. A hand-made value
control is adjustable only if it is a `Slider` node that takes the arrow keys.
**Meanwhile:** give a hand-made value control step buttons (step 3), keep
important content near the top of a scrolling page, and offer a button for
anything done by long press.

### Sliders were clickable (fixed 2026-10-21)

Until 2026-10-21 a `Slider` node was clickable, and a screen reader's double
tap was a tap in its middle: a Slider jumped to half, a Dial to wherever its
centre pointed, the TimePicker's dial to 12. Slider nodes are now adjustable
and not clickable (probe: DIL's `tests/regress/controls-1021b/`).

### Smaller ones

- **Headings.** `Header` reaches Android as a TextView without
  `setHeading(true)`, so TalkBack's heading navigation will not find it; on
  Windows it is UIA's Header control type (a column header), not a heading
  level. Still worth writing: the preview, the tests and future bridges read it.
- **One kind of live region.** A change is said without moving focus
  ("Saved", "3 results") through an `Accessible.AlertMessage` node -- appearing,
  or its name changing -- and rdil's toasts are said that way. There is no
  `Accessible.announce()` call and no polite/assertive distinction: every
  announcement interrupts as an assertive one would.
- **No high-contrast property.** The macOS host reads
  `...IncreaseContrast` and the Linux host the portal's high-contrast flag —
  but neither reaches a property a `.dil` can bind to. (Reduce motion does,
  since 2027-01-01: `Screen.reduceMotion`, step 6.)
- **Description vs. name on Android.** See [Naming well](#naming-well): a node with
  both sets text *and* content description, which TalkBack may read as the
  description alone. To be confirmed in the TalkBack pass.
- **Value controls have no name of their own.** `Slider`, `RangeSlider`, `Dial`,
  `SpinBox`, `Tumbler`, `ProgressBar` describe their value but cannot know what
  it is the value *of*: name them. (Naming one keeps the control's role — fixed
  2026-10-19.)
- **`TextField`'s name is its placeholder**, which vanishes as the person types
  on screen; set `Accessible.name` to the visible label.
- **`--dump-a11y` boxes at `--zoom` other than 1** come out shifted (the x of
  every node moved by about 75 dp at `--zoom 0.5` here); the names, roles and
  order are right. Dump at the default zoom when the boxes matter.
- **No find-by-text** on Android (`findAccessibilityNodeInfosByText` returns
  nothing), so services that search the screen by text fall back to walking it.
- **Linux has no screen-reader bridge at all.**

---

## 16. A checklist

For every screen, before it ships:

**Build**
- [ ] The `accessibility` feature is on in `Cargo.toml`.
- [ ] `rdilc --lint` reports no `a11y-no-name` and no `font-size-dp` (or each is
      silenced on purpose).

**Screen reader**
- [ ] Every control a person can use is a node with a clickable role and a name
      that says what it does (icon-only buttons and value controls named).
- [ ] Toggles are `checkable` with `checked`; their name does not change.
- [ ] Decoration is `Accessible.ignored`; text a parent already says is too.
- [ ] Groups read as one node where they belong together.
- [ ] The tree is in reading order (`--dump-a11y`).
- [ ] Nothing depends on a gesture alone: values have step buttons, long presses
      have a button or menu item.
- [ ] Section titles are `Header`s.
- [ ] Modal questions use a modal `Dialog`/`Popup`, with a title.
- [ ] Nothing the person must know is only in a toast.
- [ ] Pages that are not showing hold no live Shortcuts (an `if` block, or `enabled:` bound to the page being current).

**Keyboard**
- [ ] Every control is reachable with Tab, in a sensible order, and shows a
      focus ring.
- [ ] Space activates (Return too, on your own controls if you like); arrows
      adjust; Escape/Back closes popups.
- [ ] Groups of related buttons are one Tab stop (`FocusScope` + `KeyNavigation`).
- [ ] Shortcuts use modifiers, and are off when their page is not showing.

**Text, targets, colour, motion**
- [ ] Every font size is in sp; nothing that holds text has a fixed height;
      the page scrolls at ×2 text.
- [ ] Every tap target is at least 48 × 48 dp.
- [ ] Text is ≥ 4.5:1 against its background (≥ 3:1 for large text and icons):
      colours come from the Theme's `on…` roles.
- [ ] It reads well in dark mode.
- [ ] No state is shown by colour alone.
- [ ] Motion can be turned off; nothing flashes.

**Tests**
- [ ] An `rdil-test` test taps the main controls by `name:` (and so fails if a name
      goes missing).
- [ ] A TalkBack (and, for desktop builds, Narrator) pass has been done on a
      real device.

---

*See also:* [`REFERENCE.md` — Accessible](REFERENCE.md#accessible),
[Keyboard and focus](REFERENCE.md#keyboard-and-focus),
[rdilc --lint](REFERENCE.md#rdilc---lint),
[Testing](REFERENCE.md#testing);
[`docs/controls/`](controls/) for each control's options.
