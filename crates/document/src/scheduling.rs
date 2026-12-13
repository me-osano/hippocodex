//! Viewer scheduling: what to render, when to cancel it, and what to keep.
//!
//! Pure logic with no IO, so it is unit-testable and reusable by any
//! front-end. The desktop app feeds these decisions to the PDF engine.

use hippo_core::*;
use std::collections::HashMap;

/// Render-scale quantization: arbitrary zoom levels round **up** to the
/// next quarter step (never render below the displayed size — that
/// forces the webview to upscale and blur text) while keeping the
/// distinct cache keys coarse enough to hit. The former fixed ladder
/// topped out at 4.0, which softened every zoom beyond 400%×DPR; the
/// quarter grid reaches 8.0 and the pixel budget lives in
/// [`capped_render_scale`]. Mirrored in `PdfReader.svelte` (`bucketOf`).
pub fn bucket_scale(scale: f32) -> f32 {
    let scale = scale.clamp(0.05, 8.0);
    ((scale * 4.0).ceil() / 4.0).clamp(0.25, 8.0)
}

/// Hard bitmap budget for one rendered page (the `maxCanvasPixels`
/// analogue in pdf.js viewers): caps total pixels and any single
/// dimension so extreme zooms on huge pages stay allocatable.
pub const MAX_RENDER_PIXELS: f64 = 24_000_000.0;
pub const MAX_RENDER_DIM: f32 = 8192.0;

/// Clamp `scale` so a `page_w × page_h` pt page rendered at it fits the
/// pixel budget above.
pub fn capped_render_scale(page_w: f32, page_h: f32, scale: f32) -> f32 {
    let (w, h) = (page_w.max(1.0), page_h.max(1.0));
    let by_pixels = ((MAX_RENDER_PIXELS / (w as f64 * h as f64)).sqrt()) as f32;
    scale
        .min(by_pixels)
        .min(MAX_RENDER_DIM / w)
        .min(MAX_RENDER_DIM / h)
}

/// Pages intersecting `[scroll_top, scroll_top + viewport_height)` plus
/// `overscan` pages on each side. `page_heights` are display heights
/// (already scaled), `gap` is the spacing between pages.
pub fn visible_page_range(
    scroll_top: f32,
    viewport_height: f32,
    page_heights: &[f32],
    gap: f32,
    overscan: usize,
) -> std::ops::Range<PageIndex> {
    if page_heights.is_empty() {
        return 0..0;
    }
    let view_bottom = scroll_top + viewport_height;
    let mut top = 0f32;
    let mut first = page_heights.len() as u32;
    let mut last = 0u32; // exclusive
    for (i, h) in page_heights.iter().enumerate() {
        let bottom = top + h;
        if bottom > scroll_top && top < view_bottom {
            first = first.min(i as u32);
            last = (i as u32) + 1;
        }
        top = bottom + gap;
    }
    if first == page_heights.len() as u32 {
        // Scrolled past the end (or before the start): clamp.
        return if scroll_top <= 0.0 {
            0..overscan.min(page_heights.len()) as u32
        } else {
            let end = page_heights.len() as u32;
            (end.saturating_sub(overscan as u32))..end
        };
    }
    let start = first.saturating_sub(overscan as u32);
    let end = (last + overscan as u32).min(page_heights.len() as u32);
    start..end
}

/// Tile size in rendered pixels for high-zoom rendering.
pub const TILE_SIZE: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub page: PageIndex,
    pub scale_bits: u32,
    pub col: u32,
    pub row: u32,
}

/// Tiles of a rendered page intersecting the viewport rect (in rendered
/// pixels). Returns (col, row) pairs.
pub fn visible_tiles(
    viewport: (i32, i32, i32, i32), // x, y, width, height in rendered px
    page_rendered: (u32, u32),
) -> Vec<(u32, u32)> {
    let (vx, vy, vw, vh) = viewport;
    let (pw, ph) = page_rendered;
    let x0 = (vx.max(0) as u32).min(pw);
    let y0 = (vy.max(0) as u32).min(ph);
    let x1 = ((vx.saturating_add(vw)).max(0) as u32).min(pw);
    let y1 = ((vy.saturating_add(vh)).max(0) as u32).min(ph);
    if x0 >= x1 || y0 >= y1 || pw == 0 || ph == 0 {
        return Vec::new();
    }
    let mut tiles = Vec::new();
    for row in (y0 / TILE_SIZE)..=((y1 - 1) / TILE_SIZE) {
        for col in (x0 / TILE_SIZE)..=((x1 - 1) / TILE_SIZE) {
            tiles.push((col, row));
        }
    }
    tiles
}

/// Render-job scheduler with epoch-based cancellation: every navigation
/// bumps the epoch, and jobs from older epochs are considered cancelled.
/// This is what makes fast scrolling (page 5 -> page 80) stay responsive.
#[derive(Debug, Default)]
pub struct RenderScheduler {
    epoch: u64,
    pending: HashMap<u64, RenderJob>,
    next_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderJob {
    pub id: u64,
    pub epoch: u64,
    pub page: PageIndex,
    pub scale: f32,
}

impl RenderScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Invalidate all queued work; returns the new epoch.
    pub fn bump_epoch(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.pending.retain(|_, job| job.epoch == self.epoch);
        self.epoch
    }

    pub fn submit(&mut self, page: PageIndex, scale: f32) -> RenderJob {
        // De-duplicate: same page+scale in this epoch reuses the job.
        if let Some(job) = self
            .pending
            .values()
            .find(|j| j.page == page && j.scale == scale)
        {
            return job.clone();
        }
        self.next_id += 1;
        let job = RenderJob {
            id: self.next_id,
            epoch: self.epoch,
            page,
            scale,
        };
        self.pending.insert(job.id, job.clone());
        job
    }

