# 21. The photo library: rdil::media

**Module:** `rdil-media` — the device's photos and videos: albums, items,
thumbnails, sharing, trash, moving. **Switch it on:** the `media_library`
feature.

A gallery, a backup tool or a photo picker of your own needs the phone's
photo library. On Android that is MediaStore; on a computer, `rdil::media`
works over a folder of pictures (your Pictures folder, or one you choose),
so you can build and test a gallery without a phone.

## Before you start

```toml
# Cargo.toml
[features]
default = ["media_library"]
media_library = ["rdil/media_library"]
```

and in `AndroidManifest.xml`, the permission to read pictures:

```xml
<uses-permission android:name="android.permission.READ_MEDIA_IMAGES" />
<uses-permission android:name="android.permission.READ_MEDIA_VIDEO" />
<uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />
```

## Step 1 — Ask for access

```rust
fn make_sure_we_can_read() {
    if rdil::media::access() != rdil::media::Access::All {
        rdil::media::request_access();   // the system's question; check again when the app comes back
    }
}
```

## Step 2 — Albums and pictures

An **album** is a folder (`"DCIM/Camera/"`, `"Pictures/Screenshots/"`):

```rust
for a in rdil::media::albums().unwrap_or_default() {              // newest first
    println!("{}: {} items", a.name, a.count);
}

let q = rdil::media::Query { folder: "DCIM/Camera/".into(), ..Default::default() }; // "" for everything
let items = rdil::media::items(&q).unwrap_or_default();            // newest first
```

Every call **waits** for the answer, so call them from a thread of your own
(see [Talking to Rust](06-talking-to-cpp.md#4-work-on-another-thread-a-poster))
and post the results to the screen.

## Step 3 — Show them

Call `rdil::media::register_image_providers()` once, from `main()`. Then
a screen shows a thumbnail or a full picture by the item's `key()`
(`"i123"` for an image, `"v45"` for a video):

```dil
Thumb : Item {
    property string key: ""
    width: 120; height: 120

    Image {
        anchors.fill: parent
        source: "image://dilthumb/" + key           // the system's cached thumbnail
        asynchronous: true
        fillMode: Image.PreserveAspectCrop
        sourceSize.width: 120 * Screen.devicePixelRatio
    }
}
```

`image://dilmedia/<key>` is the picture itself, decoded at the size asked
for. Both are loaded on a worker thread, so scrolling stays smooth.

## Step 4 — Share, trash, move

```rust
rdil::media::share(&[items[0].clone(), items[1].clone()], "Share");        // the share sheet
rdil::media::trash(&[items[0].clone()], true);                              // the system trash (30 days)
rdil::media::move_to(&[items[1].clone()], &rdil::media::album_folder_for("Trip")); // into "Pictures/Trip/"
```

## Noticing changes cheaply

`rdil::media::generation()` is a number that grows whenever anything in the
library changes. Remember the last one you saw; when it moved, ask only for
what is new with `Query { since_generation, .. }`. `rdil::media::ids()` lists every
item's id (nothing else), to find what was deleted.

## On a computer

The same calls run over a folder: `rdil::media::set_desktop_root(path)`, or the
`DIL_MEDIA_ROOT` environment variable, or else your Pictures folder. Each
subfolder is an album. That is enough to develop and test a gallery in the
preview.

## Going further

- [The photo library reference](../REFERENCE.md#the-photo-library-rdil_media)
- [Keep-alive](20-keep-alive.md), for a backup that runs on with the app closed

## Next

[22. More than one window](22-windows.md)
