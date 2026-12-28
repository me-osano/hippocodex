-- Hippocodex v2 schema v1 (docs/DATA_MODEL.md)
CREATE TABLE blobs (
    sha256 TEXT PRIMARY KEY,
    size_bytes INTEGER NOT NULL
);

CREATE TABLE documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    blob_sha256 TEXT NOT NULL REFERENCES blobs(sha256),
    title TEXT,
    display_name TEXT NOT NULL,
    mime TEXT,
    page_count INTEGER,
    size_bytes INTEGER NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_opened_at TEXT,
    trash_at TEXT
);

CREATE TABLE collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);

CREATE TABLE doc_collections (
    doc_id INTEGER NOT NULL REFERENCES documents(id),
    collection_id INTEGER NOT NULL REFERENCES collections(id),
    PRIMARY KEY (doc_id, collection_id)
);

CREATE TABLE tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);

CREATE TABLE doc_tags (
    doc_id INTEGER NOT NULL REFERENCES documents(id),
    tag_id INTEGER NOT NULL REFERENCES tags(id),
    PRIMARY KEY (doc_id, tag_id)
);

CREATE TABLE reading_state (
    doc_id INTEGER PRIMARY KEY REFERENCES documents(id),
    page INTEGER NOT NULL DEFAULT 0,
    zoom REAL NOT NULL DEFAULT 1.0,
    rotation INTEGER NOT NULL DEFAULT 0,
    layout TEXT NOT NULL DEFAULT 'single',
    scroll_px REAL NOT NULL DEFAULT 0.0
);

CREATE TABLE bookmarks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_id INTEGER NOT NULL REFERENCES documents(id),
    page INTEGER NOT NULL,
    label TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE page_texts (
    doc_id INTEGER NOT NULL REFERENCES documents(id),
    page INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (doc_id, page)
);

-- Notes: canonical body is the structured document JSON (NOTESEDITOR.md
-- ADR-0004); Markdown is import/export only, never stored here.
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_id INTEGER REFERENCES documents(id),
    title TEXT,
    body_json TEXT NOT NULL,
    schema_version INTEGER NOT NULL DEFAULT 1,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE note_versions (
    note_id INTEGER NOT NULL REFERENCES notes(id),
    revision INTEGER NOT NULL,
    body_json TEXT NOT NULL,
    saved_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (note_id, revision)
);

CREATE TABLE note_attachments (
    note_id INTEGER NOT NULL REFERENCES notes(id),
    filename TEXT NOT NULL,
    blob_sha256 TEXT NOT NULL REFERENCES blobs(sha256),
    PRIMARY KEY (note_id, filename)
);

CREATE TABLE marks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_id INTEGER NOT NULL REFERENCES documents(id),
    page INTEGER NOT NULL,
    quote TEXT NOT NULL,
    occurrence INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL,
    color TEXT NOT NULL,
    opacity REAL NOT NULL DEFAULT 1.0,
    note_text TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    doc_id INTEGER REFERENCES documents(id),
    state TEXT NOT NULL DEFAULT 'pending',
    error TEXT
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Notes FTS: plain-text projection computed by the notes engine at save
-- time, committed in the same transaction (NOTESEDITOR.md section 9).
CREATE VIRTUAL TABLE notes_fts USING fts5(
    note_id UNINDEXED,
    title,
    body
);

-- FTS5 index, maintained transactionally with page_texts by hippo-store.
-- Classic (non-external-content) table so snippet() works on body (col 3).
CREATE VIRTUAL TABLE pages_fts USING fts5(
    doc_id UNINDEXED,
    page UNINDEXED,
    title,
    body
);
