//! Library view: search field, document table, notes panel.
use super::util::*;
use super::*;

impl AppView {
    pub(super) fn render_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .text_color(gpui::white())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_xl().child(if self.library_trash {
                        "Trash"
                    } else {
                        "Hippocodex Library"
                    }))
                    .child(
                        div()
                            .id("import-files")
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_via_dialog(window, cx);
                            }))
                            .child("Import…"),
                    )
                    .child(
                        div()
                            .id("library-open")
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_document_action(window, cx);
                            }))
                            .child("Open Document…"),
                    ),
            )
            .child(
                div()
                    .id("library-search")
                    .cursor_pointer()
                    .min_w(px(280.0))
                    .px_2()
                    .py_1()
                    .bg(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_active = true;
                        cx.notify();
                    }))
                    .child(if self.query.is_empty() {
                        "Search library…".to_string()
                    } else {
                        self.query.clone()
                    }),
            );

        if let Some(status) = &self.status {
            col = col.child(status.clone());
        }

        let mut list_col = div()
            .id("library-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll);

        if !self.query.is_empty() {
            if self.hits.is_empty() {
                list_col = list_col.child("No results");
            }
            for (i, hit) in self.hits.clone().iter().enumerate() {
                let doc_id = hit.document;
                let page = hit.page;
                let label = format!(
                    "{} · p{} — {}",
                    self.doc_name(doc_id),
                    page.map(|p| (p + 1).to_string())
                        .unwrap_or_else(|| "?".into()),
                    hit.snippet
                );
                list_col = list_col.child(
                    div()
                        .id(format!("hit-{i}"))
                        .cursor_pointer()
                        .px_2()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_document(doc_id, page.map(|p| p as usize), window, cx);
                        }))
                        .child(label),
                );
            }
        } else {
            let doc_rows: Vec<DocumentRecord> = if self.library_trash {
                self.store
                    .lock()
                    .ok()
                    .and_then(|s| s.list_documents(true).ok())
                    .map(|v| v.into_iter().filter(|d| d.trashed).collect())
                    .unwrap_or_default()
            } else {
                self.docs.clone()
            };
            if doc_rows.is_empty() {
                list_col = list_col.child(if self.library_trash {
                    "Trash is empty."
                } else {
                    "No documents yet — use Import… or drag files onto the window."
                });
            }
            for doc in doc_rows {
                let row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .child(doc_icon_img(
                        crate::icons::doc_icon_for_filename(
                            &doc.display_name,
                            crate::icons::DocIconStyle::Classic,
                            16,
                        ),
                        16.0,
                    ))
                    .child(
                        div()
                            .id(format!("doc-{}", doc.id))
                            .cursor_pointer()
                            .flex_1()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_document(doc.id, None, window, cx);
                            }))
                            .child(format!(
                                "{} — {} page(s)",
                                doc.display_name,
                                doc.page_count.unwrap_or(0)
                            )),
                    )
                    .child(
                        div()
                            .id(format!("trash-{}", doc.id))
                            .cursor_pointer()
                            .px_2()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Ok(mut store) = this.store.lock() {
                                    if this.library_trash {
                                        let _ = store.restore_document(doc.id);
                                    } else {
                                        let _ = store.trash_document(doc.id);
                                    }
                                }
                                this.refresh_docs();
                                cx.notify();
                            }))
                            .child(if self.library_trash {
                                "Restore"
                            } else {
                                "Trash"
                            }),
                    );
                list_col = list_col.child(row);
            }
        }

        let mut notes_col = div().flex().flex_col().gap_1().child(
            div().flex().items_center().gap_3().child("Notes").child(
                div()
                    .id("note-new")
                    .cursor_pointer()
                    .px_2()
                    .border_1()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.create_note(window, cx);
                    }))
                    .child("New note"),
            ),
        );
        for note in self.notes_list.clone() {
            notes_col = notes_col.child(
                div()
                    .id(format!("note-{}", note.id))
                    .cursor_pointer()
                    .px_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_note(note.id, window, cx);
                    }))
                    .child(format!(
                        "{} (rev {})",
                        note.title.clone().unwrap_or_else(|| "Untitled".into()),
                        note.revision
                    )),
            );
        }
        col.child(list_col).child(notes_col).into_any()
    }
}
