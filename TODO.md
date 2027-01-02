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
- [x] CI on PRs: fmt, clippy `-D warnings`, tests, `cargo deny` **incl. advisories** (scoped ignores in deny.toml), source-hygiene script (theme-only colours, file-size budget — SPDX headers not adopted); Linux-only matrix in `.github/workflows/ci.yml` (macOS/Windows legs removed 2027-01-02: the `gpui-pre` snapshot line is only proven on Linux and both other legs failed; re-add a platform when its GPUI build is proven locally). First hosted green run still owed (not yet recorded)
- [ ] Fuzz targets v0: hayro-render entry, lopdf round-trip; nightly campaign wiring (corpus committed) — full target list + campaign discipline in M6 below [H: Tauri ships 5 targets; compile-only coverage is not campaign coverage]

## M2 — Library & store

- [x] `hippo-store`: CAS blobs, SQLite schema v1 (DATA_MODEL.md), forward migrations + snapshot tests, transactional `page_texts`+FTS5, jobs table; notes/marks/bookmarks APIs; bundle v2 export/import
- [x] Import (dialog + drag-drop), collections/tags (canonicalised), trash — library UI wired to store
- [x] Watched folders (poll-import every 60 s while running, hash-deduped; no sync-delete)
- [ ] Trash undo
- [x] Library search UI w/ provenance snippets (typo fallback + chunk provenance owed — M6 search stages [H])
- [x] Reading state persistence (page+zoom); single-instance argv forwarding (Unix socket)
- [x] Perf smoke: 1k/10k-doc search suites (ignored; release-verified search 39 ms @10k, import ~9 ms/doc)

## M3 — Markdown, notes, marks

- [x] `hippo-md`: pulldown-cmark → sanitised block tree, syntax highlighting shipped; standalone `.md` opens as an ephemeral structured view (read-only snapshot), library `.md` edits via linked note (evolved from the split edit/preview plan — the notes editor *is* the edit surface)
- [ ] External-reload detection for disk-opened files (Kitab live-reload pattern [K]: mtime poll off-thread, reload in place, never clobber edit state)
- [x] `hippo-notes` phases 1–4 shipped: headless core (doc/schema/steps/history), GPUI text view with IME text input, block widgets (paragraphs/headings/lists/tasks/code/blockquote/divider/tables), host UI (tabs + notes workspace with resizable list, search, slash menu); store side (body_json/revisions/FTS) landed in M2
- [ ] `hippo-notes` phase 5 hardening: frontmatter preservation, unsupported-HTML round-trip policy; callout/math/Mermaid nodes stay P2 (FEATURES re-entry criteria)
- [ ] EPUB/TXT reflow viewer (today: text-only ephemeral view); CSV/TSV table view
- [x] docx/xlsx guarded text extraction into FTS (`hippo-formats`)
- [ ] pptx text extraction into FTS (Tauri indexes per-slide [H]; v2 has no pptx parser yet)
- [x] Versioned notes: revision-checked autosave shipped
- [ ] Notes image attachments: store + bundle side shipped (`note_attachments`, blobs); insert UI (drag/drop, paste, toolbar) owed [H pattern: app-private attachment store, never relative paths]
- [ ] Notes version-history UI (store API exists; restore-as-new-version like Tauri §4.5) and crash-recovery snapshots for the autosave debounce window [H §4.4]
- [x] Marks: selection→highlight creation + lopdf live-annotation export (CLI + library annotate) shipped
- [ ] Marks: underline/strike/squiggle creation UI (core kinds exist), Marks pane (list/jump/delete/recolour), flattened annotated-copy export

## M4 — Tools, CLI, bundle

- [x] `hippo-cli`: info/text/markdown/search/render/pages/merge/split/rotate/compress/annotate/watermark/number/library/workspaces — `--json`, stable exit codes, never-mutate-inputs. Agent-skill doc still owed
- [x] Bundle v2: manifest + SQLite backup API + hash-verified transactional import (tamper tests) — landed in M2 (see above)
- [ ] Reading stats; command palette completeness
- [x] Print via OS dialog — whole-document CUPS (`hippo-print`, Ctrl+P) on Unix; Windows dialog path owed

## M5 — Release

- [ ] release.yml: Linux .deb/.tar.gz/AppImage, macOS .dmg, Windows zip+installer; SHA256SUMS; clean-machine install tests
- [ ] Manual update check (Settings→About), opt-in only; signing-key custody doc before any updater
- [ ] CHANGELOG.md, NOTICE (deps + Kitab clean-room acknowledgement), PRIVACY.md if any network surface exists

