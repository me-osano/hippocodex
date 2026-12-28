# hippo-store

SQLite (rusqlite bundled, WAL) + content-addressed blob store + FTS5.

Implemented (schema v1): forward-only migrations with newer-than-build
refusal (`src/schema.rs`, snapshot-tested in `tests/store.rs`), CAS blobs
(`src/blob.rs`: SHA-256, atomic temp+rename dedupe), document import with
transactional `page_texts`+FTS rows, library search with snippet provenance
(char ranges into stored page text), reading state, trash/restore,
collections/tags (canonicalised), settings.

Owed next: notes (revision-checked) + marks + bookmarks APIs over the v1
tables that already exist, bundle v2 export/import, jobs queue.
Design: `docs/DATA_MODEL.md`, ADR-0003.
