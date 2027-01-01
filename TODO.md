# Hippocodex v2 — TODO

Canonical design: [`docs/`](docs/README.md) · Phases: [`ROADMAP.md`](ROADMAP.md)

## M0 — Spike (do first)

- [x] Create throwaway spike crate; try `gpui-pdf` 0.8.3 on a **stock pinned GPUI line** (`gpui-pre 0.3.12` + `gpui-pre-platform`, nightly build ✅ recorded; stable retest in progress) — Linux only so far, second platform owed
- [x] Assemble spike corpus v0 (01 text+outline, 02 rotated, 03 scanned, 04 encrypted AES-128, 05 AcroForm incl. state-dict checkbox, 06 large-format) — generate fresh, do not copy Kitab fixtures (AGPL). Remaining for full 20: 800-page, CJK/RTL, malformed, RC4/AES-256, NeedAppearances-only
- [x] Answer most of SPIKE_GPUI_PDF.md Q1–Q6 in scorecard G1–G10 (G9 lifecycle harness built, run owed; G6 large-format timing owed)
- [x] Record final decision: adopt dependency / fork-vendor / own adapter (reference-only) as amendment to `docs/adr/0001-stack.md` — draft ready (`docs/adr/0001-amendment-draft.md`, fork path), finalise at gate close — **accepted 2026-12-26** (`docs/adr/0001-amendment-fork-path.md`)

## M1 — Reader skeleton

- [x] Cargo workspace: crates listed in ARCHITECTURE.md; workspace version single-source; edition/MSRV ≥ Hayro's (1.92+); `unsafe_code = "deny"`
- [x] `hippo-core`: DocumentId/blob/locator/mark models, engine traits — zero engine/UI/DB deps
- [x] `hippo-pdf`: Hayro open/render (`render_page_rgb`/`render_tile_rgb`), custom text Device (per-char boxes), outline/links, password unlock flow — per-char boxes still owed via fork Device (see hippo-pdf lib.rs)
- [x] `hippo-pdf` (lopdf side): form normalisation path + annotated-copy writer with Hayro re-parse gate
- [x] `hippo-ui`: window/tabs shell, virtualised reader (soft-preview→sharp tiles, byte-LRU), TOC/thumbnails/bookmarks sidebar, find bar, stale-bitmap-on-zoom, two-page spread
- [x] `hippo-bench` v0: engine open/render/scroll/extract timings; first baseline in `docs/perf/baseline.json` (all within budget). Idle-CPU/window harness still owed
- [x] CI on PRs: fmt, clippy `-D warnings`, tests, `cargo deny` **incl. advisories** (scoped ignores in deny.toml), source-hygiene script (theme-only colours, file-size budget — SPDX headers not adopted); Linux/macOS/Windows matrix in `.github/workflows/ci.yml`. First hosted green run still owed (not yet recorded)
- [ ] Fuzz targets v0: hayro-render entry, lopdf round-trip; nightly campaign wiring (corpus committed)

## M2 — Library & store

- [x] `hippo-store`: CAS blobs, SQLite schema v1 (DATA_MODEL.md), forward migrations + snapshot tests, transactional `page_texts`+FTS5, jobs table; notes/marks/bookmarks APIs; bundle v2 export/import
- [x] Import (dialog + drag-drop), collections/tags (canonicalised), trash — library UI wired to store
- [x] Watched folders (poll-import every 60 s while running, hash-deduped; no sync-delete)
- [ ] Trash undo
- [x] Library search UI w/ provenance snippets (typo fallback still owed)
- [x] Reading state persistence (page+zoom); single-instance argv forwarding (Unix socket)
- [x] Perf smoke: 1k/10k-doc search suites (ignored; release-verified search 39 ms @10k, import ~9 ms/doc)

## M3 — Markdown, notes, marks

- [ ] `hippo-md`: pulldown-cmark → sanitised block tree, syntax highlighting; split edit/preview; external-reload detection (standalone-file viewer; notes editing is `hippo-notes` below)
- [ ] `hippo-notes` per NOTESEDITOR.md §11 phases (0 spike vs gpdoc → 1 headless core → 2 text view → 3 block widgets → 4 host UI → 5 Markdown hardening); store side (body_json/revisions/FTS) already landed in M2
- [ ] EPUB/TXT reflow viewer (guarded parsers); CSV/TSV table view; docx/xlsx/pptx text extraction into FTS
- [ ] Versioned notes: revision-checked autosave, attachments (blobs), history UI
- [ ] Marks: selection→highlight/underline/strike/squiggle + note; Marks pane; lopdf live-annotation + flattened export

## M4 — Tools, CLI, bundle

- [x] `hippo-cli`: info/text/markdown/search/render/pages/merge/split/rotate/compress/annotate/watermark/number/library/workspaces — `--json`, stable exit codes, never-mutate-inputs. Agent-skill doc still owed
- [x] Bundle v2: manifest + SQLite backup API + hash-verified transactional import (tamper tests) — landed in M2 (see above)
- [ ] Reading stats; command palette completeness
- [x] Print via OS dialog — whole-document CUPS (`hippo-print`, Ctrl+P) on Unix; Windows dialog path owed

## M5 — Release

- [ ] release.yml: Linux .deb/.tar.gz/AppImage, macOS .dmg, Windows zip+installer; SHA256SUMS; clean-machine install tests
- [ ] Manual update check (Settings→About), opt-in only; signing-key custody doc before any updater
- [ ] CHANGELOG.md, NOTICE (deps + Kitab clean-room acknowledgement), PRIVACY.md if any network surface exists

## Later (P2 — each needs an ADR first)

- [ ] Encrypted vault workspaces (criteria in ADR-0003)
- [ ] OCR evaluation (pure-Rust first; native Tesseract only as documented opt-in)
- [ ] PDF signing/verification — clean-room on RustCrypto CMS crates, never copied from Kitab (AGPL)
- [ ] TTS, i18n content, CBZ/DjVu/XPS format decisions, accessibility pass, self-updater
