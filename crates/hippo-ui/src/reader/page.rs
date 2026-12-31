//! Per-page element: bitmap/tile stack, selection mouse handling,
//! mark overlays, and highlight creation.

use super::*;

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
        let bounds = self.list.bounds_for_item(ix)?;
        let page_w = self.page_width;
        let page_h = page_w * (pt_h / pt_w.max(1.0));
        let origin_x = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - page_w) / 2.0;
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

    pub(super) fn page_element(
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
                                    .bg(gpui::white())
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
                    stack = stack.child(div().w(px(page_w)).h(px(page_h)).bg(gpui::white()));
                }
            }
        } else {
            self.ensure_render(ix, window, cx);
            let inner: AnyElement = match self.pages.get(&ix) {
                Some(image) => img(image.clone()).w(px(page_w)).h(px(page_h)).into_any(),
                None => div()
                    .w(px(page_w))
                    .h(px(page_h))
                    .bg(gpui::white())
                    .text_color(gpui::black())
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
                            gpui::hsla(0.12, 1.0, 0.55, 0.55)
                        } else {
                            gpui::hsla(0.16, 1.0, 0.65, 0.35)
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
                "red" => gpui::hsla(0.0, 1.0, 0.6, 0.35),
                "green" => gpui::hsla(0.33, 1.0, 0.6, 0.35),
                "blue" => gpui::hsla(0.58, 0.9, 0.65, 0.35),
                _ => gpui::hsla(0.16, 1.0, 0.6, 0.35),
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
                            .bg(gpui::hsla(0.58, 0.8, 0.6, 0.35)),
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
                        .bg(gpui::hsla(0.58, 0.8, 0.6, 0.25)),
                );
            }
        }
        div()
            .w_full()
            .flex()
            .justify_center()
            .py_4()
            .child(stack)
            .into_any()
    }
}
