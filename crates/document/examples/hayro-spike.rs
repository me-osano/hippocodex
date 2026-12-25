//! Phase 0 spike comparator: PDFium (`PdfEngine`) vs Hayro (`HayroEngine`)
//! on the same documents. See `docs/research/HAYRO-SPIKE.md` for the
//! gate criteria this feeds.
//!
//! Usage:
//!   cargo run -p hippo-document --features pdfium,hayro --example hayro-spike [-- <file.pdf> ...]
//! With no file args, a small built-in corpus is used (system docs +
//! generated fixtures + `tests/fixtures/` encrypted samples).
//! `HIPPO_SPIKE_PASSWORD` is tried as the open password for every file.

use hippo_core::DocumentRenderer;
use hippo_document::{HayroEngine, PdfEngine, TileRect, capped_render_scale};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() { 0.0 } else { v[v.len() / 2] }
}

fn time_median<F: FnMut() -> R, R>(mut f: F) -> f64 {
    let mut samples = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let _ = f();
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    median(samples)
}

/// (% pixels with any channel diff > 8, mean abs channel diff)
fn pixel_diff(a: &[u8], b: &[u8]) -> (f64, f64) {
    if a.len() != b.len() || a.is_empty() {
        return (f64::NAN, f64::NAN);
    }
    let mut changed = 0u64;
    let mut total_abs = 0u64;
    for px in a.as_chunks::<3>().0.iter().zip(b.as_chunks::<3>().0.iter()) {
        let d0 = (px.0[0] as i32 - px.1[0] as i32).unsigned_abs();
        let d1 = (px.0[1] as i32 - px.1[1] as i32).unsigned_abs();
        let d2 = (px.0[2] as i32 - px.1[2] as i32).unsigned_abs();
        total_abs += (d0 + d1 + d2) as u64;
        if d0 > 8 || d1 > 8 || d2 > 8 {
            changed += 1;
        }
    }
    let n = a.len() / 3;
    (
        changed as f64 / n as f64 * 100.0,
        total_abs as f64 / a.len() as f64,
    )
}

fn lines_summary(engine: &dyn DocumentRenderer, page: u32) -> (Vec<String>, usize) {
    match engine.page_text_lines(page) {
        Ok(lines) => {
            let nchars: usize = lines.iter().map(|l| l.chars.len()).sum();
            (lines.into_iter().map(|l| l.text).collect(), nchars)
        }
        Err(e) => (vec![format!("<error: {e}>")], 0),
    }
}

