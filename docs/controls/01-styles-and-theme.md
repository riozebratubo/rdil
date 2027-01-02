# 1. Styles and the Theme

A rdil app is built in one **style** -- a complete look for every control --
and every control, and every screen that wants to match them, draws from that
style's **`Theme`**. This chapter is about choosing a style, reading and
changing the Theme, dark mode and brand colours, and writing screens that look
right whichever style they are built with.

## Choosing a style

The style is a word in the app's `build.rs`:

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    style: "fluent".to_string(),   // material (the default), simple, material2,
                                   // materialp, fluent, cupertino, materialyou or neu
    ..Default::default()
});
```

It is decided when the app is built: only that style's artwork and Theme are
generated and linked, so an app pays for one look, not seven. The preview takes
the same word from the same call, so what it shows is what the phone shows.

| style | what it looks like | pick it when |
|---|---|---|
| `material` | Material 3's baseline scheme, light by default. A Button is tonal, filled with the accent when `highlighted`, text only when `flat` | a new app with no design of its own: the default |
| `materialyou` | Material 3 Expressive with **dynamic colour**: the phone's wallpaper colours on Android 12+, a scheme made from a seed elsewhere; pill buttons whose corners morph under the finger, wavy progress, springy motion | an Android-first app that should feel like the phone it is on |
| `material2` | Material 2, from its specification: its baseline colours, type scale and component sizes, the press ripple, elevation shadows and the dark theme's elevation overlays | **porting a desktop-toolkit app**, so it looks as it did |
| `neu` | a neumorphic material: every control is the page's own surface, raised out of it or carved into it and lit by one lamp, with every colour worked out from one surface colour; follows the system's dark mode | an app that wants a soft, physical look of its own, and can give its controls room |
| `materialp` | Material 2's colours on later Material's shapes: an indigo primary and a pink accent, grey pill buttons, the 52 x 32 switch, dialogs rounded 28 dp, a flat tool bar in the primary colour. It reads the same `Material.*` names as `material2` | Material's familiar pink and indigo with rounder, roomier controls |
| `fluent` | Windows 11 (WinUI 3): 4 dp corners, a rim and a darker bottom edge on buttons, the accent the user chose in Settings, compact mouse-sized metrics in a Windows build | a desktop-first app, or one that should feel native on Windows |
| `cupertino` | iOS (Apple's Human Interface Guidelines): tinted buttons, UISwitch, grouped-table rows, `systemBlue` | an app for iPhone and iPad, or a look that reads as Apple's |
| `simple` | flat and rounded, a violet accent, **dark by default** | a tool, a dashboard, a demo: no design system at all |

The same screen -- `GalleryButtons` in `samples/controlsgallery` -- in each:

| material | materialyou | material2 |
|---|---|---|
| ![](images/buttons-material.png) | ![](images/buttons-materialyou.png) | ![](images/buttons-material2.png) |
| **fluent** | **cupertino** | **simple** |
| ![](images/buttons-fluent.png) | ![](images/buttons-cupertino.png) | ![](images/buttons-simple.png) |

Every other page of the gallery in all six is in
[The six styles, side by side](styles-gallery.md).

### Trying the others

A project can be built in every style without changing a line, as variants of
itself -- `samples/calculatortheme` and `samples/controlsgallery` do it:

```toml
# Cargo.toml
[package.metadata.rdil]
variants = ["${DIL_STYLES}"]   # material simple material2 materialp fluent cupertino materialyou neu
```

```rust
// build.rs: the variant being built is the style
rdilc::build::app(&["main.dil"], &rdilc::build::Options {
    style: rdilc::build::variant().unwrap_or_else(|| "material".to_string()),
    ..Default::default()
});
```

```powershell
.\build.ps1 samples\myapp -Variant all                       # one APK per style, side by side
.\tools\preview.ps1 -App samples\myapp -Style cupertino      # the preview of one
```

Each variant installs as an app of its own (`com.example.myapp.cupertino`), so
the six can be compared on the phone at once.

## The Theme

`Theme` is one `global` that every style declares with **the same property
names**. A screen reads it without importing anything:

```dil
Card : Rectangle {
    property string title: ""
    color: Theme.surfaceContainer
    radius: Theme.radius
    border.color: Theme.outlineVariant
    border.width: 1
    implicitWidth: 240
    implicitHeight: 72

    Text {
        x: Theme.padding
        y: Theme.padding
        text: title
        color: Theme.onSurface
        font.pixelSize: Theme.titleFontSize
    }
}
```

That card is a Material 3 surface in `material`, a WinUI card in `fluent`, a
grouped cell in `cupertino` -- and it follows dark mode in all of them, because
every colour it reads is a binding to the Theme.

The properties fall into groups (the [Theme reference](theme-reference.md)
lists all of them, with each style's value):

**Settable inputs.** `dark` is the one every style has; the rest of the scheme
is worked out from it and from the accent. Every style declares the accent for
each mode as `accentLight`, `accentDark`, `onAccentLight` and `onAccentDark`;
`material`, `simple` and `cupertino` let an app assign them, while `fluent`,
`materialyou` and `material2` work them out from `Material.accent` /
`Material.primary` (assigning one there is a compile error). `followSystemDark` says
whether the window keeps `dark` in step with the system, and `desktopScale`
how big a dp is on a Windows display. `cupertino` also has `increaseContrast`:
iOS's stock colours are kept by default (white on its blue is 4.0:1), and an
app sets this for a person who asks for more -- the accent, the system reds
and greens, the greys and the secondary label take iOS's "Increase Contrast"
values.

**Palette roles.** Material 3's names, in every style: `primary`, `onPrimary`,
`primaryContainer`, `onPrimaryContainer`, `secondary`, `secondaryContainer`,
`tertiary`, `error`, `onError`, `surface`, `onSurface`, `surfaceVariant`,
`onSurfaceVariant`, `surfaceContainerLow` ... `surfaceContainerHighest`,
`inverseSurface`, `outline`, `outlineVariant`, `scrim`, `shadow`. And the
palette names, also in every style: `accent`, `window`, `windowText`, `base`,
`alternateBase`, `text`, `button`, `buttonText`, `highlight`,
`highlightedText`, `placeholderText`, `toolTipBase`, `toolTipText`, `link`,
`mid`, `midlight`. Plus `disabledText` and `disabledContainer`, and the
state-layer strengths `hoveredOpacity`, `focusedOpacity`, `pressedOpacity`.

**Sizes**, in dp: `spacing`, `padding`, `radius`, `smallRadius`,
`controlHeight`, `touchTarget`, `iconSize`.

**Type**, in dp: `fontSize` (body), `smallFontSize`, `largeFontSize`,
`labelFontSize` (buttons, tabs), `titleFontSize` (toolbars, dialogs),
`headlineFontSize`.

**Per control.** What each control's look defaults to: `buttonColor`,
`highlightedButtonColor`, `buttonRadius`, `switchWidth`, `trackThickness`,
`menuWidth`, `drawerWidth`, `tabHeight`, `toolBarHeight`, `transitionDuration`
and some two hundred more. Setting one changes every control that reads it.

**The read-only Material palette**: `foreground`, `background`,
`primaryTextColor`, `secondaryTextColor`, `hintTextColor`, `dividerColor`,
`iconColor`, `dialogColor`, `rippleColor` and the rest -- what
`Material.hintTextColor` and its kin compile to, laid on each style's roles so
a screen written for `material2` builds under any style.

### Reading it

Reading the Theme is a binding like any other, so whatever reads it is drawn
again when it changes -- and only that:

```dil fragment
StatusChip : Rectangle {
    property bool ok: true
    property string label: ok ? "Online" : "Offline"
    color: ok ? Theme.primaryContainer : Theme.error
    radius: height / 2
    implicitWidth: chipText.implicitWidth + 2 * Theme.padding
    implicitHeight: Theme.controlHeight * 0.75
    Text {
        id: chipText
        anchors.centerIn: parent
        text: label
        color: ok ? Theme.onPrimaryContainer : Theme.onError
        font.pixelSize: Theme.smallFontSize
    }
}
```

That will not compile: `errorContainerOr` is not a Theme function, and a
`Theme.errorContainer` is only declared by `materialyou`. Which brings up the
one rule of portable screens: **read only the properties every style
declares** -- the first table of the [Theme reference](theme-reference.md).
The version that builds everywhere:

```dil
StatusChip : Rectangle {
    property bool ok: true
    property string label: ok ? "Online" : "Offline"
    color: ok ? Theme.primaryContainer : Theme.error
    radius: height / 2
    implicitWidth: chipText.implicitWidth + 2 * Theme.padding
    implicitHeight: Theme.controlHeight * 0.75
    Text {
        id: chipText
        anchors.centerIn: parent
        text: label
        color: ok ? Theme.onPrimaryContainer : Theme.onError
        font.pixelSize: Theme.smallFontSize
    }
}
```

### Writing it

The settable properties are written like any global's, from a handler:

```dil
DarkToggle : Item {
    Button {
        text: Theme.dark ? "Light" : "Dark"
        onClicked: { Theme.dark = !Theme.dark }
    }
}
```

Every control and everything else that reads the Theme is recoloured **in the
same frame**. From Rust the generated global has a setter for each:

```rust
crate::theme::Theme::set_dark(cx, true);   // the Theme global, in the style's theme.dil
```

A property that is worked out (`primary`, `surface`...) is a binding inside the
Theme; writing it from a handler replaces the binding for the rest of the run,
which is rarely what you want. Write the inputs, and let the roles follow.

## Dark mode

There are four ways an app can decide light or dark, from least to most
control.

**1. Leave it to the style.** `fluent`, `cupertino`, `materialyou` and `neu` have
`Theme.followSystemDark: true`: the root `ApplicationWindow` writes the
system's dark mode (`Screen.darkMode`) into `Theme.dark` at start and again
whenever the user changes it. `material` and `material2` start light and
`simple` dark, and stay so.

**2. Follow the system in any style**, as `Material.theme:
Material.System` does:

```dil
App : ApplicationWindow {
    Material.theme: Material.System
    Label { text: Theme.dark ? "dark" : "light" }
}
```

`Material.Light` and `Material.Dark` force one or the other. These are read by
the root `ApplicationWindow` and need one: an app whose root is a plain `Item`
has nothing keeping `Theme.dark` in step and sets it itself.

**3. A setting the user picks**, kept across runs with a `persist property`:

```dil
enum Appearance { System, Light, Dark }

