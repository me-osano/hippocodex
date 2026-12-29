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
    assert!(
        sel.text.contains('\n'),
        "copy text keeps line breaks: {:?}",
        sel.text
    );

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

fn assert_tile_matches_crop(doc: &PdfDocument, page: u32, rect: hippo_pdf::TileRect, scale: f32) {
    let whole = doc.render_page(page, scale).unwrap();
    let tile = doc.render_tile(page, rect, scale).unwrap();
    assert_eq!(tile.width, (rect.width * scale).round() as u32);
    assert_eq!(tile.height, (rect.height * scale).round() as u32);
    let ox = (rect.x * scale) as usize;
    let oy = (rect.y * scale) as usize;
    let tw = tile.width as usize;
    for row in 0..tile.height as usize {
        let src = &whole.bgra[((oy + row) * whole.width as usize + ox) * 4
            ..((oy + row) * whole.width as usize + ox + tw) * 4];
        let dst = &tile.bgra[row * tw * 4..(row + 1) * tw * 4];
        assert_eq!(dst, src, "row {row} differs");
    }
}

#[test]
fn tile_matches_whole_page_crop() {
    let doc = PdfDocument::open(bytes("01-text-outline.pdf")).unwrap();
    let rect = hippo_pdf::TileRect {
        x: 72.0,
        y: 100.0,
        width: 200.0,
        height: 150.0,
    };
    assert_tile_matches_crop(&doc, 0, rect, 1.0);
    assert_tile_matches_crop(&doc, 0, rect, 2.0);
}

#[test]
fn tile_on_rotated_page_matches_crop() {
    let doc = PdfDocument::open(bytes("02-rotated.pdf")).unwrap();
    let rect = hippo_pdf::TileRect {
        x: 100.0,
        y: 50.0,
        width: 200.0,
        height: 100.0,
    };
    assert_tile_matches_crop(&doc, 0, rect, 1.0);
}

#[test]
fn tile_large_format_and_caps() {
    let doc = PdfDocument::open(bytes("06-large-format.pdf")).unwrap();
    let tile = doc
        .render_tile(
            0,
            hippo_pdf::TileRect {
                x: 1000.0,
                y: 1000.0,
                width: 500.0,
                height: 500.0,
            },
            2.0,
        )
        .unwrap();
    assert_eq!((tile.width, tile.height), (1000, 1000));
    // Grid lines are non-white somewhere in the tile.
    assert!(tile.bgra.as_chunks::<4>().0.iter().any(|p| p[0] < 250));

    // Whole-page-sized tile at scale 4 exceeds the pixel cap.
    assert!(matches!(
        doc.render_tile(
            0,
            hippo_pdf::TileRect {
                x: 0.0,
                y: 0.0,
                width: 2880.0,
                height: 2160.0
            },
            4.0
        ),
        Err(PdfError::TooLarge { .. })
    ));
    // Outside the page is a typed error, not a panic/clamp surprise.
    assert!(matches!(
        doc.render_tile(
            0,
            hippo_pdf::TileRect {
                x: 2800.0,
                y: 0.0,
                width: 200.0,
                height: 100.0
            },
            1.0
        ),
        Err(PdfError::Invalid(_))
    ));
}

#[test]
fn many_pages_metadata_is_cheap() {
    let doc = PdfDocument::open(bytes("07-many-pages.pdf")).unwrap();
    assert_eq!(doc.page_count(), 800);
    assert!(doc.page_text(799).unwrap().text.contains("Page 800"));
}

#[test]
fn tools_merge_split_reorganize() {
    use hippo_pdf::tools;

    // Merge 01 (3pp) + 02 (1pp rotated) -> 4 pages, order preserved.
    let merged = tools::merge_pdfs(&[
        std::fs::read(fixture("01-text-outline.pdf")).unwrap(),
        std::fs::read(fixture("02-rotated.pdf")).unwrap(),
    ])
    .unwrap();
    let doc = PdfDocument::open(Arc::new(merged)).unwrap();
    assert_eq!(doc.page_count(), 4);
    assert!(doc.page_text(1).unwrap().text.contains("Spike page 2"));
    assert_eq!(
        doc.page_dims()[3],
        (792.0, 612.0),
        "rotated page keeps rotation"
    );

    // Split ranges.
    let parts = tools::split_pdf(
        &std::fs::read(fixture("01-text-outline.pdf")).unwrap(),
        &[(2, 3), (1, 1)],
    )
    .unwrap();
    assert_eq!(parts.len(), 2);
    let first = PdfDocument::open(Arc::new(parts[0].clone())).unwrap();
    assert_eq!(first.page_count(), 2);
    assert!(first.page_text(0).unwrap().text.contains("Spike page 2"));

    // Reorganize: keep pages 3,1 in that order, rotate page 3 by 90.
    let out = tools::reorganize_pdf(
        &std::fs::read(fixture("01-text-outline.pdf")).unwrap(),
        &[3, 1],
        &[(3, 1)],
    )
    .unwrap();
    let doc = PdfDocument::open(Arc::new(out)).unwrap();
    assert_eq!(doc.page_count(), 2);
    // Rotated text extraction inserts a newline per glyph run; compare squashed.
    let squashed: String = doc
        .page_text(0)
        .unwrap()
        .text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(squashed.contains("Spikepage3"), "actual0={squashed:?}");
    assert_eq!(doc.page_dims()[0], (792.0, 612.0), "page 3 rotated 90");

    // Encrypted inputs are rejected, not silently mangled.
    assert!(tools::merge_pdfs(&[std::fs::read(fixture("04-encrypted.pdf")).unwrap()]).is_err());

    // Range parsing.
    assert_eq!(tools::parse_ranges("1-3,7", 10).unwrap(), vec![1, 2, 3, 7]);
    assert!(tools::parse_ranges("0", 10).is_err());
    assert!(tools::parse_ranges("4-2", 10).is_err());
    assert!(tools::parse_ranges("99", 10).is_err());
    assert!(tools::parse_ranges("x", 10).is_err());
}

