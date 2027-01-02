//! Library view (Hippocodex v1 parity): sortable/searchable document
//! list or grid with multi-select bulk actions, inline rename, trash
//! with confirmed permanent deletion, and the notes panel.
use super::util::*;
use super::*;
use crate::tooltip::TipExt;

fn doc_meta(doc: &DocumentRecord) -> String {
    let mut parts = Vec::new();
    if let Some(pages) = doc.page_count {
        parts.push(format!("{pages} pages"));
    }
    parts.push(format_bytes(doc.size_bytes));
    let ext = ext_of(&doc.display_name);
    if !ext.is_empty() && ext != doc.display_name.to_lowercase() {
        parts.push(ext.to_uppercase());
    }
    parts.join(" · ")
}

fn search_result_text(
    name: &str,
    location: &str,
    snippet: &str,
    range: Option<(u32, u32)>,
) -> AnyElement {
    let mut row = div()
        .flex()
        .flex_wrap()
        .text_sm()
        .child(format!("{name} · {location} — "));
    if let Some((start, end)) = range {
        let chars: Vec<char> = snippet.chars().collect();
        let start = (start as usize).min(chars.len());
        let end = (end as usize).min(chars.len());
        if start < end {
            row = row
                .child(chars[..start].iter().collect::<String>())
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme().check_on_border)
                        .child(chars[start..end].iter().collect::<String>()),
                )
                .child(chars[end..].iter().collect::<String>());
        } else {
            row = row.child(snippet.to_owned());
        }
    } else {
        row = row.child(snippet.to_owned());
    }
    row.into_any()
}

fn library_seg<F>(
    id: &str,
    label: &str,
    active: bool,
    cx: &mut Context<AppView>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut AppView, &mut Window, &mut Context<AppView>) + 'static,
{
    div()
        .id(id.to_string())
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .border_1()
        .border_color(if active {
            theme().overlay(0.35)
        } else {
            theme().overlay(0.10)
        })
        .bg(if active {
            theme().overlay(0.14)
        } else {
            theme().overlay(0.0)
        })
        .on_click(cx.listener(move |this, _, window, cx| f(this, window, cx)))
        .child(label.to_string())
        .into_any()
}

fn small_button<F>(
    id: String,
    label: &str,
    danger: bool,
    cx: &mut Context<AppView>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut AppView, &mut Window, &mut Context<AppView>) + 'static,
{
    div()
        .id(id)
        .cursor_pointer()
        .flex_none()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .text_sm()
        .text_color(if danger {
            theme().danger_text
        } else {
            theme().text
        })
        .border_color(if danger {
            theme().danger_border
        } else {
            theme().overlay(0.18)
        })
        .on_click(cx.listener(move |this, _, window, cx| f(this, window, cx)))
        .child(label.to_string())
        .into_any()
}

