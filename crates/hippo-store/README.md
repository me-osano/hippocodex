# hippo-store

> Placeholder — crate lands in M2. Schema/design: `docs/DATA_MODEL.md`, ADR-0003.

SQLite (rusqlite bundled) + content-addressed blob store + FTS5:

- CAS blobs under `workspaces/<id>/blobs/`; originals never written.
- One DB per workspace; forward-only migrations with a snapshot test per
  historical version; newer-than-build DBs refused.
- `page_texts` + FTS rows commit transactionally; index rebuildable.
- Bundle v2 export/import (hash-verified, all-or-nothing).

No crypto beyond SHA-256 until the P2 vault ADR criteria are met.
