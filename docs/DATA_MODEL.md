# Data model

Carried over from Hippocodex v1 (ADR-0003), simplified for the rebuild.
Schema sketches are *starting points to revise during M1/M2* — the
invariants are the contract, not the exact column lists.

## Invariants

1. **Blobs are content-addressed and immutable.** File bytes live at
   `blobs/<sha256[0..2]>/<sha256>`; the DB stores metadata only. Identical
   imports dedupe. Originals on disk are only ever read.
2. **One SQLite DB per workspace** under the app-data dir
   (`workspaces/<id>/hippo.db`); page-render cache lives in app-cache, is
   disposable, and is never backed up.
3. **FTS is transactional and disposable.** `page_texts` rows and FTS5 rows
   commit in the same transaction. The index can be dropped and rebuilt from
   `page_texts` (+ notes) at any time — correctness never depends on it.
4. **Newer-than-build DBs are refused**, migrations are forward-only and
   version-gated, and every historical schema has a snapshot test
   (Kitab's v1…v7 snapshot approach, which v1 lacked discipline for).
5. **Passwords and vault keys never enter the DB or backups.** PDF passwords
   go to the OS credential store; vault keys (P2) are Argon2id-wrapped.
6. **Editing never mutates a blob.** Disk-opened documents are view-only
   and create no note/marks rows. Library editing writes only to
   `notes`/`note_versions` (linked twin, `doc_id` set) or `marks` overlay
   rows; exports create a new file/blob. Promoting a disk document into
   the library copies its bytes to CAS and creates its linked note then
   — never before.

## Tables (sketch)

```sql
documents      id, blob_sha256, title, display_name, mime, page_count,
               size_bytes, imported_at, modified_at, trash_at, last_opened_at
blobs          sha256 PK, size_bytes, refcount-ish (computed), created_at
collections    id, name            -- canonicalised names (v1 behaviour)
doc_collections doc_id, collection_id
tags / doc_tags  -- same pattern; canonicalise on write (trim/case-fold)
reading_state  doc_id PK, page, zoom_bucket, rotation, layout_mode, scroll_px
bookmarks      id, doc_id, page, label, created_at
page_texts     doc_id, page, text, char_offsets_json  -- provenance for snippets
               PRIMARY KEY (doc_id, page)
pages_fts      FTS5(doc_id, title, author, text)  -- external-content or mirrored;
               -- snippet = page_texts slice by char offset, never generated text
notes          id, doc_id NULL, title, body_json, schema_version, revision,
               created/updated_at   -- canonical structured JSON (ADR-0004)
note_versions  note_id, revision, body_json, saved_at   -- append-only history
notes_fts      FTS5(note_id, title, body)  -- engine plain-text projection,
               -- committed in the same tx as each revision-checked save
note_attachments note_id, filename, blob_sha256
marks          id, doc_id, page, quote, quads_json, kind, color, opacity,
               note_text, created_at   -- render-time overlay; export writes PDF annots
jobs           id, kind, doc_id, state, error   -- indexing/extraction queue (durable)
settings       key, value            -- theme, density, update-check opt-in, cache cap
schema_version singleton row         -- migrations read/write this
```

Locator discipline (from Kitab `kitab-core`): a mark/find hit is
(doc, page, quote + char range), *not* raw pixel rects — rects are derived at
paint time from the Hayro text layer, so highlights survive zoom/DPI/rotation.

## Notes storage (ADR-0004, NOTESEDITOR.md §9)

Canonical note bodies are versioned **document JSON** (2 MiB cap enforced in
`hippo-store`, revision-checked optimistic saves). Markdown is
import/export only. A library `.md` blob stays immutable; its linked note
is a separate JSON document and editing it never rewrites the blob.
Bundles carry `body_json` **and** exported Markdown per note.

## Bundle format (portable backup)

- v1's Hippobundle exported the whole workspace; v2 defines **bundle v2**:
  a zip with `manifest.json` (format/version/schema), `data.json` (all tables
  structured — chosen over a raw DB snapshot for portability/inspectability),
  and `blobs/<sha256>` files. Import validates entry names/sizes, verifies
  every blob hash while streaming into the CAS, then applies all rows
  (ids preserved) in one transaction into an *empty* workspace.
- Import verifies every blob hash before committing; failures roll back the
  whole import (transactional), never a half-restored library.
- Optional encryption is a *later* layer over the bundle bytes (age-style or
  the vault crypto), explicitly versioned in the manifest — not SQLCipher
  coupling on the live DB.

## Vaults (P2 — designed-for, not built)

v1 shipped per-workspace SQLCipher + XChaCha20-Poly1305 blobs +
Argon2id-wrapped data key. v2 keeps the *concept* (workspace = either plain
or encrypted; encrypted workspace = encrypted DB file + encrypted blobs) but
defers implementation until the plain store is stable and the crypto has its
own test/audit plan (see SECURITY.md). No crypto code lands in M1–M4 except
hashing (SHA-256) and the OS credential store.
