# 23. The system tray: SystemTrayIcon and rdil::tray

**Module:** `rdil-tray` — an icon in the desktop's tray (the notification area
on Windows, the status area on Linux, the menu bar on macOS) with a tooltip, a
menu and messages. **Switch it on:** the `system_tray` feature, and `"tray"` in `build.rs`'s `Options { modules }`.
Desktop only; on a phone it does nothing.

A server, a sync tool or a chat app often keeps running with its window
closed, as an icon near the clock. Clicking the icon shows the window again;
right-clicking opens a menu.

## Before you start

```toml
# Cargo.toml
[features]
default = ["system_tray"]
system_tray = ["rdil/system_tray"]
```

```rust
// build.rs: the SystemTrayIcon element
rdilc::build::app(&["main.dil"], &rdilc::build::Options { modules: vec!["tray".to_string()], ..Default::default() });
```

## An icon with a menu

```dil
Server : ApplicationWindow {
    id: app
    property bool quiet: false
    property int clients: 0

    SystemTrayIcon {
        id: tray
        shown: true
        tooltip: "My Server: {app.clients} connected"
        closeHidesWindow: tray.available        // the window's X hides it instead of quitting
        menu: [
            TrayMenuItem { id: "show", text: "Show" },
            TrayMenuItem { id: "quiet", text: "Quiet", checkable: true, checked: app.quiet },
            TrayMenuItem { separator: true },
            TrayMenuItem { id: "quit", text: "Exit" }
        ]
        onActivated: (reason) => {
            if reason == SystemTrayIcon.Trigger { tray.toggleWindow() }    // a left click
        }
        onTriggered: (id) => {
            if id == "quit" { tray.quit() }
            else if id == "show" { tray.showWindow() }
            else if id == "quiet" { app.quiet = !app.quiet }
        }
    }

    Button {
        text: "Tell me"
        onClicked: { tray.showMessage("Done", "3 files received", SystemTrayIcon.Information) }
    }
}
```

- `shown` puts the icon in the tray. `icon: ""` uses the app's own icon; a
  PNG or JPEG path uses that picture.
- `menu` is a list of `TrayMenuItem`s: each has an `id` that comes back in
  `onTriggered`. `parent: "more"` hangs an item in a submenu under the item
  with id `more`.
- `closeHidesWindow` makes the window's close button hide the window rather
  than end the app. `tray.quit()` really ends it.
- `showMessage(title, text, icon)` shows a desktop notification from the
  tray.
- `available` is false where there is no tray (a phone, a Linux desktop
  without one); then keep the normal behaviour.

## Starting hidden

An app that should start in the tray, with no window, calls
`rdil_ui::app_window::set_start_hidden(cx, true)` from `main()`, in `app.with_cx`, before
`run()`.

## Per desktop

- **Windows**: the notification area. Windows 11 puts a new icon in the
  overflow (the `^`) until the person pins it.
- **Linux**: KDE, XFCE, Cinnamon, MATE, LXQt and Budgie show it; GNOME needs
  the AppIndicator extension.
- **macOS**: a menu-bar item; a click opens the menu.

## Going further

- [System tray reference](../REFERENCE.md#the-system-tray-systemtrayicon-and-rdil_tray)

## Next

[24. Starting programs](24-processes.md)
