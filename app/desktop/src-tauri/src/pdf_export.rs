//! Annotated PDF export command: storage lookup + destination
//! writing. The lopdf surgery itself lives in
//! `hippo-tools::annotated` (pure byte-in/byte-out).

use super::{AppState, err_string};
use crate::blobs::read_blob_bytes_capped;
use crate::library::MAX_THUMB_SOURCE_BYTES;
use hippo_core::{Annotation, AnnotationKind};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn export_annotated_pdf(
    document_id: String,
    dest: String,
    flattened: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<u64, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let anns = {
            let storage = state.storage.lock().unwrap();
            storage
                .list_annotations(&document_id, None)
                .map_err(err_string)?
        };
        let visible: Vec<Annotation> = anns
            .into_iter()
            .filter(|a| a.kind != AnnotationKind::Drawing)
            .collect();
        if visible.is_empty() {
            return Err("No marks to export yet.".to_string());
        }
        let bytes = read_blob_bytes_capped(&state, &document_id, MAX_THUMB_SOURCE_BYTES)?;
        let (out, written) = hippo_tools::export_annotated_pdf(&bytes, &visible, flattened)?;
        std::fs::write(&dest, out).map_err(|e| format!("cannot write export: {e}"))?;
        Ok(written)
    })
    .await
    .map_err(|e| e.to_string())?
}