fn compare_file(path: &Path, lib: &Path, password: Option<&str>) {
    println!("\n=== {} ({}) ===", path.display(), {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    });
    let mut pdfium = PdfEngine::new().with_library(lib.to_path_buf());
    let mut hayro = HayroEngine::new();
    let pinfo = pdfium.open(path, password);
    let hinfo = hayro.open(path, password);
    match (&pinfo, &hinfo) {
        (Ok(p), Ok(h)) => {
            println!(
                "info: pdfium pages={} size0={:.0}x{:.0} title={:?} | hayro pages={} size0={:.0}x{:.0} title={:?}",
                p.page_count,
                p.page_sizes.first().map(|s| s.width).unwrap_or(0.0),
                p.page_sizes.first().map(|s| s.height).unwrap_or(0.0),
                p.title,
                h.page_count,
                h.page_sizes.first().map(|s| s.width).unwrap_or(0.0),
                h.page_sizes.first().map(|s| s.height).unwrap_or(0.0),
                h.title,
            );
        }
        _ => {
            println!("open: pdfium={pinfo:?} hayro={hinfo:?}");
            return;
        }
    }
    let info = pinfo.unwrap();
    let last = info.page_count.saturating_sub(1);
    let mut pages = vec![0u32, last];
    if last > 2 {
        pages.insert(1, 1);
    }
    pages.dedup();
    let scale150 = 150.0f32 / 72.0;
    for &page in &pages {
        let prgb = pdfium.render_page_rgb(page, scale150, 0);
        let hrgb = hayro.render_page_rgb(page, scale150, 0);
        let (diff_pct, mad) = match (&prgb, &hrgb) {
            (Ok((pw, ph, p)), Ok((hw, hh, h))) => {
                if (pw, ph) != (hw, hh) {
                    println!("  p{page}: DIM MISMATCH pdfium {pw}x{ph} hayro {hw}x{hh}");
                    (f64::NAN, f64::NAN)
                } else {
                    pixel_diff(p, h)
                }
            }
            _ => (f64::NAN, f64::NAN),
        };
        let pt = time_median(|| {
            let _ = pdfium.render_page_rgb(page, scale150, 0);
        });
        let ht = time_median(|| {
            let _ = hayro.render_page_rgb(page, scale150, 0);
        });
        let (plines, pchars) = lines_summary(&pdfium, page);
        let (hlines, hchars) = lines_summary(&hayro, page);
        let text_equal = plines == hlines;
        let first_diff = plines.iter().zip(&hlines).position(|(a, b)| a != b).or(
            if plines.len() != hlines.len() {
                Some(plines.len().min(hlines.len()))
            } else {
                None
            },
        );
        println!(
            "  p{page}: render pdfium={pt:.1}ms hayro={ht:.1}ms | pixels>8: {diff_pct:.3}% mad={mad:.3} | lines pdfium={} hayro={} chars {pchars}/{hchars} text_equal={text_equal}",
            plines.len(),
            hlines.len()
        );
        if let Some(i) = first_diff {
            println!(
                "    first line diff @{i}: pdfium={:?} hayro={:?}",
                plines.get(i).map(|s| &s[..s.len().min(90)]),
                hlines.get(i).map(|s| &s[..s.len().min(90)])
            );
        }
    }
    // Tile strategy: PDFium matrix tile vs Hayro full-render+crop at max zoom.
    let (w0, h0) = info
        .page_sizes
        .first()
        .map(|s| (s.width, s.height))
        .unwrap_or((612.0, 792.0));
    let zscale = capped_render_scale(w0, h0, 4.0);
    let tile_pt = 512.0 / zscale;
    let rect = TileRect {
        x: (w0 - tile_pt) / 2.0,
        y: (h0 - tile_pt) / 2.0,
        width: tile_pt,
        height: tile_pt,
    };
    if pdfium.render_tile_rgb(0, rect, zscale, 0).is_ok() {
        let tt = time_median(|| {
            let _ = pdfium.render_tile_rgb(0, rect, zscale, 0);
        });
        println!("  tile @zoom-capped scale {zscale:.2}: pdfium matrix tile = {tt:.1}ms");
    }
    let full_t = time_median(|| {
        let _ = hayro.render_page_rgb(0, zscale, 0);
    });
    // Crop cost: copy a 512x512 region out of a full buffer.
    let crop_t = {
        if let Ok((w, _h, buf)) = hayro.render_page_rgb(0, zscale, 0) {
            let t = Instant::now();
            let mut acc = 0u64;
            let w3 = (w * 3) as usize;
            for row in 0..512 {
                let start = row * w3 + 300 * 3;
                acc += buf[start..start + 512 * 3]
                    .iter()
                    .map(|&b| b as u64)
                    .sum::<u64>();
            }
            std::hint::black_box(acc);
            t.elapsed().as_secs_f64() * 1000.0
        } else {
            f64::NAN
        }
    };
    println!(
        "  tile @zoom-capped scale {zscale:.2}: hayro full-render+crop = {full_t:.1}ms + {crop_t:.2}ms crop"
    );
    // Cached tile path (Phase 1): first call fills the bucket cache,
    // second call at a shifted rect is crop-only.
    let tile_rect = TileRect {
        x: rect.x + 10.0,
        y: rect.y + 10.0,
        width: rect.width,
        height: rect.height,
    };
    // First call pays the full-page render; later calls at the same
    // bucket are crop-only. Time the miss explicitly (median-of-3 would
    // hide it behind two cache hits).
    let t = Instant::now();
    let first = match hayro.render_tile_rgb(0, tile_rect, zscale, 0) {
        Ok(_) => t.elapsed().as_secs_f64() * 1000.0,
        Err(e) => {
            println!("  tile probe FAILED: {e:?} rect={tile_rect:?} zscale={zscale}");
            f64::NAN
        }
    };
    let second = time_median(|| {
        let _ = hayro.render_tile_rgb(0, tile_rect, zscale, 0);
    });
    println!(
        "  tile @zoom-capped scale {zscale:.2}: hayro render_tile_rgb first={first:.2}ms cached={second:.3}ms"
    );
}

