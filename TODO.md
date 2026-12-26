# Hippocodex v2 — TODO

Canonical design: [`docs/`](docs/README.md) · Phases: [`ROADMAP.md`](ROADMAP.md)

## M0 — Spike (do first)

- [ ] Create throwaway spike crate; try `gpui-pdf` 0.8.3 on a **stock pinned GPUI line** (`gpui-pre 0.3` per its requirement vs crates.io `gpui 0.2.2`) — record build friction on Linux + one other platform
- [ ] Assemble 20-PDF evaluation corpus (text, scanned, encrypted RC4/AES-128/AES-256, bare-widget + NeedAppearances forms, map, 800-page, rotated, CJK/RTL, malformed) under `tests/fixtures/` plan — generate fresh, do not copy Kitab fixtures (AGPL)
- [ ] Answer SPIKE_GPUI_PDF.md Q1–Q6 with evidence (corpus pass rate, selection-geometry fit, perf vs budgets, fork cost)
- [ ] Record decision: adopt dependency / fork-vendor / own adapter (reference-only) as amendment to `docs/adr/0001-stack.md`

## M1 — Reader skeleton

- [ ] Cargo workspace: crates listed in ARCHITECTURE.md; workspace version single-source; edition/MSRV ≥ Hayro's (1.92+); `unsafe_code = "deny"`
- [ ] `hippo-core`: DocumentId/blob/locator/mark models, engine traits — zero engine/UI/DB deps
- [ ] `hippo-pdf`: Hayro open/render (`render_page_rgb`/`render_tile_rgb`), custom text Device (per-char boxes), outline/links, password unlock flow
- [ ] `hippo-pdf` (lopdf side): form normalisation path + annotated-copy writer with Hayro re-parse gate
- [ ] `hippo-ui`: window/tabs shell, virtualised reader (soft-preview→sharp tiles, byte-LRU), TOC/thumbnails/bookmarks sidebar, find bar, stale-bitmap-on-zoom
- [ ] `hippo-bench` v0: time-to-first-page, scroll, idle CPU on corpus docs; publish first baseline in docs/perf/
- [ ] CI on PRs from day one: fmt, clippy `-D warnings`, tests, `cargo deny` **incl. advisories**, source-hygiene script (SPDX headers, theme-only colours, file-size budget); record first green hosted run
- [ ] Fuzz targets v0: hayro-render entry, lopdf round-trip; nightly campaign wiring (corpus committed)

## M2 — Library & store

- [ ] `hippo-store`: CAS blobs, SQLite schema v1 (DATA_MODEL.md), forward migrations + snapshot tests, transactional `page_texts`+FTS5, jobs table
- [ ] Import (dialog + drag-drop), collections/tags (canonicalised), trash+undo, watched folders
- [ ] Library search UI w/ provenance snippets; typo fallback
- [ ] Reading state + session/tab restore; single-instance argv forwarding
- [ ] Perf smoke: 1k/10k-doc search suites (ignored in normal CI, nightly)

## M3 — Markdown, notes, marks

- [ ] `hippo-md`: pulldown-cmark → sanitised block tree, syntax highlighting; split edit/preview; external-reload detection
- [ ] EPUB/TXT reflow viewer (guarded parsers); CSV/TSV table view; docx/xlsx/pptx text extraction into FTS
- [ ] Versioned notes: revision-checked autosave, attachments (blobs), history UI
- [ ] Marks: selection→highlight/underline/strike/squiggle + note; Marks pane; lopdf live-annotation + flattened export

## M4 — Tools, CLI, bundle

- [ ] `hippo-cli`: info/text/markdown/search/render/pages/merge/split/rotate/compress/annotate — `--json`, stable exit codes, never-mutate-inputs tests; ship agent-skill doc
- [ ] Bundle v2: manifest + SQLite backup API + hash-verified transactional import (tamper tests)
- [ ] Reading stats; command palette completeness; print via OS dialog

## M5 — Release

- [ ] release.yml: Linux .deb/.tar.gz/AppImage, macOS .dmg, Windows zip+installer; SHA256SUMS; clean-machine install tests
- [ ] Manual update check (Settings→About), opt-in only; signing-key custody doc before any updater
- [ ] CHANGELOG.md, NOTICE (deps + Kitab clean-room acknowledgement), PRIVACY.md if any network surface exists

## Later (P2 — each needs an ADR first)

- [ ] Encrypted vault workspaces (criteria in ADR-0003)
- [ ] OCR evaluation (pure-Rust first; native Tesseract only as documented opt-in)
- [ ] PDF signing/verification — clean-room on RustCrypto CMS crates, never copied from Kitab (AGPL)
- [ ] TTS, i18n content, CBZ/DjVu/XPS format decisions, accessibility pass, self-updater
