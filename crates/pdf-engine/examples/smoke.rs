//! Runtime smoke test: open a PDF, print metadata, render page 1 to PNG.
//! Usage: cargo run -p hippo-pdf-engine --features pdfium --example smoke -- <file.pdf> [out.png]

use hippo_core::DocumentRenderer;
use hippo_pdf_engine::PdfEngine;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pdf = PathBuf::from(
        args.get(1)
            .expect("usage: smoke <file.pdf> [out.png] [password]"),
    );
    let out = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/smoke-page1.png"));

    let lib = std::env::var("PDFIUM_LIB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("third_party/pdfium/libpdfium.so"));
    let mut engine = PdfEngine::new().with_library(lib);
    let password = args.get(3);
    let info = engine
        .open(&pdf, password.map(|s| s.as_str()))
        .expect("open failed");
    println!(
        "pages={} page0={}x{}pt title={:?}",
        info.page_count,
        info.page_sizes.first().map(|s| s.width).unwrap_or(0.0),
        info.page_sizes.first().map(|s| s.height).unwrap_or(0.0),
        info.title
    );
    let png = engine.render_page_png(0, 1.0, 0).expect("render failed");
    println!(
        "page1 PNG: {} bytes (magic ok: {})",
        png.len(),
        png.starts_with(b"\x89PNG")
    );
    let outline = engine.outline().expect("outline failed");
    println!("outline items: {}", outline.len());
    for item in outline.iter().take(5) {
        println!(
            "  L{} p={:?} {}",
            item.level,
            item.page.map(|p| p + 1),
            item.title
        );
    }
    let png90 = engine.render_page_png(0, 0.5, 1).expect("render90 failed");
    println!(
        "page1 @90deg PNG: {} bytes (differs: {})",
        png90.len(),
        png90 != png
    );
    let lines = engine.page_text_lines(0).expect("text lines failed");
    println!("page1 text lines: {}", lines.len());
    for line in lines.iter().take(3) {
        println!(
            "  rect=({:.2},{:.2},{:.2}x{:.2}) {:?}",
            line.rect.x,
            line.rect.y,
            line.rect.width,
            line.rect.height,
            line.text.chars().take(40).collect::<String>()
        );
    }
    let text = engine.page_text(0).expect("text failed");
    println!("page1 text chars: {}", text.chars().count());
    std::fs::write(&out, &png).expect("write failed");
    println!("wrote {}", out.display());
}
