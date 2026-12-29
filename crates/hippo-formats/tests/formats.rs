use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/formats")
        .join(name)
}

#[test]
fn epub_spine_pages() {
    let bytes = std::fs::read(fixture("sample.epub")).unwrap();
    let pages = hippo_formats::extract_text(&bytes, "sample.epub").unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages[0].1.contains("Chapter One"), "{}", pages[0].1);
    assert!(
        pages[0].1.contains("Hello & welcome needle-42."),
        "{}",
        pages[0].1
    );
    assert!(pages[1].1.contains("More text here."), "{}", pages[1].1);
    assert!(hippo_formats::is_supported("book.epub"));
}

#[test]
fn docx_paragraphs() {
    let bytes = std::fs::read(fixture("sample.docx")).unwrap();
    let pages = hippo_formats::extract_text(&bytes, "sample.docx").unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].1.contains("Hello bold world."), "{}", pages[0].1);
    assert!(
        pages[0].1.contains("Second paragraph needle-42."),
        "{}",
        pages[0].1
    );
}

#[test]
fn xlsx_shared_strings_and_inline() {
    let bytes = std::fs::read(fixture("sample.xlsx")).unwrap();
    let pages = hippo_formats::extract_text(&bytes, "sample.xlsx").unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].1.contains("alpha\tbeta needle"), "{}", pages[0].1);
    assert!(pages[0].1.contains("42\tinline"), "{}", pages[0].1);
}

#[test]
fn txt_and_md_and_garbage() {
    let pages = hippo_formats::extract_text(b"# Title\n\nbody needle", "x.md").unwrap();
    assert!(pages[0].1.contains("Title"));
    assert!(pages[0].1.contains("body needle"));

    let pages = hippo_formats::extract_text(b"plain text", "x.txt").unwrap();
    assert_eq!(pages[0].1, "plain text");

    assert!(hippo_formats::extract_text(b"not a zip", "x.epub").is_err());
    assert!(hippo_formats::extract_for_index(b"not a zip", "x.epub").is_empty());
    assert!(hippo_formats::extract_text(b"%PDF", "x.pdf").is_err());
}
