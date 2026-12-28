//! Hippobundle v2: portable whole-workspace backup as a zip containing
//! `manifest.json`, `data.json` (all tables, structured), and `blobs/<sha256>`
//! files for every referenced blob. Import is all-or-nothing: entry names and
//! blob hashes are verified before a single DB transaction applies the data
//! (into an empty workspace; ids are preserved for a faithful restore).
//! Encryption is a later format layer (manifest version field reserves it).

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use hippo_core::BlobHash;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::store::{Store, StoreError, insert_page_text_tx};

pub const BUNDLE_FORMAT: &str = "hippocodex-bundle";
pub const BUNDLE_VERSION: u32 = 2;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_DATA_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleReport {
    pub documents: usize,
    pub notes: usize,
    pub blobs: usize,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    schema_version: i64,
    created_at: String,
    documents: usize,
    blobs: usize,
}

#[derive(Serialize, Deserialize, Default)]
struct BundleData {
    documents: Vec<DocRow>,
    blobs: Vec<BlobRow>,
    collections: Vec<NamedRow>,
    doc_collections: Vec<(i64, i64)>,
    tags: Vec<NamedRow>,
    doc_tags: Vec<(i64, i64)>,
    reading_state: Vec<ReadingRow>,
    bookmarks: Vec<BookmarkRow>,
    page_texts: Vec<PageTextRow>,
    notes: Vec<NoteRow>,
    note_versions: Vec<NoteVersionRow>,
    note_attachments: Vec<AttachmentRow>,
    notes_fts: Vec<NoteFtsRow>,
    marks: Vec<MarkRow>,
    jobs: Vec<JobRow>,
    settings: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
struct DocRow {
    id: i64,
    blob_sha256: String,
    title: Option<String>,
    display_name: String,
    mime: Option<String>,
    page_count: Option<i64>,
    size_bytes: i64,
    imported_at: String,
    last_opened_at: Option<String>,
    trash_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct BlobRow {
    sha256: String,
    size_bytes: i64,
}

#[derive(Serialize, Deserialize)]
struct NamedRow {
    id: i64,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct ReadingRow {
    doc_id: i64,
    page: i64,
    zoom: f64,
    rotation: i64,
    layout: String,
    scroll_px: f64,
}

#[derive(Serialize, Deserialize)]
struct BookmarkRow {
    id: i64,
    doc_id: i64,
    page: i64,
    label: Option<String>,
    created_at: String,
}

#[derive(Serialize, Deserialize)]
struct PageTextRow {
    doc_id: i64,
    page: i64,
    text: String,
}

#[derive(Serialize, Deserialize)]
struct NoteRow {
    id: i64,
    doc_id: Option<i64>,
    title: Option<String>,
    body_json: String,
    schema_version: i64,
    revision: i64,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize, Deserialize)]
struct NoteVersionRow {
    note_id: i64,
    revision: i64,
    body_json: String,
    saved_at: String,
}

#[derive(Serialize, Deserialize)]
struct AttachmentRow {
    note_id: i64,
    filename: String,
    blob_sha256: String,
}

#[derive(Serialize, Deserialize)]
struct NoteFtsRow {
    note_id: i64,
    title: String,
    body: String,
}

#[derive(Serialize, Deserialize)]
struct MarkRow {
    id: i64,
    doc_id: i64,
    page: i64,
    quote: String,
    occurrence: i64,
    kind: String,
    color: String,
    opacity: f64,
    note_text: Option<String>,
    created_at: String,
}

#[derive(Serialize, Deserialize)]
struct JobRow {
    id: i64,
    kind: String,
    doc_id: Option<i64>,
    state: String,
    error: Option<String>,
}

fn invalid(msg: impl Into<String>) -> StoreError {
    StoreError::BundleInvalid(msg.into())
}

impl Store {
    pub fn export_bundle(&self, dest: &Path) -> Result<(), StoreError> {
        let data = self.collect_bundle_data()?;
        let referenced: BTreeSet<String> = data
            .documents
            .iter()
            .map(|d| d.blob_sha256.clone())
            .chain(data.note_attachments.iter().map(|a| a.blob_sha256.clone()))
            .collect();
        let created_at: String = self
            .conn
            .query_row("SELECT datetime('now')", [], |r| r.get(0))?;
        let manifest = Manifest {
            format: BUNDLE_FORMAT.into(),
            version: BUNDLE_VERSION,
            schema_version: crate::schema::SCHEMA_VERSION,
            created_at,
            documents: data.documents.len(),
            blobs: referenced.len(),
        };

        let file = File::create(dest)?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", options)?;
        zip.write_all(serde_json::to_vec_pretty(&manifest)?.as_slice())?;
        zip.start_file("data.json", options)?;
        zip.write_all(serde_json::to_vec(&data)?.as_slice())?;
        for hex in &referenced {
            let hash = BlobHash::from_hex(hex)
                .map_err(|e| StoreError::BundleInvalid(format!("bad blob hash in DB: {e}")))?;
            let bytes = self.blobs.read(hash)?;
            zip.start_file(format!("blobs/{hex}"), options)?;
            zip.write_all(&bytes)?;
        }
        zip.finish()?;
        Ok(())
    }

