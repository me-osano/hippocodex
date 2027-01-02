# Comparison: Hippocodex v2 vs Hippocodex v1 (Tauri) vs Kitab

Deep review, 2027-01-02, at current HEADs. Method: read all three trees'
docs (`TODO.md`/roadmaps, `ARCHITECTURE`, `RELEASING`, `SECURITY`,
`PERFORMANCE`, `SEARCH`, `PLAN.md`), counted code/tests, and ran the test
suites that run in this checkout: **v2 140 passed / 0 failed** (clippy and
`cargo deny` also clean) and **Tauri 167 passed / 0 failed**. Kitab was
**not** built: this checkout has no `vendor/` GPUI patch, so it needs
`python tools/patch_gpui.py` (+ libclang/MuPDF C build) first — itself a
finding (build friction, below).

Provenance in recommendations: **[H]** Hippocodex v1/Tauri (MIT/Apache —
code and docs may be reused per ADR-0002), **[K]** Kitab (AGPL — patterns
and behaviour only, clean-room reimplementation, per ADR-0002), **[N]** new.

## Evidence table

| | Hippocodex v2 (this repo) | Hippocodex v1 (`hippocodex-tauri/`) | Kitab (`kitab/`) |
|---|---|---|---|
| Version | 0.1.0, pre-release | 0.4.0, tagged releases | 1.70.2, frequent releases |
| Licence | MIT OR Apache-2.0 | MIT OR Apache-2.0 | AGPL-3.0-or-later (+ MuPDF AGPL) |
| Code size | 29.0k Rust lines / 11 crates (+5.0k vendored `gpui-pdf` fork) | 33.7k Rust / 4 crates + 42.2k Svelte/TS/CSS frontend | 143.8k Rust / 15 crates (`kitab-ui` alone 81.2k) |
| UI stack | GPUI `gpui-pre =0.3.12` (exact snapshot pin) | Tauri 2 + Svelte 5 + WebKitGTK | GPUI crates.io `0.2.2` + Python-patched `vendor/` copy |
| PDF engine | Hayro 0.10 (pure Rust, read) + lopdf (write), via vendored `gpui-pdf` fork | PDFium (fetched native `.so`) + lopdf fallback/export | MuPDF 0.8 (C, AGPL) worker pool |
| Tests | 147 `#[test]`; 140 passed locally today | 184 `#[test]`; 167 passed locally today; 5 fuzz targets | 868 `#[test]`; oracle corpus 110 fixture files + `expected.json` |
| CI / release | Linux-only PR CI (fmt/clippy/test/deny/hygiene; macOS/Windows legs removed 2027-01-02); **no release workflow, no packaging** | CI + release workflows; signed updater (pubkey configured); per-platform bundle confs | Build/release workflows; Store (signed) + unsigned GitHub builds with SHA-256 |
| Store | SQLite schema **v2**, FTS5, Hippobundle **v2** | SQLite schema **v14**, FTS5 (staged, eval-gated), Hippobundle **v1** (+encryption), SQLCipher vaults | SQLite schema **v7** (forward-only migrations), FTS library search |
| Native deps in core path | None (rusqlite *bundled* = compiled C SQLite amalgamation) | PDFium `.so`, WebKitGTK, SQLCipher, optional static Tesseract, LibreOffice shell-out (Word→PDF) | MuPDF C via bindgen/libclang, patched GPUI |
| Perf evidence | Engine-only baseline (`docs/perf/baseline.json`): first-page ≤30 ms, scroll ≤9.1 ms/page — all inside budget; **no window-level/startup/idle measurement yet** | Optimization log with tool timings (e.g. entry JS 1.1 MB→343 KB via lazy screens; 10k-doc search 198 ms release) | Strongest: external black-box bench vs SumatraPDF, published budgets (PLAN §6), admitted shortfalls |
| Build friction | Lowest: `cargo build` (but MSRV 1.94 / edition 2024 bleeding edge) | Medium: `fetch-pdfium.sh`, Node, WebKitGTK dev libs | Highest: `patch_gpui.py` first, libclang, VS tools on Windows |

## Formats and features (as built today)

