# Hippocodex Storage, Library, and Notes Review

## Overview

This review covers the three main components of the Hippocodex codebase:
1. **Storage crate** (`crates/storage/`) - SQLite persistence layer
2. **Library** - Document metadata and listing
3. **Notes** - Versioned Markdown notes with full revision history

## Architecture

The system is built around a SQLite database (optionally SQLCipher-encrypted) that stores all metadata, with PDF binaries stored separately on the filesystem. The database schema evolves through a well-defined migration chain.

### Key Crates

| Crate | Purpose |
|-------|---------|
| `crates/storage` | SQLite persistence: documents, notes, annotations, collections, tags, search indexes, vault encryption, bundle import/export |
| `crates/core` | Shared types: `DocumentInfo`, `LibraryDocument`, `Note`, `Annotation`, `DocumentKind`, `ReadingPosition`, etc. |
| `crates/document` | PDF/DOCX/DOCX/EPUB parsing, formats, thumbnails, OCR |
| `crates/tools` | Conversion utilities, PDF handling, annotation tools |

## Storage Layer (`crates/storage/`)

### Module Map (from `lib.rs`)
- `schema` - DDL, migrations, parser version constants
- `documents` - Document rows, listing, trash, blob ownership
- `notes` - Full-featured note management (CRUD, versions, trash, conventions)
- `annotations` - PDF annotation marks (highlight, sticky, drawing, quads, strokes)
- `bookmarks` - Page-level bookmarks
- `labels` - Collections and tags
- `reading` - Reading positions (page, zoom, scroll offset)
- `texts` - Extracted page text with quality scores
- `search_index` - FTS5 index maintenance and note row management
- `jobs` - Background indexing jobs
- `chunks` - Text chunk extraction with headings
- `bundle` / `bundle_crypto` - Hippobundle v1 import/export
- `vault` - SQLCipher key derivation and encryption

### Database Schema (v14)

Core tables:
- `documents` - Library entries (content-hash identity, kind, metadata, soft-delete)
- `notes` - First-class text records with `document_id` linking, tags, soft-delete
- `note_versions` - Revision history for notes
- `page_texts` - Extracted text per page with quality and parser version
- `chunks` - Text chunks with heading detection
- `search_fts` / `search_tri` - FTS5 full-text search (porter + trigram)
- `collections` / `document_collections` / `tags` / `document_tags` - Organization
- `annotations` - PDF annotation marks
- `bookmarks` - Page bookmarks
- `jobs` - Background indexing jobs
- `reading_progress` - Reading positions

Migration chain (v3 → v14) adds:
- `documents.kind` column with extension backfill
- FTS recreation at current shape (origin + chunk_id columns)
- `notes.document_id` + unique index
- `notes.tags`
- `annotations.group_id`, `opacity`, `note`, `strokes`
- `notes.deleted_at_unix` (soft-delete/Trash)
- Documents table rebuild with FK off (surrogate ids for note entries)
- `annotations.strokes` (freehand drawing)

### Key Structures

#### `LibraryDocument` (`core/src/types.rs:398-432`)
The enriched library row shown in the UI:
- `id`: content hash (document identity)
- `kind`: `DocumentKind` enum (Pdf, Markdown, Text, Code, Image, Word, Csv, Xlsx, Pptx, Epub, Html)
- `title`, `author`, `original_name`
- `page_count`, `file_size`
- `collections`, `tags`
- `content_title`: derived from note title or page-0 text (for unnamed Markdown)
- `has_linked_note`: whether a Markdown document has a linked editable note

#### `Note` (`core/src/types.rs:497-513`)
First-class library text records:
- `id`: unique identifier (≤64 chars)
- `title`, `body`: Markdown content
- `revision`: optimistic concurrency token
- `created_at`, `updated_at`
- `document_id`: linked Markdown document (None for standalone notes)
- `tags`: footer tags (≤20, ≤80 chars each, case-ins dedup)