/// Minimal PDF with one filled AcroForm text field whose widget has NO
/// appearance stream (relies on the viewer generating one from /DA + /V).
fn form_fixture(dir: &Path) -> PathBuf {
    use lopdf::{Dictionary, Document, Object};
    let mut doc = Document::new();
    let catalog_id = doc.new_object_id();
    let pages_id = doc.new_object_id();
    let page_id = doc.new_object_id();
    let content_id = doc.new_object_id();
    let font_id = doc.new_object_id();
    let acro_id = doc.new_object_id();
    let widget_id = doc.new_object_id();
    let name = |s: &str| Object::Name(s.as_bytes().to_vec());

    let mut catalog = Dictionary::new();
    catalog.set("Type", name("Catalog"));
    catalog.set("Pages", Object::Reference(pages_id));
    catalog.set("AcroForm", Object::Reference(acro_id));
    doc.set_object(catalog_id, Object::Dictionary(catalog));

    let mut pages = Dictionary::new();
    pages.set("Type", name("Pages"));
    pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
    pages.set("Count", Object::Integer(1));
    doc.set_object(pages_id, Object::Dictionary(pages));

    let mut font_res = Dictionary::new();
    let mut fonts = Dictionary::new();
    fonts.set("F1", Object::Reference(font_id));
    font_res.set("Font", Object::Dictionary(fonts));
    let mut page = Dictionary::new();
    page.set("Type", name("Page"));
    page.set("Parent", Object::Reference(pages_id));
    page.set(
        "MediaBox",
        Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
    );
    page.set("Contents", Object::Reference(content_id));
    page.set("Resources", Object::Dictionary(font_res));
    page.set("Annots", Object::Array(vec![Object::Reference(widget_id)]));
    doc.set_object(page_id, Object::Dictionary(page));

    let stream = "BT /F1 24 Tf 100 700 Td (Form) Tj ET";
    doc.set_object(
        content_id,
        Object::Stream(lopdf::Stream::new(
            Dictionary::new(),
            stream.as_bytes().to_vec(),
        )),
    );

    let mut font = Dictionary::new();
    font.set("Type", name("Font"));
    font.set("Subtype", name("Type1"));
    font.set("BaseFont", name("Helvetica"));
    doc.set_object(font_id, Object::Dictionary(font));

    let mut acro = Dictionary::new();
    acro.set("Fields", Object::Array(vec![Object::Reference(widget_id)]));
    acro.set("DA", Object::string_literal("/Helv 12 Tf 0 g"));
    acro.set("NeedAppearances", Object::Boolean(true));
    doc.set_object(acro_id, Object::Dictionary(acro));

    // Combined field + widget, filled value, NO /AP appearance stream:
    // viewers must generate the appearance from /DA + /V to show it.
    let mut widget = Dictionary::new();
    widget.set("Type", name("Annot"));
    widget.set("Subtype", name("Widget"));
    widget.set("FT", name("Tx"));
    widget.set("T", Object::string_literal("full_name"));
    widget.set("V", Object::string_literal("Ada Lovelace"));
    widget.set("DA", Object::string_literal("/Helv 12 Tf 0 g"));
    widget.set(
        "Rect",
        Object::Array(vec![100.into(), 600.into(), 300.into(), 630.into()]),
    );
    widget.set("F", Object::Integer(4));
    doc.set_object(widget_id, Object::Dictionary(widget));

    doc.trailer.set("Root", Object::Reference(catalog_id));
    let path = dir.join("form-no-ap.pdf");
    let mut f = std::fs::File::create(&path).unwrap();
    doc.save_to(&mut f).unwrap();
    path
}
fn dark_pixels_in_rect(
    img: &(u32, u32, Vec<u8>),
    rect_pdf: (f32, f32, f32, f32),
    scale: f32,
) -> usize {
    let (w, h, buf) = img;
    let x0 = (rect_pdf.0 * scale) as i32;
    let x1 = (rect_pdf.1 * scale) as i32;
    let row_top = *h as i32 - (rect_pdf.3 * scale) as i32;
    let row_bot = *h as i32 - (rect_pdf.2 * scale) as i32;
    let mut dark = 0usize;
    for y in row_top.max(0)..row_bot.min(*h as i32) {
        for x in x0.max(0)..x1.min(*w as i32) {
            let i = (y as u32 * w + x as u32) as usize * 3;
            if buf[i] < 100 && buf[i + 1] < 100 && buf[i + 2] < 100 {
                dark += 1;
            }
        }
    }
    dark
}

