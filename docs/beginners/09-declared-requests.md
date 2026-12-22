# 9. Declared requests: `.req` files and the Request element

**Module:** `rdil-net` (`rdil_net::req`) and `rdilc` (which reads `.req`
files). **Switch it on:** list your `.req` files in `build.rs`'s `Options { requests }`,
and add `rdil-net = "1"` to the app's `[dependencies]`.

Writing every request in Rust gets repetitive: the address, the headers, the
timeouts, turning the JSON answer into your own types. A `.req` file
**describes** your API instead, and rdilc writes the Rust for you. A screen then
sends a request with a `Request` element — no Rust at all.

## Step 1 — Describe the requests

Create `api.req` next to your `.dil` file:

```req
Common {
    id: common
    base "https://jsonplaceholder.typicode.com/"
}

ListPosts {
    id: posts
    use request Common
    url "posts"
    param get int "userId"
    result json array path "" {
        type "Post"
        member int    "id"
        member string "title"
    }
}

CreatePost {
    id: newpost
    use request Common
    url  "posts"
    verb post
    param post int    "userId"
    param post string "title"
    body json
    result json object {
        type "Created"
        member int "id"
    }
}
```

Reading it:

- Each block (`Common`, `ListPosts`, `CreatePost`) is one request; its `id` is
  the name a screen uses.
- `Common` has no `url`, so it is never sent itself: it holds what the others
  share. `use request Common` takes everything it says.
- `param get int "userId"` is a typed field sent in the address
  (`?userId=1`); `param post` goes in the body. A field with no default must be
  given before sending.
- `result json array ... { ... }` says what comes back, and which members to
  keep.

## Step 2 — Tell the build

```rust
// build.rs
rdilc::build::app(&["posts.dil"], &rdilc::build::Options {
    requests: vec!["api.req".to_string()],
    ..Default::default()
});
```

and `rdil-net = "1"` in the app's `[dependencies]` (the generated code calls it).

Add `INTERNET` to `AndroidManifest.xml`, as for any network use.

## Step 3 — Send one from a screen

```dil requests
PostsPage : ColumnLayout {
    id: page
    property int    userId: 1
    property string draft:  ""
    property string line:   ""

    Request {
        id: posts
        request: "posts"                   // the id from api.req, checked at build time
        userId: page.userId                // a field, typed: text here would be an error
        onFinished: { page.line = "{result.count} posts" }
        onFailed:   { page.line = "{failure}: {message}" }
    }

    Request {
        id: poster
        request: "newpost"
        userId: page.userId
        title: page.draft
        onFinished: { page.line = "created post {result.id}" }
    }

    Button { text: "Load"; enabled: !posts.busy; onClicked: { posts.send() } }
    TextField { text: page.draft; onTextEdited: { page.draft = text } }
    Button { text: "Post"; onClicked: { poster.send() } }
    Label { text: posts.busy ? "loading…" : page.line }
}
```

- `send()` sends it; `busy`, `progress`, `success` and `failure` can be read
  at any moment, so the screen can show what is happening with bindings.
- `onFinished` runs when the answer came and was understood; `onFailed`
  otherwise, with `failure` (such as `Offline`, `Timeout`, `HttpStatus`) and
  `message`.
- A misspelt request id, a missing field, or a field of the wrong type is a
  **build** error, with a "did you mean".

## From Rust, if you prefer

Each block is also a Rust struct in the module `crate::req`, with a setter per field (named
as the `.req` names it):

```rust
fn load_posts(cx: &mut rdil_ui::Cx, user: i64) {
    let mut r = crate::req::ListPosts::new();
    r.set_userId(user);
    r.send(cx, |_cx, res| {                     // on the frame thread
        if res.success {
            println!("{} posts", res.rows.len());  // rows: Vec<api::Post>
        } else {
            println!("{}", res.summary());       // "HttpStatus 404: Not Found", ...
        }
    }, None);
}
```

## Trying requests by hand

DIL's build also writes each `.req` as a `.http` file and a curl script you can run
yourself, and DIL's preview has a **requests** section that sends one by hand. rdil does
not have either yet.

## Going further

- `samples/api` — the worked example
- [Declared requests reference](../REFERENCE.md#declared-requests-req) —
  headers, authentication, files, `into model`, retries, every option

## Next

[10. SQL databases](10-sql.md)