    pub fn import_bundle(&mut self, src: &Path) -> Result<BundleReport, StoreError> {
        let mut archive = zip::ZipArchive::new(File::open(src)?)?;
        if archive.len() > MAX_ENTRIES {
            return Err(invalid("too many entries"));
        }
        // Validate entry names up front (guarded reader discipline).
        let mut index: HashMap<String, usize> = HashMap::new();
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            let name = entry.name().to_string();
            let ok = name == "manifest.json"
                || name == "data.json"
                || (name
                    .strip_prefix("blobs/")
                    .is_some_and(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())));
            if !ok {
                return Err(invalid(format!("unexpected bundle entry: {name}")));
            }
            index.insert(name, i);
        }
        let manifest: Manifest = {
            let mut e = archive.by_index(
                *index
                    .get("manifest.json")
                    .ok_or_else(|| invalid("missing manifest.json"))?,
            )?;
            let bytes = read_capped(&mut e, MAX_MANIFEST_BYTES)?;
            serde_json::from_slice(&bytes).map_err(|e| invalid(format!("bad manifest: {e}")))?
        };
        if manifest.format != BUNDLE_FORMAT || manifest.version != BUNDLE_VERSION {
            return Err(invalid(format!(
                "unsupported bundle {} v{}",
                manifest.format, manifest.version
            )));
        }
        if manifest.schema_version != crate::schema::SCHEMA_VERSION {
            return Err(invalid(format!(
                "bundle schema {} != build schema {}",
                manifest.schema_version,
                crate::schema::SCHEMA_VERSION
            )));
        }
        let data: BundleData = {
            let mut e = archive.by_index(
                *index
                    .get("data.json")
                    .ok_or_else(|| invalid("missing data.json"))?,
            )?;
            let bytes = read_capped(&mut e, MAX_DATA_BYTES)?;
            serde_json::from_slice(&bytes).map_err(|e| invalid(format!("bad data.json: {e}")))?
        };

