//! Per-page element: bitmap/tile stack, selection mouse handling,
//! mark overlays, and highlight creation.

use super::*;

/// X origin of page `slot` inside a list item of width `item_w` whose
/// `slots` pages (each `page_w` wide, `gap` apart) are centered as a row.
/// Pure geometry for selection hit-testing; unit-tested below.
pub(super) fn spread_origin(
    item_x: f32,
    item_w: f32,
    page_w: f32,
    gap: f32,
    slots: usize,
    slot: usize,
) -> f32 {
    let slots = slots.max(1);
    let total = page_w * slots as f32 + gap * (slots - 1) as f32;
    item_x + (item_w - total) / 2.0 + slot as f32 * (page_w + gap)
}

impl ReaderView {
    /// Convert a window-space point to normalized page coords for `ix`,
    /// using the list item bounds (item is centered, py_4 = 16px top pad).
    pub(super) fn norm_point(
        &self,
        ix: usize,
        pos: gpui::Point<gpui::Pixels>,
    ) -> Option<(f32, f32)> {
        let LoadState::Ready(doc) = &self.state else {
            return None;
        };
        let (pt_w, pt_h) = doc.page_dims().get(ix).copied()?;
        let pages = doc.page_count();
        let (item_ix, slot, slots) = if self.spread {
            // A lone last page (odd page count) centers as a single slot.
            let slots = if ix.is_multiple_of(2) && ix + 1 >= pages {
                1
            } else {
                2
            };
            (ix / 2, ix % 2, slots)
        } else {
            (ix, 0, 1)
        };
        let bounds = self.list.bounds_for_item(item_ix)?;
        let page_w = self.page_width;
        let page_h = page_w * (pt_h / pt_w.max(1.0));
        let origin_x = spread_origin(
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
            page_w,
            if self.spread { SPREAD_GAP } else { 0.0 },
            slots,
            slot,
        );
        let origin_y = f32::from(bounds.origin.y) + 16.0;
        Some((
            ((f32::from(pos.x) - origin_x) / page_w).clamp(0.0, 1.0),
            ((f32::from(pos.y) - origin_y) / page_h).clamp(0.0, 1.0),
        ))
    }