    pub fn is_current(&self, job: &RenderJob) -> bool {
        job.epoch == self.epoch
    }

    pub fn complete(&mut self, job_id: u64) {
        self.pending.remove(&job_id);
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

/// Byte-budgeted LRU cache for rendered pages/tiles.
pub struct LruCache<K: Eq + std::hash::Hash + Clone, V> {
    capacity_bytes: usize,
    current_bytes: usize,
    map: HashMap<K, (V, usize)>,
    order: Vec<K>, // front = least recently used
}

impl<K: Eq + std::hash::Hash + Clone, V> LruCache<K, V> {
    pub fn new(capacity_bytes: usize) -> Self {
        Self {
            capacity_bytes,
            current_bytes: 0,
            map: HashMap::new(),
            order: Vec::new(),
        }
    }

    pub fn get(&mut self, key: &K) -> Option<&V> {
        if self.map.contains_key(key) {
            self.touch(key);
            self.map.get(key).map(|(v, _)| v)
        } else {
            None
        }
    }

    pub fn peek(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(v, _)| v)
    }

    /// Insert with its byte cost; evicts LRU entries until it fits.
    /// Entries larger than the whole budget are not stored.
    pub fn insert(&mut self, key: K, value: V, cost_bytes: usize) {
        if cost_bytes > self.capacity_bytes {
            return;
        }
        if let Some((_, old)) = self.map.remove(&key) {
            self.current_bytes -= old;
            self.order.retain(|k| k != &key);
        }
        while self.current_bytes + cost_bytes > self.capacity_bytes {
            if self.order.is_empty() {
                break;
            }
            let lru = self.order.remove(0);
            if let Some((_, cost)) = self.map.remove(&lru) {
                self.current_bytes -= cost;
            }
        }
        self.current_bytes += cost_bytes;
        self.map.insert(key.clone(), (value, cost_bytes));
        self.order.push(key);
    }

    fn touch(&mut self, key: &K) {
        self.order.retain(|k| k != key);
        self.order.push(key.clone());
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn current_bytes(&self) -> usize {
        self.current_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_bucketing_rounds_up_to_quarter_steps() {
        assert_eq!(bucket_scale(1.1), 1.25);
        assert_eq!(bucket_scale(1.3), 1.5);
        assert_eq!(bucket_scale(1.0), 1.0);
        assert_eq!(bucket_scale(2.8), 3.0);
        assert_eq!(bucket_scale(3.2), 3.25);
        assert_eq!(bucket_scale(4.2), 4.25);
        assert_eq!(bucket_scale(0.01), 0.25);
        assert_eq!(bucket_scale(99.0), 8.0);
        // Pixel-budget cap: A4 at 8x (~31Mpx) already exceeds the 24Mpx
        // budget, so it clamps below 8 (but above the old 4.0 ceiling);
        // a huge poster page clamps far lower.
        let a4 = capped_render_scale(612.0, 792.0, 8.0);
        assert!(a4 > 4.0 && a4 < 8.0, "A4 capped scale in (4, 8), got {a4}");
        assert_eq!(capped_render_scale(612.0, 792.0, 2.0), 2.0);
        let poster = capped_render_scale(5000.0, 5000.0, 8.0);
        assert!(poster < 1.0, "poster scale capped, got {poster}");
        assert!((poster as f64 * poster as f64 * 25_000_000.0) <= MAX_RENDER_PIXELS + 1.0);
    }

    #[test]
    fn visible_range_includes_overscan() {
        let heights = vec![100.0; 10];
        let range = visible_page_range(200.0, 200.0, &heights, 10.0, 1);
        // pages laid out at 0,110,220,330 (bottoms 100,210,320,430);
        // viewport 200..400 intersects pages 1,2,3 -> 1..4, +1 overscan -> 0..5
        assert_eq!(range, 0..5);
    }

    #[test]
    fn visible_range_clamps_at_ends() {
        let heights = vec![100.0; 3];
        assert_eq!(visible_page_range(0.0, 100.0, &heights, 0.0, 1), 0..2);
        assert_eq!(visible_page_range(9999.0, 100.0, &heights, 0.0, 1), 2..3);
        assert_eq!(visible_page_range(0.0, 100.0, &[], 0.0, 1), 0..0);
    }

    #[test]
    fn tiles_cover_viewport_only() {
        let tiles = visible_tiles((100, 100, 800, 600), (2000, 2000));
        assert!(tiles.contains(&(0, 0)));
        assert!(tiles.contains(&(1, 1)));
        assert!(visible_tiles((5000, 0, 100, 100), (2000, 2000)).is_empty());
    }

    #[test]
    fn scheduler_cancels_stale_epoch() {
        let mut s = RenderScheduler::new();
        let job = s.submit(5, 1.0);
        assert!(s.is_current(&job));
        s.bump_epoch();
        assert!(!s.is_current(&job));
        let dup = s.submit(5, 1.0);
        assert_eq!(s.submit(5, 1.0).id, dup.id); // de-duplicated
        assert_eq!(s.pending_count(), 1);
    }

    #[test]
    fn lru_evicts_least_recently_used() {
        let mut cache: LruCache<u32, u32> = LruCache::new(30);
        cache.insert(1, 10, 10);
        cache.insert(2, 20, 10);
        cache.insert(3, 30, 10);
        assert_eq!(cache.get(&1), Some(&10)); // 1 is now most-recent
        cache.insert(4, 40, 10); // evicts 2
        assert_eq!(cache.peek(&2), None);
        assert_eq!(cache.peek(&1), Some(&10));
        assert_eq!(cache.current_bytes(), 30);
        cache.insert(9, 90, 1000); // oversized: never stored
        assert_eq!(cache.peek(&9), None);
    }
}
