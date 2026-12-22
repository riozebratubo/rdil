# 11. Files: ZIP archives and XML

**Modules:** `rdil-zip` (read and write `.zip` files) and `rdil-xml` (read XML).
**Switch them on:** the `zip` and `xml` features (`zip = ["rdil/zip"]`, `xml = ["rdil/xml"]`
in the app's `Cargo.toml`); the code reaches them as `rdil::zip` and `rdil::xml`.

Two everyday file formats. A `.zip` is many files packed into one — backups,
e-books (an EPUB is a zip), downloaded bundles. XML is a text format of tags,
`<book title="Dune"/>`, still found in feeds, office files and e-books.

## Reading a zip

```rust
use rdil::zip::Archive;

fn list_zip(path: &str) {
    let mut zip = Archive::new();
    if !zip.open(path) {
        println!("cannot open: {}", zip.error());
        return;
    }

    for e in zip.entries() {                                  // every file inside
        println!("{}, {} bytes", e.name, e.size);
    }

    let mut readme = Vec::new();
    if zip.read_named("README.txt", &mut readme, 64 << 20) {  // one file, unpacked (up to 64 MB)
        println!("README is {} bytes", readme.len());
    }
}
```

Opening a zip reads only its table of contents. A file inside is unpacked only
when you `read()` it, so a big archive opens instantly.

## Writing a zip

A backup of the app's database and a text file:

```rust
use rdil::zip::{Method, Writer};

fn make_backup(zip_path: &str, db_path: &str) -> bool {
    let mut zip = Writer::new();
    if !zip.open(zip_path, false) {
        return false;                                          // zip.error() says why
    }
    zip.add_file("notes.db", db_path, Method::Auto, 6);        // a file from disk
    zip.add("about.txt", b"Backup made by My App", Method::Auto, 6);
    zip.close()                                                // false if anything failed
}
```

Always check what `close()` returns: it is the moment the archive is finished.

To let the person save or send the backup, see `FileDialog` in
[The platform](05-the-platform.md#picking-a-file), or
`rdil_ui::screen::platform::share_file()`.

## Reading XML

`rdil::xml::Reader` walks a document **one piece at a time**: a start tag, some
text, an end tag. You look at each piece and keep what you want:

```rust
use rdil::xml::{Reader, Token};

// <library><book title="Dune" year="1965"/><book title="Emma" year="1815"/></library>
fn list_books(text: &str) {
    let mut xml = Reader::new(text.as_bytes());
    while !xml.at_end() {
        if xml.read_next() != Token::StartElement {
            continue;                                          // skip text, end tags, comments
        }
        if xml.name() == "book" {
            println!("{} ({})", xml.attribute("title"), xml.attribute("year"));
        }
    }
    if xml.has_error() {
        println!("broken XML at line {}: {}", xml.error().line, xml.error().message);
    }
}
```

This is the shape of a stream reader.

Two things to remember:

- The reader keeps its own copy of the bytes you give it, so the text may go
  once it is made.
- `name()`, `attribute()` and `text()` hand you `&str`s into what the reader holds —
  copy them (`.to_string()`, as above) if you keep them past the next `read_next()`;
  the compiler says so if you forget.
- A broken document stops at the error, and everything before it was read
  correctly.

## Both together: an EPUB's table of contents

An EPUB is a zip with an XML file, `META-INF/container.xml`, saying where the
book's contents are:

```rust
use rdil::xml::{Reader, Token};
use rdil::zip::Archive;

fn epub_root(path: &str) -> String {
    let mut zip = Archive::new();
    let mut bytes = Vec::new();
    if !zip.open(path) || !zip.read_named("META-INF/container.xml", &mut bytes, 1 << 20) {
        return String::new();
    }
    let mut xml = Reader::new(&bytes);
    while !xml.at_end() {
        if xml.read_next() == Token::StartElement && xml.name() == "rootfile" {
            return xml.attribute("full-path").to_string();
        }
    }
    String::new()
}
```

## Safety

Both treat files as untrusted: a damaged or hostile zip cannot make the app
read past the file or allocate gigabytes, and a hostile XML cannot nest
forever. You still check the return values.

## Going further

- [ZIP and XML reference](../REFERENCE.md#rdil_zip)
- [12. Documents](12-documents.md) — showing an HTML chapter or a book

## Next

[12. Documents](12-documents.md)
