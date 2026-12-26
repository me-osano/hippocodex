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
| **P2 (post-M5)** | Vault encryption, OCR evaluation, PDF signing (clean-room), TTS, i18n content, CBZ, accessibility pass, self-updater | Each gets its own ADR before work starts (see FEATURES.md re-entry criteria) |

## v1.0 criteria (all must hold; no claiming “1.0” earlier)

- M1–M5 exit criteria met and bench budgets verified on ≥2 platforms.
- Stored-DB migration path proven from M2 schema v1 → current.
- Security checklist (SECURITY.md caps/guards) covered by fuzz + oracle tests.
- At least one signed distribution channel (Store or notarised dmg/installer),
  or an explicit, dated decision to ship unsigned with checksums.
- Docs (README quickstart, PRIVACY if any network feature exists) match the
  shipped binary — verified by a clean-machine run, not by reading.
