//! Portable library bundles (Hippobundle v1): plain or passphrase-encrypted.
//!
//! Container (mirrors the reference build): a ZIP with `envelope.json`
//! (encrypted bundles only), one entry per blob under `blobs/`, and the
//! manifest last. Plain bundles carry `manifest.json` and blobs named by
//! content hash; encrypted bundles carry an Argon2id-wrapped key envelope,
//! an encrypted `manifest.enc`, and blobs named by keyed opaque ids with
//! HCBL-framed ciphertext. Import validates the whole entry set and every
//! blob's hash *before* writing any rows, so a bad archive restores nothing.

use crate::Storage;
use crate::bundle_crypto::{self as crypto, KEY_BYTES, VaultKeyEnvelope};
use hippo_core::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

pub const BUNDLE_FORMAT: &str = "hippocodex-bundle";
pub const BUNDLE_VERSION: u32 = 1;
const ENCRYPTED_FORMAT: &str = "hippocodex-hippobundle-encrypted";
const ENCRYPTED_FORMAT_VERSION: u32 = 1;
const ENCRYPTED_CONTEXT: &str = "hippobundle";
const MANIFEST_FILE: &str = "manifest.json";
const ENCRYPTED_MANIFEST_FILE: &str = "manifest.enc";
const ENVELOPE_FILE: &str = "envelope.json";
const BLOBS_DIR: &str = "blobs/";

const MAX_ENTRIES: usize = 1024;
const MAX_DOCS: usize = 512;
const MAX_NOTES: usize = 512;
const MAX_ATTACHMENTS: usize = 512;
const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ENVELOPE_BYTES: u64 = 8 * 1024;
const MAX_BLOB_BYTES: u64 = 200 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub imported: usize,
    pub skipped: usize,
    /// Documents whose content hash already existed (row refreshed).
    pub deduped: usize,
    pub annotations: usize,
    pub pages: usize,
    pub labels_linked: usize,
    pub notes: usize,
    pub attachments: usize,
}

/// What an export contained (shown in the export dialog's report).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub documents: usize,
    pub annotations: usize,
    /// Extracted page texts included.
    pub pages: usize,
    /// Sum of stored blob bytes written to the archive.
    pub bytes: u64,
    /// Created notes included (whole-library exports only).
    pub notes: usize,
    /// Attachment files included (whole-library exports only).
    pub attachments: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackupEnvelope {
    format: String,
    format_version: u32,
    envelope: VaultKeyEnvelope,
}

impl BackupEnvelope {
    fn new(envelope: VaultKeyEnvelope) -> Self {
        Self {
            format: ENCRYPTED_FORMAT.into(),
            format_version: ENCRYPTED_FORMAT_VERSION,
            envelope,
        }
    }
    fn validate(&self) -> Result<(), String> {
        if self.format != ENCRYPTED_FORMAT || self.format_version != ENCRYPTED_FORMAT_VERSION {
            return Err("This is not a supported encrypted Hippobundle.".into());
        }
        self.envelope
            .validate_format()
            .map_err(|_| "The encrypted Hippobundle envelope is invalid.".to_string())
    }
}

#[derive(Serialize, Deserialize)]
struct BundleManifest {
    format: String,
    version: u32,
    exported_at: i64,
    documents: Vec<BundleDocument>,
    /// Created notes. `#[serde(default)]` keeps v1 bundles written
    /// before notes were bundled readable (and older readers ignore it).
    #[serde(default)]
    notes: Vec<BundleNote>,
    /// Note attachment files (whole-library exports only).
    #[serde(default)]
    attachments: Vec<BundleAttachment>,
}

#[derive(Serialize, Deserialize, Clone)]
struct BundleAttachment {
    /// Stored filename (`<id>.<ext>`), referenced as
    /// `hippo-attach://localhost/<id>` from note Markdown.
    id: String,
    sha256: String,
    /// Entry name inside encrypted bundles (keyed opaque id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opaque: Option<String>,
}

fn is_attachment_name(name: &str) -> bool {
    let Some((id, ext)) = name.split_once('.') else {
        return false;
    };
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp")
}

fn attachments_dir(blobs_dir: &Path) -> PathBuf {
    blobs_dir
        .parent()
        .map(|p| p.join("attachments"))
        .unwrap_or_else(|| PathBuf::from("attachments"))
}

