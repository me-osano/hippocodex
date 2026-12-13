//! Thin desktop wrappers over `hippo-operations` bundle export/import.
//! All format and cryptography logic lives in the operations crate;
//! blob bytes go through vault-aware hooks so bundles always carry
//! plaintext (the bundle has its own optional passphrase encryption).

use std::path::Path;
use std::sync::Arc;

pub use hippo_operations::{BlobHooks, ExportReport, ImportReport};

#[allow(clippy::type_complexity)]
fn vault_hooks(
    state: &Arc<crate::AppState>,
) -> (
    impl Fn(&str) -> Result<Vec<u8>, String>,
    impl Fn(&str, &[u8]) -> Result<(), String>,
    impl Fn(&str) -> Result<Vec<u8>, String>,
    impl Fn(&str, &[u8]) -> Result<(), String>,
) {
    let shared = state.clone();
    let read_document = move |hash: &str| crate::read_blob_bytes(&shared, hash);
    let shared = state.clone();
    let write_document =
        move |hash: &str, bytes: &[u8]| crate::write_blob_bytes(&shared, hash, bytes);
    let shared = state.clone();
    let read_attachment = move |name: &str| crate::read_attachment_bytes(&shared, name);
    let shared = state.clone();
    let write_attachment =
        move |name: &str, bytes: &[u8]| crate::write_attachment_bytes(&shared, name, bytes);
    (
        read_document,
        write_document,
        read_attachment,
        write_attachment,
    )
}

pub fn export_bundle(
    state: &Arc<crate::AppState>,
    dest: &Path,
    passphrase: Option<&str>,
    collection: Option<&str>,
) -> Result<ExportReport, String> {
    let mut storage = state.storage.lock().unwrap();
    let blobs = crate::blobs_dir_of(state);
    let (read_document, write_document, read_attachment, write_attachment) = vault_hooks(state);
    hippo_operations::export_bundle_with_hooks(
        &mut storage,
        &blobs,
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

pub fn import_bundle(
    state: &Arc<crate::AppState>,
    src: &Path,
    passphrase: Option<&str>,
) -> Result<ImportReport, String> {
    let mut storage = state.storage.lock().unwrap();
    let blobs = crate::blobs_dir_of(state);
    let (read_document, write_document, read_attachment, write_attachment) = vault_hooks(state);
    hippo_operations::import_bundle_with_hooks(
        &mut storage,
        &blobs,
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
