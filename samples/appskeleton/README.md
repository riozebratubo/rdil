# App Skeleton

The app `rdil --create <folder> --from-skeleton` copies and renames: a start with more in it than
[`blank`](../blank). A window with a top bar and a menu, a settings page (immersive fullscreen, dark or
light, eight accent colours, the font size), settings kept in SQLite, toasts, and an app font packed with it.

```powershell
.\rdil.exe --create ..\myapp --from-skeleton --name "My App" --id org.example.myapp
.\build.ps1 samples\appskeleton -Install              # or build the skeleton itself
.\tools\preview.ps1 -App samples\appskeleton     # its desktop preview
```

| | |
|---|---|
| `main.rs`, `android.rs` | `app_bridge::ensure()` before the first frame |
| `Cargo.toml`, `build.rs` | the modules, the font and the icons; the screens, the queries and the routes |
| `src/app_bridge.rs` | the Rust behind the `App` global: settings, theme presets, the app font |
| `src/database.rs`, `src/skeleton.qry` | the SQLite file and every statement it runs |
| `src/settings.rs` | the settings' defaults, over them what the database holds |
| `ui/globals.dil` | the `App` and `UI` globals |
| `ui/main.dil`, `ui/toolbar.dil`, `ui/app.nav` | the window, the top bar, the routes |
| `ui/settings_screen.dil`, `ui/settings_switch.dil` | the settings page |
| `ui/toast.dil` | `toast.show(...)`; the skeleton itself shows none |
| `ui/fonts/` | Open Sans, under the Apache License 2.0 (`LICENSE-Apache-2.0.txt` beside it) |

To add a setting: give it a default in `src/settings.rs`, read it with `App.setting("name")` and save it
with `App.saveSetting("name", value)`.