| Area | v2 | Tauri v1 | Kitab |
|---|---|---|---|
| PDF reader | Full: virtualised scroll, tiles, spread, password, outline/thumbs/bookmarks, find, selection+copy, highlight marks, print (Unix CUPS) | Full: + per-char selection (XY-cut columns), embedded annotations, form *display* (fill deferred), OCR text layer | Full: + annotations/drawing/forms fill, presentation mode, split view, page labels, TTS |
| Other formats | MD/TXT/EPUB/DOCX/XLSX as **text-only** ephemeral notes view; no reflow, no PPTX/CBZ/DjVu/XPS/MOBI | Bounded viewers: DOCX blocks, XLSX sheets, CSV/TSV, EPUB chapters, HTML blocks, **native PPTX slides + presenter** | Reflow books (EPUB/MOBI/FB2), CBZ/CBR, DjVu, XPS, MD/MDX/AsciiDoc with math+Mermaid, code/JSON onramps |
| Notes | **Own structured engine** (`hippo-notes` JSON canonical): IME text input, slash menu, tables, tasks, images as placeholders, reading width + focus mode just landed | ProseMirror, **Markdown canonical**: tasks/tables/slash/bubble, image attachments, settings (font/size/width/modes) | Markdown documents (view/edit/reload); marks + annotations, no structured note engine |
| Library/search | CAS + collections/tags/trash, watched folders (poll-import), FTS5 w/ snippets; **no typo fallback, no chunk provenance** | CAS + linked mode, collections/tags/saved filters, trash+undo+purge, FTS5 staged (chunking w/ char provenance, typo only-on-miss, eval harness, Tantivy gate evaluated → FTS5 kept) | Home shelves, watched/collection folders in sync, FTS over opened docs, reading stats |
| Tools/CLI | `hippo` CLI: info/text/markdown/search/render/pages/merge/split/compress/annotate/watermark/number/library/workspaces; GUI tools workspace absent | 11 converters in Rust (pure) incl. Word/Markdown→PDF own layout writer, images↔PDF | `kitab` CLI (17 commands, agent-skill installer) + GUI PDF tools, sign/verify, compress, watermark/number |
| Trust/distribution | None yet (no packaging, no updater, unsigned-by-absence) | Signed self-update (opt-in startup check), vaults, encrypted bundles | Store-signed build; GitHub builds unsigned w/ checksums; manual update check |

## Findings

1. **v2's GPUI line is its largest single-point-of-failure.** An exact
   `gpui-pre =0.3.12` snapshot pin plus a vendored `gpui-pdf` fork means
   two upstream lifecycles to babysit, on a line Kitab does not share
   (Kitab: crates.io 0.2.2 + surgical patches). Nothing prevents the
   snapshot line from being abandoned; the fork's documented exit ramp
   (own Hayro adapter) is the mitigation and should stay rehearsed.
2. **Engine fidelity, not features, is v2's deepest gap.** Hayro lacks a
   glyph cache and per-char geometry is still owed via the fork's text
   Device (highlight-only marks UI today; underline/strike/squiggle kinds
   exist in core with no creation UI). Tauri's PDFium char geometry with
   XY-cut column reconstruction and Kitab's MuPDF text layer are years
   ahead on exactly the provenance story v2 wants to tell. The 15-fixture
   self-generated corpus cannot surface fidelity losses; Kitab's oracle
   model (`MANIFEST.md` + `expected.json` from independent tools) can.
3. **No migration path from v1 — and none needed (owner decision,
   2027-01-02).** Tauri was lightly used; there are no user libraries to
   migrate. v2 is a fresh start that ports the *best features and logic*
   from both predecessors natively (Tauri code reusable MIT/Apache;
   Kitab patterns clean-room), rather than preserving v1 data
   compatibility. The importer recommendation below is therefore dropped.
4. **Delivery infrastructure is v2's emptiest quadrant.** No release
   workflow, `packaging/` is a README, first hosted CI run still
   unrecorded (in-repo debt both predecessors also carried — v1 TODO
   1.5/Phase 0, honestly inherited). Kitab and Tauri both prove the
   pattern is cheap once decided: tag → CI builds → checksums/signing →
   in-app manual check.
5. **Notes engine is the differentiator and the debt.** v2's structured
   editor now covers IME input, slash menu, tables, hit-testing, reading
   width, and focus mode — breadth Tauri needed ProseMirror + 42k
   frontend lines for. But attachments are store-only (no insert UI),
   versions have no history UI, crash recovery doesn't exist, and every
   future editor feature is single-team. Tauri's §4.4/§4.6 open items
   (crash snapshots, frontmatter, callouts/math/Mermaid) are a ready-made
   prioritization debate, already reflected in FEATURES P2 criteria.
