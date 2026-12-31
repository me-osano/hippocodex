//! Page/tile raster jobs: supersampled whole-page renders, thumbnails,
//! and the deep-zoom tile grid.

use super::*;

/// Grid covering a page at `scale` (pixels per point) with ~`TILE_PX`
/// square tiles. Returns (cols, rows, tile_pt_width, tile_pt_height);
/// the last column/row may be narrower (clamped to the page).
fn tile_grid(pt_w: f32, pt_h: f32, scale: f32) -> (usize, usize, f32, f32) {
    let tile_pt = TILE_PX / scale.max(0.001);
    let cols = (pt_w / tile_pt).ceil().max(1.0) as usize;
    let rows = (pt_h / tile_pt).ceil().max(1.0) as usize;
    (cols, rows, tile_pt, tile_pt)
}

/// Everything ensure_tiles needs to know about one visible tile window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TilePlan {
    pub(super) scale: f32,
    pub(super) tile_pt: f32,
    pub(super) range: (usize, usize, usize, usize), // tx0, tx1, ty0, ty1 inclusive
}

impl ReaderView {
    pub(super) fn ensure_render(&mut self, ix: usize, window: &Window, cx: &mut Context<Self>) {
        let sharp = self
            .sharp_widths
            .get(&ix)
            .is_some_and(|w| (w - self.page_width).abs() <= 1.0);
        if sharp || self.in_flight.contains(&ix) || self.failed.contains(&ix) {
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
            return;
        };
        // Bitmap pixels across the column at display pixel ratio, times
        // the supersample factor (GPU downscales; see DEFAULT_SUPERSAMPLE),
        // capped so huge pages stay under hippo-pdf's MAX_PIXELS limit.
        // Capped results are soft previews (stretched on paint); sharp
        // deep-zoom comes from the tile grid.
        let want_scale = (self.page_width * window.scale_factor()) / pt_w.max(1.0);
        let cap_scale = (hippo_pdf::MAX_PIXELS as f32 / (pt_w.max(1.0) * pt_h.max(1.0))).sqrt();
        let scale = (want_scale * self.supersample)
            .min(cap_scale)
            .max(want_scale.min(cap_scale));
        let job_width = self.page_width;
        let doc = doc.clone();
        self.in_flight.insert(ix);
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move { doc.render_page(ix as u32, scale) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.in_flight.remove(&ix);
                if (job_width - this.page_width).abs() > 1.0 {
                    return; // stale width; a fresh job will be issued on paint
                }
                match rendered {
                    Ok(bmp) => {
                        if let Some(image) = to_render_image(bmp) {
                            this.pages.insert(ix, image);
                            this.sharp_widths.insert(ix, job_width);
                        } else {
                            this.failed.insert(ix);
                        }
                    }
                    Err(_) => {
                        this.failed.insert(ix);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ensure_thumb(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.thumbs.contains_key(&ix)
            || self.thumbs_in_flight.contains(&ix)
            || self.thumbs_failed.contains(&ix)
        {
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let Some((pt_w, _pt_h)) = doc.page_dims().get(ix).copied() else {
            return;
        };
        let scale = THUMB_WIDTH / pt_w.max(1.0);
        let doc = doc.clone();
        self.thumbs_in_flight.insert(ix);
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move { doc.render_page(ix as u32, scale) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.thumbs_in_flight.remove(&ix);
                match rendered {
                    Ok(bmp) => match to_render_image(bmp) {
                        Some(image) => {
                            this.thumbs.insert(ix, image);
                        }
                        None => {
                            this.thumbs_failed.insert(ix);
                        }
                    },
                    Err(_) => {
                        this.thumbs_failed.insert(ix);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// (want_scale, cap_scale, needs_tiles) for a page at the current width.
    pub(super) fn scale_plan(&self, pt_w: f32, pt_h: f32, window: &Window) -> (f32, f32, bool) {
        let want = (self.page_width * window.scale_factor()) / pt_w.max(1.0);
        let cap = (hippo_pdf::MAX_PIXELS as f32 / (pt_w.max(1.0) * pt_h.max(1.0))).sqrt();
        (want, cap, want > cap)
    }

    /// Inclusive tile-index range intersecting the window (plus 1 tile of
    /// margin). `None` when the item has no laid-out bounds yet.
    pub(super) fn visible_tile_plan(
        &self,
        ix: usize,
        pt_w: f32,
        pt_h: f32,
        scale: f32,
        window: &Window,
    ) -> Option<TilePlan> {
        let (cols, rows, tile_pt, _) = tile_grid(pt_w, pt_h, scale);
        let bounds = self.list.bounds_for_item(ix)?;
        let win = window.bounds();
        let x0 = f32::from(bounds.origin.x).max(f32::from(win.origin.x));
        let y0 = f32::from(bounds.origin.y).max(f32::from(win.origin.y));
        let x1 = (f32::from(bounds.origin.x) + f32::from(bounds.size.width))
            .min(f32::from(win.origin.x) + f32::from(win.size.width));
        let y1 = (f32::from(bounds.origin.y) + f32::from(bounds.size.height))
            .min(f32::from(win.origin.y) + f32::from(win.size.height));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let page_w = self.page_width;
        let disp = page_w / pt_w.max(1.0);
        let ox = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - page_w) / 2.0;
        let oy = f32::from(bounds.origin.y) + 16.0;
        let pt_x0 = ((x0 - ox) / disp).clamp(0.0, pt_w);
        let pt_y0 = ((y0 - oy) / disp).clamp(0.0, pt_h);
        let pt_x1 = ((x1 - ox) / disp).clamp(0.0, pt_w);
        let pt_y1 = ((y1 - oy) / disp).clamp(0.0, pt_h);
        let tx0 = ((pt_x0 / tile_pt).floor() as usize).saturating_sub(1);
        let ty0 = ((pt_y0 / tile_pt).floor() as usize).saturating_sub(1);
        let tx1 = (((pt_x1 / tile_pt).ceil() as usize).saturating_sub(1) + 1).min(cols - 1);
        let ty1 = (((pt_y1 / tile_pt).ceil() as usize).saturating_sub(1) + 1).min(rows - 1);
        Some(TilePlan {
            scale,
            tile_pt,
            range: (tx0, tx1.max(tx0), ty0, ty1.max(ty0)),
        })
    }

    pub(super) fn ensure_tiles(
        &mut self,
        ix: usize,
        plan: &TilePlan,
        pt_w: f32,
        pt_h: f32,
        cx: &mut Context<Self>,
    ) {
        // Tiles render supersampled too; display slots stay at display
        // scale and the GPU downscales (see DEFAULT_SUPERSAMPLE).
        let scale = plan.scale * self.supersample;
        let tile_pt = plan.tile_pt;
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let doc = doc.clone();
        let job_width = self.page_width;
        let (tx0, tx1, ty0, ty1) = plan.range;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let key = (ix, tx, ty);
                let sharp = self
                    .tiles_sharp_widths
                    .get(&key)
                    .is_some_and(|w| (w - job_width).abs() <= 1.0);
                if sharp || self.tiles_in_flight.contains(&key) || self.tiles_failed.contains(&key)
                {
                    continue;
                }
                let rect = hippo_pdf::TileRect {
                    x: tx as f32 * tile_pt,
                    y: ty as f32 * tile_pt,
                    width: tile_pt.min(pt_w - tx as f32 * tile_pt),
                    height: tile_pt.min(pt_h - ty as f32 * tile_pt),
                };
                self.tiles_in_flight.insert(key);
                let doc = doc.clone();
                cx.spawn(async move |this, cx| {
                    let rendered = cx
                        .background_executor()
                        .spawn(async move { doc.render_tile(ix as u32, rect, scale) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.tiles_in_flight.remove(&key);
                        if (job_width - this.page_width).abs() > 1.0 {
                            return;
                        }
                        match rendered {
                            Ok(bmp) => match to_render_image(bmp) {
                                Some(image) => {
                                    this.tiles.insert(key, image);
                                    this.tiles_sharp_widths.insert(key, job_width);
                                }
                                None => {
                                    this.tiles_failed.insert(key);
                                }
                            },
                            Err(_) => {
                                this.tiles_failed.insert(key);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
}

fn to_render_image(bmp: RawBitmap) -> Option<Arc<RenderImage>> {
    let buf = RgbaImage::from_raw(bmp.width, bmp.height, bmp.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buf)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_covers_page_at_scale() {
        // 2880x2160pt at scale 2.0 -> 256pt tiles -> 12x9 grid (last tile clamps).
        let (cols, rows, tw, th) = tile_grid(2880.0, 2160.0, 2.0);
        assert_eq!((cols, rows), (12, 9));
        assert_eq!((tw, th), (256.0, 256.0));
        assert!((cols as f32 * tw) >= 2880.0);
    }

    #[test]
    fn grid_single_tile_when_page_small() {
        let (cols, rows, _, _) = tile_grid(612.0, 792.0, 1.0);
        assert_eq!((cols, rows), (2, 2)); // 512pt tiles at scale 1
    }
}
