//! Custom URI protocols: the `pdfpage://` page-render handler and its
//! path/query parsing (`hippodoc://`/`hippo-attach://` live in `run()`).

use super::AppState;
use crate::engine;
use crate::engine::{CacheKey, TileCacheKey};
use std::sync::Arc;
use tauri::http::{Response, StatusCode, header};

pub(crate) fn debug_enabled() -> bool {
    std::env::var_os("HIPPO_DEBUG_LOG").is_some()
}

/// Tile parameters carried in the query of a tile URL (`t`-suffixed
/// path): rect in display points plus grid indices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TileQuery {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub ix: u32,
    pub iy: u32,
}

pub(crate) fn parse_query(query: &str) -> (u8, u64, Option<TileQuery>) {
    let (mut priority, mut epoch) = (1u8, 0u64);
    let (mut tx, mut ty, mut tw, mut th, mut tix, mut tiy) = (
        None::<f32>,
        None::<f32>,
        None::<f32>,
        None::<f32>,
        None::<u32>,
        None::<u32>,
    );
    for part in query.split('&') {
        if let Some(v) = part.strip_prefix("p=") {
            priority = v.parse().unwrap_or(1);
        } else if let Some(v) = part.strip_prefix("e=") {
            epoch = v.parse().unwrap_or(0);
        } else if let Some(v) = part.strip_prefix("x=") {
            tx = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("y=") {
            ty = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("w=") {
            tw = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("h=") {
            th = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("t=") {
            let mut it = v.split(',');
            tix = it.next().and_then(|s| s.parse().ok());
            tiy = it.next().and_then(|s| s.parse().ok());
        }
    }
    let tile = match (tx, ty, tw, th, tix, tiy) {
        (Some(x), Some(y), Some(width), Some(height), Some(ix), Some(iy)) => Some(TileQuery {
            x,
            y,
            width,
            height,
            ix,
            iy,
        }),
        _ => None,
    };
    (priority, epoch, tile)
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
    // uri_path: "/<dochash>/<page>@<bucket>r<rotation>.png" (full page)
    //           "/<dochash>/<page>@<scale>r<rotation>t.png" (tile)
    let Some((key, is_tile)) = parse_page_path(uri_path) else {
        return page_not_found();
    };
    let (priority, epoch, tile_q) = parse_query(query);
    if is_tile {
        let Some(tq) = tile_q else {
            return page_not_found();
        };
        return handle_tile_request(state, key, tq, priority, epoch);
    }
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

/// Serve one tile image: tile L1 -> disk cache -> worker tile job.
/// PNG encoding happens here (protocol thread), not on the PDFium
/// worker, so a tile encode never blocks page renders.
pub(crate) fn handle_tile_request(
    state: &AppState,
    key: CacheKey,
    tq: TileQuery,
    priority: u8,
    epoch: u64,
) -> Response<Vec<u8>> {
    let tile_key = TileCacheKey::new(key.clone(), tq.ix, tq.iy);
    if let Some(hit) = state.tile_l1.lock().unwrap().get(&tile_key) {
        return page_ok((**hit).clone());
    }
    let file = engine::tile_disk_file(&state.cache_pages_dir, &tile_key);
    if file.exists()
        && let Ok(bytes) = std::fs::read(&file)
    {
        let shared = Arc::new(bytes);
        state
            .tile_l1
            .lock()
            .unwrap()
            .insert(tile_key, shared.clone(), shared.len());
        return page_ok((*shared).clone());
    }
    let rect = hippo_document::TileRect {
        x: tq.x,
        y: tq.y,
        width: tq.width,
        height: tq.height,
    };
    let scale = key.bucket_scale();
    let rx = state
        .worker
        .submit_tile_rgb(tile_key.clone(), rect, scale, epoch, priority);
    match rx.recv() {
        Ok(Ok((w, h, rgb))) => {
            let Some(png) = encode_png_rgb(w, h, rgb) else {
                return page_not_found();
            };
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = file.with_extension("png.tmp");
            if std::fs::write(&tmp, &png).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
            let shared = Arc::new(png);
            state
                .tile_l1
                .lock()
                .unwrap()
                .insert(tile_key, shared.clone(), shared.len());
            page_ok((*shared).clone())
        }
        Ok(Err(e)) => {
            if debug_enabled() {
                eprintln!("[pdfpage] tile render failed: {e}");
            }
            page_not_found()
        }
        Err(_) => page_not_found(),
    }
}

/// PNG-encode an RGB8 raster with the same fast settings as the
/// full-page path (lossless; encoder choice is not a quality knob).
fn encode_png_rgb(w: u32, h: u32, rgb: Vec<u8>) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, rgb)?);
    let mut png = Vec::new();
    let encoder = PngEncoder::new_with_quality(
        std::io::Cursor::new(&mut png),
        CompressionType::Fast,
        FilterType::Sub,
    );
    img.write_with_encoder(encoder).ok()?;
    Some(png)
}

/// Parse `/<dochash>/<page>@<label>r<rotation>[t].png`; the trailing
/// `t` marks a tile URL (label is then the exact tile scale, not a
/// quarter bucket).
pub(crate) fn parse_page_path(uri_path: &str) -> Option<(CacheKey, bool)> {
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
    let (rot_s, is_tile) = match rot_s.strip_suffix('t') {
        Some(s) => (s, true),
        None => (rot_s, false),
    };
    let rotation: u8 = rot_s.parse().ok()?;
    Some((CacheKey::new(hash, page, bucket, rotation), is_tile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tile_path_and_query() {
        let (key, is_tile) = parse_page_path("/abc123/3@2p53r1t.png").unwrap();
        assert!(is_tile);
        assert_eq!(key.doc_hash, "abc123");
        assert_eq!(key.page, 3);
        assert_eq!(key.bucket_scale(), 2.53);
        assert_eq!(key.rotation, 1);
        let (key, is_tile) = parse_page_path("/abc123/3@1p5r2.png").unwrap();
        assert!(!is_tile);
        assert_eq!(key.bucket_scale(), 1.5);
        let (p, e, tq) = parse_query("x=10.5&y=20&w=256.25&h=128&t=2,3&p=1&e=9");
        assert_eq!((p, e), (1, 9));
        let tq = tq.expect("tile query");
        assert_eq!(
            (tq.x, tq.y, tq.width, tq.height, tq.ix, tq.iy),
            (10.5, 20.0, 256.25, 128.0, 2, 3)
        );
        // Full-page query has no tile params.
        let (_, _, tq) = parse_query("p=2&e=4");
        assert!(tq.is_none());
    }
}
