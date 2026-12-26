//! Corpus tests against tests/fixtures/pdf/spike (generator: tools/gen_spike_corpus.py).

use std::path::PathBuf;
use std::sync::Arc;

use hippo_pdf::{PdfDocument, PdfError};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/pdf/spike")
        .join(name)
}

fn bytes(name: &str) -> Arc<Vec<u8>> {
    Arc::new(std::fs::read(fixture(name)).expect("fixture"))
}

#[test]
fn text_outline_and_needle() {
    let doc = PdfDocument::open(bytes("01-text-outline.pdf")).unwrap();
    assert_eq!(doc.page_count(), 3);
    assert_eq!(doc.page_dims()[0], (612.0, 792.0));
    assert_eq!(doc.outline().len(), 3);
    assert_eq!(doc.outline()[1].page, Some(1));

    let text = doc.page_text(0).unwrap();
    assert!(!text.is_empty);
    assert!(text.text.contains("needle-spike-42"));

    let hits = doc.find(0, "needle-spike-42");
    assert_eq!(hits.len(), 4, "one hit group per needle occurrence");
    assert!(!hits[0].is_empty());

    let sel = doc.select(0, (0.05, 0.05), (0.9, 0.2)).unwrap();
    assert!(sel.quote.contains("Spike page 1"), "quote: {}", sel.quote);

    let bmp = doc.render_page(0, 1.0).unwrap();
    assert_eq!((bmp.width, bmp.height), (612, 792));
    assert_eq!(bmp.bgra.len(), 612 * 792 * 4);
}

#[test]
fn scanned_page_has_no_text_layer() {
    let doc = PdfDocument::open(bytes("03-scanned.pdf")).unwrap();
    let text = doc.page_text(0).unwrap();
    assert!(text.is_empty);
    assert!(doc.find(0, "needle").is_empty());
    // Rendering still works (image-only page).
    assert!(doc.render_page(0, 0.5).is_ok());
}

#[test]
fn encrypted_locked_then_unlocked() {
    let raw = bytes("04-encrypted.pdf");
    assert!(matches!(
        PdfDocument::open(raw.clone()),
        Err(PdfError::Locked)
    ));
    let doc = PdfDocument::open_with_password(raw, "spike").unwrap();
    assert_eq!(doc.page_count(), 3);
}

#[test]
fn forms_enumerate_normalize_and_fill() {
    let raw = std::fs::read(fixture("05-form.pdf")).unwrap();
    let fields = hippo_pdf::form_fields(&raw);
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].name, "name");
    assert_eq!(fields[0].value, "preset-value");
    assert_eq!(fields[1].name, "agree");

    let normalized =
        hippo_pdf::normalize_form_appearances(&raw).expect("normalisation changes bytes");
    let doc = PdfDocument::open(Arc::new(normalized)).unwrap();
    assert_eq!(doc.page_count(), 1);

    // NeedAppearances-only fixture synthesizes an appearance too.
    let raw11 = std::fs::read(fixture("11-form-needappearances.pdf")).unwrap();
    assert!(hippo_pdf::normalize_form_appearances(&raw11).is_some());

    let filled = hippo_pdf::set_form_value(&raw, "name", "changed-value").expect("fill works");
    let after = hippo_pdf::form_fields(&filled);
    assert_eq!(after[0].value, "changed-value");
    assert!(PdfDocument::open(Arc::new(filled)).is_ok());
}

#[test]
fn hostile_files_error_without_panic() {
    assert!(PdfDocument::open(bytes("09-garbage.pdf")).is_err());
    // Truncated: Hayro recovers the page tree (graceful degradation, no panic).
    let doc = PdfDocument::open(bytes("09-malformed-truncated.pdf")).unwrap();
    assert_eq!(doc.page_count(), 3);
}

#[test]
fn large_format_pixel_cap() {
    let doc = PdfDocument::open(bytes("06-large-format.pdf")).unwrap();
    assert_eq!(doc.page_dims()[0], (2880.0, 2160.0));
    // 2880*2160*16 (scale 4) pixels exceeds MAX_PIXELS: typed error, no alloc.
    assert!(matches!(
        doc.render_page(0, 4.0),
        Err(PdfError::TooLarge { .. })
    ));
    assert!(doc.render_page(0, 1.0).is_ok());
}

#[test]
fn many_pages_metadata_is_cheap() {
    let doc = PdfDocument::open(bytes("07-many-pages.pdf")).unwrap();
    assert_eq!(doc.page_count(), 800);
    assert!(doc.page_text(799).unwrap().text.contains("Page 800"));
}