fn form_gate(lib: &Path) {
    let dir = std::env::temp_dir().join(format!("hippo-spike-form-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = form_fixture(&dir);
    let scale = 150.0f32 / 72.0;
    let rect = (100.0f32, 300.0f32, 600.0f32, 630.0f32); // x0,x1,y0,y1 (PDF bottom-up)
    let mut p = PdfEngine::new().with_library(lib.to_path_buf());
    let mut h = HayroEngine::new();
    let pok = p.open(&path, None).is_ok();
    let hok = h.open(&path, None).is_ok();
    println!("\n=== AcroForm appearance gate (field value, NO /AP stream) ===");
    println!("open: pdfium={pok} hayro={hok}");
    if pok {
        match p.render_page_rgb(0, scale, 0) {
            Ok(img) => println!(
                "  pdfium dark px in widget rect: {}",
                dark_pixels_in_rect(&img, rect, scale)
            ),
            Err(e) => println!("  pdfium render failed: {e:?}"),
        }
    }
    if hok {
        match h.render_page_rgb(0, scale, 0) {
            Ok(img) => println!(
                "  hayro  dark px in widget rect: {}",
                dark_pixels_in_rect(&img, rect, scale)
            ),
            Err(e) => println!("  hayro render failed: {e:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let password = std::env::var("HIPPO_SPIKE_PASSWORD").ok();
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let lib = std::env::var("PDFIUM_LIB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest.join("../../third_party/pdfium/libpdfium.so"));
    if !lib.exists() {
        eprintln!(
            "libpdfium not found at {} (run scripts/fetch-pdfium.sh)",
            lib.display()
        );
        std::process::exit(2);
    }
    let files: Vec<PathBuf> = if args.is_empty() {
        [
            "/usr/share/doc/speex/manual.pdf",
            "/usr/share/doc/ghostscript/Ghostscript.pdf",
            "/usr/share/doc/ImageMagick-7/www/magick++/tutorial/Magick++_tutorial.pdf",
        ]
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .chain([
            manifest.join("tests/fixtures/cropbox.pdf"),
            manifest.join("tests/fixtures/emptyuser.pdf"),
            manifest.join("tests/fixtures/locked.pdf"),
        ])
        .collect()
    } else {
        args.iter().map(PathBuf::from).collect()
    };
    for f in &files {
        if f.exists() {
            compare_file(f, &lib, password.as_deref());
        } else {
            println!("\n=== {} (missing, skipped) ===", f.display());
        }
    }
    form_gate(&lib);
}
