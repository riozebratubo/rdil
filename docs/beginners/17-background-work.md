# 17. Background work and downloads: rdil::work

**Module:** `rdil-work` — code the system runs later, even with the app
closed, and downloads that keep going. **Switch it on:** the `background_work`
feature (and `downloads` for the system's downloader).

"Check for new messages every hour." "Upload this when there is Wi-Fi."
"Download this big file even if I close the app." A phone does not let apps
run whenever they like; it runs them when it suits the battery. `rdil::work`
asks the system (Android's JobScheduler, Windows' Task Scheduler) to run a
piece of your Rust when the conditions you give are met.

## Before you start

```toml
# Cargo.toml
[features]
default = ["background_work"]
background_work = ["rdil/background_work"]
```

## Step 1 — Write a task

A **task** is a Rust function with a name, registered before anything runs:

```rust
// tasks.rs
pub fn sync(_cx: &mut rdil_ui::Cx, _t: &mut rdil::work::Task) -> rdil::work::Result {
    let q = rdil_net::Request::new(rdil_net::Method::Get, "https://example.com/feed");
    let r = rdil_net::send_blocking(&q, rdil_net::SyncHooks::default()); // waiting is fine: a task has its own thread
    if !r.ok() {
        return rdil::work::Result::Retry;               // the system tries again later
    }
    save_feed(&r.body);
    rdil::work::Result::Success
}

/// Every task, by name, before anything runs: call it first thing in main().
pub fn register_tasks() {
    rdil::work::register_task("sync", sync);
}
```

A task may run while the app is open, in the background, or **long after it
was closed** — then in a process started just for it, with no screen. So a
task never touches a screen. It may use files, the network, the database and
notifications.

It answers one of:

| | |
| --- | --- |
| `Success` | done |
| `Retry` | could not now (offline, server busy): try again later |
| `Failure` | give up |

## Step 2 — Schedule it

From a screen:

```dil
SyncButtons : Column {
    Button { text: "Sync soon"; onClicked: { Work.schedule("sync", "", 30000) } }           // in about 30 s
    Button { text: "Sync every hour"; onClicked: { Work.schedulePeriodic("sync", "", 3600000) } }
    Button { text: "Stop syncing"; onClicked: { Work.cancel("sync") } }
}
```

or from Rust, with conditions:

```rust
let q = rdil::work::Request {
    task: "sync".into(),
    period_ms: 3_600_000,     // every hour (Android will not go below 15 minutes)
    network: true,            // only with a network
    ..Default::default()
};
rdil::work::schedule(&q);
```

Scheduling the same task again **replaces** the earlier request, so it is
safe to call every time the app starts.

## Trying a task

The desktop preview schedules nothing. To run a task right away — in the
preview or from a test — call it by name:

```rust
rdil::work::run("sync", "", None);
```

## Downloads

Two kinds:

- **The system's downloader** (`downloads`): Android's DownloadManager,
  Windows' BITS. It keeps going with the app closed and shows its own
  progress. Best for big public files.
- **`rdil_net` inside a task** (`background_work`): sends your own headers
  (a sign-in token), and resumes where it stopped.

From a screen:

```dil
Downloader : Column {
    property int job: 0
    Button {
        text: "Download the map"
        onClicked: { job = Work.systemDownload("https://example.com/map.zip", "Download/map.zip", "City map") }
    }
    Button { text: "Cancel"; enabled: job != 0; onClicked: { Work.cancelDownload(job); job = 0 } }
}
```

Keep the id in an `int` property, as here.

## Going further

- [16. Notifications](16-notifications.md) — tell the person the work is done
- [20. Keeping an app alive](20-keep-alive.md) — when "some time later" is
  not soon enough
- [Background work reference](../REFERENCE.md#background-work)

## Next

[18. Alarms](18-alarms.md)
