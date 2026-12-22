# Notes — a DIL sample

A small notes app written entirely in DIL: two `.dil` files and no C++ of its
own. The host is DIL's own `dil::Application` (`dil/app/dil_app.h`); all this
app writes of C++ is the five lines of `main.cpp` that name its screen.

```
CMakeLists.txt  imports DIL and calls dil_android_app()
AndroidManifest.xml  the package and the label
main.cpp        int dil_main(dil::Application& app) { return app.run<ui::Notes>(); }
notes.dil       the app: its state, what changes it, and the screen
note_row.dil    one note in the list, as a SwipeDelegate
```

## Build and run

```powershell
.\build.ps1 samples\notes              # -> out\notes.apk, package com.example.dil.notes
.\build.ps1 samples\notes -Install     # ...and start it on the attached phone
.\tools\preview.ps1 -App samples\notes      # the same app on the desktop
.\tests\runtime-platform\sample-test.ps1 -Sample notes   # driven frame by frame, no window
```

Each app builds in a directory of its own (`build\arm64-v8a-notes` here), so no
two apps share generated code, and their APKs install side by side.

## What it shows

| | where |
|---|---|
| A list the component owns, changed by handlers | `property list<Note> notes`, `append`, `removeAt`, `notes[i].title = ...` |
| Search and tabs over it without copying it | `SortFilterModel { filter: shown }` |
| A view over a filtered model, newest first | `ListView { model: app.shownCount }`, `sourceRow()` |
| A row that slides aside to delete | `SwipeDelegate` with `swipe.right` and a two-line `contentItem` |
| A modal editor | `Dialog` with a `TextField` and a `TextArea`, `onAccepted` |
| A value read from a control's alias | `property string query: search.text` |
| Keeping state across restarts | `persist property` for the tab, the sort order and the notes |
| Back that means something before it leaves | `onBackPressed` clears a search first |
| Following the phone | `Theme.dark = Screen.darkMode`, again on `onActivated` |
| Translatable text | every visible string is `dTr()` |

**Persisting a list.** `persist` keeps a component's own values, not a list, so
the notes are kept as one string, three lines a note: a star mark, the title
and the body, with a line break inside either written as a tab. `flatten()`,
`save()` and `load()` in `notes.dil` are the whole of it — plain DIL
statements, walking the text a character at a time with `slice()`.

## How the host finds it

`CMakeLists.txt` takes `DIL_APP`, which `build.ps1` sets. For a sample it
compiles every `.dil` in `samples/<name>/`, and tells the host which component
to build with two definitions: the component (`ui::Notes`, the directory's name
with a capital) and the header dilc wrote for it (`notes.dil.h`). An app with
C++ of its own — the demo — also names a header of hooks the host calls as it
starts and on every frame; a sample has none.

A new sample is a directory: `samples/<name>/<name>.dil` holding a component
called `<Name>`, and whatever else it imports beside it.
