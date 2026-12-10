//! Generates a 3-page PDF with a two-item outline, for TOC smoke tests.
//! cargo run -p hippo-pdf-engine --features pdfium --example gen_outline -- /tmp/with-outline.pdf

use lopdf::{Document, Object, Stream, dictionary};
use std::path::PathBuf;

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/with-outline.pdf"));

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });

    let mut page_ids = Vec::new();
    for n in 1..=3u32 {
        let content = format!("BT /F1 24 Tf 72 720 Td (Page {n}) Tj ET");
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Contents" => content_id,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
        });
        page_ids.push(page_id);
    }
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(),
            "Count" => page_ids.len() as i64,
        }),
    );

    // Outline: outlines root + two items (Chapter 1 -> p1, Chapter 2 -> p3).
    let outlines_id = doc.new_object_id();
    let item1_id = doc.new_object_id();
    let item2_id = doc.new_object_id();
    let dest = |page: lopdf::ObjectId| {
        Object::Array(vec![
            Object::Reference(page),
            Object::Name(b"XYZ".to_vec()),
            Object::Integer(0),
            Object::Integer(792),
            Object::Integer(0),
        ])
    };
    doc.objects.insert(
        item1_id,
        Object::Dictionary(dictionary! {
            "Title" => Object::String(b"Chapter 1".to_vec(), lopdf::StringFormat::Literal),
            "Parent" => Object::Reference(outlines_id),
            "Dest" => dest(page_ids[0]),
            "Next" => Object::Reference(item2_id),
        }),
    );
    doc.objects.insert(
        item2_id,
        Object::Dictionary(dictionary! {
            "Title" => Object::String(b"Chapter 2".to_vec(), lopdf::StringFormat::Literal),
            "Parent" => Object::Reference(outlines_id),
            "Dest" => dest(page_ids[2]),
            "Prev" => Object::Reference(item1_id),
        }),
    );
    doc.objects.insert(
        outlines_id,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => Object::Reference(item1_id),
            "Last" => Object::Reference(item2_id),
            "Count" => 2,
        }),
    );

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
        "Outlines" => Object::Reference(outlines_id),
        "PageMode" => "UseOutlines",
    });
    doc.trailer.set("Root", Object::Reference(catalog_id));
    doc.save(&out).expect("save failed");
    println!("wrote {}", out.display());
}