#[derive(Serialize, Deserialize, Clone)]
struct BundleNote {
    id: String,
    title: String,
    body: String,
    revision: u32,
    created_at: i64,
    updated_at: i64,
    versions: Vec<BundleNoteVersion>,
    /// Library document this note was registered from; absent in
    /// bundles written before linked notes (serde default).
    #[serde(default)]
    document_id: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct BundleNoteVersion {
    revision: u32,
    body: String,
    created_at: i64,
}

#[derive(Serialize, Deserialize, Clone)]
struct BundleDocument {
    title: Option<String>,
    author: Option<String>,
    page_count: u32,
    file_size: Option<i64>,
    needs_password: bool,
    #[serde(default)]
    kind: DocumentKind,
    #[serde(default)]
    original_name: String,
    blob_hash: Option<String>,
    collections: Vec<String>,
    tags: Vec<String>,
    bookmarks: Vec<Bookmark>,
    annotations: Vec<Annotation>,
    progress: Option<ReadingPosition>,
    page_texts: Vec<(u32, String)>,
    #[serde(default)]
    page_qualities: Vec<(u32, f64)>,
}

struct Snapshot {
    document: BundleDocument,
    blob_file: Option<PathBuf>,
}

fn err_string(e: CoreError) -> String {
    e.to_string()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `blobs_dir/{hash[0..2]}/{hash}.bin` — the managed blob store layout.
pub fn blob_path(blobs_dir: &Path, hash: &str) -> PathBuf {
    let shard = hash.get(..2).unwrap_or("zz");
    blobs_dir.join(shard).join(format!("{hash}.bin"))
}

/// Byte-level access to the managed stores, abstracted so the desktop
/// shell can supply vault-aware hooks (decrypt on read, encrypt on
/// write) while bundle code stays format-only. All hooks move
/// *plaintext* bytes: document hooks are keyed by content hash,
/// attachment hooks by stored filename.
pub type BlobReadFn<'a> = &'a (dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync);
pub type BlobWriteFn<'a> = &'a (dyn Fn(&str, &[u8]) -> Result<(), String> + Send + Sync);

pub struct BlobHooks<'a> {
    pub read_document: BlobReadFn<'a>,
    pub write_document: BlobWriteFn<'a>,
    pub read_attachment: BlobReadFn<'a>,
    pub write_attachment: BlobWriteFn<'a>,
}

/// Plain-filesystem document read (the pre-vault store layout).
pub fn plain_read_document(blobs_dir: &Path, hash: &str) -> Result<Vec<u8>, String> {
    std::fs::read(blob_path(blobs_dir, hash)).map_err(|e| e.to_string())
}

/// Plain-filesystem document store: atomic temp+rename, skipped when
/// the blob already exists (content-addressed — same hash, same bytes).
pub fn plain_write_document(blobs_dir: &Path, hash: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = blob_path(blobs_dir, hash);
    if dest.exists() {
        return Ok(());
    }
    let shard = dest.parent().expect("blob shard dir");
    std::fs::create_dir_all(shard).map_err(|e| e.to_string())?;
    let temp = shard.join(format!("{hash}.bin.part"));
    std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &dest).map_err(|e| e.to_string())
}

/// Plain-filesystem attachment read.
pub fn plain_read_attachment(blobs_dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    std::fs::read(attachments_dir(blobs_dir).join(name)).map_err(|e| e.to_string())
}