impl AppView {
    fn library_rows(&self) -> Vec<DocumentRecord> {
        let Ok(store) = self.store.lock() else {
            return Vec::new();
        };
        let mut rows = if self.library_trash {
            store
                .list_documents(true)
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d.trashed)
                .collect()
        } else if self.library_sort == LibrarySort::Recent {
            store.list_recent(100_000).unwrap_or_default()
        } else {
            store.list_documents(false).unwrap_or_default()
        };
        match self.library_sort {
            LibrarySort::Recent => {}
            LibrarySort::Title => {
                rows.sort_by_key(|d| doc_primary_name(d).to_lowercase());
            }
            LibrarySort::Pages => {
                rows.sort_by_key(|d| std::cmp::Reverse(d.page_count.unwrap_or(0)));
            }
            LibrarySort::Size => {
                rows.sort_by_key(|d| std::cmp::Reverse(d.size_bytes));
            }
        }
        rows
    }

    fn library_note_rows(&self) -> Vec<hippo_store::NoteSummary> {
        if self.library_trash {
            Vec::new()
        } else if self.query.trim().is_empty() {
            self.notes_list.clone()
        } else {
            self.note_hits
                .iter()
                .filter_map(|hit| {
                    self.notes_list
                        .iter()
                        .find(|note| note.id == hit.note_id)
                        .cloned()
                })
                .collect()
        }
    }

    fn toggle_library_checked(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if !self.library_checked.insert(id) {
            self.library_checked.remove(&id);
        }
        cx.notify();
    }

    pub(super) fn commit_library_rename(
        &mut self,
        id: DocumentId,
        draft: &str,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .store
            .lock()
            .map_err(|_| "store unavailable".to_string())
            .and_then(|mut store| {
                store
                    .rename_document(id, draft)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = result {
            self.report_activity(format!("Rename failed: {error}"), true);
        }
        self.refresh_docs(cx);
        cx.notify();
    }

    fn run_library_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.library_confirm.take() else {
            return;
        };
        let (ids, delete_forever) = match confirm {
            LibraryConfirm::Trash(ids) => (ids, false),
            LibraryConfirm::DeleteForever(ids) => (ids, true),
            LibraryConfirm::EmptyTrash(_) => {
                let ids = self
                    .store
                    .lock()
                    .ok()
                    .and_then(|s| s.list_documents(true).ok())
                    .map(|v| {
                        v.into_iter()
                            .filter(|d| d.trashed)
                            .map(|d| d.id)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                (ids, true)
            }
        };
        if let Ok(mut store) = self.store.lock() {
            for id in &ids {
                if delete_forever {
                    let _ = store.delete_document(*id);
                } else {
                    let _ = store.trash_document(*id);
                }
            }
        }
        self.library_checked.retain(|id| !ids.contains(id));
        if delete_forever {
            // Close tabs of permanently deleted documents (descending
            // indices keep positions valid while closing).
            let mut idxs: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(i, t)| match t.kind {
                    TabKind::Document(id) if ids.contains(&id) => Some(i),
                    _ => None,
                })
                .collect();
            idxs.sort_unstable_by(|a, b| b.cmp(a));
            for idx in idxs {
                self.close_tab(idx, window, cx);
            }
        }
        self.refresh_docs(cx);
        cx.notify();
    }

    fn library_checkbox(&self, id: DocumentId, cx: &mut Context<Self>) -> AnyElement {
        let checked = self.library_checked.contains(&id);
        div()
            .id(format!("check-{id}"))
            .cursor_pointer()
            .flex_none()
            .w(px(16.0))
            .h(px(16.0))
            .rounded_sm()
            .border_1()
            .border_color(if checked {
                theme().check_on_border
            } else {
                theme().overlay(0.30)
            })
            .bg(if checked {
                theme().check_on
            } else {
                theme().overlay(0.0)
            })
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .tip(if checked { "Deselect" } else { "Select" })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_library_checked(id, cx);
            }))
            .child(if checked { "✓" } else { "" })
            .into_any()
    }

    fn library_row(&mut self, doc: &DocumentRecord, cx: &mut Context<Self>) -> AnyElement {
        let renaming = self.library_rename == Some(doc.id);
        let selected = self.library_selected == Some(doc.id);
        let doc_id = doc.id;
        let title_area: AnyElement = if renaming {
            div()
                .id(format!("doc-rename-input-{}", doc.id))
                .px_2()
                .py_1()
                .rounded_md()
                .bg(theme().overlay(0.12))
                .child(if self.library_rename_draft.is_empty() {
                    div().text_color(theme().muted).child("Title…").into_any()
                } else {
                    div().child(self.library_rename_draft.clone()).into_any()
                })
                .into_any()
        } else {
            let doc_id = doc.id;
            div()
                .id(format!("doc-open-{}", doc.id))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_document(doc_id, None, window, cx);
                }))
                .child(doc_primary_name(doc))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme().muted)
                        .child(doc_meta(doc)),
                )
                .into_any()
        };

        let mut row = div()
            .id(format!("doc-row-{}", doc.id))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(if selected {
                theme().check_on_border
            } else {
                theme().overlay(0.10)
            })
            .bg(if selected {
                theme().overlay(0.10)
            } else {
                theme().overlay(0.0)
            })
            .hover(|s| s.bg(theme().overlay(0.06)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.library_selected = Some(doc_id);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(self.library_checkbox(doc.id, cx))
            .child(doc_icon_img(
                crate::icons::doc_icon_for_filename(
                    &doc.display_name,
                    crate::icons::DocIconStyle::Classic,
                    20,
                ),
                20.0,
            ))
            .child(div().flex_1().min_w_0().child(title_area));

        if !renaming {
            let doc_id = doc.id;
            let primary = doc_primary_name(doc);
            row = row.child(
                div()
                    .id(format!("doc-rename-{}", doc.id))
                    .cursor_pointer()
                    .flex_none()
                    .px_1()
                    .py_1()
                    .text_sm()
                    .text_color(theme().muted)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.library_rename = Some(doc_id);
                        this.library_rename_draft = primary.clone();
                        cx.notify();
                    }))
                    .child("Rename"),
            );
        }

        if self.library_trash {
            let doc_id = doc.id;
            row = row
                .child(small_button(
                    format!("restore-{}", doc.id),
                    "Restore",
                    false,
                    cx,
                    move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        if let Ok(mut store) = this.store.lock() {
                            let _ = store.restore_document(doc_id);
                        }
                        this.refresh_docs(cx);
                        cx.notify();
                    },
                ))
                .child(small_button(
                    format!("delete-forever-{}", doc.id),
                    "Delete forever",
                    true,
                    cx,
                    move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_confirm = Some(LibraryConfirm::DeleteForever(vec![doc_id]));
                        cx.notify();
                    },
                ));
        } else {
            let doc_id = doc.id;
            row = row.child(small_button(
                format!("trash-{}", doc.id),
                "Trash",
                false,
                cx,
                move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                    this.library_confirm = Some(LibraryConfirm::Trash(vec![doc_id]));
                    cx.notify();
                },
            ));
        }
        row.into_any()
    }

    fn library_note_row(
        &mut self,
        note: &hippo_store::NoteSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note_id = note.id;
        let title = note
            .title
            .as_deref()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or("Untitled note")
            .to_owned();
        div()
            .id(format!("library-note-row-{note_id}"))
            .debug_selector(|| "library-note-row".to_owned())
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_2()
            .rounded_md()
            .hover(|style| style.bg(theme().overlay(0.06)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_note(note_id, window, cx);
            }))
            .child(icon_el("note", 18.0))
            .child(div().flex_1().min_w_0().child(title))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme().muted)
                    .child("Note"),
            )
            .into_any()
    }

    fn library_card(&mut self, doc: &DocumentRecord, cx: &mut Context<Self>) -> AnyElement {
        let doc_id = doc.id;
        let selected = self.library_selected == Some(doc.id);
        let mut card = div()
            .id(format!("doc-card-{}", doc.id))
            .relative()
            .w(px(168.0))
            .flex_none()
            .p_3()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(if selected {
                theme().check_on_border
            } else {
                theme().overlay(0.10)
            })
            .bg(if selected {
                theme().overlay(0.10)
            } else {
                theme().overlay(0.0)
            })
            .hover(|s| s.bg(theme().overlay(0.06)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.library_selected = Some(doc_id);
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .top_1()
                    .left_1()
                    .child(self.library_checkbox(doc.id, cx)),
            )
            .child(doc_icon_img(
                crate::icons::doc_icon_for_filename(
                    &doc.display_name,
                    crate::icons::DocIconStyle::Classic,
                    40,
                ),
                40.0,
            ))
            .child(div().text_sm().child(doc_primary_name(doc)))
            .child(
                div()
                    .text_xs()
                    .text_color(theme().muted)
                    .child(doc_meta(doc)),
            );

        let mut actions = div().flex().items_center().gap_1();
        if self.library_trash {
            actions = actions
                .child(small_button(
                    format!("card-restore-{}", doc.id),
                    "Restore",
                    false,
                    cx,
                    move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        cx.stop_propagation();
                        if let Ok(mut store) = this.store.lock() {
                            let _ = store.restore_document(doc_id);
                        }
                        this.refresh_docs(cx);
                        cx.notify();
                    },
                ))
                .child(small_button(
                    format!("card-delete-{}", doc.id),
                    "Delete",
                    true,
                    cx,
                    move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        cx.stop_propagation();
                        this.library_confirm = Some(LibraryConfirm::DeleteForever(vec![doc_id]));
                        cx.notify();
                    },
                ));
        } else {
            actions = actions.child(small_button(
                format!("card-trash-{}", doc.id),
                "Trash",
                false,
                cx,
                move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                    cx.stop_propagation();
                    this.library_confirm = Some(LibraryConfirm::Trash(vec![doc_id]));
                    cx.notify();
                },
            ));
        }
        card = card.child(actions);
        card.into_any()
    }

    fn library_confirm_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(confirm) = &self.library_confirm else {
            return div().into_any();
        };
        let (eyebrow, title, body, confirm_label) = match confirm {
            LibraryConfirm::Trash(ids) => {
                let title = if ids.len() == 1 {
                    format!("Move “{}” to trash?", self.doc_name(ids[0]))
                } else {
                    format!("Move {} documents to trash?", ids.len())
                };
                (
                    "Move to trash",
                    title,
                    "Removed records stay in Trash and can be restored from there. Nothing is deleted permanently yet.".to_string(),
                    "Move to trash",
                )
            }
            LibraryConfirm::DeleteForever(ids) => {
                let title = if ids.len() == 1 {
                    format!("Delete “{}” permanently?", self.doc_name(ids[0]))
                } else {
                    format!("Delete {} documents permanently?", ids.len())
                };
                (
                    "Delete permanently",
                    title,
                    "This cannot be undone. The document and any stored copy no longer used by this workspace will be removed.".to_string(),
                    "Delete forever",
                )
            }
            LibraryConfirm::EmptyTrash(count) => (
                "Delete permanently",
                "Empty trash?".to_string(),
                format!(
                    "This cannot be undone. {count} trashed item{} and any stored copies no longer used by this workspace will be removed.",
                    if *count == 1 { "" } else { "s" }
                ),
                "Delete forever",
            ),
        };
        div()
            .id("library-confirm-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(theme().scrim(0.55))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.library_confirm = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("library-confirm-card")
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme().overlay(0.12))
                    .bg(theme().surface)
                    .text_color(theme().text)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().muted)
                            .child(eyebrow.to_string()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().subtle_text)
                            .child(body.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .justify_end()
                            .child(small_button(
                                "library-confirm-cancel".into(),
                                "Cancel",
                                false,
                                cx,
                                |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                                    this.library_confirm = None;
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .id("library-confirm-run")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .text_sm()
                                    .bg(theme().danger_bg)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_library_confirm(window, cx);
                                    }))
                                    .child(confirm_label.to_string()),
                            ),
                    ),
            )
            .into_any()
    }

    pub(super) fn render_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let searching = !self.query.trim().is_empty();
        let doc_rows: Vec<DocumentRecord> = if searching {
            Vec::new()
        } else {
            self.library_rows()
        };
        let note_rows = self.library_note_rows();
        if self.library_selected.is_none()
            && let Some(first) = doc_rows.first()
        {
            self.library_selected = Some(first.id);
        }
        let count_label = if searching {
            String::new()
        } else if self.library_trash {
            format!("{} in trash", doc_rows.len())
        } else {
            format!("{} documents · {} notes", doc_rows.len(), note_rows.len())
        };

        let mut header =
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(theme().muted).child(
                            if self.library_trash {
                                "Trash"
                            } else {
                                "Local library"
                            },
                        ))
                        .child(div().text_xl().font_weight(gpui::FontWeight::BOLD).child(
                            if self.library_trash {
                                "Trash"
                            } else {
                                "Your library, organised."
                            },
                        ))
                        .child(div().text_sm().text_color(theme().muted).child(
                            if self.library_trash {
                                "Restore items or permanently remove them."
                            } else {
                                "Imported originals are stored once on this device."
                            },
                        )),
                )
                .child(div().text_sm().text_color(theme().muted).child(count_label))
                .child(div().flex_1());
        if !searching {
            header = header
                .child(library_seg(
                    "sort-recent",
                    "Recent",
                    self.library_sort == LibrarySort::Recent,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_sort = LibrarySort::Recent;
                        cx.notify();
                    },
                ))
                .child(library_seg(
                    "sort-title",
                    "Title",
                    self.library_sort == LibrarySort::Title,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_sort = LibrarySort::Title;
                        cx.notify();
                    },
                ))
                .child(library_seg(
                    "sort-pages",
                    "Pages",
                    self.library_sort == LibrarySort::Pages,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_sort = LibrarySort::Pages;
                        cx.notify();
                    },
                ))
                .child(library_seg(
                    "sort-size",
                    "Size",
                    self.library_sort == LibrarySort::Size,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_sort = LibrarySort::Size;
                        cx.notify();
                    },
                ))
                .child(library_seg(
                    "layout-list",
                    "List",
                    !self.library_grid,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_grid = false;
                        cx.notify();
                    },
                ))
                .child(library_seg(
                    "layout-grid",
                    "Grid",
                    self.library_grid,
                    cx,
                    |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_grid = true;
                        cx.notify();
                    },
                ));
        }
        header = header
            .child(
                div()
                    .id("import-files")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.40))
                    .font_weight(gpui::FontWeight::BOLD)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.import_via_dialog(window, cx);
                    }))
                    .child("Import…"),
            )
            .child(
                div()
                    .id("library-watch")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.20))
                    .tip("Auto-import new documents from a folder while Hippocodex runs")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.prompt_watch_folder(window, cx);
                    }))
                    .child("Watch folder…"),
            )
            .child(
                div()
                    .id("library-open")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.20))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_document_action(window, cx);
                    }))
                    .child("Open Document…"),
            );

        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .text_color(theme().text)
            .child(header)
            .child(
                div()
                    .id("library-search")
                    .debug_selector(|| "library-search-input".to_owned())
                    .w_full()
                    .min_w(px(280.0))
                    .px_2()
                    .py_1()
                    .h(px(32.0))
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.15))
                    .bg(theme().overlay(0.08))
                    .track_focus(&self.query_focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        search_input::handle_key_down(this, event, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            search_input::mouse_down(this, event.position, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        search_input::mouse_move(this, event.position, window, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _cx| search_input::mouse_up(this)),
                    )
                    .child(search_input::SearchInputElement::new(
                        cx.entity(),
                        "Search library…",
                    )),
            );

        if let Some(status) = &self.status {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(theme().subtle_text)
                    .child(status.clone()),
            );
        }

        // Empty-trash action (trash scope, nothing selected required).
        if self.library_trash && !searching && !doc_rows.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1())
                    .child(small_button(
                        "empty-trash".into(),
                        "Empty trash",
                        true,
                        cx,
                        move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                            let count = this.library_rows().len();
                            this.library_confirm = Some(LibraryConfirm::EmptyTrash(count));
                            cx.notify();
                        },
                    )),
            );
        }

        // Bulk-action bar for multi-select.
        if !searching && !self.library_checked.is_empty() {
            let n = self.library_checked.len();
            let checked_ids: Vec<DocumentId> = self.library_checked.iter().copied().collect();
            let mut bar = div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(theme().overlay(0.08))
                .child(div().flex_none().child(format!("{n} selected")));
            if self.library_trash {
                let ids_restore = checked_ids.clone();
                let ids = checked_ids.clone();
                bar = bar
                    .child(small_button(
                        "bulk-restore".into(),
                        "Restore",
                        false,
                        cx,
                        move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                            if let Ok(mut store) = this.store.lock() {
                                for id in &ids_restore {
                                    let _ = store.restore_document(*id);
                                }
                            }
                            this.library_checked.clear();
                            this.refresh_docs(cx);
                            cx.notify();
                        },
                    ))
                    .child(small_button(
                        "bulk-delete-forever".into(),
                        "Delete forever",
                        true,
                        cx,
                        move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                            this.library_confirm = Some(LibraryConfirm::DeleteForever(ids.clone()));
                            cx.notify();
                        },
                    ));
            } else {
                bar = bar.child(small_button(
                    "bulk-trash".into(),
                    "Move to trash",
                    false,
                    cx,
                    move |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                        this.library_confirm = Some(LibraryConfirm::Trash(checked_ids.clone()));
                        cx.notify();
                    },
                ));
            }
            bar = bar.child(small_button(
                "bulk-clear".into(),
                "Clear",
                false,
                cx,
                |this: &mut AppView, _w: &mut Window, cx: &mut Context<AppView>| {
                    this.library_checked.clear();
                    cx.notify();
                },
            ));
            col = col.child(bar);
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

        if !note_rows.is_empty() {
            list_col = list_col.child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(theme().muted)
                    .child("NOTES"),
            );
            for note in &note_rows {
                list_col = list_col.child(self.library_note_row(note, cx));
            }
        }

        if searching {
            if self.hits.is_empty() && note_rows.is_empty() {
                list_col = list_col.child(
                    div()
                        .w_full()
                        .py_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(theme().muted)
                        .child(format!("No results for “{}”", self.query)),
                );
            }
            for (i, hit) in self.hits.clone().iter().enumerate() {
                let doc_id = hit.document;
                let page = hit.page;
                let name = self.doc_name(doc_id);
                let location = page
                    .map(|p| format!("p{}", p + 1))
                    .unwrap_or_else(|| "title".into());
                let result = search_result_text(&name, &location, &hit.snippet, hit.snippet_range);
                list_col = list_col.child(
                    div()
                        .id(format!("hit-{i}"))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_2()
                        .rounded_md()
                        .hover(|s| s.bg(theme().overlay(0.06)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_document(doc_id, page.map(|p| p as usize), window, cx);
                        }))
                        .child(doc_icon_img(
                            crate::icons::doc_icon_for_filename(
                                &name,
                                crate::icons::DocIconStyle::Classic,
                                16,
                            ),
                            16.0,
                        ))
                        .child(div().flex_1().min_w_0().child(result)),
                );
            }
        } else if doc_rows.is_empty() && note_rows.is_empty() {
            list_col = list_col.child(self.library_empty_state(cx));
        } else if self.library_grid {
            let mut grid = div().flex().flex_col().gap_3().p_1();
            for chunk in doc_rows.chunks(4) {
                let mut row_div = div().flex().flex_row().gap_3();
                for doc in chunk {
                    row_div = row_div.child(self.library_card(doc, cx));
                }
                grid = grid.child(row_div);
            }
            list_col = list_col.child(grid);
        } else {
            for doc in &doc_rows {
                list_col = list_col.child(self.library_row(doc, cx));
            }
        }

        let overlay = self.library_confirm_overlay(cx);

        let pages: u64 = doc_rows
            .iter()
            .filter_map(|doc| doc.page_count.map(|page| page as u64))
            .sum();
        let bytes: u64 = doc_rows.iter().map(|doc| doc.size_bytes).sum();
        let mut kind_counts = std::collections::HashMap::<String, usize>::new();
        for doc in &doc_rows {
            let kind = ext_of(&doc.display_name).to_uppercase();
            let kind = if kind.is_empty() {
                "Document".into()
            } else {
                kind
            };
            *kind_counts.entry(kind).or_default() += 1;
        }
        let mut kinds: Vec<(String, usize)> = kind_counts.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut overview = div()
            .flex_none()
            .w(px(228.0))
            .min_h_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(theme().faint_line)
            .bg(theme().surface)
            .child(
                div()
                    .text_xs()
                    .text_color(theme().muted)
                    .child("AT A GLANCE"),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().child("Documents"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().soft_text)
                            .child(doc_rows.len().to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().child("Notes"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().soft_text)
                            .child(note_rows.len().to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().child("Pages"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().soft_text)
                            .child(pages.to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_sm().child("Stored originals"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme().soft_text)
                            .child(format_bytes(bytes)),
                    ),
            )
            .child(div().h(px(1.0)).bg(theme().faint_line));
        if kinds.is_empty() {
            overview = overview.child(
                div()
                    .text_sm()
                    .text_color(theme().muted)
                    .child("No records in this section yet."),
            );
        } else {
            for (kind, count) in kinds {
                overview = overview.child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().text_color(theme().soft_text).child(kind))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme().muted)
                                .child(count.to_string()),
                        ),
                );
            }
        }

        let mut detail = div()
            .flex_none()
            .w(px(260.0))
            .min_h_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(theme().faint_line)
            .bg(theme().surface);
        if let Some(doc) = self
            .library_selected
            .and_then(|id| doc_rows.iter().find(|doc| doc.id == id))
        {
            detail = detail
                .child(
                    div()
                        .text_xs()
                        .text_color(theme().muted)
                        .child("DOCUMENT DETAILS"),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(doc_primary_name(doc)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme().muted)
                        .child(doc_meta(doc)),
                )
                .child(div().h(px(1.0)).bg(theme().faint_line))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().child("Pages"))
                        .child(
                            div().text_sm().text_color(theme().soft_text).child(
                                doc.page_count
                                    .map(|n| n.to_string())
                                    .unwrap_or_else(|| "—".into()),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().child("Size"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme().soft_text)
                                .child(format_bytes(doc.size_bytes)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().text_sm().child("Format"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme().soft_text)
                                .child(ext_of(&doc.display_name).to_uppercase()),
                        ),
                );
            let doc_id = doc.id;
            detail = detail.child(
                div()
                    .id(format!("detail-open-{}", doc.id))
                    .cursor_pointer()
                    .mt_2()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().check_on_border)
                    .text_sm()
                    .justify_center()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_document(doc_id, None, window, cx);
                    }))
                    .child("Open document"),
            );
        } else {
            detail = detail
                .child(
                    div()
                        .text_xs()
                        .text_color(theme().muted)
                        .child("DOCUMENT DETAILS"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme().muted)
                        .child("Select a document to inspect details."),
                );
        }

        list_col = list_col
            .p_2()
            .rounded_lg()
            .border_1()
            .border_color(theme().faint_line)
            .bg(theme().surface);

        let columns = div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_3()
            .child(overview)
            .child(div().flex_1().min_w_0().min_h_0().child(list_col))
            .child(detail);

        col.child(columns).child(overlay).into_any()
    }

    fn library_empty_state(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.library_trash {
            return div()
                .w_full()
                .py_16()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .child(icon_el("trash", 36.0))
                .child(div().child("Trash is empty"))
                .into_any();
        }
        div()
            .w_full()
            .py_16()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(icon_el("book", 36.0))
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("No documents in your library yet"),
            )
            .child(
                div().text_sm().text_color(theme().muted).child(
                    "Import files to search and annotate them — or open one without importing.",
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("empty-import")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme().overlay(0.40))
                            .font_weight(gpui::FontWeight::BOLD)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_via_dialog(window, cx);
                            }))
                            .child("Import…"),
                    )
                    .child(
                        div()
                            .id("empty-open")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme().overlay(0.20))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_document_action(window, cx);
                            }))
                            .child("Open Document…"),
                    ),
            )
            .into_any()
    }
}
