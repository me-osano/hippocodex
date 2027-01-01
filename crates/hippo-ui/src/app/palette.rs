//! Command palette: item construction, filtering, and execution.
use super::*;

impl AppView {
    pub(super) fn palette_items(&self) -> Vec<PaletteItem> {
        let mut items = vec![
            PaletteItem {
                label: "Go to Library".into(),
                section: "Navigation",
                action: PaletteAction::GoLibrary,
            },
            PaletteItem {
                label: "Go to Notes".into(),
                section: "Navigation",
                action: PaletteAction::GoNotes,
            },
            PaletteItem {
                label: "Toggle sidebar".into(),
                section: "Navigation",
                action: PaletteAction::ToggleSidebar,
            },
            PaletteItem {
                label: "Import files…".into(),
                section: "Actions",
                action: PaletteAction::ImportFiles,
            },
            PaletteItem {
                label: "New note".into(),
                section: "Actions",
                action: PaletteAction::NewNote,
            },
            PaletteItem {
                label: "Open settings".into(),
                section: "Actions",
                action: PaletteAction::OpenSettings,
            },
        ];
        if !self.library_trash {
            items.push(PaletteItem {
                label: "Go to Trash".into(),
                section: "Navigation",
                action: PaletteAction::GoTrash,
            });
        }
        for (idx, tab) in self.tabs.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            items.push(PaletteItem {
                label: format!("Switch to tab: {}", tab.label),
                section: "Tabs",
                action: PaletteAction::ActivateTab(idx),
            });
        }
        if self.tabs.active >= PERMANENT_TABS {
            items.push(PaletteItem {
                label: if self.tabs[self.tabs.active].pinned {
                    "Unpin tab".into()
                } else {
                    "Pin tab".into()
                },
                section: "Tabs",
                action: PaletteAction::TogglePinActive,
            });
        }
        if !self.closed_tabs.is_empty() {
            items.push(PaletteItem {
                label: "Reopen closed tab".into(),
                section: "Tabs",
                action: PaletteAction::ReopenClosedTab,
            });
        }
        for doc in &self.docs {
            items.push(PaletteItem {
                label: format!("Open: {}", doc.display_name),
                section: "Documents",
                action: PaletteAction::OpenDocument(doc.id),
            });
        }
        for note in &self.notes_list {
            items.push(PaletteItem {
                label: format!(
                    "Open note: {}",
                    note.title.clone().unwrap_or_else(|| "Untitled".into())
                ),
                section: "Notes",
                action: PaletteAction::OpenNote(note.id),
            });
        }
        items
    }

    pub(super) fn filtered_palette_items(&self) -> Vec<PaletteItem> {
        let tokens: Vec<String> = self
            .palette_query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        self.palette_items()
            .into_iter()
            .filter(|item| {
                let label = item.label.to_lowercase();
                tokens.iter().all(|t| label.contains(t))
            })
            .collect()
    }

    pub(super) fn open_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = true;
        self.notifications_open = false;
        self.palette_query.clear();
        self.palette_index = 0;
        self.search_active = false;
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        cx.notify();
    }

    pub(super) fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_index = 0;
        match action {
            PaletteAction::GoLibrary => self.goto_library(window, cx),
            PaletteAction::GoTrash => self.goto_trash(window, cx),
            PaletteAction::GoNotes => self.goto_notes(window, cx),
            PaletteAction::ToggleSidebar => self.toggle_sidebar(cx),
            PaletteAction::ImportFiles => {
                self.activate_tab(0, window, cx);
                self.import_via_dialog(window, cx);
            }
            PaletteAction::NewNote => self.create_note(window, cx),
            PaletteAction::OpenSettings => {
                self.settings_open = true;
                cx.notify();
            }
            PaletteAction::OpenDocument(id) => self.open_document(id, None, window, cx),
            PaletteAction::OpenNote(id) => self.open_note(id, window, cx),
            PaletteAction::ActivateTab(idx) => self.activate_tab(idx, window, cx),
            PaletteAction::TogglePinActive => self.toggle_pin_active(cx),
            PaletteAction::ReopenClosedTab => self.reopen_closed_tab(window, cx),
        }
    }
}