#[test]
fn tools_compress_roundtrip() {
    use hippo_pdf::tools;
    let orig = std::fs::read(fixture("01-text-outline.pdf")).unwrap();
    let compressed = tools::compress_pdf(&orig).unwrap();
    assert!(
        compressed.len() <= orig.len(),
        "compressed {} <= orig {}",
        compressed.len(),
        orig.len()
    );
    let doc = PdfDocument::open(Arc::new(compressed)).unwrap();
    assert_eq!(doc.page_count(), 3);
    assert!(doc.page_text(0).unwrap().text.contains("needle-spike-42"));
}

#[test]
fn annotated_export_writes_live_highlight() {
    use hippo_pdf::tools::{AnnotationSpec, export_annotated_pdf};

    let orig = std::fs::read(fixture("01-text-outline.pdf")).unwrap();
    let src = PdfDocument::open(Arc::new(orig.clone())).unwrap();
    let rects = src.find(0, "needle-spike-42").into_iter().next().unwrap();
    let spec = AnnotationSpec {
        page: 0,
        rects,
        kind: hippo_core::MarkKind::Highlight,
        color: "yellow".into(),
        opacity: 1.0,
        contents: Some("test note".into()),
    };
    let (out, written) = export_annotated_pdf(&orig, &[spec]).unwrap();
    assert_eq!(written, 1);

    // Re-open with lopdf and inspect the annotation directly.
    let doc = lopdf::Document::load_from(std::io::Cursor::new(&out)).unwrap();
    let page_id = doc.get_pages()[&1];
    let page = doc.get_object(page_id).unwrap().as_dict().unwrap();
    let annots = page.get(b"Annots").unwrap().as_array().unwrap();
    assert_eq!(annots.len(), 1);
    let annot_id = annots[0].as_reference().unwrap();
    let annot = doc.get_object(annot_id).unwrap().as_dict().unwrap();
    assert_eq!(
        annot.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Highlight"
    );
    let quads = annot.get(b"QuadPoints").unwrap().as_array().unwrap();
    assert_eq!(quads.len(), 8, "one quad per rect, 4 points");
    let contents = annot.get(b"Contents").unwrap().as_str().unwrap();
    assert_eq!(String::from_utf8_lossy(contents), "test note");

    // Hayro can still render the annotated copy.
    let reopened = PdfDocument::open(Arc::new(out)).unwrap();
    assert_eq!(reopened.page_count(), 3);

    // No rects / bad page only -> typed error, original untouched contract.
    let bad = AnnotationSpec {
        page: 99,
        rects: vec![],
        kind: hippo_core::MarkKind::Underline,
        color: "#ff0000".into(),
        opacity: 0.5,
        contents: None,
    };
    assert!(export_annotated_pdf(&orig, &[bad]).is_err());
}

#[test]
fn watermark_and_page_numbers_stamp() {
    use hippo_pdf::tools::{page_numbers_pdf, watermark_pdf};

    let orig = std::fs::read(fixture("01-text-outline.pdf")).unwrap();

    let wm = watermark_pdf(&orig, "DRAFT", 0.25).unwrap();
    let doc = PdfDocument::open(Arc::new(wm)).unwrap();
    assert_eq!(doc.page_count(), 3);
    let squashed: String = doc
        .page_text(0)
        .unwrap()
        .text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(
        squashed.contains("DRAFT"),
        "rotated watermark text in extraction: {squashed:.80}"
    );

    let numbered = page_numbers_pdf(&orig, "{n} / {total}").unwrap();
    let doc = PdfDocument::open(Arc::new(numbered)).unwrap();
    let p3 = doc.page_text(2).unwrap().text;
    assert!(p3.contains("3 / 3"), "page number stamp on page 3: {p3:?}");
    let p1 = doc.page_text(0).unwrap().text;
    assert!(p1.contains("1 / 3"), "page number stamp on page 1: {p1:?}");

    // Encrypted inputs rejected by the shared loader.
    let enc = std::fs::read(fixture("04-encrypted.pdf")).unwrap();
    assert!(watermark_pdf(&enc, "X", 0.5).is_err());
}