    pub(super) fn create_highlight(&mut self, cx: &mut Context<Self>) {
        let (Some(sel), Some(page)) = (self.sel_info.clone(), self.sel_page) else {
            self.mark_status = Some("Select text first".into());
            cx.notify();
            return;
        };
        let Some((store, doc_id)) = self.persist.clone() else {
            self.mark_status = Some("Open from the library to save marks".into());
            cx.notify();
            return;
        };
        let loc = hippo_core::TextLocator {
            document: doc_id,
            page: page as u32,
            quote: sel.quote.clone(),
            occurrence: sel.occurrence,
            char_range: None,
        };
        let result = store
            .lock()
            .map_err(|_| "store locked".to_string())
            .and_then(|mut g| {
                g.add_mark(&loc, hippo_core::MarkKind::Highlight, "yellow", 1.0, None)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(rec) => {
                self.marks.push((rec, sel.rects.clone()));
                self.mark_status = Some("Highlighted".into());
            }
            Err(e) => self.mark_status = Some(format!("Mark failed: {e}")),
        }
        cx.notify();
    }

    /// One page's stack (bitmap/tiles + selection handlers + overlays),
    /// without the centering wrapper — shared by single and spread modes.
    pub(super) fn page_stack(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let LoadState::Ready(doc) = &self.state else {
            return div().into_any();
        };
        let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
            return div().into_any();
        };
        let page_w = self.page_width;
        let page_h = page_w * (pt_h / pt_w.max(1.0));
        let (want_scale, _cap_scale, needs_tiles) = self.scale_plan(pt_w, pt_h, window);
        let mut stack = div().relative().w(px(page_w)).h(px(page_h));
        if needs_tiles {
            let disp = page_w / pt_w.max(1.0);
            match self.visible_tile_plan(ix, pt_w, pt_h, want_scale, window) {
                Some(plan) => {
                    self.ensure_tiles(ix, &plan, pt_w, pt_h, cx);
                    let tile_pt_w = plan.tile_pt;
                    let tile_pt_h = plan.tile_pt;
                    let (tx0, tx1, ty0, ty1) = plan.range;
                    for ty in ty0..=ty1 {
                        for tx in tx0..=tx1 {
                            let tw = tile_pt_w.min(pt_w - tx as f32 * tile_pt_w);
                            let th = tile_pt_h.min(pt_h - ty as f32 * tile_pt_h);
                            let tile_el: AnyElement = match self.tiles.get(&(ix, tx, ty)) {
                                Some(image) => img(image.clone())
                                    .w(px(tw * disp))
                                    .h(px(th * disp))
                                    .into_any(),
                                None => div()
                                    .w(px(tw * disp))
                                    .h(px(th * disp))
                                    .bg(theme().page_bg)
                                    .into_any(),
                            };
                            stack = stack.child(
                                div()
                                    .absolute()
                                    .left(px(tx as f32 * tile_pt_w * disp))
                                    .top(px(ty as f32 * tile_pt_h * disp))
                                    .child(tile_el),
                            );
                        }
                    }
                }
                None => {
                    stack = stack.child(div().w(px(page_w)).h(px(page_h)).bg(theme().page_bg));
                }
            }
        } else {
            self.ensure_render(ix, window, cx);
            let inner: AnyElement = match self.pages.get(&ix) {
                Some(image) => img(image.clone()).w(px(page_w)).h(px(page_h)).into_any(),
                None => div()
                    .w(px(page_w))
                    .h(px(page_h))
                    .bg(theme().page_bg)
                    .text_color(theme().page_fg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if self.failed.contains(&ix) {
                        format!("Page {} could not be rendered", ix + 1)
                    } else {
                        format!("Page {}", ix + 1)
                    })
                    .into_any(),
            };
            stack = stack.child(inner);
        }
        stack = stack
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(p) = this.norm_point(ix, event.position) {
                        this.sel_page = Some(ix);
                        this.sel_anchor = Some(p);
                        this.sel_current = Some(p);
                        this.sel_info = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && this.sel_page == Some(ix)
                    && let Some(p) = this.norm_point(ix, event.position)
                {
                    this.sel_current = Some(p);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _, cx| {
                    if this.sel_page == Some(ix) {
                        if let (Some(a), Some(b)) = (this.sel_anchor, this.sel_current) {
                            let dragged = (a.0 - b.0).abs().max((a.1 - b.1).abs()) > 0.002;
                            this.sel_info = if dragged {
                                match &this.state {
                                    LoadState::Ready(doc) => doc.select(ix as u32, a, b),
                                    _ => None,
                                }
                            } else {
                                None
                            };
                        }
                        this.sel_anchor = None;
                        this.sel_current = None;
                        cx.notify();
                    }
                }),
            );
        for (hit_i, hit) in self.find_hits.iter().enumerate() {
            if hit.page != ix {
                continue;
            }
            let current = hit_i == self.find_index;
            for rect in &hit.rects {
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(rect.x * page_w))
                        .top(px(rect.y * page_h))
                        .w(px(rect.w * page_w))
                        .h(px(rect.h * page_h))
                        .bg(if current {
                            theme().find_current
                        } else {
                            theme().find_other
                        }),
                );
            }
        }
        // Persisted marks overlay (rects resolved at load/add time).
        for (rec, rects) in &self.marks {
            if rec.page != ix as u32 {
                continue;
            }
            let color = match rec.color.as_str() {
                "red" => theme().mark_red,
                "green" => theme().mark_green,
                "blue" => theme().mark_blue,
                _ => theme().mark_yellow,
            };
            for rect in rects {
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(rect.x * page_w))
                        .top(px(rect.y * page_h))
                        .w(px(rect.w * page_w))
                        .h(px(rect.h * page_h))
                        .bg(color),
                );
            }
        }
        // Selection overlay: live drag bbox, then resolved quote rects.
        if self.sel_page == Some(ix) {
            if let Some(sel) = &self.sel_info {
                for rect in &sel.rects {
                    stack = stack.child(
                        div()
                            .absolute()
                            .left(px(rect.x * page_w))
                            .top(px(rect.y * page_h))
                            .w(px(rect.w * page_w))
                            .h(px(rect.h * page_h))
                            .bg(theme().sel_done),
                    );
                }
            } else if let (Some(a), Some(b)) = (self.sel_anchor, self.sel_current) {
                let x = a.0.min(b.0);
                let y = a.1.min(b.1);
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(x * page_w))
                        .top(px(y * page_h))
                        .w(px((a.0 - b.0).abs() * page_w))
                        .h(px((a.1 - b.1).abs() * page_h))
                        .bg(theme().sel_drag),
                );
            }
        }
        stack.into_any()
    }

    pub(super) fn page_element(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .flex()
            .justify_center()
            .py_4()
            .child(self.page_stack(ix, window, cx))
            .into_any()
    }

    /// One spread row: pages `2*item_ix` and (when present) `2*item_ix+1`
    /// side by side, top-aligned (mixed page sizes keep their own heights).
    pub(super) fn spread_element(
        &mut self,
        item_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pages = match &self.state {
            LoadState::Ready(doc) => doc.page_count(),
            _ => return div().into_any(),
        };
        let left = item_ix * 2;
        let mut row = div()
            .w_full()
            .flex()
            .justify_center()
            .items_start()
            .gap(px(SPREAD_GAP))
            .py_4()
            .child(self.page_stack(left, window, cx));
        if left + 1 < pages {
            row = row.child(self.page_stack(left + 1, window, cx));
        }
        row.into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::spread_origin;

    #[test]
    fn single_page_is_centered() {
        // Item 100..900, page 600 wide -> origin 200.
        assert_eq!(spread_origin(100.0, 800.0, 600.0, 0.0, 1, 0), 200.0);
    }

    #[test]
    fn spread_pair_centers_as_a_row() {
        // Two 300px pages + 12px gap = 612 total in 800px item at x=100:
        // row starts at 100 + (800-612)/2 = 194; slot 1 at 194+312=506.
        assert_eq!(spread_origin(100.0, 800.0, 300.0, 12.0, 2, 0), 194.0);
        assert_eq!(spread_origin(100.0, 800.0, 300.0, 12.0, 2, 1), 506.0);
    }

    #[test]
    fn lone_last_page_centers_alone() {
        assert_eq!(spread_origin(100.0, 800.0, 300.0, 12.0, 1, 0), 350.0);
    }
}
