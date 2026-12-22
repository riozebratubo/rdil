# 26. Translations: dTr and catalogs

**Modules:** `rdil-ui` (`dTr`, the active language, number and date
formats) and `rdilc` (compiling catalogs).
**Switch it on:** nothing to switch on.

An app that speaks the person's language: every piece of text they read is
written through `dTr()`, translated in a `.po` file, and compiled into the
app.

## Step 1 — Mark the text

```dil
Inbox : Column {
    property int unread: 3
    property real total: 1234.5

    Text { text: dTr("Inbox") }
    Text { text: dTr("%n unread message(s)", "", unread) }     // plurals
    Text { text: dTr("Total: %1").arg(total.toLocaleString()) }
}
```

- `dTr("Inbox")` is "the text *Inbox*, translated".
- With a number as the third argument, `%n` is that number, and the
  translation can have a different form for one, few and many — "1 unread
  message", "3 unread messages", and whatever your language needs.
- `toLocaleString()` writes a number the local way: `1,234.50` in English,
  `1.234,50` in Portuguese.

Only text a person reads needs `dTr`. Ids, file names and keys do not.

## Step 2 — Extract the strings

rdilc does not extract strings yet. Until it does, DIL's compiler does it from the same
`.dil` files (they are the same language):

```powershell
dilc --extract-strings build\app.pot hello.dil settings.dil
```

writes every `dTr` text into a `.pot` file (a template).

## Step 3 — Translate

Copy `app.pot` to `pt_BR.po` (or `fr.po`, `de.po`, ...) and fill in the
translations with any `.po` editor — Poedit is a good free one — or by hand:

```
msgid "Inbox"
msgstr "Caixa de entrada"
```

Leave out a translation and the English text is shown: a half-translated
catalog is never broken.

## Step 4 — Compile them into the app

List each `.po` in `build.rs`'s `translations`; the build turns each into a table in
the app (a language you do not list costs nothing):

```rust
// build.rs
rdilc::build::app(&["hello.dil"], &rdilc::build::Options {
    translations: vec!["i18n/pt_BR.po".to_string()],
    ..Default::default()
});
```

The app follows the phone's language. Changing the language re-translates
every `dTr` on screen at once — no restart. The desktop preview does not get
the catalogs, so it shows the source text.
[Creating an app, step 9](../CREATING_AN_APP.md#10-step-9--other-languages)
shows a complete app translated, including choosing the language in the app.

## Tips

- Write whole sentences. `dTr("Delete") + " " + name` cannot be translated
  well; `dTr("Delete %1").arg(name)` can, because the translator can move
  `%1`.
- Leave room. German and Portuguese are often a third longer than English.
- Try the app in a right-to-left language once: rdil mirrors layouts for
  Arabic and Hebrew ([Mirroring](../REFERENCE.md#mirroring-and-right-to-left)).

## Going further

- [Translations reference](../REFERENCE.md#translations)
- [Dates and calendars](../REFERENCE.md#dates-and-calendars)

## Next

[27. Testing](27-testing.md)