App : ApplicationWindow {
    id: app
    persist property Appearance appearance: Appearance.System

    Material.theme: appearance == Appearance.Light ? Material.Light
                  : appearance == Appearance.Dark ? Material.Dark
                  : Material.System

    VerticalLayout {
        width: fill
        padding: 16
        spacing: 8
        RadioButton {
            text: "Use the system's setting"
            checked: app.appearance == Appearance.System
            onClicked: { app.appearance = Appearance.System }
        }
        RadioButton {
            text: "Light"
            checked: app.appearance == Appearance.Light
            onClicked: { app.appearance = Appearance.Light }
        }
        RadioButton {
            text: "Dark"
            checked: app.appearance == Appearance.Dark
            onClicked: { app.appearance = Appearance.Dark }
        }
    }
}
```

The radio buttons' `checked` is a binding to the setting, and each one's
handler writes the setting, never `checked` itself: one source of truth. (A
two-way binding, `<=>`, does not fit here: `checked` is a comparison with the
setting, not a copy of it. Writing `checked` from a handler
would replace the binding, and the button would stop following.)

**4. A screen of its own.** A screen that must be dark whatever the rest of the
app does -- a photo viewer -- writes `Theme.followSystemDark = false` and then
`Theme.dark = true`, and puts both back as it closes. `Theme` is global, so
this recolours the whole app while the screen is up.

Here is `GalleryButtons` and `GalleryChecks` in `material`, dark:

| | |
|---|---|
| ![](images/buttons-dark-material.png) | ![](images/checks-dark-material.png) |

## A brand colour

The **portable** way, which works in every style, is:

```dil
App : ApplicationWindow {
    Material.accent: "#00897b"
    Material.primary: "#00897b"

    Button { text: "Teal"; highlighted: true }
}
```

On the root `ApplicationWindow` these are the Theme's own inputs, so every
control on every screen takes them, in light and dark alike. `Material.accent`
is the accent (highlighted buttons, checked boxes, slider fills, focus);
`Material.primary` is the primary colour (what `material2` paints tool bars in). In
the styles that work a whole scheme out, the colour seeds it:

| style | what an app's colour does |
|---|---|
| `material`, `simple` | `Material.accent` colours the controls, `Material.primary` the tonal button's text and the page dots (and the controls too while no accent is set), in two roles; the containers stay the style's |
| `material2` | `Material.accent` is the secondary colour, `Material.primary` the primary |
| `fluent` | the accent, with its light and dark shades worked out in HSL (`Theme.accentLight1`..`accentDark3`) instead of the system's |
| `cupertino` | the tint (`Theme.tint`), the same in both appearances |
| `materialyou` | the **seed**: a whole Material 3 scheme is made from it, replacing the wallpaper's |

Each style also has its own, finer way:

- `material`, `simple`, `cupertino`: `Theme.accentLight` and
  `Theme.accentDark` -- a colour for each mode, and `onAccentLight` /
  `onAccentDark` for what is drawn on it. Every style declares these four, so a
  screen *reading* them builds anywhere; in `fluent`, `materialyou` and
  `material2` they are worked out from the accent and cannot be assigned.
  In code meant for every style, write `Material.accent` for the controls'
  colour and `Material.primary` for the tool bar's; one brand colour
  for everything is both. `Theme.onAccent` is what is written on the accent.
- `materialyou`: `Theme.seedColor`, `Theme.variant` (`"tonalSpot"`,
  `"neutral"`, `"vibrant"`, `"expressive"`, `"fidelity"`, `"content"`,
  `"monochrome"`, `"rainbow"`, `"fruitSalad"`), `Theme.contrastLevel` (-1 to 1),
  `Theme.specVersion` (2025 or 2021) and `Theme.useSystemColors`.
  `samples/materialyou` changes all of them while running.
- `fluent`: the accent Windows gives (`Theme.systemAccent`), and
  `Theme.compact`, WinUI's mouse-sized metrics, true in a Windows build.

## Material properties

Every control in every style takes the attached Material properties, so a
screen ported from elsewhere keeps them:

| property | what it does |
|---|---|
| `Material.theme` | on the root ApplicationWindow: `Material.Light`, `Material.Dark` or `Material.System` (above) |
| `Material.accent`, `Material.primary` | on the root ApplicationWindow: the app's colour (above). On any other element: that element and those written inside it |
| `Material.foreground` | what a control's label and icon are drawn in -- white on a coloured tool bar |
| `Material.background` | a control's fill: a Button's, a ToolBar's, a Pane's |
| `Material.elevation` | how raised it is: the shadow `material2` draws (the other styles draw none) |
| `Material.roundedScale` | accepted, and changes nothing  |

`Material.accent` on a control, or on anything it is written inside, is what
that control draws its accent in: a highlighted Button, a CheckBox, a
RadioButton, a Switch, a Slider, a RangeSlider, a Dial, a ProgressBar, a
BusyIndicator, a TextField and a TextArea, a TabBar's line and its tab's label,
a SegmentedButton's chosen segment, a PageIndicator's dot, a NavigationItem's
mark, a checkable MenuItem's box, and the chosen day and the clock's hand of
the date and time pickers and their dialogs. What is written on it is black or
white, whichever reads. The style's softer colours made from its own accent --
a tonal button, a row's highlight -- stay the style's.

```dil
Pane {
    Material.accent: "#d81b60"
    CheckBox { text: "In the pane's colour"; checked: true }
    Slider { value: 0.5 }
}
```

They are worked out **when the screen is compiled**, in the file that writes
them: a write passes to the elements written inside it (except `elevation`,
which is one element's), and a read gives the nearest write above it in the
file. Nothing of it exists while the app runs.

```dil
Toolbar : ToolBar {
    Material.background: "#1565c0"
    Material.foreground: "#ffffff"
    ToolButton { icon.source: "icons/menu.svg" }
    Label { text: "Inbox"; stretch: 1 }
}
```

Both ToolButton and Label are drawn in white, because they are written inside
the ToolBar that says so.

## Each style's own tokens

Beyond the shared set, each style declares the names its design system uses,
for a screen that wants to match it exactly. A screen that reads them builds
only in that style, so keep them to screens that are that style's anyway.

**fluent** -- WinUI's theme resources: fills (`controlFill`,
`controlFillSecondary`, `controlFillTertiary`, `controlFillDisabled`,
`subtleFillSecondary`), the accent (`accentFill`, `accentText`,
`textOnAccent`, `accentLight1`..`accentLight3`, `accentDark1`..`accentDark3`),
text (`textPrimary`, `textSecondary`, `textTertiary`, `textDisabled`),
surfaces (`cardFill`, `flyoutFill`, `layerFill`, `windowFill`), strokes
(`controlStroke`, `controlStrongStroke`, `dividerStroke`, `cardStroke`) and
radii (`controlRadius`, `overlayRadius`), plus `compact`.

**cupertino** -- iOS's semantic colours: `tint`, `systemGreen`, `systemRed`,
`systemOrange`, `gray`..`gray6`, `label`, `labelSecondary`, `labelTertiary`,
`fillPrimary`..`fillQuaternary`, `separator`, `groupedBackground`, `cellFill`,
`barFill`, `sheetFill`, `alertFill`, and the radii `controlRadius`,
`cardRadius`, `sheetRadius`.

**materialyou** -- every Material 3 colour role (`inversePrimary`,
`tertiaryContainer`, `errorContainer`, `surfaceDim`, `surfaceBright`,
`primaryFixed`, `primaryFixedDim` and the rest), `Theme.m3("role_name")` to read
one by its Material name, the shape scale (`shapeExtraSmall`..
`shapeExtraExtraLarge`), the motion times (`motionFastSpatial` and kin), and
the seed inputs above.

**material2** -- `paneRaisedRadius`, `textFieldFilledColor` and the scroll bars' timings
(`scrollBarLinger`, `scrollBarFade`, `scrollBarPartPadding`).

The full lists are at the end of the [Theme reference](theme-reference.md).

## Sizes on a desktop

Every style's sizes are a phone's touch sizes, in dp. On Windows a dp is
`Theme.desktopScale` of 1/96 inch -- 0.8 in most styles, 0.95 in `fluent` --
times the Windows scale factor (125%, 150%...), and the Accessibility text size
enlarges text on top. A screen may change `Theme.desktopScale` while running and
the window lays itself out again. It has no effect on Android or in the
preview.

`fluent` also has `Theme.compact`, true in a Windows build: 32 dp buttons,
fields and check rows, 40 dp list rows, as WinUI sizes them for a mouse; on
Android it is false and the same look grows to 40-44 dp touch targets.

## Type

The Theme's type sizes are the style's type scale: in `material` and
`materialyou` Material 3's (body medium is 14 sp), in `fluent` WinUI's, in
`cupertino` the HIG's (17 sp body). Use them rather than numbers, and text
follows the phone's font-size setting and the style's scale together:

```dil
Heading : Text {
    color: Theme.onSurface
    font.pixelSize: Theme.titleFontSize
    font.weight: 500
}
```

rdil measures a font size as the height of the line; some toolkits measure it as the em.
`material2` always reads a size as the em. A ported app that wants
its own `font.pixelSize: 14` to mean what it meant before in any style builds, in DIL,
with `dil_app(... FONT_SIZES em)`; rdil has no switch for it yet. The Theme's sizes go
through `Theme.textSize()` and are not affected.

The face is the platform's own unless the app packs one: `materialyou` draws
in Roboto Flex when the app packs it (`fonts = ["<the roboto-flex folder>"]` in
`[package.metadata.rdil]`), and
`fluent` uses Segoe UI Variable on Windows.

## Putting it together: a screen for every style

Everything above, in one screen that builds and looks right in all six styles:
it reads only shared Theme properties, takes its colour through
`Material.accent`, follows the user's appearance setting, and draws its own
card from the Theme rather than from numbers.

```dil allstyles
enum Appearance { System, Light, Dark }

