# Hippocodex v2 — documentation index

Status: **implemented through M1/M2, well into M3/M4** (reader, library/store,
CLI, notes engine + view + workspace, formats text extraction, theme
tokens + bundled fonts, bench baseline). Cross-project evidence and the
M6 convergence backlog: [`COMPARISON.md`](COMPARISON.md) (2027-01-02).
This directory remains the canonical design record for the GPUI + Hayro/lopdf
rebuild; [`../TODO.md`](../TODO.md) is the live status checklist.

## Read in this order

| # | Document | What it decides |
|---|---|---|
| 1 | [ARCHITECTURE.md](ARCHITECTURE.md) | Stack, crate graph, threading, engine split, invariants |
| 2 | [FEATURES.md](FEATURES.md) | What is picked from Hippocodex v1 / Kitab, what is deferred or dropped, MVP cut |
| 3 | [DATA_MODEL.md](DATA_MODEL.md) | Blob store, SQLite schema sketch, FTS5, notes/marks, bundle format |
| 4 | [SPIKE_GPUI_PDF.md](SPIKE_GPUI_PDF.md) | First task: adopt/fork `gpui-pdf` vs write own Hayro→GPUI adapter (decision gate) |
| 5 | [PERFORMANCE.md](PERFORMANCE.md) | Budgets, cache/tile strategy, bench plan |
| 6 | [SECURITY.md](SECURITY.md) | Hostile-document threat model, caps, supply chain, licence clean-room |
| 7 | [TESTING.md](TESTING.md) | Fixture oracle, test layers, fuzzing, CI gates |
| 8 | [RELEASING.md](RELEASING.md) | Packaging, signing, updates, versioning |
| 9 | [NOTESEDITOR.md](NOTESEDITOR.md) | Structured notes engine (`hippo-notes`): doc model, transactions, Markdown adapters, build order (ADR-0004) |
| 10 | [COMPARISON.md](COMPARISON.md) | Deep comparison vs Hippocodex v1 (Tauri) and Kitab at current HEADs: evidence table, findings, prioritised recommendations feeding TODO M6 |

Project-level: [`../ROADMAP.md`](../ROADMAP.md) (phases + exit criteria),
[`../TODO.md`](../TODO.md) (actionable checklist).

## Decision records

| ADR | Decision |
|---|---|
| [0001-stack.md](adr/0001-stack.md) | GPUI + Hayro (read) / lopdf (write); no PDFium, no MuPDF |
| [0002-licence-cleanroom.md](adr/0002-licence-cleanroom.md) | MIT OR Apache-2.0; Kitab is a design reference, never a code source (AGPL) |
| [0003-storage.md](adr/0003-storage.md) | Content-addressed blobs + SQLite/FTS5; vault encryption deferred |
| [0004-notes-structured.md](adr/0004-notes-structured.md) | Notes are structured JSON (`hippo-notes`); Markdown import/export only |

## Source projects (references, not dependencies)

- Hippocodex v1 (`~/Projects/hippocodex-tauri`, v0.4.0, MIT/Apache-2.0): data model,
  CAS store, FTS5, guarded parsers, tools — code *may* be reused.
- Kitab (`~/Projects/kitab`, v1.70.2, AGPL-3.0): GPUI shell patterns, perf
  discipline, CLI/mardown design — **ideas only, clean-room rewrite**.
- External crates: `hayro` 0.10 (Apache-2.0 OR MIT), `lopdf` (MIT/Apache-2.0),
  `gpui-pdf` 0.8.3 (MIT, *early* — see spike doc), `gpui` (Apache-2.0).

## Research notes already in repo root

`comparison.md`, `comparison-three-approaches.md`, and
`hayro-gpui-integration.md` predate these docs and contain known errors
(e.g. calling `gpui-pdf` “production-ready”, nonexistent Kitab crates
`kitab-tools`/`kitab-e2e`, unmeasured perf claims). They are kept for history;
**where they conflict with `docs/`, `docs/` wins.**