### Note Lifecycle

- **Standalone notes**: `document_id IS NULL`, have surrogate `note:<uuid>` document entry
- **Linked notes**: `document_id` set to associated Markdown document id
- **Versioned saves**: Each body change appends to `note_versions`; `max_versions` prunes old revisions
- **Trash**: `deleted_at_unix` soft-delete; cascades to linked documents (Markdown twins only)
- **Convention twins**: Pairs of `note:X` convention entries and explicit `document_id = X` entries are deduped, keeping the newer

### Search System

- `search_library(query)`: Full-text search across document titles, authors, and page text
- `search_facets(query)`: Count distinct matches by kind, collections, tags
- FTS5 virtual tables: `search_fts` (porter tokenize), `search_tri` (trigram)
- Note rows are included in FTS via `search_index::replace_note_row` / `delete_note_rows`

### Vault/Encryption

- SQLCipher-encrypted databases with key derivation from user data key + workspace_id
- `migrate_plain_to_encrypted()`: Safe in-place conversion with row preservation
- `database_is_encrypted()`: Detects SQLCipher header bytes
- `SQLCIPHER_COMPATIBILITY`: Pinned KDF iterations/hash for upgrade safety

### Bundle Import/Export

- Hippobundle v1 format (`bundle` + `bundle_crypto` modules)
- Blob hooks for custom read/write during import/export
- Preserves metadata, annotations, notes, collections, tags

## Library Listing (`documents.rs`)

### `list_library()` — The core library view

The method builds the library view in stages:

1. **Base document rows**: Query all documents (live + trashed), ordered by `last_opened_at DESC, rowid DESC`
2. **Enrich with collections/tags**: Join `document_collections` → `collections` and `document_tags` → `tags`
3. **Markdown content titles**: For unnamed Markdown documents:
   - Check if a linked note exists → use note's derived title
   - Else derive from page-0 text using `derive_note_title()`
   - User explicit title takes priority

4. **`has_linked_note` flag**: Set when a note's `document_id` matches the document id

Key behaviors:
- **Trashed documents** still appear in library (with `deleted_at_unix` set)
- **Extraction quality** mean is computed from `page_texts.quality`
- **Content title derivation**:
  - If document has explicit `title` → use it
  - If document is Markdown + has linked note → use note title
  - If document is Markdown + no linked note → derive from page-0 text
  - Otherwise → `None` (shows original filename in UI)

### `list_recent(limit)` — Recently opened documents

Simple query: `WHERE deleted_at_unix IS NULL ORDER BY last_opened_at DESC, rowid DESC LIMIT ?`

### Trash Management

- `trash_document()`: Sets `deleted_at_unix`, cascades to linked Markdown notes
- `restore_document()`: Clears `deleted_at_unix`, restores linked notes
- `empty_trash()`: Permanently deletes expired trashed documents + linked notes
- `purge_expired_trash()`: Retention-based purge (30 days default)

## Notes System (`notes.rs`)

### Full-Featured Note Management

#### CRUD Operations
- `create_note(id, body)`: Creates note at revision 1; errors if id exists
- `get_note(id)`: Retrieve a note by id
- `list_notes()`: All notes, most recently updated first (no bodies)
- `save_note(id, body, expected_revision, max_versions)`: Optimistic concurrency; unchanged body is no-op; prunes old versions
- `list_note_versions(id)`: Full version history (revision, body, created_at)
- `restore_note(note, versions)`: Replace note from bundle with validated version history

#### Tag Management
- `set_note_tags(id, tags)`: Normalize and persist footer tags
- `normalize_note_tags(tags)`: Trim, strip leading `#`, drop empties, case-ins dedup, ≤80 chars/tag, ≤20 tags

#### Trash for Notes
- `trash_note()`: Soft-delete with `deleted_at_unix`; removes FTS rows
- `restore_trashed_note()`: Restore note + linked document (Markdown twins only)
- `delete_note()`: Permanent delete + version history + FTS rows
- `purge_expired_trashed_notes()`: Retention-based purge

