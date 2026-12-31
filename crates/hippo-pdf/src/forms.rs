//! Form field inspection and value setting (lopdf-backed, in the
//! vendored layer).

use hippo_core::PageIndex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Checkbox,
    Radio,
    Choice,
    Signature,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormFieldInfo {
    pub name: String,
    pub kind: FieldKind,
    pub page: PageIndex,
    /// Widget rect in PDF points, bottom-left origin, corners ordered.
    pub rect: [f32; 4],
    pub value: String,
    pub read_only: bool,
    pub options: Vec<String>,
}

/// Every form widget in the document (bytes are the *original*, un-normalized).
pub fn form_fields(bytes: &[u8]) -> Vec<FormFieldInfo> {
    gpui_pdf::form_fields(bytes)
        .into_iter()
        .map(|f| FormFieldInfo {
            name: f.name,
            kind: match f.kind {
                gpui_pdf::FieldKind::Text => FieldKind::Text,
                gpui_pdf::FieldKind::Checkbox => FieldKind::Checkbox,
                gpui_pdf::FieldKind::Radio => FieldKind::Radio,
                gpui_pdf::FieldKind::Choice => FieldKind::Choice,
                gpui_pdf::FieldKind::Signature => FieldKind::Signature,
            },
            page: f.page as PageIndex,
            rect: f.rect.into(),
            value: f.value,
            read_only: f.read_only,
            options: f.options,
        })
        .collect()
}

/// Rewrite bytes so every widget has a renderable appearance stream.
/// `None` = unchanged (no widgets, nothing to fix, encrypted/unparseable).
pub fn normalize_form_appearances(bytes: &[u8]) -> Option<Vec<u8>> {
    gpui_pdf::normalize_form_appearances(bytes)
}

/// Set a field's value and regenerate its appearance. Caller persists the
/// returned bytes as a *new* blob and re-opens through [`crate::PdfDocument::open`].
pub fn set_form_value(bytes: &[u8], name: &str, value: &str) -> Option<Vec<u8>> {
    gpui_pdf::set_form_value(bytes, name, value)
}