## M6 — Convergence & trust (from the 2027-01-02 comparison, `docs/COMPARISON.md`)

- [ ] ADR: positioning (does v2 replace Tauri?) + GPUI-line decision (stay on the `gpui-pre` snapshot + `gpui-pdf` fork with upgrade rehearsals, or converge toward Kitab's crates.io line) — decide before the UI grows further; either way rehearse the fork exit ramp (own Hayro adapter) annually
- [x] Hippobundle v1 → v2 importer — **dropped 2027-01-02 (owner decision)**: Tauri was lightly used, no user libraries to migrate; fresh start porting best features/logic natively instead (COMPARISON finding 3). Revisit only if v1 gains users
- [ ] Oracle corpus expansion [K pattern, fresh fixtures]: `MANIFEST.md` + `expected.json` per fixture from independent tools (MuPDF/PDFium/pyHanko in harness only, never shipped), ≥80 fixtures incl. damaged/encrypted/forms/RTL-CJK/oversized/hostile-Markdown; differential engine job (Hayro vs MuPDF/PDFium page counts/dims/text hashes/outline) informational until the per-char Device lands
- [ ] Per-char text Device in the `gpui-pdf` fork: char boxes + char offsets → selection quote-anchoring and FTS char provenance; column-aware selection/copy (recursive XY-cut ordering [H TODO 1.4 pattern, Tauri shipped]) — hardest open reader item, blocks search-provenance honesty
- [ ] Search stages [H, walk Tauri SEARCH.md ladder]: structure-aware chunking (≤1200 chars) with page+char provenance and parser-version stamps on `page_texts` (schema v3 candidate); typo tolerance only-on-miss (trigram candidates + bounded edit distance); field/phrase query syntax; synthetic eval harness (recall@k/MRR/latency, ignored perf suites promoted to a recorded baseline); engine gate: revisit Tantivy-class only on a measured FTS5 deficit (Tauri gate evaluated 2026-12-13, FTS5 retained)
- [ ] Fuzz targets + nightly campaigns [H]: guarded-ZIP, office parsers, Hayro-render entry, lopdf write round-trip, bundle envelope, FTS query parser; corpus committed, crashes become regression fixtures same day (SECURITY.md honesty rule: compile coverage ≠ campaign coverage)
- [ ] Window-level bench [K]: external black-box harness (fresh profile, timed outside the process) for startup-to-first-page, idle CPU, scroll frame percentiles, find-first-hit; nightly job failing on >10% median regression vs last main (Kitab PLAN §6.4 — wire it or delete the promise, PERFORMANCE.md)
- [ ] Live GUI pass [H discipline]: malformed/textless/wrong-extension files, annotation persistence click-through, tabs/session restore, watched folders, print (Unix), notes/settings/palette flows — record date + build + result in `docs/perf/` or TESTING.md log; unit-verified is not click-verified
- [ ] Notes completion [H §4.4–4.6]: crash-recovery snapshots; external-change detection for linked notes (hash compare before overwrite); notes outline sidebar (headings, click-to-jump); word/char count in status; export note as Markdown file from the editor
- [ ] Release hardening [H+K]: first hosted CI green run recorded in RELEASING.md; `CHANGELOG.md` (Keep a Changelog, source of truth for release notes); signing-key custody doc written *before* any key is generated (Tauri RELEASING custody/sanitisation lessons); clean-machine install tests per platform incl. file associations + bundle-v2 restore on a clean install; SBOM/reproducible-build evaluation at M5
- [ ] Library indexing parity [H]: background indexing verified for bundle imports + startup scan of unopened PDFs; `rebuild_search_index` diagnostics (CLI + Settings→About); per-page extraction quality + parser version surfaced in library detail
- [ ] Trust/a11y scaffolds [H+K]: SECURITY.md gains Reporting + Supported-versions sections; keyboard-only audit (Settings/Library/Notes — Tauri §5.1 still-open item); locale-file loading skeleton (`assets/locales/*.json`, en fallback) + completeness-checker script (Kitab pattern) before any translation content; full accessibility pass stays P2-gated (FEATURES)

## Later (P2 — each needs an ADR first)

- [ ] Encrypted vault workspaces (criteria in ADR-0003)
- [ ] OCR evaluation (pure-Rust first; native Tesseract only as documented opt-in)
- [ ] PDF signing/verification — clean-room on RustCrypto CMS crates, never copied from Kitab (AGPL)
- [ ] TTS, i18n content, CBZ/DjVu/XPS format decisions, accessibility pass, self-updater
