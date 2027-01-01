# Features — what to pick, what to defer, what to drop

Provenance key: **[H]** Hippocodex v1 · **[K]** Kitab · **[N]** new in v2.
MVP = M1–M4 in ROADMAP.md. Nothing in MVP requires a native library.

## P0 — MVP reader + library

| Feature | Src | Notes |
|---|---|---|
| PDF: virtualised continuous scroll, zoom/fit-width/fit-page, 2-page spread, rotation | H+K | Hayro raster → GPUI textures; stale-bitmap-on-zoom (K) |
| Password-protected PDF unlock prompt | H+K | Locked-state event; password → OS credential store only |
| TOC/outline sidebar, page thumbnails, bookmarks | H+K | Outline via Hayro/lopdf functions; thumbs rendered off-thread |
| Find in document (case/whole-word) | K | On Hayro text layer; hits highlighted on page |
| Text selection + copy | H | Needs custom Hayro Device per-char geometry (hardest P0 item — spike validates) |
| Library: CAS import, drag-and-drop, collections/tags, trash+undo, bulk actions | H | Originals read-only; SHA-256 blobs |
| Library FTS5 search (BM25, phrase/Boolean/field, snippets w/ provenance) | H | Transactional with page-text writes; typo fallback |
| Reading position + session/tab restore | H+K | Per-doc page/zoom/layout persisted |
| Markdown viewer + split edit/preview | K | pulldown-cmark block tree; disk opens read-only (reload on external change), library opens edit via linked note |
| EPUB/TXT viewer (reflow) | K pattern | Via guarded parsers; typography controls later |
| PDF tools: merge/split/rotate/extract text·images·Markdown | H+K | lopdf byte-in/byte-out; CLI-first implementation |
| Command palette (Ctrl+K), themes, single instance | K | Theme tokens in `hippo-theme` only |

**Editing rule (all formats):** disk opens are read-only; library opens
are read + edit via layers over the immutable blob (linked note / marks
overlay), never by mutating the blob or the original file. See
ARCHITECTURE.md principle 6.

## P1 — fast follows (design for, don't block MVP on)

| Feature | Src | Notes |
|---|---|---|
| Marks/highlights/notes on PDF text; export annotated copy | H | lopdf writes live annotations; never mutate source blob |
| Fillable AcroForms (display + host-owns-input editing) | K+gpui-pdf | Hayro draws `/AP` only; lopdf normalises bare widgets/`NeedAppearances` |
| Versioned notes: own structured engine `hippo-notes`, JSON canonical, Markdown import/export (ADR-0004) | H+K pattern | Revision-checked saves + version history in store (live); engine/UI phased per NOTESEDITOR §11 (spike-gated vs gpdoc) |
| Watched folders / “collection from folder” | K | Cheap once CAS import exists — **landed-lite**: poll-import while running, hash-deduped, no sync-delete/collection-from-folder yet |
| Reading stats (today/week, streak) | K | Store session intervals; UI bar chart |
| CLI beyond tools: `info/text/markdown/search/render/pages/sign-verify` | K | `--json`, stable exit codes; agent skill file |
| Hippobundle v2 export/import (unencrypted first) | H | Then encrypted variant (v1 used SQLCipher separately — do not repeat that coupling early) |
| CSV/TSV table viewer, DOCX/XLSX/PPTX text search+preview | H | Guarded parsers; PPTX native drawn slides deferred (below) |
| Print via OS dialog | K pattern | `hippo-print` crate: whole-document CUPS (`lp`, argv only) on Unix + Ctrl+P landed; Windows system-dialog path owed |

## P2 — deferred with explicit re-entry criteria

| Feature | Why deferred | Re-enter when |
|---|---|---|
| Encrypted vault workspaces (SQLCipher + Argon2id-wrapped key) | Largest security surface in v1; needs audit-grade tests | Core store stable ≥1 release; threat model + key-loss UX written |
| OCR (scanned PDFs) | Tesseract is native/static — breaks pure-Rust purity; v1 needed `libclang` + fetched traineddata | A pure-Rust OCR path is evaluated, or OCR is an optional feature with its own packaging story |
| PDF signing/verification (.pfx) | Kitab's `kitab-sign` is AGPL — must be clean-room or built on RustCrypto CMS crates fresh | CLI/tools stable; signing UX + revocation limits documented honestly |
| Native PPTX drawn-slide viewer + presenter mode | v1 spent ~1.5k LOC on parser alone; viewer is a second renderer | Office text extraction proven; only if users demand it |
| Read-aloud (OS TTS) | Per-OS COM/ObjC/dbus glue (K needed a whole crate) | Reader stable; isolate in `hippo-speech` leaf crate |
| i18n (12 locales like K) | Content, not architecture | Locale-file loading + en shipped from day 1; translations follow demand |
| Comics CBZ/CBR, DjVu, XPS, MOBI/FB2 | MuPDF-adjacent breadth; Hayro is PDF-only — each format is its own parser/renderer project | Post-MVP format-by-format decisions; CBZ (images in zip) is cheapest |
| Self-updater | Signing-key custody + infra (v1 RELEASING notes the pain) | Manual GitHub-release check first (opt-in, off by default at startup) |
| Accessibility pass (screen readers) | K lists it as “coming next” despite design claims — do not repeat the claim | GPUI/AccessKit maturity assessed; budget as its own phase |
| Accessibility/notes extras: callouts, Mermaid, math typesetting | Renderer work in GPUI (no DOM) | After Markdown block tree is stable; math via K-style hand-rolled TeX subset |

## Dropped outright

- **Tauri/Svelte/webview stack**, `pdfpage://` protocol, ProseMirror editor.
- **PDFium** (fetched native lib, `unsafe impl Send` confinement tricks) and
  **MuPDF** (AGPL + C build) as shipped engines. Either may still be used
  *in test harnesses only* to generate oracle fixtures (see TESTING.md) —
  never linked into the shipped binary.
- **LibreOffice shell-out conversions** (Word→PDF etc.). Non-deterministic,
  external dependency, violates byte-in/byte-out tools purity.
- **Kitab's vendor patch script** as a day-1 requirement (see ARCHITECTURE.md
  GPUI gate). Patches are added surgically, upstreamed where possible.
- **15-crate sprawl / 9.8k-line UI files / 5-manifest version bumps** — the
  crate list and file-size budget in ARCHITECTURE.md are the ceiling, not floor.
