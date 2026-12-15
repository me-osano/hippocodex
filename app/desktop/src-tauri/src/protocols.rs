//! Custom URI protocols: the `pdfpage://` page-render handler and its
//! path/query parsing (`hippodoc://`/`hippo-attach://` live in `run()`).

use super::AppState;
use crate::engine;
use crate::engine::CacheKey;
use std::sync::Arc;
use tauri::http::{Response, StatusCode, header};

pub(crate) fn debug_enabled() -> bool {
    std::env::var_os("HIPPO_DEBUG_LOG").is_some()
}

pub(crate) fn parse_query(query: &str) -> (u8, u64) {
    let (mut priority, mut epoch) = (1u8, 0u64);
    for part in query.split('&') {
        if let Some(v) = part.strip_prefix("p=") {
            priority = v.parse().unwrap_or(1);
        } else if let Some(v) = part.strip_prefix("e=") {
            epoch = v.parse().unwrap_or(0);
        }
    }
    (priority, epoch)
}

pub(crate) fn page_not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Vec::new())
        .unwrap()
}

pub(crate) fn page_ok(bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .body(bytes)
        .unwrap()
}

/// Serve one page image: L1 memory cache -> disk cache -> worker queue.
pub(crate) fn handle_page_request(
    state: &AppState,
    uri_path: &str,
    query: &str,
) -> Response<Vec<u8>> {
    // uri_path: "/<dochash>/<page>@<bucket>r<rotation>.png"
    let Some(key) = parse_page_path(uri_path) else {
        return page_not_found();
    };
    let (priority, epoch) = parse_query(query);
    if debug_enabled() {
        eprintln!("[pdfpage] {uri_path} p={priority} e={epoch}");
    }
    if let Some(hit) = state.l1.lock().unwrap().get(&key) {
        return page_ok((**hit).clone());
    }
    let file = engine::disk_file(&state.cache_pages_dir, &key);
    if file.exists()
        && let Ok(bytes) = std::fs::read(&file)
    {
        let shared = Arc::new(bytes);
        state
            .l1
            .lock()
            .unwrap()
            .insert(key, shared.clone(), shared.len());
        return page_ok((*shared).clone());
    }
    let rx = state.worker.submit_render(key, epoch, priority);
    match rx.recv() {
        Ok(Ok(bytes)) => page_ok((*bytes).clone()),
        Ok(Err(e)) => {
            if debug_enabled() {
                eprintln!("[pdfpage] render failed: {e}");
            }
            page_not_found()
        }
        Err(_) => page_not_found(),
    }
}

pub(crate) fn parse_page_path(uri_path: &str) -> Option<CacheKey> {
    let mut parts = uri_path.trim_start_matches('/').split('/');
    let hash = parts.next()?;
    let file = parts.next()?;
    if hash.is_empty() || parts.next().is_some() {
        return None;
    }
    let stem = file.strip_suffix(".png")?;
    let (page_s, rest) = stem.split_once('@')?;
    let (bucket_s, rot_s) = rest.split_once('r')?;
    let page: u32 = page_s.parse().ok()?;
    let bucket = engine::parse_bucket_label(bucket_s)?;
    let rotation: u8 = rot_s.parse().ok()?;
    Some(CacheKey::new(hash, page, bucket, rotation))
}