6. **Search maturity differs by stages, not kind.** All three are
   SQLite/FTS5. Tauri is two stages ahead (chunked char provenance, typo
   tolerance only-on-miss, recall/MRR eval harness, Tantivy gate with a
   measured decision — SEARCH.md §8/§11). v2 has snippets without char
   offsets and no typo fallback; Kitab searches opened docs. v2 should
   walk Tauri's stage ladder (it's [H], reusable) rather than invent one.
7. **Performance honesty is Kitab's exportable discipline.** v2's bench
   measures the engine only; startup-to-first-page, idle CPU, and
   scroll frame percentiles (Kitab S2/S9/S14, Tauri startup anatomy) are
   unmeasured — and the PERFORMANCE.md budgets reference exactly those.
   A budget without a harness is a hope; PERFORMANCE.md already says so.
8. **Docs drift is v2's recurring self-inflicted wound.** TODO M3 items
   remain unchecked despite the shipped notes workspace; FEATURES marks
   row predates the highlight-only UI reality. Both predecessors document
   status snapshots inline (Tauri TODO header, Kitab PLAN "done since"
   notes) — cheap, and it works.

## Recommendations (prioritised; sequenced in TODO.md M6)

- **P0 — Convergence decision (importer dropped).** ADR: v2 is the
  fresh Hippocodex; Tauri remains the reference parts bin (its storage
  was lightly used — no Hippobundle v1 importer, no schema-v14 mapping).
  Port best features/logic natively, sequenced in TODO M6. Remaining
  decision: GPUI line (snapshot+fork vs converge with Kitab).
- **P0 — Oracle corpus + differential harness [K pattern, N code].**
  Grow fixtures toward Kitab's MANIFEST/expected.json model (fresh
  generation, ≥80 by M2-exit standards in TESTING.md), with a
  test-harness-only MuPDF/PDFium differential job (never shipped —
  ADR-0002). Land the per-char text Device before more reader UI.
- **P0 — Delivery basics [H+K].** First hosted green CI run recorded;
  `release.yml` for Linux (.deb/.tar.gz/AppImage) first, SHA256SUMS,
  CHANGELOG as source of truth (Tauri RELEASING), signing-key custody
  doc *before* any key exists; manual update check (Settings→About)
  before any self-updater (already the M5 plan — now with Tauri's
  custody/sanitisation lessons attached).
- **P1 — Search stages [H].** Chunked indexing with char provenance +
  parser-version stamping on `page_texts` (Tauri schema-v5 lesson),
  typo fallback only-on-miss, synthetic eval harness (recall@k/MRR),
  field/phrase syntax; revisit engines only on a measured deficit.
- **P1 — Fuzz + nightly gates [H+K].** Targets mirroring Tauri's five
  (guarded ZIP, office parsers, search query, bundle envelope) mapped
  to v2 seams (archive guard, lopdf round-trip, Hayro render entry,
  bundle import, FTS query); nightly campaigns with committed corpus —
  compile coverage explicitly not campaign coverage (Tauri SECURITY).
- **P1 — Window-level bench + nightly regression [K].** External
  black-box harness (fresh profile, outside-process timing) for
  startup-to-page/idle-CPU/scroll percentiles; nightly job failing on
  >10% median regression (Kitab §6.4) — wire it or delete the promise
  (PERFORMANCE.md already holds this line).
- **P1 — Notes completion items [H].** Image attachments UI
  (drag/paste/insert — store side exists), versions/history UI, crash
  recovery snapshots for the autosave window, external-change detection
  for linked notes, notes outline sidebar (headings jump), word count
  in status. Callouts/math/Mermaid/frontmatter stay P2 per FEATURES.
- **P1 — GPUI-line decision [N].** ADR recording: stay on the
  `gpui-pre` snapshot + fork (with upgrade rehearsals), or converge
  toward Kitab's crates.io line. Rehearse the gpui-pdf exit ramp
  annually either way.
- **P2 — Trust/a11y/i18n scaffolding [H+K].** SECURITY.md reporting +
  supported-versions section; keyboard-only audit of Settings/Library
  (Tauri §5.1 open item); locale-file loading + completeness checker
  (Kitab pattern) before any translation content; accessibility pass
  as its own phase when GPUI/AccessKit allows (both rivals say the
  same — believe them).
