# 12. Documents: HTML pages, books and PDFs

**Modules:** `rdil-doc` (lays out and paginates HTML, like an e-book reader)
and `rdil-pdfium` (links Google's PDFium for PDF pages). **Switch it on:**
`rdil::doc` needs the `doc` feature; PDF needs the `pdfium` feature.

A `Text` element is for labels and paragraphs. For a whole **document** —
an HTML chapter with headings, lists, tables and pictures, shown as pages you
turn — use `DocumentPage`.

## Showing an HTML chapter

```dil
Reader : ColumnLayout {
    property string chapter: "<h1>Chapter 1</h1><p>It was a <b>bright</b> cold day in April.</p><ul><li>one</li><li>two</li></ul>"
    property int page: 0

    DocumentPage {
        id: doc
        Layout.fillWidth: true
        Layout.fillHeight: true
        text: chapter               // the HTML
        font.pixelSize: 16
        margin: 20
        lineHeight: 1.2
        paged: true                 // pages you turn; false is one long column
        currentPage: page
    }

    RowLayout {
        Button { text: "‹"; enabled: page > 0; onClicked: { page -= 1 } }
        Label { Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; text: "{page + 1} / {doc.pageCount}" }
        Button { text: "›"; enabled: page + 1 < doc.pageCount; onClicked: { page += 1 } }
    }
}
```

- `text` is the HTML. Inline `<style>` blocks and `style="..."` attributes
  work; external stylesheets are ignored.
- `paged: true` cuts it into pages the size of the element; `pageCount` says
  how many there are, `currentPage` picks one.
- `paged: false` shows one tall column instead — put it in a `Flickable` or
  `ScrollView` to scroll it.

## Links and pictures

`doc.linkAt(x, y)` and `doc.imageAt(x, y)` tell you what is at a point, from
a tap handler. Pictures come from your app (usually from the EPUB's zip — see
[ZIP](11-zip-and-xml.md)); until you provide them, each picture is drawn as a
light placeholder box. The reference shows how: `rdil::doc::Pictures` and
`set_pictures()`.

## A whole book

A book is many chapters, and "page 212" is a fact about all of them. For
that, your Rust does the pagination by implementing `rdil::doc::PageSource` and
registering it with `rdil::doc::add_page_source(name, book)`; the screen then
shows it by name:

```dil fragment
DocumentPage { anchors.fill: parent; source: bookHandle; currentPage: bookPage }
```

## PDF pages

rdil does not draw PDFs itself; it links **PDFium**, the PDF engine Chrome uses.
Ask for it in the build:

```toml
# Cargo.toml
[features]
default = ["pdfium"]
pdfium = ["rdil/pdfium"]
```

The first configure downloads a pinned PDFium build (and on Windows ships
`pdfium.dll` beside the exe). Your Rust then renders pages with `rdil::pdfium`
(`Document::open`, `Page::render_bgra`; `raw()` reaches PDFium's own C API) inside a
**sized image provider**, and the screen shows them as ordinary images:

```rust
// main.rs, before the screen runs:
rdil_ui::pictures::add_image_sized_provider("pdfpage", render_pdf_page);

/// id is what follows "image://pdfpage/": say "<document>/<page>". The page, rendered
/// want_w pixels wide: (RGBA pixels, width, height).
fn render_pdf_page(id: &str, want_w: i32, _want_h: i32) -> Option<(Vec<u8>, i32, i32)> {
    let (path, page) = id.rsplit_once('/')?;
    let doc = rdil::pdfium::Document::open(path, None).ok()?;
    let p = doc.page(page.parse().ok()?)?;
    let (pw, ph) = p.size();
    let (w, h) = (want_w.max(1), ((want_w.max(1) as f64) * ph / pw) as i32);
    let mut px = p.render_bgra(w, h, 0);
    for q in px.chunks_exact_mut(4) {
        q.swap(0, 2); // BGRA -> RGBA
    }
    Some((px, w, h))
}
```

```dil fragment
Image { source: "image://pdfpage/book/7"; asynchronous: true; sourceSize.width: width * Screen.devicePixelRatio }
```

The provider runs on a worker thread, so a slow page never freezes the screen.

## Going further

- [rdil::doc and DocumentPage reference](../REFERENCE.md#rdil_doc-and-documentpage)
- [Pictures from Rust](../REFERENCE.md#pictures-from-rust) — image providers
- `samples/docpage` — a real chapter on screen

## Next

[13. Encryption and secrets](13-crypto-and-secrets.md)
