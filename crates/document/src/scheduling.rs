//! Viewer scheduling helpers: render-scale quantization + pixel budget
//! and the byte-budgeted LRU page cache. Pure logic, no IO.
//!
//! (The former visible-range/tiling/epoch-scheduler helpers were
//! removed: the desktop engine implements its own priority queue and
//! the frontend its own virtualization, so they had no callers.)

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