#### Convention Twin Dedup
- `dedupe_convention_twins()`: Removes old `note:X` convention entries when explicit `document_id = X` twins exist
- Keeps the newer (by `updated_at`, `revision`) entry; adopts it as the canonical note

#### Linked Note Lifecycle (Markdown twins)

Core concept: Markdown documents can have an "editable note" linked via `notes.document_id`. This is the **twin** relationship:

- **`ensure_document_note(document_id, body)`**: Registers a linked note for a Markdown document
  - If note exists → return it
  - If convention note `note:X` exists → adopt it
  - Else create new note with `doc-` prefix id
  - Linked Markdown document's hash/size syncs to note body on save

- **Shared lifecycle**: Trash/restore/delete on document cascades to note, and vice versa
  - Document trash → note trash (and FTS removal)
  - Note trash → document trash (and FTS removal)
  - Document permanent delete → note permanent delete
  - Note permanent delete → document permanent delete

- **PDF companion notes**: Notes attached to PDF documents are companions, not twins
  - Trashing/deleting a PDF leaves the note alone
  - Trashing/deleting a PDF's companion note leaves the PDF alone

### Note Title Derivation (`derive_note_title`)

```rust
pub fn derive_note_title(body: &str) -> String {
    for line in body.lines() {
        let cleaned = line.trim().trim_start_matches('#').trim();
        if !cleaned.is_empty() {
            return cleaned.chars().take(120).collect();
        }
    }
    "Untitled".to_string()
}
```

Derives from first non-empty line with `#` markers stripped, capped at 120 chars.

### Note Body Bounds

- `MAX_NOTE_BODY_BYTES`: 2 MB limit (mirrors library record bounds)
- Body validation on create/save

## Interconnections

### Document ↔ Note Linking

```
Markdown Document ── document_id ──► Note (linked editable note)
  │                                  │
  │                                  └─► note_versions (revision history)
  │                                          │
  └─► content_hash ──► document entry  └─► tags (via document_tags)
      (content address)                      │
                                             └─► collections (via document_collections)
```

### Search Integration

- Document page texts → `search_fts` (porter) + `search_tri` (trigram)
- Note bodies → FTS5 rows via `search_index::replace_note_row`
- `search_library()` searches both documents and notes
- `search_facets()` counts by kind (pdf/markdown/text/etc.), collections, tags

### Trash/Cascade Policies

| Action | Document → Note | Note → Document |
|--------|----------------|-----------------|
| Trash | If Markdown twin → trash both | If Markdown twin → trash both |
| Restore | Restore both | Restore both |
| Permanent delete | Delete note with document | Delete document with note |
| Expire (retention) | Purge with document | Purge with document |

PDF companion notes are **isolated**: they do not cascade.

### Collection/Tag Organization

- Notes can belong to collections/tags via surrogate document entries (`note:<uuid>` id)
- The `entry_document_id()` function determines the "entry" id for a note:
  - If `document_id` is set → use that
  - Otherwise → `note:<note_id>` convention entry
- Collection/tag membership is checked against this entry id

## Bug Fix: Note List Stops Responding After Opening a Note from the Library

### Symptom

At cold launch, going to the Notes view first and switching notes in
the note list works. But opening a note from the Library first (a
Markdown document, a search hit, "Open in notes", "Open in new tab",
or a titlebar note tab) permanently breaks list switching for the
rest of the session: clicking another note snaps straight back to
the deep-linked note. The backend is not involved — every Tauri note
command (`app/desktop/src-tauri/src/notes.rs`) is stateless per call.

### Root Cause

The shell's deep-link command `pendingNoteFocus = { id, nonce }`
(`App.svelte`, set by `openNoteById`) is a **one-shot command**, but
it was consumed by a **level-triggered** Svelte effect in
`NotesView.svelte`:

