//! Find-in-document: query scheduling, hit stepping, scroll-to-page.

use super::*;

impl ReaderView {
    pub(super) fn schedule_find(&mut self, cx: &mut Context<Self>) {
        let generation = self.find_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if self.find_query.is_empty() {
            self.find_hits.clear();
            self.find_index = 0;
            self.find_searching = false;
            cx.notify();
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let doc = doc.clone();
        let query = self.find_query.clone();
        let counter = self.find_gen.clone();
        self.find_searching = true;
        cx.spawn(async move |this, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move {
                    let mut hits = Vec::new();
                    for page in 0..doc.page_count() {
                        if counter.load(Ordering::SeqCst) != generation {
                            return hits; // superseded by a newer query
                        }
                        for rects in doc.find(page as u32, &query) {
                            hits.push(FindHit { page, rects });
                        }
                    }
                    hits
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.find_gen.load(Ordering::SeqCst) == generation {
                    this.find_hits = hits;
                    this.find_index = 0;
                    this.find_searching = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn find_step(&mut self, delta: i32, cx: &mut Context<Self>) {
        if self.find_hits.is_empty() {
            return;
        }
        let len = self.find_hits.len() as i32;
        let next = (self.find_index as i32 + delta).rem_euclid(len);
        self.find_index = next as usize;
        let page = self.find_hits[self.find_index].page;
        self.list.scroll_to_reveal_item(self.to_item(page));
        cx.notify();
    }

    pub(super) fn scroll_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.list.scroll_to_reveal_item(self.to_item(page));
        cx.notify();
    }
}
