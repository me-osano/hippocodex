//! Home view: hero, Open Document dropzone, recent-document cards.
use super::util::*;
use super::*;

impl AppView {
    pub(super) fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let recents = self
            .store
            .lock()
            .map(|g| g.list_recent(6).unwrap_or_default())
            .unwrap_or_default();
        let mut col = div()
            .id("home-scroll")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .text_color(gpui::white())
            .overflow_y_scroll()
            .track_scroll(&self.home_scroll)
            .child(div().text_color(gpui::rgb(0x888888)).child("Welcome"))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("A quieter place\nto read."),
            )
            .child(
                div()
                    .w(px(560.0))
                    .text_color(gpui::rgb(0xaaaaaa))
                    .child("Open a paper, a chapter, or a page of notes. Hippocodex renders it here, on this device, without uploading a word."),
            )
            .child(
                div()
                    .id("home-open")
                    .cursor_pointer()
                    .border_1()
                    .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.18))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_document_action(window, cx);
                    }))
                    .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).child("Open a document"))
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Choose a file, or drop one anywhere in this window"),
                    )
                    .child({
                        let mut chips = div().flex().gap_1();
                        for label in ["PDF", "EPUB", "DOCX", "XLSX", "Markdown", "TXT"] {
                            chips = chips.child(
                                div()
                                    .border_1()
                                    .rounded_md()
                                    .px_1()
                                    .text_sm()
                                    .child(label),
                            );
                        }
                        chips
                    }),
            )
            .child(
                div()
                    .id("home-import")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.import_via_dialog(window, cx);
                    }))
                    .child("+ Import into your library")
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Keep an immutable copy on this device"),
                    ),
            );

        if !recents.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Recently opened"),
                    )
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Pick up where you left off"),
                    ),
            );
            let mut grid = div().flex().flex_wrap().gap_2();
            for doc in &recents {
                let doc_id = doc.id;
                let kind_label = ext_of(&doc.display_name).to_uppercase();
                grid = grid.child(
                    div()
                        .id(format!("recent-card-{}", doc.id))
                        .cursor_pointer()
                        .w(px(220.0))
                        .p_2()
                        .border_1()
                        .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                        .rounded_lg()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_document(doc_id, None, window, cx);
                        }))
                        .child(doc_icon_img(
                            crate::icons::doc_icon_for_filename(
                                &doc.display_name,
                                crate::icons::DocIconStyle::Classic,
                                24,
                            ),
                            24.0,
                        ))
                        .child(div().overflow_hidden().child(doc.display_name.clone()))
                        .child(
                            div()
                                .text_color(gpui::rgb(0x888888))
                                .text_sm()
                                .child(format!(
                                    "{kind_label} · {} page(s)",
                                    doc.page_count.unwrap_or(0)
                                )),
                        )
                        .child(
                            div()
                                .text_color(gpui::rgb(0x888888))
                                .text_sm()
                                .child("In your library"),
                        ),
                );
            }
            col = col.child(grid);
        }

        col.child(
            div()
                .text_color(gpui::rgb(0x888888))
                .text_sm()
                .child("Local identity only. No uploads. No telemetry."),
        )
        .into_any()
    }

    // ---- render: library ----
}