```ts
$effect(() => {
    const focus = focusNote;
    if (!focus) return;
    void focus.nonce;
    if (notes.some((n) => n.id === focus.id) && selectedId !== focus.id) {
        void selectNote(focus.id);
    }
});
```

Reading `notes` and `selectedId` inside the effect subscribes it to
both, and nothing ever cleared `pendingNoteFocus` in the shell
(except cancelling the unsaved-changes dialog). So after a Library
open armed it:

1. The effect selects the deep-linked note (correct, once).
2. The user clicks a different note; `loadSelected` sets
   `selectedId` to the clicked note.
3. That change re-fires the effect, which still sees the stale focus
   prop naming the old note and calls `selectNote(oldId)` — the
   click appears to do nothing.

This explains the order dependence exactly: with no Library open,
`pendingNoteFocus` is `null` and the trap never arms; restarting
clears it. (A dirty click that went through the shell's unsaved
dialog worked once, because the dialog's resume path overwrote
`pendingNoteFocus` with the clicked note — re-arming the trap on
that note for the next click.)

A second, related defect: the `onMount` fallback that was supposed
to select the focus note was an unreachable `else if` behind
`notes[0]`, leaving the effect as the only path.

### Fix

- `NotesView.svelte`: the focus effect is now edge-triggered via a
  `consumedFocusNonce` guard (`consumeFocus`): each nonce is handled
  at most once per instance, `selectedId` is read untracked, and a
  not-yet-loaded list still retries (the nonce is only consumed once
  the note is present). `onMount` now checks the focus command
  *before* the default first-note selection and consumes it there.
- `NotesView.svelte` / `App.svelte`: consuming reports
  `onFocusNoteHandled(nonce)`; the shell clears `pendingNoteFocus`
  when the nonce matches. This matters across remounts — `NotesView`
  unmounts whenever another view is shown, so without clearing, a
  stale command would resurrect on every return to the Notes view.
  Tab activation is unaffected: it always re-issues `openNoteById`
  with a fresh nonce.

### Follow-up regression: Library open showed the last-opened note

The first version of the fix above made `onMount` *also* handle the
focus command, racing the effect: `refreshList()` assigning `notes`
re-fired the effect, which consumed the command, cleared the live
`focusNote` prop via the new callback, and started
`loadSelected(selectedId)`; the `onMount` continuation then found
`focusNote` already `null`, fell through to the `notes[0]`
(most-recently-updated) fallback, and its later-resolving `getNote`
won — "opens the last opened note instead of the selected one".
Fixed by giving the mount-time command a single owner:
`NotesView` snapshots the initial `focusNote` object (`mountFocus`);
`onMount` solely handles that snapshot during initial load, the
effect ignores that exact object and handles only commands issued
while mounted, and the `notes[0]` fallback is suppressed once a
post-mount command has been consumed. A monotonic `loadSeq` token
in `loadSelected` additionally ensures only the most recent load
commits, so overlapping `getNote` calls (rapid list clicks, initial
loads) cannot resurrect a superseded selection regardless of
response order.

### Secondary fix (unrelated inconsistency, kept)

`list_library()` (`crates/storage/src/documents.rs`) built its
`note_titles` map from **all** notes including trashed ones, unlike
`list_notes()` which filters `deleted_at_unix IS NULL`. Trashed
notes could therefore set `has_linked_note` / derive
`content_title` in the library view. The query now applies the same
filter. This was *not* the cause of the symptom above.

### Testing

- `npm run check` (svelte-check): 0 errors, 0 warnings.
- `npm run test:unit`: 27/27 pass.
- `npm run build`: succeeds.
- `cargo test -p hippo-storage --lib`: 67 pass (3 ignored) for the
  storage-side change. There is no Svelte component-test harness in
  this repo, so the reactivity fix is covered by type-check + build
  plus manual verification of the sequence above.