/// Plain-filesystem attachment store: atomic temp+rename.
pub fn plain_write_attachment(blobs_dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = attachments_dir(blobs_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let temp = dir.join(format!("{name}.part"));
    std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, dir.join(name)).map_err(|e| e.to_string())
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn snapshot(
    storage: &mut Storage,
    blobs_dir: &Path,
    collection: Option<&str>,
) -> Result<Vec<Snapshot>, String> {
    // Library documents are managed copies keyed by content hash: the blob
    // file is derived from the id, no source path exists to fall back to.
    let library = storage.list_library().map_err(err_string)?;
    let mut out = Vec::new();
    for doc in library {
        if doc.deleted_at_unix.is_some() {
            continue;
        }
        // Collection-scoped exports include only members of that collection
        // (case-insensitive name match, mirroring import label resolution).
        if let Some(wanted) = collection
            && !doc
                .collections
                .iter()
                .any(|name| name.eq_ignore_ascii_case(wanted))
        {
            continue;
        }
        let blob_file = {
            let candidate = blob_path(blobs_dir, &doc.id);
            candidate.exists().then_some(candidate)
        };
        let blob_hash = blob_file.is_some().then(|| doc.id.clone());
        out.push(Snapshot {
            document: BundleDocument {
                title: doc.title.clone(),
                author: doc.author.clone(),
                page_count: doc.page_count,
                file_size: doc.file_size,
                needs_password: doc.needs_password,
                kind: doc.kind,
                original_name: doc.original_name.clone(),
                blob_hash,
                collections: doc.collections.clone(),
                tags: doc.tags.clone(),
                bookmarks: storage.list_bookmarks(&doc.id).map_err(err_string)?,
                annotations: storage
                    .list_annotations(&doc.id, None)
                    .map_err(err_string)?,
                progress: storage.get_reading_position(&doc.id).map_err(err_string)?,
                page_texts: storage.get_page_texts(&doc.id).map_err(err_string)?,
                page_qualities: storage.get_page_qualities(&doc.id).map_err(err_string)?,
            },
            blob_file,
        });
    }
    Ok(out)
}

fn encrypted_manifest_hash() -> String {
    sha256_hex(b"hippocodex-hippobundle-manifest:v1")
}

/// Export the library (or one collection of it, when `collection` is
/// given) to `dest`. With a passphrase the archive is encrypted
/// (envelope plus encrypted manifest/blobs); without, it is the plain
/// v1 container. Reads go through the plain-filesystem hooks;
/// vault-aware callers use [`export_bundle_with_hooks`].
pub fn export_bundle(
    storage: &mut Storage,
    blobs_dir: &Path,
    dest: &Path,
    passphrase: Option<&str>,
    collection: Option<&str>,
) -> Result<ExportReport, String> {
    let blobs = blobs_dir.to_path_buf();
    let read_document = move |hash: &str| plain_read_document(&blobs, hash);
    let blobs = blobs_dir.to_path_buf();
    let write_document = move |hash: &str, bytes: &[u8]| plain_write_document(&blobs, hash, bytes);
    let blobs = blobs_dir.to_path_buf();
    let read_attachment = move |name: &str| plain_read_attachment(&blobs, name);
    let blobs = blobs_dir.to_path_buf();
    let write_attachment =
        move |name: &str, bytes: &[u8]| plain_write_attachment(&blobs, name, bytes);
    export_bundle_with_hooks(
        storage,
        blobs_dir,
        dest,
        passphrase,
        collection,
        &BlobHooks {
            read_document: &read_document,
            write_document: &write_document,
            read_attachment: &read_attachment,
            write_attachment: &write_attachment,
        },
    )
}

/// [`export_bundle`] with caller-supplied blob hooks (see [`BlobHooks`]).
pub fn export_bundle_with_hooks(
    storage: &mut Storage,
    blobs_dir: &Path,
    dest: &Path,
    passphrase: Option<&str>,
    collection: Option<&str>,
    hooks: &BlobHooks<'_>,
) -> Result<ExportReport, String> {
    let snapshots = snapshot(storage, blobs_dir, collection)?;
    if snapshots.len() > MAX_DOCS {
        return Err("This library is too large to export in one backup.".into());
    }
    let blob_count = snapshots
        .iter()
        .filter(|s| s.document.blob_hash.is_some())
        .count();
    let fixed_entries = 1 + usize::from(passphrase.is_some());
    if blob_count + fixed_entries > MAX_ENTRIES {
        return Err("This library is too large to export in one backup.".into());
    }
    for snap in &snapshots {
        if let Some(hash) = &snap.document.blob_hash
            && !is_hex64(hash)
        {
            return Err("A stored original has an invalid content hash.".into());
        }
    }
    // Notes travel only with whole-library exports: they carry no
    // collections, so a collection-scoped export cannot include them.
    let bundle_notes: Vec<BundleNote> = if collection.is_none() {
        let summaries = storage.list_notes().map_err(err_string)?;
        if summaries.len() > MAX_NOTES {
            return Err("This library has too many notes to export in one backup.".into());
        }
        let mut out = Vec::new();
        for summary in summaries {
            let note = storage
                .get_note(&summary.id)
                .map_err(err_string)?
                .ok_or_else(|| "a note vanished during export".to_string())?;
            let versions = storage
                .list_note_versions(&note.id)
                .map_err(err_string)?
                .into_iter()
                .map(|(revision, body, created_at)| BundleNoteVersion {
                    revision,
                    body,
                    created_at,
                })
                .collect();
            out.push(BundleNote {
                id: note.id,
                title: note.title,
                body: note.body,
                revision: note.revision,
                created_at: note.created_at,
                updated_at: note.updated_at,
                versions,
                document_id: note.document_id.clone(),
                tags: note.tags.clone(),
            });
        }
        out
    } else {
        Vec::new()
    };
    // Attachment files (whole-library exports only, like notes).
    let attachment_files: Vec<(String, String)> = if collection.is_none() {
        let dir = attachments_dir(blobs_dir);
        let mut found: Vec<(String, String)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !is_attachment_name(&name) {
                    continue;
                }
                let bytes = (hooks.read_attachment)(&name)
                    .map_err(|e| format!("Could not read an attachment: {e}"))?;
                if bytes.len() as u64 > MAX_BLOB_BYTES {
                    return Err("An attachment is too large to export.".into());
                }
                found.push((name, sha256_hex(&bytes)));
            }
        }
        found.sort();
        if found.len() > MAX_ATTACHMENTS {
            return Err("This library has too many attachments to export in one backup.".into());
        }
        found
    } else {
        Vec::new()
    };
    let mut manifest = BundleManifest {
        format: BUNDLE_FORMAT.to_string(),
        version: BUNDLE_VERSION,
        exported_at: now_secs(),
        documents: snapshots.iter().map(|s| s.document.clone()).collect(),
        notes: bundle_notes.clone(),
        attachments: Vec::new(), // filled below once crypto keys exist
    };
    let crypto = match passphrase {
        Some(passphrase) => {
            let (envelope, key) = VaultKeyEnvelope::create(passphrase)?;
            Some((BackupEnvelope::new(envelope), key))
        }
        None => None,
    };

    manifest.attachments = attachment_files
        .iter()
        .map(|(name, sha)| -> Result<BundleAttachment, String> {
            Ok(BundleAttachment {
                id: name.clone(),
                sha256: sha.clone(),
                opaque: crypto
                    .as_ref()
                    .map(|(_, key)| crypto::opaque_blob_id(key, ENCRYPTED_CONTEXT, sha))
                    .transpose()?,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Could not encode the backup manifest: {e}"))?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("The backup manifest is too large to export.".into());
    }

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file =
        std::fs::File::create(dest).map_err(|e| format!("Could not create the backup: {e}"))?;
    let mut archive = ZipWriter::new(file);
    let deflated =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut total: u64 = 0;

    if let Some((envelope, _)) = &crypto {
        let encoded = serde_json::to_vec_pretty(envelope)
            .map_err(|e| format!("Could not encode the backup envelope: {e}"))?;
        if encoded.len() as u64 > MAX_ENVELOPE_BYTES {
            return Err("The backup envelope is too large.".into());
        }
        archive
            .start_file(ENVELOPE_FILE, deflated)
            .map_err(|e| format!("Could not start the backup envelope: {e}"))?;
        archive
            .write_all(&encoded)
            .map_err(|e| format!("Could not write the backup envelope: {e}"))?;
    }

    for snap in &snapshots {
        let (Some(hash), Some(_path)) = (&snap.document.blob_hash, &snap.blob_file) else {
            continue;
        };
        let plaintext = (hooks.read_document)(hash)
            .map_err(|e| format!("Could not read a stored original: {e}"))?;
        let next = total.saturating_add(plaintext.len() as u64);
        if next > MAX_TOTAL_BYTES {
            return Err("This library is too large to export in one backup.".into());
        }
        total = next;
        let (name, payload) = match &crypto {
            Some((_, key)) => {
                let opaque = crypto::opaque_blob_id(key, ENCRYPTED_CONTEXT, hash)?;
                (
                    format!("{BLOBS_DIR}{opaque}"),
                    crypto::encrypt_blob(key, ENCRYPTED_CONTEXT, hash, &plaintext)?,
                )
            }
            None => (format!("{BLOBS_DIR}{hash}"), plaintext),
        };
        archive
            .start_file(name, stored)
            .map_err(|e| format!("Could not add a stored original: {e}"))?;
        archive
            .write_all(&payload)
            .map_err(|e| format!("Could not write a stored original: {e}"))?;
    }

    for (name, sha) in &attachment_files {
        let plaintext = (hooks.read_attachment)(name)
            .map_err(|e| format!("Could not read an attachment: {e}"))?;
        if sha256_hex(&plaintext) != *sha {
            return Err("An attachment changed while the backup was being written.".into());
        }
        let next = total.saturating_add(plaintext.len() as u64);
        if next > MAX_TOTAL_BYTES {
            return Err("This library is too large to export in one backup.".into());
        }
        total = next;
        let (entry_name, payload) = match &crypto {
            Some((_, key)) => {
                let opaque = crypto::opaque_blob_id(key, ENCRYPTED_CONTEXT, sha)?;
                (
                    format!("attachments/{opaque}"),
                    crypto::encrypt_blob(key, ENCRYPTED_CONTEXT, sha, &plaintext)?,
                )
            }
            None => (format!("attachments/{name}"), plaintext),
        };
        archive
            .start_file(entry_name, stored)
            .map_err(|e| format!("Could not start an attachment entry: {e}"))?;
        archive
            .write_all(&payload)
            .map_err(|e| format!("Could not write an attachment: {e}"))?;
    }

    let (manifest_name, payload, options) = match &crypto {
        Some((_, key)) => (
            ENCRYPTED_MANIFEST_FILE,
            crypto::encrypt_blob(
                key,
                ENCRYPTED_CONTEXT,
                &encrypted_manifest_hash(),
                &manifest_bytes,
            )?,
            stored,
        ),
        None => (MANIFEST_FILE, manifest_bytes, deflated),
    };
    archive
        .start_file(manifest_name, options)
        .map_err(|e| format!("Could not start the backup manifest: {e}"))?;
    archive
        .write_all(&payload)
        .map_err(|e| format!("Could not write the backup manifest: {e}"))?;
    archive
        .finish()
        .map_err(|e| format!("Could not finish the backup: {e}"))?;
    Ok(ExportReport {
        documents: snapshots.len(),
        notes: bundle_notes.len(),
        attachments: attachment_files.len(),
        annotations: snapshots.iter().map(|s| s.document.annotations.len()).sum(),
        pages: snapshots.iter().map(|s| s.document.page_texts.len()).sum(),
        bytes: total,
    })
}

fn find_or_create_label(storage: &mut Storage, kind: &str, name: &str) -> Result<String, String> {
    let existing = if kind == "collection" {
        storage.list_collections().map_err(err_string)?
    } else {
        storage.list_tags().map_err(err_string)?
    };
    for (id, existing_name) in &existing {
        if existing_name.eq_ignore_ascii_case(name) {
            return Ok(id.clone());
        }
    }
    // Deterministic-ish id from the name (FNV-1a, same scheme as doc_hash).
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in name.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let id = format!("{}-{hash:016x}", &kind[..1]);
    if kind == "collection" {
        storage.create_collection(&id, name).map_err(err_string)?;
    } else {
        storage.create_tag(&id, name).map_err(err_string)?;
    }
    Ok(id)
}

fn entry_names<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<Vec<String>, String> {
    let mut names = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| format!("zip: {e}"))?;
        match entry.name() {
            Ok(name) => names.push(name.into_owned()),
            Err(e) => return Err(format!("invalid bundle entry name: {e}")),
        }
    }
    Ok(names)
}