SettingsCard : Rectangle {
    default property alias content: body.children
    property string title: ""
    width: fill
    height: content
    color: Theme.surfaceContainer
    radius: Theme.radius
    border.color: Theme.outlineVariant
    border.width: 1
    VerticalLayout {
        id: body
        width: fill
        padding: Theme.padding
        spacing: Theme.spacing
        Text {
            text: title
            color: Theme.onSurfaceVariant
            font.pixelSize: Theme.smallFontSize
            font.weight: 600
        }
    }
}

Settings : ApplicationWindow {
    id: app
    persist property Appearance appearance: Appearance.System
    persist property bool sync: true

    Material.accent: "#00897b"
    Material.theme: appearance == Appearance.Light ? Material.Light
                  : appearance == Appearance.Dark ? Material.Dark
                  : Material.System

    header: ToolBar {
        Label { text: "Settings"; stretch: 1; fontSize: Theme.titleFontSize }
    }

    VerticalLayout {
        width: fill
        padding: 16
        spacing: 12

        SettingsCard {
            title: "Appearance"
            RadioButton {
                text: "System"
                checked: app.appearance == Appearance.System
                onClicked: { app.appearance = Appearance.System }
            }
            RadioButton {
                text: "Light"
                checked: app.appearance == Appearance.Light
                onClicked: { app.appearance = Appearance.Light }
            }
            RadioButton {
                text: "Dark"
                checked: app.appearance == Appearance.Dark
                onClicked: { app.appearance = Appearance.Dark }
            }
        }

        SettingsCard {
            title: "Account"
            Switch {
                text: "Sync over Wi-Fi"
                checked: app.sync
                onToggled: { app.sync = checked }
            }
            Button { text: "Sign out"; flat: true }
        }
    }
}
```

The next chapters go through the controls one family at a time, starting with
the one every screen has: [Buttons](02-buttons.md).
