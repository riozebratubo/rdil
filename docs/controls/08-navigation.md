# 8. Navigation

How a person gets from one screen to another: **StackView** pushes pages on
top of each other, **SwipeView** puts them side by side, **TabBar** picks
among them, **Drawer** slides in from an edge, **MenuBar** is a desktop's row
of menus -- and **Navigator** turns a route table into the pushes, so any
screen can open any other by name.

| a tab bar, a swipe view, a page indicator | a drawer | a pushed page |
|---|---|---|
| ![](images/navigation-material.png) | ![](images/navigation-drawer-material.png) | ![](images/stack-detail-material.png) |

## StackView

Pages on a stack, the top one shown, pushed and popped with a slide.

```dil
Notes : ApplicationWindow {
    header: ToolBar {
        ToolButton { text: "<"; visible: stack.depth > 1; onClicked: { stack.pop() } }
        Label { text: stack.depth > 1 ? "Note" : "Notes"; stretch: 1; fontSize: Theme.titleFontSize }
    }

    StackView {
        id: stack
        initialItem: list

        Page {
            id: list
            Button { anchors.centerIn: parent; text: "Open a note"; onClicked: { stack.push(note) } }
        }
        Page {
            id: note
            Label { anchors.centerIn: parent; text: "The note" }
        }
    }
}
```

The pages a stack can show are **written inside it** and named by their `id`:
`stack.push(note)` takes the element itself, so nothing is looked up by name
while the app runs. Only the pages on the stack are drawn -- and during a push
or a pop only the two it moves between. `initialItem` is the page it starts on
(the first written, when left out).

**Back** pops it, down to the first page, before anything else on the screen
hears the key -- a screen with a StackView needs nothing written for that (an
open popup still takes Back first).

### Moving around

| function | |
|---|---|
| `push(page)` | slide `page` in over the top |
| `pop()` | slide the top page out |
| `replace(page)` | the top page swapped for `page` |
| `pushImmediate(page)`, `popImmediate()` | the same with no slide (`StackView.Immediate`) |
| `insertItem(index, page)` | `page` at `index`, bottom first, with no slide  |
| `popToIndex(index)` | back down to the page at `index`; `popToIndex(indexOf(page))` is `pop(page)` |
| `clear()` | every page off at once, the first too |
| `get(index)` | the page at `index`, bottom first |
| `indexOf(page)` | where a page is, or -1 (the attached `StackView.index`) |

| property | |
|---|---|
| `depth` | how many pages are on the stack |
| `empty` | none are |
| `currentItem` | the top page |
| `busy` | a move is running; presses on the pages are eaten meanwhile, as (a press that began before keeps its release) |
| `slide` | 0 to 1 through every move: a page may read it to animate itself |
| `transition` | `"slide"` (default) or `"none"` |
| `transitionDuration` | `Theme.transitionDuration` ms |

### Pages made when they are opened

A page written inside the stack exists for the app's whole life -- right for a
few screens, wasteful for a detail page that is opened once in a while, and
impossible for one that is opened many times over itself (a book page that
links to another book). A script pushes a component; rdil does too, by its name,
with the properties to give it:

```dil
BookPage : Page {
    property int bookId: 0
    Label { anchors.centerIn: parent; text: "Book {bookId}" }
}

Library : ApplicationWindow {
    StackView {
        id: stack
        initialItem: shelf
        Page {
            id: shelf
            Button { anchors.centerIn: parent; text: "Open book 7"; onClicked: { stack.push(BookPage, { bookId: 7 }) } }
        }
    }
}
```

The name is a literal, checked when the screen is compiled (every `required`
property of the page given). The stack owns the page: once it is popped and has
slid out it is destroyed, and its memory kept for the next. `stack.push(
"BookPage.dil", { ... })`, the file form, means the same.

