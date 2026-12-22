# 19. Push messages: rdil::push

**Module:** `rdil-push` — messages your server sends to the phone through
Firebase Cloud Messaging (FCM), even with the app closed. **Switch it on:**
the `push` feature and `push_config` in `[package.metadata.rdil]`. Android only.

"You have a new message" while the app is closed: the server cannot reach
the phone directly, so it sends the message to Google's FCM, which delivers it.
Your app gets a **token** — the phone's address on FCM — and gives it to your
server.

## Before you start

1. Create a project in the Firebase console, add an Android app with your
   package name, and download its `google-services.json`.
2. In `Cargo.toml`:

   ```toml
   # Cargo.toml
   [features]
   default = ["push"]
   push = ["rdil/push"]

   [package.metadata.rdil]
   push_config = "google-services.json"
   ```

The first configure downloads a pinned Firebase Messaging library. No Gradle
is involved. `PUSH` also brings `NOTIFICATIONS` and `BACKGROUND_WORK`. It adds
about 2.2 MB to the APK, which is why it is a separate word.

## Step 1 — Send the token to your server

```rust
fn setup_push(cx: &mut rdil_ui::Cx) {
    rdil::push::set_token_hook(cx, Some(|cx, token| {
        my_server::register_device(cx, token);  // your own request
    }));
}
```

The token can change; the hook is called again when it does.

## Step 2 — Receive messages

```rust
rdil::push::set_message_hook(cx, Some(|cx, m| {
    inbox::add(cx, &m.get("id"));               // a data key your server sent
}));
```

Every message reaches this hook: at once if the app is running, or the next
time it runs.

Topics let one send reach many phones: `rdil::push::subscribe("news")`.

## With the app closed

Without any of your Rust running, two kinds of message still do something:

- A message with a **notification** part is shown by the system; its tap
  reaches `rdil::notify`'s tap hook ([16](16-notifications.md)).
- A data message with `dil_title` and `dil_body` keys posts a notification;
  one with `dil_task` runs that [background task](17-background-work.md).

## Sending, for testing

The Firebase console's "Send test message" takes the token (log it from the
token hook). A real server uses FCM's HTTP v1 API.

## Going further

- [Push reference](../REFERENCE.md#push)
- `samples/notifywork`

## Next

[20. Keeping an app alive](20-keep-alive.md)