/// Import a bundle (plain or passphrase-encrypted). Validation of the
/// whole archive (entries, caps, blob hashes) completes before any rows
/// are written; blob bytes are then stored deduplicated before rows.
/// Stores go through the plain-filesystem hooks; vault-aware callers
/// use [`import_bundle_with_hooks`].
pub fn import_bundle(
    storage: &mut Storage,
    blobs_dir: &Path,
    src: &Path,
    passphrase: Option<&str>,
) -> Result<ImportReport, String> {
    let blobs = blobs_dir.to_path_buf();
    let read_document = move |hash: &str| plain_read_document(&blobs, hash);
    let blobs = blobs_dir.to_path_buf();
    let write_document = move |hash: &str, bytes: &[u8]| plain_write_document(&blobs, hash, bytes);
    let blobs = blobs_dir.to_path_buf();
    let read_attachment = move |name: &str| plain_read_attachment(&blobs, name);
    let blobs = blobs_dir.to_path_buf();
    let write_attachment =
        move |name: &str, bytes: &[u8]| plain_write_attachment(&blobs, name, bytes);
    import_bundle_with_hooks(
        storage,
        blobs_dir,
        src,
        passphrase,
        &BlobHooks {
            read_document: &read_document,
            write_document: &write_document,
            read_attachment: &read_attachment,
            write_attachment: &write_attachment,
        },
    )
}

