//! Headless spike probe: exercises gpui-pdf's low-level API (no window).
//! Usage: probe <file.pdf> [password]
//! Prints: parse result, page dims, outline, page-0 text needle check,
//! find_matches, and (forms feature) widget enumeration + normalisation diff.

use std::sync::Arc;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: probe <file.pdf> [password]");
        std::process::exit(2);
    };
    let password = args.next().unwrap_or_default();
    let bytes = Arc::new(std::fs::read(&path).expect("read pdf"));

    // Parse paths: plain (expect Locked on encrypted), then with password.
    match gpui_pdf::parse(bytes.clone()) {
        Ok(_) => println!("parse: OK"),
        Err(gpui_pdf::LoadError::Locked) => println!("parse: Locked"),
        Err(gpui_pdf::LoadError::Other(e)) => println!("parse: Other({e})"),
    }
    let doc = match gpui_pdf::parse_with_password(bytes.clone(), &password) {
        Ok(d) => { println!("parse_with_password({password:?}): OK"); d }
        Err(gpui_pdf::LoadError::Locked) => { println!("parse_with_password: Locked"); std::process::exit(3); }
        Err(gpui_pdf::LoadError::Other(e)) => { println!("parse_with_password: Other({e})"); std::process::exit(3); }
    };

    // G6 probe: whole-page raster cost at deep-zoom scale (PdfView clamps
    // zoom to 3.0; low-level render_page has no clamp).
    for scale in [1.0f32, 4.0] {
        let t = std::time::Instant::now();
        match gpui_pdf::render_page(&doc, 0, scale) {
            Ok(_img) => println!("render_page(scale={scale}): OK in {:?}", t.elapsed()),
            Err(e) => println!("render_page(scale={scale}): Err({e})"),
        }
    }

    let dims = gpui_pdf::page_dims(&doc);
    println!("pages: {} first_dims: {:?}", dims.len(), dims.first());

    let outline = gpui_pdf::outline(&doc);
    println!("outline: {:?}", outline.iter().map(|o| (o.title.clone(), o.page)).collect::<Vec<_>>());

    if let Some(page0) = gpui_pdf::extract_page_text(&doc, 0) {
        let text = page0.text();
        println!("page0 text len={} needle={} empty={}", text.len(), text.contains("needle-spike-42"), page0.is_empty());
        let hits = page0.find_matches("needle-spike-42");
        println!("find_matches(needle-spike-42): {} match(es), first rects={:?}", hits.len(), hits.first());
        if let Some(sel) = page0.select(gpui_pdf::NormPoint { x: 0.05, y: 0.05 }, gpui_pdf::NormPoint { x: 0.9, y: 0.2 }) {
            println!("select(drag): quote={:?} occurrence={} rects={}", sel.quote, sel.occurrence, sel.rects.len());
        } else { println!("select(drag): None"); }
    } else { println!("page0 text: None (no such page)"); }

    // Forms: enumerate widgets on original bytes; check normalisation diff.
    let fields = gpui_pdf::form_fields(&bytes);
    println!("form_fields: {:?}", fields.iter().map(|f| (f.name.clone(), format!("{:?}", f.kind), f.value.clone())).collect::<Vec<_>>());
    match gpui_pdf::normalize_form_appearances(&bytes) {
        Some(new_bytes) => {
            println!("normalize_form_appearances: CHANGED ({} -> {} bytes)", bytes.len(), new_bytes.len());
            match gpui_pdf::parse(Arc::new(new_bytes)) {
                Ok(d2) => println!("reparse(normalized): OK pages={}", gpui_pdf::page_dims(&d2).len()),
                Err(e) => println!("reparse(normalized): {e:?}"),
            }
        }
        None => println!("normalize_form_appearances: unchanged"),
    }

    // Form fill round-trip: set field, re-enumerate, reparse.
    if let Some(filled) = gpui_pdf::set_form_value(&bytes, "name", "changed-value") {
        let fields2 = gpui_pdf::form_fields(&filled);
        println!("set_form_value(name): fields_now={:?}", fields2.iter().map(|f| (f.name.clone(), f.value.clone())).collect::<Vec<_>>());
        match gpui_pdf::parse(Arc::new(filled)) {
            Ok(d3) => println!("reparse(filled): OK pages={}", gpui_pdf::page_dims(&d3).len()),
            Err(e) => println!("reparse(filled): {e:?}"),
        }
    } else {
        println!("set_form_value(name): None (no such/writable field)");
    }
}
