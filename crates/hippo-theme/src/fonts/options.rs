//! Font family constants and the selectable-option lists (UI fonts and
//! note-editor fonts). Persisted setting values are family names.

pub const UI_FONT_FAMILY: &str = "Inter";
pub const ALT_FONT_FAMILY: &str = "Geist";
pub const GOOGLE_SANS_FONT_FAMILY: &str = "Google Sans";
pub const COMIC_RELIEF_FONT_FAMILY: &str = "Comic Relief";
/// Edu VIC WA NT Hand, bundled under the friendlier Tauri name.
pub const HANDWRITING_FONT_FAMILY: &str = "Handwriting";

/// One selectable font in Settings (family name is the persisted value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontOption {
    pub family: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

/// UI font choices (Settings → Appearance), Tauri `UI_FONT_OPTIONS`-style.
/// No "System" entry: GPUI text styles name a family, and every bundled
/// family is registered at startup with system fallback behind it.
pub const UI_FONT_OPTIONS: &[FontOption] = &[
    FontOption {
        family: UI_FONT_FAMILY,
        label: "Inter",
        description: "Clean, highly legible UI sans.",
    },
    FontOption {
        family: ALT_FONT_FAMILY,
        label: "Geist",
        description: "Vercel's clean grotesque — the Hippocodex brand sans.",
    },
    FontOption {
        family: GOOGLE_SANS_FONT_FAMILY,
        label: "Google Sans",
        description: "Rounded geometric sans.",
    },
    FontOption {
        family: COMIC_RELIEF_FONT_FAMILY,
        label: "Comic Relief",
        description: "Playful comic lettering for the whole shell.",
    },
];

/// Note-editor font choices (Settings → Appearance → Note font). The
/// empty family is the sentinel for "inherit the UI font" (Tauri's
/// "system" choice), stored by absence rather than as a value.
pub const NOTE_FONT_OPTIONS: &[FontOption] = &[
    FontOption {
        family: "",
        label: "UI default",
        description: "Follow the UI font above.",
    },
    FontOption {
        family: UI_FONT_FAMILY,
        label: "Inter",
        description: "Clean, highly legible sans.",
    },
    FontOption {
        family: ALT_FONT_FAMILY,
        label: "Geist",
        description: "Clean grotesque.",
    },
    FontOption {
        family: GOOGLE_SANS_FONT_FAMILY,
        label: "Google Sans",
        description: "Rounded geometric sans.",
    },
    FontOption {
        family: COMIC_RELIEF_FONT_FAMILY,
        label: "Comic Relief",
        description: "Playful comic lettering.",
    },
    FontOption {
        family: HANDWRITING_FONT_FAMILY,
        label: "Handwriting",
        description: "Edu VIC WA NT Hand — handwritten notes.",
    },
];

pub fn is_ui_font_family(value: &str) -> bool {
    UI_FONT_OPTIONS.iter().any(|o| o.family == value)
}

pub fn is_note_font_family(value: &str) -> bool {
    NOTE_FONT_OPTIONS.iter().any(|o| o.family == value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_options_are_consistent() {
        assert!(is_ui_font_family(UI_FONT_FAMILY));
        assert!(is_ui_font_family(GOOGLE_SANS_FONT_FAMILY));
        assert!(is_ui_font_family(COMIC_RELIEF_FONT_FAMILY));
        assert!(!is_ui_font_family(HANDWRITING_FONT_FAMILY));
        assert!(!is_ui_font_family("Comic Sans MS"));
        assert!(is_note_font_family(""));
        assert!(is_note_font_family(HANDWRITING_FONT_FAMILY));
        assert!(!is_note_font_family("Papyrus"));
        // Every UI option is also a note option.
        for o in UI_FONT_OPTIONS {
            assert!(is_note_font_family(o.family), "{}", o.family);
        }
    }
}
