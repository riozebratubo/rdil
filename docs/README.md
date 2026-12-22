# rdil documentation

Guides for writing apps with **rdil**, the Declarative Interface Library re-created in
Rust. The reference is [`REFERENCE.md`](REFERENCE.md); these guides teach, it specifies. When
a guide and `rdilc` disagree, the compiler wins — and please fix the guide.

Every guide is built around one example app that grows section by section, and each
example is a real, compiled sample under [`samples/`](../samples), so you can build and
run the code at any step.

## Start here

| if you... | read |
| --- | --- |
| are new to programming, or to rdil | [rdil for beginners](beginners/README.md): one short guide per module |
| are new to rdil | [Creating an app](CREATING_AN_APP.md), then [State and data flow](STATE_AND_DATA_FLOW.md) |
| know DIL | [From DIL to rdil](FROM_DIL_TO_RDIL.md): the Rust an rdil app needs, and every place Rust and rdil meet |
| want to look up a control | [rdil controls](controls/README.md) |
| are about to ship | [Release](RELEASE.md), [Targets](TARGETS.md), [Performance](PERFORMANCE.md) |

## Guides

**Building an app**

| guide | what it covers | sample |
| --- | --- | --- |
| [Creating an app](CREATING_AN_APP.md) | from an empty folder to a tested, translated app: project layout, Rust ↔ UI data flow, SQL, navigation, networking, architecture | `samples/habits` |
| [State and data flow](STATE_AND_DATA_FLOW.md) | cookbook: where state lives, forms, `<=>`, master/detail, loading states, optimistic updates, undo/redo, persist, threads | `samples/stateguide` |
| [rdil controls](controls/README.md) | every control and its options, per-style screenshots, Theme reference | `samples/controlsgallery` |
| [Adding an arrangeable toolbar](EDITABLE_TOOLBAR_GUIDE.md) | step by step: an `EditableToolBar` the user arranges, saved across restarts, with ⋯ overflow | `tests/controls` (`editable-toolbar-1121-probe.dil`) |
| [Custom controls and styles](CUSTOM_CONTROLS_AND_STYLES.md) | your own components, customising controls, theming, writing a style | `samples/customstyleguide` |
| [Graphics](GRAPHICS.md) | rectangles to paths, Canvas, Rust painting, layers, shaders, images | `samples/graphicsguide` |
| [Animation](ANIMATION.md) | animations, Behavior, springs, gestures, transitions, frame pacing | `samples/animationguide` |
| [Accessibility](ACCESSIBILITY.md) | `Accessible.*`, focus and keyboard, screen readers, contrast, testing | `samples/a11yguide` |

**Devices and platforms**

| guide | what it covers | sample |
| --- | --- | --- |
| [Targets](TARGETS.md) | Android, Windows, Linux, macOS: manifests, permissions, files, sharing, notifications, windows | `samples/targetsguide` |
| [Bluetooth](BLUETOOTH.md) | scanning, connecting, GATT, notifications, remembering and binding to a device, serial, the fake backend | `samples/btguide` |
| [Audio](AUDIO.md) | sound effects, music, focus, recording, encoding, generated audio, latency | `samples/audioguide` |
| [Progress on the taskbar button](TASKBAR_PROGRESS.md) | `Dil.taskbarProgress`: a bar on the taskbar button / Dock icon / launcher icon, pause and error, worker threads, several windows, Linux `desktop_id` | `samples/taskbarprogress` |

**Quality and shipping**

| guide | what it covers | sample |
| --- | --- | --- |
| [Testing](TESTING.md) | unit tests, `rdil_test` screens, goldens, preview scripting, device tests, CI | `samples/testingguide` |
| [Performance](PERFORMANCE.md) | bindings, layout, paint caches, lists, memory, startup, APK size — with measured numbers | `samples/perfguide` |
| [Release](RELEASE.md) | versioning, signing, APK/AAB, store checklists, desktop packaging | DIL's `tools/docs-guides/release/shipdemo` |

**Topic books and references**

| | |
| --- | --- |
| [rdil for beginners](beginners/README.md) | 28 short guides, one per module and feature, every example compiled |
| [From DIL to rdil](FROM_DIL_TO_RDIL.md) | what changes for an app moving from DIL: Cargo, native Rust, features, tools |
| [`.qry` — SQL in rdil](qry/README.md) | the query files, schema, generated API |
| [Debugging](debugging/) | [a layout bug](debugging/DEBUGGING_A_LAYOUT_BUG.md), [memory on Android](debugging/DEBUGGING_MEMORY_ON_ANDROID.md) |
| [Build environment](BUILD_ENVIRONMENT.md) | toolchains and what each build needs |
| [Sizes](SIZES.md) | what each module costs in the APK |

## Keeping the guides honest

The checks that re-run a guide live in rdil's own tree:

- `python tests/guide-docs/doc_examples.py <doc>` compiles every `dil`, `qry` and `req`
  example of a page with rdilc (a block marked `fragment` is an excerpt and is skipped),
  and builds the Rust natives in scratch apps (`--no-build` to skip that);
- `python tools/docs/check_links.py [docs...]` checks every link and anchor
  (`--fix-anchors` tries the renames DIL → rdil);
- `python tools/docs/mark_fragments.py <doc>` marks the excerpts that do not compile
  alone, for a person to read over;
- `tests\samples\shots.ps1 -Only <sample>` builds a guide's sample and compares its
  screenshot with DIL's.

When you change an rdil API, update the guide that teaches it and re-run its checks.
