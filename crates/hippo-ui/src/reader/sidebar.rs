//! Reader sidebar: outline entries + page thumbnails.

use super::*;

use crate::tooltip::TipExt;

impl ReaderView {
    /// Sidebar: outline (click-to-page) + thumbnails for pages around the
    /// current read position. Thumbnail jobs are only issued for that window,
    /// so an 800-page document does not rasterize every thumbnail up front.
    pub(super) fn sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let LoadState::Ready(doc) = &self.state else {
            return div().into_any();
        };
        let doc = doc.clone();
        let top = self.list.logical_scroll_top().item_ix;

        let mut col = div()
            .id("reader-sidebar")
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .text_color(theme().text)
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll);

        if self.outline_entries.is_empty() {
            col = col.child("No contents");
        } else {
            col = col.child("Contents");
            for (i, entry) in self.outline_entries.iter().enumerate() {
                let indent = 8.0 + entry.level as f32 * 16.0;
                let row = div()
                    .id(format!("outline-{i}"))
                    .pl(px(indent))
                    .child(entry.title.clone());
                col = if let Some(page) = entry.page {
                    let row = row
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.scroll_to_page(page as usize, cx);
                        }));
                    col.child(row)
                } else {
                    col.child(row.text_color(theme().muted))
                };
            }
        }

        col = col.child("Pages");
        let count = doc.page_count();
        if count > 0 {
            let start = top.saturating_sub(2);
            let end = (top + 10).min(count - 1);
            for ix in start..=end {
                // Defer thumbnail rasterization until the current page's
                // main bitmap has landed (first-paint contention).
                let top_ready =
                    self.pages.contains_key(&top) || self.tiles.keys().any(|(p, _, _)| *p == top);
                if top_ready {
                    self.ensure_thumb(ix, cx);
                }
                let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
                    continue;
                };
                let thumb_h = THUMB_WIDTH * (pt_h / pt_w.max(1.0));
                let thumb: AnyElement = match self.thumbs.get(&ix) {
                    Some(image) => img(image.clone())
                        .w(px(THUMB_WIDTH))
                        .h(px(thumb_h))
                        .into_any(),
                    None => div()
                        .w(px(THUMB_WIDTH))
                        .h(px(thumb_h))
                        .bg(theme().page_bg)
                        .text_color(theme().page_fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(format!("{}", ix + 1))
                        .into_any(),
                };
                let row = div()
                    .id(format!("thumb-{ix}"))
                    .cursor_pointer()
                    .tip(&format!("Go to page {}", ix + 1))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(thumb)
                    .child(format!("Page {}", ix + 1));
                col = col.child(row.on_click(cx.listener(move |this, _, _, cx| {
                    this.scroll_to_page(ix, cx);
                })));
            }
        }
        col.into_any()
    }
}
