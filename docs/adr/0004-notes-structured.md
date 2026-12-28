# ADR-0004: Notes are a structured document (`hippo-notes`), JSON canonical

Status: **accepted 2026-12-28** for the persistence model and engine
direction. Phase-0 spike gate **passed 2026-12-28**: GO own engine,
NO-GO gpdoc adoption now (GPUI line mismatch) — evidence and revisit
triggers in [`../../spikes/NOTES-SPIKE-RESULTS.md`](../../spikes/NOTES-SPIKE-RESULTS.md).
Full design:
[`../NOTESEDITOR.md`](../NOTESEDITOR.md).

## Decision

- Canonical note storage is **versioned document JSON** (`notes.body_json`
  + per-note `schema_version` + `revision`), enforced in `hippo-store`
  (2 MiB cap, JSON-object validation, FTS plain-text projection committed
  in the same transaction as the save). Implemented in schema v1.
- **Markdown is import/export only** for notes: `hippo-md` is the single
  parser (files, import, export validation, FTS text source). Markdown
  library files stay immutable blobs; an editable linked note is a
  separate JSON document (the "twin" rule, NOTESEDITOR §9) and never
  rewrites its source blob.
- The editor engine will be our own headless crate (`hippo-notes`:
  doc/schema/position/steps/transactions/selection/history/commands),
  with GPUI only in `hippo-ui`. Compatibility with ProseMirror/Tiptap/
  gpdoc is **document-JSON level only** (camelCase node/mark names and
  attrs); transaction formats are internal.
- Search hits for notes map back by **node ID** (stable block IDs), not
  char offsets — implemented once `hippo-notes::extract` lands; until
  then the store keeps the plain-text projection only.

## Consequences

- `DATA_MODEL.md`, `FEATURES.md`, `ARCHITECTURE.md`, `SECURITY.md`,
  `TODO.md` amended in the same change set (NOTESEDITOR §14).
- Bundles will carry `body_json` **and** exported Markdown per note, so a
  bundle stays readable without v2.
- Engine caps (NOTESEDITOR §10): ≤2 MiB JSON (store), ≤10k nodes,
  nesting ≤128, table ≤256×64 — enforced in `hippo-notes` when it lands;
  the store cap is already live.
- Revisit trigger: if the phase-0 spike shows our skeleton can't reach
  typing/IME parity in the timebox, adopting gpdoc (or revisiting
  zorite-editor) requires a superseding ADR before `hippo-ui` depends
  on it.
