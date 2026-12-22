# Demo — every DIL feature, and C++ of its own

The app DIL was built and verified against: fourteen pages covering positioning
and layouts, input and gestures, visuals, animation and states, models and views
(a 10,000-row list, a grid, a table, a carousel), the controls gallery, and the
platform page. It is a stress test rather than a small app — a real two-screen
app links a fraction of it.

It is also the worked example of an app with a native side.

```
CMakeLists.txt          imports DIL and calls dil_android_app()
AndroidManifest.xml     com.example.dilmin, "DIL Min"
main.cpp                the whole of the app's entry point
demo.cpp / demo.h       the image provider `source: "image://swatch/..."` reaches
contacts.cpp / .h       the address book the models page shows
app_state.h             the state the screen's `bind` reads
main_screen.dil         the screen, and the four components beside it
main_screen.preview.cpp what the screen's `native` blocks need when the app is absent
images/                 the pictures it draws
```

## Build and run

```powershell
.\build.ps1                    # the default project -> out\demo.apk
.\build.ps1 -Install
.\tools\preview.ps1            # the same screens on the desktop
```

## The two places C++ goes

`main.cpp` is the whole of it:

```cpp
int dil_main(dil::Application& app)
{
    // Once, with the platform already live.
    demo::install_image_providers();

    // At the top of every frame that is drawn.
    return app.run<ui::MainScreen>([](dil::Application&) { ++app::state.frames; });
}
```

Everything else the demo's C++ does is reached from the screen itself — the
address book through `native` blocks, the frame count through `bind
"app::state.frames"` — and needs nothing in `main.cpp` at all.

Until v13 this was the repository root: one host (`src/main.cpp`) that was told
which app it was by a compile definition. The host is DIL's now
(DIL's `dil/app/dil_app.h`), and the demo is an app project like any other.