        // Whole-library restore semantics: refuse to merge into a live library.
        let existing: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM documents) + (SELECT COUNT(*) FROM notes)",
            [],
            |r| r.get(0),
        )?;
        if existing > 0 {
            return Err(StoreError::BundleConflict(
                "workspace is not empty; bundle import restores into a fresh workspace".into(),
            ));
        }

        // Blob phase: stream each expected blob into the CAS, verifying hashes.
        let mut referenced: BTreeSet<String> = data
            .documents
            .iter()
            .map(|d| d.blob_sha256.clone())
            .collect();
        referenced.extend(data.note_attachments.iter().map(|a| a.blob_sha256.clone()));
        for hex in &referenced {
            let Some(&i) = index.get(&format!("blobs/{hex}")) else {
                return Err(invalid(format!("missing blob entry {hex}")));
            };
            let entry = archive.by_index(i)?;
            let (hash, _size) = self.blobs.put_reader(entry)?;
            if hash.to_hex() != *hex {
                return Err(invalid(format!("blob hash mismatch for {hex}")));
            }
        }

        // DB phase: one transaction, ids preserved.
        let report = BundleReport {
            documents: data.documents.len(),
            notes: data.notes.len(),
            blobs: referenced.len(),
        };
        let tx = self.conn.transaction()?;
        for b in &data.blobs {
            if referenced.contains(&b.sha256) {
                tx.execute(
                    "INSERT INTO blobs (sha256, size_bytes) VALUES (?1, ?2)",
                    params![b.sha256, b.size_bytes],
                )?;
            }
        }
        for d in &data.documents {
            tx.execute(
                "INSERT INTO documents (id, blob_sha256, title, display_name, mime, page_count, size_bytes, imported_at, last_opened_at, trash_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![d.id, d.blob_sha256, d.title, d.display_name, d.mime, d.page_count, d.size_bytes, d.imported_at, d.last_opened_at, d.trash_at],
            )?;
        }
        let titles: HashMap<i64, String> = data
            .documents
            .iter()
            .map(|d| (d.id, d.display_name.clone()))
            .collect();
        for p in &data.page_texts {
            let title = titles.get(&p.doc_id).map(String::as_str).unwrap_or("");
            insert_page_text_tx(&tx, p.doc_id, p.page as u32, title, &p.text)?;
        }
        for c in &data.collections {
            tx.execute(
                "INSERT INTO collections (id, name) VALUES (?1, ?2)",
                params![c.id, c.name],
            )?;
        }
        for (doc, coll) in &data.doc_collections {
            tx.execute(
                "INSERT INTO doc_collections (doc_id, collection_id) VALUES (?1, ?2)",
                params![doc, coll],
            )?;
        }
        for t in &data.tags {
            tx.execute(
                "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                params![t.id, t.name],
            )?;
        }
        for (doc, tag) in &data.doc_tags {
            tx.execute(
                "INSERT INTO doc_tags (doc_id, tag_id) VALUES (?1, ?2)",
                params![doc, tag],
            )?;
        }
        for r in &data.reading_state {
            tx.execute(
                "INSERT INTO reading_state (doc_id, page, zoom, rotation, layout, scroll_px) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![r.doc_id, r.page, r.zoom, r.rotation, r.layout, r.scroll_px],
            )?;
        }
        for b in &data.bookmarks {
            tx.execute(
                "INSERT INTO bookmarks (id, doc_id, page, label, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![b.id, b.doc_id, b.page, b.label, b.created_at],
            )?;
        }
        for n in &data.notes {
            tx.execute(
                "INSERT INTO notes (id, doc_id, title, body_json, schema_version, revision, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![n.id, n.doc_id, n.title, n.body_json, n.schema_version, n.revision, n.created_at, n.updated_at],
            )?;
        }
        for v in &data.note_versions {
            tx.execute(
                "INSERT INTO note_versions (note_id, revision, body_json, saved_at) VALUES (?1, ?2, ?3, ?4)",
                params![v.note_id, v.revision, v.body_json, v.saved_at],
            )?;
        }
        for a in &data.note_attachments {
            tx.execute(
                "INSERT INTO note_attachments (note_id, filename, blob_sha256) VALUES (?1, ?2, ?3)",
                params![a.note_id, a.filename, a.blob_sha256],
            )?;
        }
        for f in &data.notes_fts {
            tx.execute(
                "INSERT INTO notes_fts (note_id, title, body) VALUES (?1, ?2, ?3)",
                params![f.note_id, f.title, f.body],
            )?;
        }
        for m in &data.marks {
            tx.execute(
                "INSERT INTO marks (id, doc_id, page, quote, occurrence, kind, color, opacity, note_text, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![m.id, m.doc_id, m.page, m.quote, m.occurrence, m.kind, m.color, m.opacity, m.note_text, m.created_at],
            )?;
        }
        for j in &data.jobs {
            tx.execute(
                "INSERT INTO jobs (id, kind, doc_id, state, error) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![j.id, j.kind, j.doc_id, j.state, j.error],
            )?;
        }
        for (k, v) in &data.settings {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
        }
        tx.commit()?;
        Ok(report)
    }

    fn collect_bundle_data(&self) -> Result<BundleData, StoreError> {
        let mut d = BundleData::default();
        macro_rules! collect {
            ($field:ident, $sql:literal, $row:expr) => {{
                let mut stmt = self.conn.prepare($sql)?;
                let rows = stmt.query_map([], $row)?;
                for r in rows {
                    d.$field.push(r?);
                }
            }};
        }
        collect!(
            documents,
            "SELECT id, blob_sha256, title, display_name, mime, page_count, size_bytes, imported_at, last_opened_at, trash_at FROM documents ORDER BY id",
            |r| Ok(DocRow {
                id: r.get(0)?,
                blob_sha256: r.get(1)?,
                title: r.get(2)?,
                display_name: r.get(3)?,
                mime: r.get(4)?,
                page_count: r.get(5)?,
                size_bytes: r.get(6)?,
                imported_at: r.get(7)?,
                last_opened_at: r.get(8)?,
                trash_at: r.get(9)?
            })
        );
        collect!(
            blobs,
            "SELECT sha256, size_bytes FROM blobs ORDER BY sha256",
            |r| Ok(BlobRow {
                sha256: r.get(0)?,
                size_bytes: r.get(1)?
            })
        );
        collect!(
            collections,
            "SELECT id, name FROM collections ORDER BY id",
            |r| Ok(NamedRow {
                id: r.get(0)?,
                name: r.get(1)?
            })
        );
        collect!(tags, "SELECT id, name FROM tags ORDER BY id", |r| Ok(
            NamedRow {
                id: r.get(0)?,
                name: r.get(1)?
            }
        ));
        collect!(
            reading_state,
            "SELECT doc_id, page, zoom, rotation, layout, scroll_px FROM reading_state ORDER BY doc_id",
            |r| Ok(ReadingRow {
                doc_id: r.get(0)?,
                page: r.get(1)?,
                zoom: r.get(2)?,
                rotation: r.get(3)?,
                layout: r.get(4)?,
                scroll_px: r.get(5)?
            })
        );
        collect!(
            bookmarks,
            "SELECT id, doc_id, page, label, created_at FROM bookmarks ORDER BY id",
            |r| Ok(BookmarkRow {
                id: r.get(0)?,
                doc_id: r.get(1)?,
                page: r.get(2)?,
                label: r.get(3)?,
                created_at: r.get(4)?
            })
        );
        collect!(
            page_texts,
            "SELECT doc_id, page, text FROM page_texts ORDER BY doc_id, page",
            |r| Ok(PageTextRow {
                doc_id: r.get(0)?,
                page: r.get(1)?,
                text: r.get(2)?
            })
        );
        collect!(
            notes,
            "SELECT id, doc_id, title, body_json, schema_version, revision, created_at, updated_at FROM notes ORDER BY id",
            |r| Ok(NoteRow {
                id: r.get(0)?,
                doc_id: r.get(1)?,
                title: r.get(2)?,
                body_json: r.get(3)?,
                schema_version: r.get(4)?,
                revision: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?
            })
        );
        collect!(
            note_versions,
            "SELECT note_id, revision, body_json, saved_at FROM note_versions ORDER BY note_id, revision",
            |r| Ok(NoteVersionRow {
                note_id: r.get(0)?,
                revision: r.get(1)?,
                body_json: r.get(2)?,
                saved_at: r.get(3)?
            })
        );
        collect!(
            note_attachments,
            "SELECT note_id, filename, blob_sha256 FROM note_attachments ORDER BY note_id, filename",
            |r| Ok(AttachmentRow {
                note_id: r.get(0)?,
                filename: r.get(1)?,
                blob_sha256: r.get(2)?
            })
        );
        collect!(
            notes_fts,
            "SELECT note_id, title, body FROM notes_fts ORDER BY note_id",
            |r| Ok(NoteFtsRow {
                note_id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?
            })
        );
        collect!(
            marks,
            "SELECT id, doc_id, page, quote, occurrence, kind, color, opacity, note_text, created_at FROM marks ORDER BY id",
            |r| Ok(MarkRow {
                id: r.get(0)?,
                doc_id: r.get(1)?,
                page: r.get(2)?,
                quote: r.get(3)?,
                occurrence: r.get(4)?,
                kind: r.get(5)?,
                color: r.get(6)?,
                opacity: r.get(7)?,
                note_text: r.get(8)?,
                created_at: r.get(9)?
            })
        );
        collect!(
            jobs,
            "SELECT id, kind, doc_id, state, error FROM jobs ORDER BY id",
            |r| Ok(JobRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                doc_id: r.get(2)?,
                state: r.get(3)?,
                error: r.get(4)?
            })
        );

        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM settings ORDER BY key")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            d.settings.push(r?);
        }
        let mut stmt = self.conn.prepare(
            "SELECT doc_id, collection_id FROM doc_collections ORDER BY doc_id, collection_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for r in rows {
            d.doc_collections.push(r?);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT doc_id, tag_id FROM doc_tags ORDER BY doc_id, tag_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for r in rows {
            d.doc_tags.push(r?);
        }
        Ok(d)
    }
}

fn read_capped<R: Read>(reader: &mut R, cap: u64) -> Result<Vec<u8>, StoreError> {
    let mut buf = Vec::new();
    reader.by_ref().take(cap + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > cap {
        return Err(invalid("bundle entry exceeds size cap"));
    }
    Ok(buf)
}
