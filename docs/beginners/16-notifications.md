# 16. Notifications: rdil::notify

**Module:** `rdil-notify` — system notifications now, at a set time, or
repeating, and what happens when one is tapped. **Switch it on:**
the `notifications` feature; the code reaches it as `rdil::notify`.

A notification is the message that appears in the phone's notification shade
(or in Windows' notification centre), even when your app is closed.

## Before you start

```toml
# Cargo.toml
[features]
default = ["notifications"]
notifications = ["rdil/notifications"]
```

That one word adds everything Android needs (the receivers that show a
scheduled notification while your app is closed, and after a reboot) to a copy
of the manifest the build makes; your own `AndroidManifest.xml` needs no
changes. Without the word — and in the desktop preview — a notification is
written to the log and shown as a toast, so screens still work.

## From a screen

Everything a screen needs is in the `Notification` global:

```dil
Reminders : ColumnLayout {
    Label { text: Notification.permitted ? "Notifications are on" : "Notifications are off" }

    Button {
        text: "Allow notifications"
        visible: !Notification.permitted
        onClicked: { Notification.requestPermission() }
    }
    Button {
        text: "Now"
        onClicked: { Notification.show("Saved", "3 files were saved", "open:files") }
    }
    Button {
        text: "In one hour"
        onClicked: { Notification.scheduleIn("Stand up", "You have been sitting for an hour", 3600000) }
    }
    Button {
        text: "This time tomorrow"
        onClicked: { Notification.schedule("Backup", "Time for the weekly backup", Date.now().addDays(1)) }
    }
    Button { text: "Cancel all"; onClicked: { Notification.cancelAll() } }

    Label { text: "Last tapped: {Notification.lastTap}" }
}
```

- `show(title, body, payload)` shows one now.
- `scheduleIn(title, body, milliseconds)` and `schedule(title, body, date)`
  show one later — **even if the app is closed** by then, and after a reboot.
- The **payload** (`"open:files"`) is a string of your choosing that comes
  back when the person taps the notification, so the app can open the right
  page. `Notification.lastTap` is the last one tapped.

## Permission

From Android 13, an app must ask before it may show notifications.
`Notification.requestPermission()` shows the system's question;
`Notification.permitted` follows the answer. Ask at a moment that makes sense
to the person ("Remind me?"), not as soon as the app starts.

## From Rust

Rust has more control: channels, progress bars, repeating notifications, and a
hook for taps:

```rust
use rdil::notify::{Channel, Importance, Notification, Tap};

fn setup_notifications(cx: &mut rdil_ui::Cx) {
    // Android groups notifications in "channels" the person can switch off one by one.
    rdil::notify::create_channel(cx, &Channel {
        id: "news".into(),
        name: "News".into(),
        description: "Headlines as they happen".into(),
        importance: Importance::High,
    });
    rdil::notify::set_tap_hook(cx, Some(on_tap));
}

fn on_tap(cx: &mut rdil_ui::Cx, t: &Tap) {
    open_page(cx, &t.payload);                 // on the frame thread
}

fn backup_finished(cx: &mut rdil_ui::Cx, photos: i32) {
    let n = Notification {
        channel: "news".into(),
        title: "Backup done".into(),
        body: format!("{photos} photos"),
        payload: "open:backups".into(),
        ..Notification::default()
    };
    rdil::notify::show(cx, &n);
}
```

Showing a notification with the same `id` again **replaces** it — that is how
a progress bar moves (`progress`, `progress_max`, `ongoing`).

## The small icon

Android draws a notification's small icon in white. Ship one as
`res/drawable-*/ic_notification.png` — white on a transparent background —
or the app's launcher icon is used and shows as a plain square.

## Going further

- [17. Background work](17-background-work.md) — running code later, with
  the app closed
- [18. Alarms](18-alarms.md) — an alarm clock that rings over the lock screen
- [Notifications reference](../REFERENCE.md#notifications)
- `samples/notifywork` — notifications, work and downloads together

## Next

[17. Background work](17-background-work.md)
