# 18. Alarms: rdil::alarm

**Module:** `rdil-alarm` — an alarm clock's alarm: exact, wakes the device,
opens the app over the lock screen, rings with the app closed, and offers
Snooze. **Switch it on:** the `alarms` feature (it brings
`notifications` and `background_work` along).

A scheduled notification ([16](16-notifications.md)) appears *about* when you
asked and makes the usual notification sound. An **alarm** must do much more:
fire at the exact minute while the phone sleeps, show over the lock screen,
ring at the alarm volume, and take a Snooze button. That is `rdil::alarm`.

## Before you start

```toml
# Cargo.toml
[features]
default = ["alarms"]
alarms = ["rdil/alarms"]
```

and in `AndroidManifest.xml`, the activity must be **`dil.DilActivity`**
(rdil's own activity, which can show over the lock screen) with
`android:launchMode="singleTask"`.

## Step 1 — Set an alarm

```rust
use rdil::alarm::{Action, Alarm};

fn set_wake_up(when_unix_ms: i64) {
    let a = Alarm {
        id: 1,                                    // setting id 1 again replaces it
        at_unix_ms: when_unix_ms,
        title: "Alarm".into(),
        body: "07:00 · Work".into(),
        payload: "ring/1".into(),                 // handed back to your code
        task: "ring".into(),                      // the task that rings (step 2)
        actions: vec![Action::new("snooze", "Snooze"), Action::new("dismiss", "Dismiss")],
        ..Alarm::default()
    };
    if !rdil::alarm::set(&a) {
        fall_back_to_notification();              // no alarm clock here (the preview, ...)
    }
}
```

`rdil::alarm::cancel(1)` removes it.

## Step 2 — The ring is a task

When the alarm goes off, rdil starts the **task** you named — a registered task, as
in [background work](17-background-work.md) — with no screen needed. The task
starts the sound and answers `Pending`; it ends when the ringing ends:

```rust
thread_local! {
    static RING: std::cell::RefCell<Option<rdil::work::Finisher>> = const { std::cell::RefCell::new(None) };
}

fn ring(_cx: &mut rdil_ui::Cx, t: &mut rdil::work::Task) -> rdil::work::Result {
    start_ringing();                // rdil::audio with Usage::Alarm, a vibration pattern
    RING.with_borrow_mut(|r| *r = Some(t.finisher()));
    rdil::work::Result::Pending     // not finished yet
}

fn stop_ringing_and_finish() {
    stop_ringing();
    if let Some(f) = RING.with_borrow_mut(|r| r.take()) {
        f.finish(rdil::work::Result::Success);
    }
}

// with the app's other tasks: rdil::work::register_task("ring", ring);
```

## Step 3 — Snooze and Dismiss

```rust
rdil::alarm::set_action_hook(cx, Some(|_cx, a| {
    if a.action == "snooze" {
        snooze_ten_minutes();
    } else {
        stop_ringing_and_finish();
    }
}));
```

## Ringing like an alarm

- Play through the alarm stream so the alarm volume (and Do Not Disturb's
  alarm rule) applies: `rdil::audio::StreamOptions { usage: Usage::Alarm, .. }`.
- `rdil_ui::screen::platform::vibrate_pattern(...)` vibrates in a repeating pattern;
  `stop_vibration()` stops it.
- When the ring is over, call `rdil::alarm::show_over_lock_screen(false)` so
  the phone goes back behind its lock screen.

## On Windows

The alarm is a scheduled task that wakes the computer and shows an alarm
toast with your buttons; your task rings in a hidden instance of the app. Make
the app `single_instance` in `WindowsManifest.json`.

## Going further

- [Alarms reference](../REFERENCE.md#alarms) — permissions, Android 14's
  full-screen rule, reboots and time-zone changes

## Next

[19. Push messages](19-push.md)
