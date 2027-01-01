//! Settings panel (Hippocodex v1 pattern): overlay toggled from the
//! sidebar gear, Ctrl+,, or the command palette. Preferences persist in
//! the workspace store (`ui.font_family`, `pdf.supersample`).
use super::util::*;
use super::*;
use crate::tooltip::TipExt;

/// Load persisted UI preferences from a store: (font family, supersample).
/// Supersample falls back to the env override, then the 1.5 default.
pub(super) fn load_preferences(store: &hippo_store::Store) -> (String, f32) {
    let font = store
        .get_setting("ui.font_family")
        .ok()
        .flatten()
        .filter(|v| crate::fonts::is_ui_font_family(v))
        .unwrap_or_else(|| crate::fonts::UI_FONT_FAMILY.to_string());
    let supersample = store
        .get_setting("pdf.supersample")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(1.0, 2.0))
        .or_else(env_supersample)
        .unwrap_or(1.5);
    (font, supersample)
}

fn env_supersample() -> Option<f32> {
    std::env::var("HIPPO_PDF_SUPERSAMPLE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(1.0, 2.0))
}

impl AppView {
    pub(super) fn effective_supersample(&self) -> f32 {
        env_supersample().unwrap_or(self.pdf_supersample)
    }

    pub(super) fn toggle_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        self.notifications_open = false;
        cx.notify();
    }

    fn set_ui_font(&mut self, name: &str, cx: &mut Context<Self>) {
        self.ui_font = name.to_string();
        if let Ok(mut store) = self.store.lock() {
            let _ = store.set_setting("ui.font_family", name);
        }
        cx.notify();
    }

    /// Persisted note-editor font ("" = inherit the UI font).
    fn current_note_font(&self) -> String {
        self.store
            .lock()
            .ok()
            .and_then(|s| s.get_setting("notes.font_family").ok().flatten())
            .filter(|v| crate::fonts::is_note_font_family(v))
            .unwrap_or_default()
    }

    fn set_note_font(&mut self, family: &str, cx: &mut Context<Self>) {
        if crate::fonts::is_note_font_family(family)
            && let Ok(mut store) = self.store.lock()
        {
            let _ = store.set_setting("notes.font_family", family);
        }
        // Live-update open note views (empty = inherit UI font).
        let notes: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|t| match &t.view {
                TabView::Notes(e) => Some((Some(e.clone()), None)),
                TabView::NotesWorkspace(e) => Some((None, Some(e.clone()))),
                _ => None,
            })
            .collect();
        let owned = (!family.is_empty()).then(|| family.to_string());
        for (note, workspace) in notes {
            if let Some(note) = note {
                note.update(cx, |v, cx| {
                    v.set_font_family(owned.clone());
                    cx.notify();
                });
            }
            if let Some(workspace) = workspace {
                workspace.update(cx, |v, cx| v.set_font_family(owned.clone(), cx));
            }
        }
        cx.notify();
    }

    fn font_button(
        &self,
        id: String,
        label: &str,
        active: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .cursor_pointer()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if active {
                theme().overlay(0.35)
            } else {
                theme().overlay(0.12)
            })
            .bg(if active {
                theme().overlay(0.14)
            } else {
                theme().overlay(0.0)
            })
            .hover(|s| s.bg(theme().overlay(0.10)))
            .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
            .child(label.to_string())
            .into_any()
    }

    fn set_pdf_supersample(&mut self, value: f32, cx: &mut Context<Self>) {
        self.pdf_supersample = value;
        if let Ok(mut store) = self.store.lock() {
            let _ = store.set_setting("pdf.supersample", &value.to_string());
        }
        cx.notify();
    }

    fn set_ss_1(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_pdf_supersample(1.0, cx);
    }

    fn set_ss_15(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_pdf_supersample(1.5, cx);
    }

    fn set_ss_2(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_pdf_supersample(2.0, cx);
    }

    /// Re-read persisted preferences (after switching workspaces, whose
    /// store may carry different values).
    fn reload_preferences(&mut self, cx: &mut Context<Self>) {
        if let Ok(store) = self.store.lock() {
            let (font, supersample) = load_preferences(&store);
            self.ui_font = font;
            self.pdf_supersample = supersample;
        }
        cx.notify();
    }

    pub(super) fn render_settings_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.settings_open {
            return div().into_any();
        }
        let mut rail = div()
            .w(px(190.0))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme().overlay(0.08));
        rail = rail.child(
            div()
                .px_2()
                .py_1()
                .text_lg()
                .font_weight(gpui::FontWeight::BOLD)
                .child("Settings"),
        );
        for (slug, label, tab) in [
            ("appearance", "Appearance", SettingsTab::Appearance),
            ("reading", "Reading", SettingsTab::Reading),
            ("workspaces", "Workspaces", SettingsTab::Workspaces),
            ("shortcuts", "Shortcuts", SettingsTab::Shortcuts),
            ("app", "App", SettingsTab::App),
            ("about", "About", SettingsTab::About),
        ] {
            rail = rail.child(self.settings_tab_button(slug, label, tab, cx));
        }

        let (title, content) = match self.settings_tab {
            SettingsTab::Appearance => ("Appearance", self.appearance_section(cx)),
            SettingsTab::Reading => ("Reading", self.reading_section(cx)),
            SettingsTab::Workspaces => ("Workspaces", self.workspaces_section(window, cx)),
            SettingsTab::Shortcuts => ("Shortcuts", self.shortcuts_section()),
            SettingsTab::App => ("App", self.app_section()),
            SettingsTab::About => ("About", self.about_section()),
        };

        div()
            .id("settings-backdrop")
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
                this.settings_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("settings-panel")
                    .w(px(860.0))
                    .h(px(540.0))
                    .flex()
                    .flex_row()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme().overlay(0.12))
                    .bg(theme().surface)
                    .text_color(theme().text)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }))
                    .child(rail)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_4()
                                    .py_3()
                                    .border_b_1()
                                    .border_color(theme().overlay(0.08))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_lg()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(title.to_string()),
                                    )
                                    .child(
                                        div()
                                            .id("settings-close")
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Close", "Esc")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.settings_open = false;
                                                cx.notify();
                                            }))
                                            .child(icon_el("x", 16.0)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.settings_scroll)
                                    .p_4()
                                    .child(content),
                            ),
                    ),
            )
            .into_any()
    }

    fn settings_tab_button(
        &self,
        slug: &str,
        label: &str,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.settings_tab == tab;
        div()
            .id(format!("settings-tab-{slug}"))
            .cursor_pointer()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(if active {
                theme().overlay(0.14)
            } else {
                theme().overlay(0.0)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings_tab = tab;
                cx.notify();
            }))
            .child(label.to_string())
            .into_any()
    }

    fn seg_button(
        &self,
        id: String,
        label: &str,
        active: bool,
        cx: &mut Context<Self>,
        action: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> AnyElement {
        div()
            .id(id)
            .cursor_pointer()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if active {
                theme().overlay(0.35)
            } else {
                theme().overlay(0.12)
            })
            .bg(if active {
                theme().overlay(0.14)
            } else {
                theme().overlay(0.0)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                action(this, window, cx);
            }))
            .child(label.to_string())
            .into_any()
    }

    fn appearance_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut ui_row = div().flex().flex_wrap().gap_2();
        for opt in crate::fonts::UI_FONT_OPTIONS {
            let family = opt.family;
            ui_row = ui_row.child(self.font_button(
                format!("font-{family}"),
                opt.label,
                self.ui_font == family,
                cx,
                move |this, cx| this.set_ui_font(family, cx),
            ));
        }
        let current_note = self.current_note_font();
        let mut note_row = div().flex().flex_wrap().gap_2();
        for opt in crate::fonts::NOTE_FONT_OPTIONS {
            let family = opt.family;
            note_row = note_row.child(self.font_button(
                format!("note-font-{label}", label = opt.label.replace(' ', "-")),
                opt.label,
                current_note == family,
                cx,
                move |this, cx| this.set_note_font(family, cx),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(setting_row(
                "UI font",
                "Bundled with the app; applies immediately.",
                ui_row.into_any(),
            ))
            .child(setting_row(
                "Note font",
                "Editor face for notes (Handwriting = Edu VIC WA NT Hand).",
                note_row.into_any(),
            ))
            .into_any()
    }

    fn reading_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let effective = self.effective_supersample();
        let mut col = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(setting_row(
                "PDF render supersampling",
                "Renders pages above display resolution, then downscales — crisper scans. Applies to documents opened afterwards.",
                div()
                    .flex()
                    .gap_2()
                    .child(self.seg_button(
                        "ss-1".into(),
                        "1.0×",
                        (effective - 1.0).abs() < 0.01,
                        cx,
                        Self::set_ss_1,
                    ))
                    .child(self.seg_button(
                        "ss-15".into(),
                        "1.5×",
                        (effective - 1.5).abs() < 0.01,
                        cx,
                        Self::set_ss_15,
                    ))
                    .child(self.seg_button(
                        "ss-2".into(),
                        "2.0×",
                        (effective - 2.0).abs() < 0.01,
                        cx,
                        Self::set_ss_2,
                    ))
                    .into_any(),
            ));
        if env_supersample().is_some() {
            col = col.child(
                div()
                    .px_2()
                    .py_1()
                    .text_sm()
                    .text_color(theme().muted)
                    .child("HIPPO_PDF_SUPERSAMPLE is set in the environment and overrides this."),
            );
        }
        col.into_any()
    }

    fn workspaces_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap_1();
        for info in self.registry.list().to_vec() {
            let wid = info.id.clone();
            let is_active = info.id == self.registry.active_id();
            col = col.child(
                div()
                    .id(format!("settings-ws-{}", info.id))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .rounded_md()
                    .bg(if is_active {
                        theme().overlay(0.14)
                    } else {
                        theme().overlay(0.0)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_workspace(&wid, window, cx);
                        this.reload_preferences(cx);
                    }))
                    .child(format!(
                        "{} {}",
                        if is_active { "•" } else { " " },
                        info.name
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme().muted)
                            .child(info.dir.display().to_string()),
                    )
                    .child(if info.is_default {
                        div()
                            .text_sm()
                            .text_color(theme().muted)
                            .child("(default library)")
                            .into_any()
                    } else {
                        div().into_any()
                    }),
            );
        }
        if self.ws_creating {
            col = col
                .child(
                    div()
                        .id("settings-ws-name-input")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme().overlay(0.12))
                        .child(if self.ws_name_input.is_empty() {
                            "Workspace name…".to_string()
                        } else {
                            self.ws_name_input.clone()
                        }),
                )
                .child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(theme().muted)
                        .child("Enter to create · Esc to cancel"),
                );
        } else {
            col = col.child(
                div()
                    .id("settings-ws-new")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ws_creating = true;
                        this.search_active = false;
                        cx.notify();
                    }))
                    .child("+ New workspace"),
            );
        }
        let _ = window;
        col.into_any()
    }

    fn shortcuts_section(&mut self) -> AnyElement {
        let mut col = div().flex().flex_col().gap_1();
        for (label, binding) in [
            ("Command palette", "Ctrl+K"),
            ("Open document", "Ctrl+O"),
            ("Settings", "Ctrl+,"),
            ("Close palette / panel", "Esc"),
            ("Open files", "Drag & drop onto the window"),
        ] {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(theme().overlay(0.08))
                    .child(div().flex_1().child(label.to_string()))
                    .child(div().text_color(theme().muted).child(binding.to_string())),
            );
        }
        col.into_any()
    }

    fn app_section(&mut self) -> AnyElement {
        let active = self.registry.active().clone();
        let schema = self
            .store
            .lock()
            .ok()
            .and_then(|s| s.schema_version().ok())
            .map(|v| format!("v{v}"))
            .unwrap_or_else(|| "unavailable".into());
        let mut col = div().flex().flex_col().gap_1();
        for (label, value) in [
            (
                "Data root".to_string(),
                self.workspace.display().to_string(),
            ),
            (
                "Active workspace".to_string(),
                format!("{} ({})", active.name, active.dir.display()),
            ),
            (
                "Cache directory".to_string(),
                hippo_store::cache_dir().display().to_string(),
            ),
            ("Database schema".to_string(), schema),
            ("Documents".to_string(), self.docs.len().to_string()),
            ("Notes".to_string(), self.notes_list.len().to_string()),
        ] {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(theme().overlay(0.08))
                    .child(div().w(px(180.0)).flex_none().child(label))
                    .child(div().text_color(theme().soft_text).child(value)),
            );
        }
        col.into_any()
    }

    fn about_section(&mut self) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Hippocodex"),
            )
            .child(format!("Version {}", env!("CARGO_PKG_VERSION")))
            .child(
                div()
                    .text_sm()
                    .text_color(theme().muted)
                    .child("Native GPUI document reader — Hayro PDF engine, SQLite library."),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme().muted)
                    .child("Licence: MIT OR Apache-2.0"),
            )
            .into_any()
    }
}

/// One settings row: label + description on the left, control on the right.
fn setting_row(label: &str, desc: &str, control: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_3()
        .border_b_1()
        .border_color(theme().overlay(0.08))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(label.to_string())
                .child(
                    div()
                        .text_sm()
                        .text_color(theme().muted)
                        .child(desc.to_string()),
                ),
        )
        .child(control)
        .into_any()
}