A page in **another file** cannot name the stack that holds it. That is what
routes are for -- [below](#navigator-and-routes).

### Pages that animate themselves

`pushEnter`, `pushExit`, `popEnter` and `popExit` are taken: rdilc reads
each `Transition { NumberAnimation { property; from; to; duration } }` and the
moving page runs that property instead of the slide:

```dil
Fade : Item {
    StackView {
        id: stack
        initialItem: a
        pushEnter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 200 } }
        popExit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: 200 } }
        Page { id: a; Button { text: "Next"; onClicked: { stack.push(b) } } }
        Page { id: b; Button { text: "Back"; onClicked: { stack.pop() } } }
    }
}
```

The StackView is written **inside** the component, not as its root: rdilc reads
`pushEnter` and its kin where a StackView instance is written, and on a
component whose root is a StackView it takes them for ordinary states'
transitions and refuses them.

### One page, two stacks

A page written inside one StackView can be pushed, inserted or replaced into
**another** in the same screen: it comes off the first stack and moves into the
second view, nothing created or destroyed. That is how a tablet keeps a list in
one pane and opens screens beside it, and moves them back onto the phone's
single stack when the layout changes:

```dil fragment
function openLog() {
    if wide { rightPane.push(logScreen) } else { mainStack.push(logScreen) }
}
onWideChanged: {
    if !wide && rightPane.indexOf(logScreen) > 0 {
        mainStack.insertItem(1, logScreen)
    }
}
```

## SwipeView

Pages side by side, one at a time, moved by dragging across them.

```dil
Welcome : VerticalLayout {
    width: fill
    height: fill

    SwipeView {
        id: view
        width: fill
        stretch: 1
        Page { Label { anchors.centerIn: parent; text: "Welcome" } }
        Page { Label { anchors.centerIn: parent; text: "Pick your interests" } }
        Page { Label { anchors.centerIn: parent; text: "All set" } }
    }
    HorizontalLayout {
        width: fill
        padding: 16
        Button { text: "Back"; flat: true; enabled: view.currentIndex > 0; onClicked: { view.decrementCurrentIndex() } }
        PageIndicator { stretch: 1; alignment: "center"; count: view.count; currentIndex: view.currentIndex }
        Button {
            text: view.currentIndex == view.count - 1 ? "Done" : "Next"
            highlighted: true
            onClicked: { view.incrementCurrentIndex() }
        }
    }
}
```

Each page is given the whole view. A drag follows the finger -- a drag that
starts on a control inside a page still swipes once it has moved far enough --
and letting go settles on the nearest page, or one page on when the finger was
thrown (at least 400 dp a second after 25 dp of drag, Android's ViewPager rule).
Never more than one page, however far the drag got.

| | |
|---|---|
| `currentIndex` | the page shown: a drag moves it; writing it, or `setCurrentIndex(i)`, slides there |
| `count` | how many pages were written (a Repeater's included, live) |
| `interactive` | false: only the app moves it |
| `orientation` | `Dil.Horizontal` (default) or `Dil.Vertical`: pages stacked down, each the view's height, a swipe up for the next; `horizontal` and `vertical` say which |
| `position` | where it is, in pages (1.5 is halfway between the second and third) |
| `moving` | a finger is moving it |
| `transitionDuration` | the settle |
| `incrementCurrentIndex()`, `decrementCurrentIndex()` | a page on or back, stopping at the ends |

Right to left the pages run the other way: the first is shown first and the
next is to its left. A vertical view is never mirrored.

## TabBar and TabButton

A row of tabs with a line under the current one.

```dil
Tabs : VerticalLayout {
    width: fill
    TabBar {
        id: bar
        TabButton { text: "Recent" }
        TabButton { text: "Starred" }
        TabButton { text: "Shared" }
    }
    Label { padding: 16; text: ["Recent files", "Starred files", "Shared with you"][bar.currentIndex] }
}
```

Tapping a tab moves `currentIndex`; writing `currentIndex` checks the tab it
names. Every tab is the same width, sharing the bar, unless it is given a width
of its own. With more tabs than the bar has room for at `minimumTabWidth` (56 dp)
each, the tabs keep that width and the row scrolls sideways, the current tab
brought into view (`minimumTabWidth: 0`: they only shrink). With the keyboard
on a tab, Left and Right go to the tab beside it. A TabButton finds its bar by being a child of the bar's row --
written outside a TabBar it is a checkable button that, 
(`autoExclusive: true`), unchecks the checkable buttons beside it, or the
other members of the `group` (a ButtonGroup) it is given.

A TabBar given to an ApplicationWindow's or a Page's `footer` is a footer bar
(`position: TabBar.Footer`): its line runs along its top, and it pads itself
clear of the navigation bar.

### TabBar and SwipeView together

The usual pair: tabs over pages that can also be swiped. A plain binding each
way would be a cycle, and each must stay free for the person to move, so link
the two indexes with a **two-way binding**, `<=>`: a tap on a tab moves the
view, a swipe moves the tab.

```dil
Mail : ApplicationWindow {
    footer: TabBar {
        id: bar
        currentIndex <=> view.currentIndex
        TabButton { text: "All"; icon.source: "icons/star.svg"; display: Display.TextUnderIcon }
        TabButton { text: "Unread"; icon.source: "icons/search.svg"; display: Display.TextUnderIcon }
    }

    SwipeView {
        id: view
        Page { Label { anchors.centerIn: parent; text: "All mail" } }
        Page { Label { anchors.centerIn: parent; text: "Unread mail" } }
    }
}
```

The side that says `<=>` starts as the other is (here the tab bar takes the
view's page). The long way, still fine when a change needs more than copying,
is a handler on each side writing the other's index (`onCurrentIndexChanged: {
view.setCurrentIndex(bar.currentIndex) }`, and back); the two do not chase each
other, because a change handler runs only when the value **really** changed.

| TabBar | default | |
|---|---|---|
| `currentIndex` | 0 | |
| `position` | `TabBar.Header` | `TabBar.Footer` puts the line on top |
| `color` | `Theme.tabBarColor` | |
| `indicatorColor`, `indicatorHeight` | `Theme.tabIndicatorColor`, `tabIndicatorHeight` | the line |
| `spacing` | `Theme.tabSpacing` | between tabs |
| `count` | | read only |

| TabButton | default | |
|---|---|---|
| `text`, `icon.*`, `display` | | as a Button's |
| `checked` | | the tab the bar is on; written by the bar |
| `textColor`, `fontSize`, `font.*` | the style's (`Theme.tabTextColor`, `tabSelectedTextColor`) | |
| `padding`, `spacing` | `Theme.tabButtonPadding`, `toolButtonSpacing` | a long label is elided inside the padding |

TabButton says `clicked`, `toggled` (a tap checked it), `released`,
`canceled`, `doubleClicked` and `pressAndHold` (heard, a hold does not pick
the tab); `click()` -- or `tap()`, the same -- picks it from code, and
`toggle()` turns `checked` over. Slots: TabBar `background`; TabButton
`background`, `contentItem`.

`onActivated` (with `index`) is said when a person picks a tab -- a tap, the arrows, Home and End, the wheel -- and not when the app writes `currentIndex`. A NavigationBar, a NavigationRail, a NavigationSuite and a SwipeView (a swipe, the wheel, Ctrl+PageUp and PageDown) say the same. A NavigationBar, rail or suite also says it for a tap on the item that is current already -- the tap that takes a screen back to its top.

## Drawer

A panel that slides in from an edge of the screen.

```dil
App : ApplicationWindow {
    id: app
    property string folder: "Inbox"

    header: ToolBar {
        ToolButton { icon.source: "icons/menu.svg"; Accessible.name: "Folders"; onClicked: { side.open() } }
        Label { text: folder; stretch: 1; fontSize: Theme.titleFontSize }
    }

    Label { anchors.centerIn: parent; text: "Messages in {folder}" }

    Drawer {
        id: side
        VerticalLayout {
            width: fill
            for name in ["Inbox", "Sent", "Drafts", "Trash"] {
                ItemDelegate {
                    text: name
                    highlighted: name == folder
                    onClicked: { app.folder = name; side.close() }
                }
            }
        }
    }
}
```

It is **always there**: a strip `dragMargin` wide along the screen's edge takes
a drag while it is shut (and along the panel's inner edge once it is in), the
panel follows the finger, and letting go finishes the way the finger was going
-- past halfway, or fast enough, opens it. While it is open what is under it
hears nothing, and a press on the dimmed part or Back closes it.

- `edge` is `"left"` (default), `"right"`, `"top"` or `"bottom"` -- the usual
  `Dil.LeftEdge` and the rest. Left and right ones are `drawerWidth` wide and as
  tall as the screen; top and bottom ones `drawerHeight` tall (half the screen
  by default) and as wide as it -- a bottom sheet.
- `interactive: false` turns the drag off, leaving `open()` and `close()`: a
  press beside the panel and Escape (the back key) do not shut it either, as
   -- it is the app's to close, from its own `onBackPressed` say.
  `dragMargin: 0` turns only the drag off. A press within `dragMargin` of the
  edge belongs to the drawer and does not reach what is under it.
- `position` runs 0 (shut) to 1 (open) and everything is drawn from it, so a
  screen can follow it -- a hamburger that turns into an arrow:

```dil fragment
ToolButton { rotation: side.position * 90; icon.source: "icons/menu.svg" }
```

| property | default | |
|---|---|---|
| `edge` | `"left"` | |
| `drawerWidth`, `drawerHeight` | `Theme.drawerWidth`, half the screen | |
| `interactive`, `dragMargin` | true, `Theme.drawerDragMargin` (20) | |
| `modal`, `dim`, `scrimOpacity` | true, `modal`, `Theme.scrimOpacity` | |
| `padding`, `spacing`, `color` | `Theme.drawerPadding`, `drawerSpacing`, `drawerColor` | |
| `safeTop`, `safeBottom`, `safeLeft`, `safeRight` | the safe area, edge to edge only | what the content is also kept clear of; 0 for a content that pads itself |
| `position` | 0 | |
| `opened` | | read only: fully in |
| `Material.elevation` | `Theme.drawerElevation` | |

Functions `open()`, `close()`. Callbacks `opened` and `closed` (at the ends,
never on the way), `aboutToShow` (as it sets off in, by `open()` or a drag) and
`aboutToHide`. Slots `contentItem`, `background`.

## MenuBar

A row of names, each opening a menu -- a desktop's habit and a phone's rarity
(on a phone, a ToolBar with a Menu behind one button is what this usually
wants to be).

```dil
Editor : ApplicationWindow {
    id: app
    property int saves: 0

    menuBar: MenuBar {
        Menu {
            title: "&File"
            MenuItem { text: "&Save"; onTriggered: { app.saves += 1 } }
            MenuSeparator { }
            MenuItem { text: "&Quit" }
        }
        Menu {
            title: "&Edit"
            MenuItem { text: "Undo" }
            MenuItem { text: "Redo" }
        }
    }
}
```

That is The long form; rdilc writes each titled Menu as a **MenuBarItem**
named by the title. The longhand is a MenuBarItem with the Menu written inside
it, which it opens when clicked, as MenuBarItem opens its `menu` (an
`onClicked` that opens it too, written before this, still works):

```dil fragment
MenuBar {
    MenuBarItem {
        text: "File"
        Menu { id: fileMenu; MenuItem { text: "Open" } }
    }
}
```

What a desktop's menu bar does between its menus, it does too: while one menu
is open, the pointer resting on another item opens that one instead; Left and
Right in an open menu (on a row with no submenu) go to the menu beside it, its
first row highlighted, round the ends. **Alt** tapped alone or **F10** puts the
keyboard on the first item: Left and Right move along the bar, Down, Return
and Space open the item's menu with its first row highlighted, Escape -- or
Alt again -- gives the keyboard back to what had it, as does a bar menu
closing. The item whose menu is open is drawn pressed until it closes.

In a window too narrow for them on one line the names **wrap** onto a second,
as a desktop's menu bar does, and the bar is as tall as its lines.

On the Mac, where the system has the menu bar, the menus go **there** and
nothing is drawn in the window. MenuBar takes `color`, `padding` and `spacing`;
A MenuBarItem is a flat Button with a menu's look (`MenuBarItem : Button`):
it takes whatever a Button takes, and its menu opens after `clicked` is said.

## Navigator and routes

A screen cannot reach the StackView that holds it, so an app with more than a
few pages needs a way for any page to say "open the settings". rdil's answer is
a **route table** -- a `.nav` file the compiler checks -- and a **Navigator**
that turns a route into the push.

```nav
// contacts.nav
routes Nav

route contact(contactId: int) -> ContactPage   path "contact/{contactId}"
route settings()              -> SettingsPage
```

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    routes: vec!["ui/contacts.nav".to_string()],
    ..Default::default()
});
```

```dil rdilc=--routes,tests/guide-docs/support/contacts.nav
ContactPage : Page {
    property int contactId: 0
    property int opened: 0

    // Called every time the route is served: the place to fetch, or to scroll to the top.
    function routed() { opened += 1 }

    header: ToolBar {
        ToolButton { text: "<"; onClicked: { Nav.back() } }
        Label { text: "Contact {contactId}"; stretch: 1 }
    }
    Button { anchors.centerIn: parent; text: "Settings"; onClicked: { Nav.settings() } }
}

SettingsPage : Page {
    Label { anchors.centerIn: parent; text: "Settings" }
}

Contacts : ApplicationWindow {
    StackView {
        id: stack
        initialItem: home
        Page {
            id: home
            VerticalLayout {
                width: fill
                for n in [1, 2, 3] {
                    ItemDelegate { text: "Contact {n}"; onClicked: { Nav.contact(n) } }
                }
            }
        }
        SettingsPage { id: settings }       // held: one instance, reused
        // ContactPage is written nowhere: made each time it is opened
    }
    Navigator { routes: Nav; stack: stack }
}
```

Every `.dil` of the app sees the table as a global, `Nav`:

| | |
|---|---|
| `Nav.contact(42)` | opens the route: the page gets the arguments and is pushed |
| `Nav.contact.push(42)` | a fresh page even when one is up |
| `Nav.back()` | pops the newest routed page, asking its `onBackPressed` first; false when there is none |
| `Nav.current` | the newest routed page, as `Nav.Route.contact`; `Nav.Route.none` on the first page -- a bottom bar binds to it |
| `Nav.depth`, `Nav.canGoBack` | how many routed pages are up |
| `Nav.open(url)` | a link turned into its route (`myapp://contact/42`) |
| `Nav.contactUrl(42)` | the link for a route with a `path` |

`crate::contacts_nav::Nav::fn_contact(cx, 42)` calls a route from Rust (the `.nav`'s global
is the module `<stem>_nav`). rdilc prints, for each route,
whether its page is **held** (written inside a managed stack: one instance,
popped back to when opened again) or **created** (written nowhere: made when
opened, destroyed after it slides out). `Navigator { persist: true }` keeps the
back stack across the app being killed; `reload: true` slides a held page in
again when it is reopened; `function placeOf(route: Nav.Route) -> element`
inside the Navigator sends routes to different stacks -- a two-pane layout.

All of it -- link paths, optional parameters, structs and enums in routes,
popup routes, a Navigator per window, results back from a page -- is in the
reference: [Navigation: routes and the
Navigator](../REFERENCE.md#navigation-routes-and-the-navigator), and
`samples/links` and DIL's `tests/controls-nav/navtest` use it.

Next: [Popups, dialogs and menus](09-popups-dialogs-menus.md).
