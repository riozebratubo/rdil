# DocPage

D5's verification app: `dil::doc` and the `DocumentPage` element
(DIL's `dil/doc/`, `dil/runtime/dil_document_page.{h,cpp}`), showing a real book
chapter laid out and paginated.

```
.\build.ps1 samples\docpage -Install
.\tools\preview.ps1 -App samples\docpage
```

Prev / Next turn the page; the header shows the page number and
`DocumentPage.pageCount`.

## The chapter

`chapter_data.cpp` is generated, not written by hand. It holds chapter 15 of "A Philosophy
of Software Design" (`build/d5/books/002/text/part0018.html`, a local
copy), baked into a
C++ string literal so the phone shows the exact same bytes as the preview
with no asset-loading plumbing -- this app's job is to verify layout and
typography, not prove out asset packaging (that is D6's).

To swap in a different chapter:

```
python an app's files <path\to\chapter.html> samples\docpage\chapter_data.cpp kChapterHtml
```

## What this does and does not check

Checks: real HTML/CSS (the chapter's own inline styling; its external
`<link>` stylesheets are ignored),
block and inline layout, line breaking, pagination, and DIL's own font
metrics against the same text.

Does not check: pictures. The chosen chapter has none, and `DocumentPage`
here never calls `set_pictures()`, so a chapter with `<img>` would show
`dil::doc`'s placeholder box for each one rather than the real picture --
that plumbing (an app wiring a `Pictures` provider from its own EPUB/zip
reading) is an app's job, not this stage's.
