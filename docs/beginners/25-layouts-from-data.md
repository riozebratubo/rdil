# 25. Layouts from data: rdil_ui::dynamic and Host

**Module:** `rdil-ui's dynamic, rdil-dyn` — build part of a screen at run time from a JSON
document, for example one your server sends. **Switch it on:** the `dynamic` feature, and in `build.rs` the names of the
components a document may use (`dyn_components`).

Almost all of a rdil app is compiled. But sometimes part of a screen must
change **without a new app release**: a home page your server arranges, this
week's promotion, a form an administrator designs. `rdil_ui::dynamic` builds such a
part from a JSON document and shows it inside a `Host` element.

There is **no code** in a document: only elements, values and the names of
actions your app wrote. A server can rearrange your screen, but it cannot make
your app do anything you did not program.

## Before you start

```toml
# Cargo.toml
[features]
default = ["dynamic"]
dynamic = ["rdil/dynamic"]
```

```rust
// build.rs: documents may use Button and your own StatTile
rdilc::build::app(&["main.dil", "stat_tile.dil"], &rdilc::build::Options {
    modules: vec!["dynamic".to_string()],
    dyn_components: vec!["StatTile".to_string(), "Button".to_string()],
    ..Default::default()
});
```

A document can always use the basic elements (`Item`, `Rectangle`, `Text`,
`Image`, `Row`, `Column`, `Grid`, `Flow`, the layouts). Anything else must be
named after `DYNAMIC`; each name adds its table to the app.

## Step 1 — A document

`layouts/home.json`, packed into the app with `ASSETS`:

```json
{
  "type": "Column", "spacing": 12,
  "children": [
    { "type": "Text", "text": "{@count} new messages", "font": { "pixelSize": 18 } },
    { "type": "Rectangle", "width": "100%", "height": 4, "color": "@accent" },
    { "repeat": "@people", "template": { "type": "Text", "text": "@.name" } },
    { "type": "Button", "id": "refresh", "text": "Refresh", "onClicked": "refresh" }
  ]
}
```

- `type` is the element, and every other key a property, named as in a `.dil`.
- `"@count"` reads the value `count` from the **store** (step 3).
  `"{@count} new messages"` puts it inside text.
- `repeat` makes one copy of `template` per row of the list `people`;
  `"@.name"` is that row's `name`.
- `"onClicked": "refresh"` names an **action** — a name your app handles.

## Step 2 — Show it

```dil
Home : ColumnLayout {
    Host {
        id: board
        Layout.fillWidth: true
        source: "layouts/home.json"            // an asset, or an https:// address
        onAction: (name, nodeId) => {
            if name == "refresh" { board.source = "layouts/home.json" }
        }
    }
    Text {
        visible: board.status == 3              // 3: Error
        text: board.errorString
        color: "red"
    }
}
```

A document with mistakes still shows: an unknown element becomes a red
placeholder, and `errorString` lists the mistakes with where they are
(`children[2].color: '#zz' is not a colour`).

## Step 3 — Fill the store from Rust

```rust
fn fill_home() {
    let store = rdil_ui::dynamic::store();
    let mut s = store.borrow_mut();
    s.set("count", 3.into());                             // "@count" shows 3
    s.set("accent", "#2e9e5b".into());
    let mut row = rdil_json::object();
    row.set("name", "Ada".into());
    s.list("people").append(row);                         // one more copy appears
}
```

Changing a value updates only the elements that read it.

## Documents from the internet

`source: "https://example.com/home.json"` fetches the document. To be sure a
document really comes from you, sign it with an Ed25519 key and set the public
key in the app with `rdil_dyn::set_trusted_key(...)`: then an unsigned or
altered document is refused. The reference shows the `openssl` commands.

## Trying documents quickly

`.\tools\preview.ps1 --layout home.json` puts the file into the screen's first `Host`
and reloads it every time you save it.

## Going further

- [Layouts from data reference](../REFERENCE.md#layouts-from-data) — every
  value form, limits, signing, building a tree in Rust
- `rdilc --dump-schema` lists every element kind and its properties, the document's vocabulary

## Next

[26. Translations](26-translations.md)
