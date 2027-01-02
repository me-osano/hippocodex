# Hippocodex v2 — roadmap

Design docs live in [`docs/`](docs/README.md). This file is phases + exit
criteria only; the actionable checklist is [`TODO.md`](TODO.md).

| Phase | Scope | Exit criteria |
|---|---|---|
| **M0 — Spike** | `gpui-pdf` vs own Hayro→GPUI adapter (SPIKE_GPUI_PDF.md); GPUI version line chosen | ADR-0001 amended (adopt/fork/reimplement); 20-PDF corpus results recorded; demo window scrolls corpus PDFs |
| **M1 — Reader** | Workspace skeleton (crates/*), `hippo-core` models, Hayro render+text Device (per-char boxes), virtualised reader view, TOC/thumbs/bookmarks, find, password unlock, single-instance stub | Reader passes oracle corpus; bench harness measures PERFORMANCE.md budgets; PR CI green (fmt/clippy -D/test/deny incl. advisories); first hosted green run recorded |
| **M2 — Library** | CAS blob store, SQLite + migrations + snapshots, collections/tags/trash, FTS5 search w/ provenance, watched folders, session restore, GPUI shell (tabs/palette/themes) | Import→search→restore round-trip tested; 10k-doc perf smoke within budget; migration-from-every-version tests pass |
| **M3 — Docs & notes** | Markdown viewer + split editor, EPUB/TXT reflow view, versioned notes (Markdown canonical, attachments, history), marks overlay + lopdf annotated-copy export | Notes survive restart + revision conflicts tested; marks export re-parses clean in Hayro; hostile-Markdown fixture suite passes |
| **M4 — Tools & CLI** | `hippo` CLI (`info/text/markdown/search/merge/split/rotate/render/...`, `--json`), lopdf tools, bundle v2 export/import, reading stats, print (OS dialog) | CLI golden tests; input-never-mutated proven; bundle tamper tests pass; agent-skill file shipped |
| **M5 — Release** | Linux (.deb/.tar.gz/AppImage) + macOS dmg + Windows zip/installer, SHA256SUMS, manual update check, clean-machine install tests per platform | RELEASING.md checklist complete on a real tag; unsigned status (if any) documented honestly |
| **M6 — Convergence & trust** | Fresh-start feature porting from Tauri/Kitab best-of (no v1 data migration — owner decision 2027-01-02), oracle corpus + differential harness [K], per-char text Device + XY-cut selection, search stages (chunking/typo/eval) [H], fuzz campaigns, window-level bench + nightly regression gate, live GUI pass, signing-key custody doc | Oracle corpus ≥80 fixtures green in CI; bench nightly wired (or budgets deleted); SECURITY.md reporting live. See `docs/COMPARISON.md` |
| **P2 (post-M5)** | Vault encryption, OCR evaluation, PDF signing (clean-room), TTS, i18n content, CBZ, accessibility pass, self-updater | Each gets its own ADR before work starts (see FEATURES.md re-entry criteria) |

Status at 2027-01-02 (evidence in `docs/COMPARISON.md`): M0 done. M1
code-complete; exit criteria *not* yet fully met — oracle corpus is still
the 15-fixture spike set, bench is engine-only (no window-level harness),
first hosted CI run unrecorded. M2 exit criteria met (round-trip +
tamper tests, 10k search 39 ms recorded; only migration v1→v2 exists so
far). M3 largely shipped ahead of its checkboxes (notes engine/view,
marks highlight + lopdf export; reflow viewers, attachments UI, history
UI, marks pane owed). M4 CLI/bundle/print(Unix) shipped; GUI tools
workspace deliberately absent (CLI-first). M5 not started. M6 added by
the comparison review: fresh-start porting (no v1 importer),
oracle, fuzz, window bench, custody.

## v1.0 criteria (all must hold; no claiming “1.0” earlier)

- M1–M6 exit criteria met and bench budgets verified on ≥2 platforms.
- Stored-DB migration path proven from M2 schema v1 → current.
- Security checklist (SECURITY.md caps/guards) covered by fuzz + oracle tests.
- At least one signed distribution channel (Store or notarised dmg/installer),
  or an explicit, dated decision to ship unsigned with checksums.
- Docs (README quickstart, PRIVACY if any network feature exists) match the
  shipped binary — verified by a clean-machine run, not by reading.
