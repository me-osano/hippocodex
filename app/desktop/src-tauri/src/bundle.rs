//! Thin desktop wrappers over `hippo-operations` bundle export/import.
//! All format and cryptography logic lives in the operations crate.

use std::path::Path;
use std::sync::Arc;

pub use hippo_operations::{ExportReport, ImportReport};

pub fn export_bundle(
    state: &Arc<crate::AppState>,
    dest: &Path,
    passphrase: Option<&str>,
    collection: Option<&str>,
) -> Result<ExportReport, String> {
    let mut storage = state.storage.lock().unwrap();
    hippo_operations::export_bundle(
        &mut storage,
        &crate::blobs_dir_of(state),
        dest,
        passphrase,
        collection,
    )
}

pub fn import_bundle(
    state: &Arc<crate::AppState>,
    src: &Path,
    passphrase: Option<&str>,
) -> Result<ImportReport, String> {
    let mut storage = state.storage.lock().unwrap();
    hippo_operations::import_bundle(&mut storage, &crate::blobs_dir_of(state), src, passphrase)
}
