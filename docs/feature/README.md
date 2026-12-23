# Hippocodex feature guides

![Hippocodex — Read · Search · Explore](../../assets/brand/hippocodex-wordmark-bg.png)

User-facing guides to each major feature: what it does, how to use
it, and where it lives in the code. Design/implementation references
stay in the top-level docs (`../LIBRARY.md`, `../ARCHITECTURE.md`,
`../SEARCH.md`, `../DOCTOOLS.md`, `../OCR.md`); these pages are the
“how do I…” layer on top of them.

| Guide | Covers |
|---|---|
| [Library](library.md) | Importing, collections/tags, trash, bundles, workspaces, the detail pane |
| [Notes](notes.md) | Rich-text notes, versions, tags, attachments, linked Markdown notes |
| [PDF reader](pdf-reader.md) | Rendering/zoom, text selection, highlights & marks, tabs and split view, focus mode |
| [Search](search.md) | Query syntax, ranking, notes-in-search, extraction quality |
| [OCR](ocr.md) | Recognizing scanned pages (native Tesseract, opt-in build) |
| [Encrypted vaults](vault.md) | Creating, locking, and encrypting workspaces |
| [Tools](tools.md) | Offline converters (merge, split, compress, OCR-free utilities) |

Cross-cutting invariants every feature relies on: everything is
offline (no accounts, telemetry, or network calls in core flows);
library documents are content-addressed and immutable (edits become
new versions or new notes, never in-place blob rewrites); Markdown
is the canonical storage for note text.