/// [`import_bundle`] with caller-supplied blob hooks (see [`BlobHooks`]).
#[allow(clippy::too_many_arguments)]
pub fn import_bundle_with_hooks(
    storage: &mut Storage,
    _blobs_dir: &Path,
    src: &Path,
    passphrase: Option<&str>,
    hooks: &BlobHooks<'_>,
) -> Result<ImportReport, String> {
    let file = std::fs::File::open(src).map_err(|e| format!("Could not read the backup: {e}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Could not read the backup: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err("This backup has too many entries to restore.".into());
    }
    let names = entry_names(&mut archive)?;

    // Envelope (encrypted bundles only).
    let key: Option<zeroize::Zeroizing<[u8; KEY_BYTES]>> =
        if names.iter().any(|n| n == ENVELOPE_FILE) {
            let envelope: BackupEnvelope = {
                let mut entry = archive
                    .by_name(ENVELOPE_FILE)
                    .map_err(|e| format!("zip: {e}"))?;
                if entry.size() > MAX_ENVELOPE_BYTES {
                    return Err("The backup envelope is too large.".into());
                }
                let mut bytes = Vec::new();
                entry
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("Could not read the backup envelope: {e}"))?;
                serde_json::from_slice(&bytes)
                    .map_err(|_| "The encrypted Hippobundle envelope is invalid.".to_string())?
            };
            envelope.validate()?;
            let passphrase = passphrase.ok_or_else(|| {
                "This Hippobundle is encrypted. A passphrase is required to restore it.".to_string()
            })?;
            Some(envelope.envelope.unlock(passphrase)?)
        } else {
            if passphrase.is_some() {
                return Err(
                    "This Hippobundle is not encrypted; restore it without a passphrase.".into(),
                );
            }
            None
        };

    // Manifest (decrypting first when encrypted).
    let manifest: BundleManifest = {
        let (name, limit) = match &key {
            Some(_) => (ENCRYPTED_MANIFEST_FILE, MAX_BLOB_BYTES),
            None => (MANIFEST_FILE, MAX_MANIFEST_BYTES),
        };
        let mut entry = archive
            .by_name(name)
            .map_err(|_| format!("This backup has no {name}."))?;
        if entry.size() > limit {
            return Err("The backup manifest is too large to restore.".into());
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read the backup manifest: {e}"))?;
        let plain = match &key {
            Some(key) => {
                let decrypted = crypto::decrypt_blob(
                    key,
                    ENCRYPTED_CONTEXT,
                    &encrypted_manifest_hash(),
                    &bytes,
                )?;
                if decrypted.len() as u64 > MAX_MANIFEST_BYTES {
                    return Err("The backup manifest is too large to restore.".into());
                }
                decrypted.to_vec()
            }
            None => bytes,
        };
        serde_json::from_slice(&plain)
            .map_err(|e| format!("The backup manifest is invalid: {e}"))?
    };
    if manifest.format != BUNDLE_FORMAT || manifest.version != BUNDLE_VERSION {
        return Err("This is not a supported Hippobundle.".into());
    }
    if manifest.documents.len() > MAX_DOCS {
        return Err("This backup has too many documents to restore.".into());
    }
    if manifest.attachments.len() > MAX_ATTACHMENTS {
        return Err("This backup has too many attachments to restore.".into());
    }
    if manifest.notes.len() > MAX_NOTES {
        return Err("This backup has too many notes to restore.".into());
    }

    // Entry-set validation: every entry must be expected, sizes capped.
    let mut expected: std::collections::HashSet<String> = std::collections::HashSet::new();
    if key.is_some() {
        expected.insert(ENVELOPE_FILE.to_string());
        expected.insert(ENCRYPTED_MANIFEST_FILE.to_string());
    } else {
        expected.insert(MANIFEST_FILE.to_string());
    }
    let mut blob_entry_by_hash: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for doc in &manifest.documents {
        let Some(hash) = &doc.blob_hash else { continue };
        if !is_hex64(hash) {
            return Err("A stored original has an invalid content hash.".into());
        }
        let candidates: Vec<String> = match &key {
            Some(key) => vec![format!(
                "{BLOBS_DIR}{}",
                crypto::opaque_blob_id(key, ENCRYPTED_CONTEXT, hash)?
            )],
            None => vec![
                format!("{BLOBS_DIR}{hash}"),
                format!("{BLOBS_DIR}{hash}.bin"),
                format!("{BLOBS_DIR}{hash}.pdf"),
            ],
        };
        let found = names.iter().find(|n| candidates.contains(n));
        match found {
            Some(name) => {
                expected.insert(name.clone());
                blob_entry_by_hash.insert(hash.clone(), name.clone());
            }
            None => {
                return Err("This backup is missing a stored original.".into());
            }
        }
    }
    for att in &manifest.attachments {
        if !is_attachment_name(&att.id) || !is_hex64(&att.sha256) {
            return Err("A stored attachment has an invalid name or hash.".into());
        }
        let entry_name = match &key {
            Some(_) => {
                let opaque = att.opaque.as_deref().ok_or_else(|| {
                    "This encrypted backup has an attachment without an entry.".to_string()
                })?;
                format!("attachments/{opaque}")
            }
            None => format!("attachments/{}", att.id),
        };
        if !names.contains(&entry_name) {
            return Err("This backup is missing an attachment.".into());
        }
        expected.insert(entry_name);
    }
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| format!("zip: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("invalid bundle entry name: {e}"))?
            .into_owned();
        if !expected.contains(&name) {
            return Err(format!("Unexpected entry in this backup: {name}"));
        }
        if entry.size() > MAX_BLOB_BYTES {
            return Err("A stored original in this backup is too large.".into());
        }
        total += entry.size();
        if total > MAX_TOTAL_BYTES {
            return Err("This backup is too large to restore.".into());
        }
    }

    // Blob phase: decrypt (when needed), verify hash, store deduplicated.
    let mut report = ImportReport {
        imported: 0,
        skipped: 0,
        deduped: 0,
        annotations: 0,
        pages: 0,
        labels_linked: 0,
        notes: 0,
        attachments: 0,
    };
    for doc in &manifest.documents {
        let Some(hash) = &doc.blob_hash else {
            report.skipped += 1;
            continue;
        };
        let entry_name = blob_entry_by_hash.get(hash).expect("validated above");
        let mut entry = archive
            .by_name(entry_name)
            .map_err(|e| format!("zip: {e}"))?;
        let mut payload = Vec::new();
        entry
            .read_to_end(&mut payload)
            .map_err(|e| format!("Could not read a stored original: {e}"))?;
        let plaintext: Vec<u8> = match &key {
            Some(key) => crypto::decrypt_blob(key, ENCRYPTED_CONTEXT, hash, &payload)?.to_vec(),
            None => payload,
        };
        if sha256_hex(&plaintext) != *hash {
            return Err("A stored original does not match its content hash.".into());
        }
        (hooks.write_document)(hash, &plaintext)
            .map_err(|e| format!("Could not store a restored original: {e}"))?;
    }

    // Attachment phase: verify hashes, store (replace-by-content).
    for att in &manifest.attachments {
        let entry_name = match &key {
            Some(_) => format!("attachments/{}", att.opaque.as_deref().unwrap_or_default()),
            None => format!("attachments/{}", att.id),
        };
        let mut entry = archive
            .by_name(&entry_name)
            .map_err(|e| format!("zip: {e}"))?;
        let mut payload = Vec::new();
        entry
            .read_to_end(&mut payload)
            .map_err(|e| format!("Could not read an attachment: {e}"))?;
        let plaintext: Vec<u8> = match &key {
            Some(key) => {
                crypto::decrypt_blob(key, ENCRYPTED_CONTEXT, &att.sha256, &payload)?.to_vec()
            }
            None => payload,
        };
        if sha256_hex(&plaintext) != att.sha256 {
            return Err("An attachment does not match its content hash.".into());
        }
        let current_matches = (hooks.read_attachment)(&att.id)
            .map(|b| sha256_hex(&b) == att.sha256)
            .unwrap_or(false);
        if !current_matches {
            (hooks.write_attachment)(&att.id, &plaintext)
                .map_err(|e| format!("Could not store a restored attachment: {e}"))?;
        }
        report.attachments += 1;
    }

    // Row phase: replace-by-hash, strict child inserts.
    for doc in &manifest.documents {
        let Some(hash) = &doc.blob_hash else { continue };
        if storage
            .get_document_by_hash(hash)
            .map_err(err_string)?
            .is_some()
            && let Ok(Some(existing)) = storage.get_document_by_hash(hash).map(|d| d.map(|d| d.id))
        {
            report.deduped += 1;
            storage.delete_document(&existing).map_err(err_string)?;
        }
        report.annotations += doc.annotations.len();
        report.pages += doc.page_texts.len();
        report.labels_linked += doc.collections.len() + doc.tags.len();
        let original_name = if doc.original_name.is_empty() {
            "document".to_string()
        } else {
            doc.original_name.clone()
        };
        let info = DocumentInfo {
            id: hash.clone(),
            title: doc.title.clone(),
            author: doc.author.clone(),
            page_count: doc.page_count,
            page_sizes: Vec::new(),
            needs_password: doc.needs_password,
            source_path: None,
            kind: doc.kind,
        };
        let new_id = storage
            .upsert_document(&info, hash, &original_name, doc.file_size)
            .map_err(err_string)?;
        // upsert deliberately ignores metadata titles; a bundle title
        // is an explicit user rename from the exporting library, so
        // restore it as one.
        if let Some(t) = doc.title.as_deref().filter(|t| !t.trim().is_empty()) {
            storage.rename_document(&new_id, t).map_err(err_string)?;
        }
        for bookmark in &doc.bookmarks {
            storage
                .add_bookmark(
                    &bookmark.id,
                    &new_id,
                    bookmark.page,
                    bookmark.label.as_deref(),
                )
                .map_err(err_string)?;
        }
        for annotation in &doc.annotations {
            let mut ann = annotation.clone();
            ann.document_id = new_id.clone();
            storage.create_annotation(&ann).map_err(err_string)?;
        }
        if !doc.page_texts.is_empty() {
            storage
                .save_page_texts(&new_id, &doc.page_texts, &doc.page_qualities)
                .map_err(err_string)?;
        }
        if let Some(progress) = &doc.progress {
            storage
                .save_reading_position(progress, &new_id)
                .map_err(err_string)?;
        }
        for name in &doc.collections {
            let collection_id = find_or_create_label(storage, "collection", name)?;
            storage
                .add_document_to_collection(&new_id, &collection_id)
                .map_err(err_string)?;
        }
        for name in &doc.tags {
            let tag_id = find_or_create_label(storage, "tag", name)?;
            storage
                .add_tag_to_document(&new_id, &tag_id)
                .map_err(err_string)?;
        }
        report.imported += 1;
    }
    // Notes: replace-by-id with full version history (validated in storage).
    for note in &manifest.notes {
        let versions: Vec<(u32, String, i64)> = note
            .versions
            .iter()
            .map(|v| (v.revision, v.body.clone(), v.created_at))
            .collect();
        storage
            .restore_note(
                &hippo_core::Note {
                    id: note.id.clone(),
                    title: note.title.clone(),
                    body: note.body.clone(),
                    revision: note.revision,
                    created_at: note.created_at,
                    updated_at: note.updated_at,
                    document_id: note.document_id.clone(),
                    tags: note.tags.clone(),
                },
                &versions,
            )
            .map_err(err_string)?;
        report.notes += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_library(root: &Path) -> (Storage, PathBuf, Vec<u8>, String) {
        let blobs = root.join("blobs-a");
        std::fs::create_dir_all(&blobs).unwrap();
        let source = root.join("paper.pdf");
        let pdf_bytes: Vec<u8> = b"%PDF-1.4 fake bytes for round-trip".to_vec();
        std::fs::write(&source, &pdf_bytes).unwrap();
        let hash = sha256_hex(&pdf_bytes);
        let dest = blob_path(&blobs, &hash);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&source, &dest).unwrap();

        let mut a = Storage::in_memory().unwrap();
        let info = DocumentInfo {
            id: hash.clone(),
            title: Some("Paper".into()),
            author: Some("Ada".into()),
            page_count: 2,
            page_sizes: Vec::new(),
            needs_password: false,
            source_path: None,
            kind: DocumentKind::Pdf,
        };
        let id = a
            .upsert_document(&info, &hash, "paper.pdf", Some(pdf_bytes.len() as i64))
            .unwrap();
        // Simulate a user rename (metadata titles are no longer stored).
        a.rename_document(&id, "Paper").unwrap();
        a.create_collection("c1", "Study").unwrap();
        a.add_document_to_collection(&id, "c1").unwrap();
        a.create_tag("t1", "exam").unwrap();
        a.add_tag_to_document(&id, "t1").unwrap();
        a.add_bookmark("b1", &id, 1, Some("Intro")).unwrap();
        a.create_annotation(&Annotation {
            id: "a1".into(),
            document_id: id.clone(),
            page: 0,
            kind: AnnotationKind::Highlight,
            rect: NormalizedRect {
                x: 0.1,
                y: 0.2,
                width: 0.3,
                height: 0.02,
            },
            color: "#F5D76E".into(),
            opacity: 1.0,
            text: Some("note".into()),
            note: None,
            group_id: None,
            quads: Vec::new(),
            strokes: Vec::new(),
            created_at: 1,
            updated_at: 1,
        })
        .unwrap();
        a.save_page_texts(
            &id,
            &[(0, "alpha".into()), (1, "beta".into())],
            &[(0, 0.8), (1, 0.4)],
        )
        .unwrap();
        a.save_reading_position(
            &ReadingPosition {
                page: 1,
                zoom: 1.25,
                scroll_offset: 40.0,
            },
            &id,
        )
        .unwrap();
        (a, blobs, pdf_bytes, hash)
    }

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "hippo-bundle-{tag}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn assert_restored(b: &Storage, blobs_b: &Path, hash: &str, pdf_bytes: &[u8]) {
        let library = b.list_library().unwrap();
        assert_eq!(library.len(), 1);
        assert_eq!(library[0].title.as_deref(), Some("Paper"));
        assert_eq!(library[0].id, hash);
        assert_eq!(library[0].original_name, "paper.pdf");
        assert_eq!(library[0].collections, vec!["Study".to_string()]);
        assert_eq!(library[0].tags, vec!["exam".to_string()]);
        assert!(
            library[0]
                .extraction_quality
                .is_some_and(|q| (q - 0.6).abs() < 1e-9)
        );
        assert_eq!(std::fs::read(blob_path(blobs_b, hash)).unwrap(), pdf_bytes);
        assert_eq!(b.list_bookmarks(hash).unwrap().len(), 1);
        assert_eq!(b.list_annotations(hash, None).unwrap().len(), 1);
        assert_eq!(b.get_page_texts(hash).unwrap().len(), 2);
        assert_eq!(
            b.get_page_qualities(hash).unwrap(),
            vec![(0, 0.8), (1, 0.4)]
        );
    }

    #[test]
    fn plain_bundle_round_trip() {
        let root = temp_root("plain");
        let (mut a, blobs_a, pdf_bytes, hash) = build_library(&root);
        let bundle_path = root.join("library.hippobundle");
        let exported = export_bundle(&mut a, &blobs_a, &bundle_path, None, None).unwrap();
        assert_eq!(exported.documents, 1);
        assert_eq!(exported.annotations, 1);
        assert_eq!(exported.pages, 2);
        assert_eq!(exported.bytes, pdf_bytes.len() as u64);
        drop(a);
        let blobs_b = root.join("blobs-b");
        std::fs::create_dir_all(&blobs_b).unwrap();
        let mut b = Storage::in_memory().unwrap();
        let report = import_bundle(&mut b, &blobs_b, &bundle_path, None).unwrap();
        assert_eq!(report.imported, 1);
        assert_restored(&b, &blobs_b, &hash, &pdf_bytes);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bundle_notes_round_trip_plain_and_encrypted() {
        let root = temp_root("notes");
        let (mut a, blobs_a, _pdf_bytes, _hash) = build_library(&root);
        a.create_note("note-1", "# Trip\n\nquixotic packing")
            .unwrap();
        a.save_note("note-1", "# Trip\n\nquixotic packing list", 1, 0)
            .unwrap();
        // Attachment file (workspace attachments dir is blobs-a's parent).
        let attach_dir = root.join("attachments");
        std::fs::create_dir_all(&attach_dir).unwrap();
        let png_bytes: Vec<u8> = [
            vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
            vec![7u8; 64],
        ]
        .concat();
        std::fs::write(attach_dir.join("pic1.png"), &png_bytes).unwrap();

        // Plain export carries the note with its version history.
        let plain = root.join("notes.hippobundle");
        let exported = export_bundle(&mut a, &blobs_a, &plain, None, None).unwrap();
        assert_eq!(exported.notes, 1);
        assert_eq!(exported.attachments, 1);
        let blobs_b = root.join("blobs-b");
        std::fs::create_dir_all(&blobs_b).unwrap();
        let mut b = Storage::in_memory().unwrap();
        let report = import_bundle(&mut b, &blobs_b, &plain, None).unwrap();
        assert_eq!(report.notes, 1);
        assert_eq!(report.attachments, 1);
        assert_eq!(
            std::fs::read(attach_dir.join("pic1.png")).unwrap(),
            png_bytes
        );
        let note = b.get_note("note-1").unwrap().expect("note restored");
        assert_eq!(note.title, "Trip");
        assert_eq!(note.revision, 2);
        assert_eq!(note.body, "# Trip\n\nquixotic packing list");
        let versions = b.list_note_versions("note-1").unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[1].1, "# Trip\n\nquixotic packing list");
        // Restored notes are searchable.
        let hits = b.search_library("quixotic").unwrap();
        assert!(
            hits.iter()
                .any(|h| h.kind == "note" && h.document_id == "note-1")
        );

        // Collection-scoped exports carry no notes.
        let scoped = root.join("scoped.hippobundle");
        let scoped_report = export_bundle(&mut a, &blobs_a, &scoped, None, Some("Study")).unwrap();
        assert_eq!(scoped_report.notes, 0);
        assert_eq!(scoped_report.attachments, 0);
        let blobs_c = root.join("blobs-c");
        std::fs::create_dir_all(&blobs_c).unwrap();
        let mut c = Storage::in_memory().unwrap();
        import_bundle(&mut c, &blobs_c, &scoped, None).unwrap();
        assert!(c.get_note("note-1").unwrap().is_none());

        // Encrypted export carries notes inside the encrypted manifest.
        let encrypted = root.join("notes-encrypted.hippobundle");
        let enc_report = export_bundle(
            &mut a,
            &blobs_a,
            &encrypted,
            Some("correct horse battery staple"),
            None,
        )
        .unwrap();
        assert_eq!(enc_report.notes, 1);
        assert_eq!(enc_report.attachments, 1);
        std::fs::remove_file(attach_dir.join("pic1.png")).unwrap();
        let blobs_d = root.join("blobs-d");
        std::fs::create_dir_all(&blobs_d).unwrap();
        let mut d = Storage::in_memory().unwrap();
        let report = import_bundle(
            &mut d,
            &blobs_d,
            &encrypted,
            Some("correct horse battery staple"),
        )
        .unwrap();
        assert_eq!(report.notes, 1);
        assert_eq!(report.attachments, 1);
        assert_eq!(
            std::fs::read(attach_dir.join("pic1.png")).unwrap(),
            png_bytes
        );
        assert_eq!(d.get_note("note-1").unwrap().unwrap().revision, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn collection_scoped_export_filters_documents() {
        let root = temp_root("scoped");
        let (mut a, blobs_a, _pdf_bytes, _hash) = build_library(&root);
        // The fixture document is in collection "Study" only.
        let scoped = root.join("study.hippobundle");
        let report = export_bundle(&mut a, &blobs_a, &scoped, None, Some("study")).unwrap();
        assert_eq!(report.documents, 1);
        let empty = root.join("empty.hippobundle");
        let report = export_bundle(&mut a, &blobs_a, &empty, None, Some("Nope")).unwrap();
        assert_eq!(report.documents, 0);
        assert_eq!(report.bytes, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn encrypted_bundle_round_trip_and_wrong_passphrase() {
        let root = temp_root("encrypted");
        let (mut a, blobs_a, pdf_bytes, hash) = build_library(&root);
        let bundle_path = root.join("library-encrypted.hippobundle");
        assert_eq!(
            export_bundle(
                &mut a,
                &blobs_a,
                &bundle_path,
                Some("correct horse battery staple"),
                None,
            )
            .unwrap()
            .documents,
            1
        );
        drop(a);
        let blobs_b = root.join("blobs-b");
        std::fs::create_dir_all(&blobs_b).unwrap();
        let mut b = Storage::in_memory().unwrap();
        // Missing passphrase is a clear, retryable error.
        let err = import_bundle(&mut b, &blobs_b, &bundle_path, None).unwrap_err();
        assert!(err.contains("passphrase is required"), "{err}");
        // Wrong passphrase fails authentication.
        assert!(
            import_bundle(
                &mut b,
                &blobs_b,
                &bundle_path,
                Some("wrong passphrase wrong")
            )
            .is_err()
        );
        assert!(b.list_library().unwrap().is_empty());
        let report = import_bundle(
            &mut b,
            &blobs_b,
            &bundle_path,
            Some("correct horse battery staple"),
        )
        .unwrap();
        assert_eq!(report.imported, 1);
        assert_restored(&b, &blobs_b, &hash, &pdf_bytes);
        let _ = std::fs::remove_dir_all(&root);
    }
}
