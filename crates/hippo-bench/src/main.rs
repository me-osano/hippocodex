//! Minimal headless engine bench (M1 gate): open + first-render + scroll
//! simulation + full text extraction over the spike corpus, as JSON.
//!
//! These are Hayro-engine timings only — no GPUI window, texture upload, or
//! layout — so compare against the engine-relevant budgets in
//! `docs/PERFORMANCE.md`, not the window-on-screen numbers. Run with
//! `--release` for meaningful figures:
//!
//! ```sh
//! cargo run --release -p hippo-bench -- --out docs/perf/baseline.json
//! cargo run --release -p hippo-bench -- --strict   # exit 1 over budget
//! ```
//!
//! Corpus roles: 01 text+outline · 06 large-format (tile stress) ·
//! 07 many-pages (800 pp, scroll/virtualisation) · 12 CMYK colour ·
//! 15 text-dense. Missing files are reported as skipped, never fatal.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hippo_pdf::{PdfDocument, TileRect};

const CORPUS: &[&str] = &[
    "01-text-outline.pdf",
    "15-text-dense.pdf",
    "06-large-format.pdf",
    "07-many-pages.pdf",
    "12-cmyk.pdf",
];

/// Engine budgets this bench reports against (`docs/PERFORMANCE.md`).
const BUDGET_RENDER_FIRST_MS: f64 = 250.0;
const BUDGET_SCROLL_PER_PAGE_MS: f64 = 16.7;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn bench_one(path: &Path, scroll_pages: usize) -> serde_json::Value {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = match std::fs::read(path) {
        Ok(b) => Arc::new(b),
        Err(e) => {
            return serde_json::json!({ "file": name, "error": format!("read: {e}") });
        }
    };
    let size = bytes.len();
    let t = Instant::now();
    let doc = match PdfDocument::open(bytes) {
        Ok(d) => d,
        Err(e) => {
            return serde_json::json!({ "file": name, "error": format!("open: {e}") });
        }
    };
    let open_ms = ms(t);
    let pages = doc.page_count();
    if pages == 0 {
        return serde_json::json!({ "file": name, "error": "zero pages", "open_ms": open_ms });
    }
    // First-page render at a display-ish scale; large-format pages cap at
    // 1.0 px/pt here (the tile path is exercised separately below).
    let (pt_w, _) = doc.page_dims()[0];
    let first_scale = if pt_w > 1000.0 { 1.0 } else { 2.0 };
    let t = Instant::now();
    let mut render_first_ms = None;
    if let Ok(bmp) = doc.render_page(0, first_scale) {
        render_first_ms = Some(ms(t));
        let _ = bmp.bgra.len();
    }
    // Tile stress for oversized pages: one 512pt tile at 2x.
    let mut tile_ms = None;
    if pt_w > 1000.0 {
        let t = Instant::now();
        if let Ok(bmp) = doc.render_tile(
            0,
            TileRect {
                x: pt_w / 2.0,
                y: 0.0,
                width: 512.0,
                height: 512.0,
            },
            2.0,
        ) {
            tile_ms = Some(ms(t));
            let _ = bmp.bgra.len();
        }
    }
    // Scroll simulation: rasterise the first N pages sequentially at 1.5x
    // (what fast scrolling asks the engine for, minus texture upload).
    let n = scroll_pages.min(pages);
    let t = Instant::now();
    let mut rendered = 0usize;
    for p in 0..n as u32 {
        let (w, _) = doc.page_dims()[p as usize];
        let scale = if w > 1000.0 { 0.5 } else { 1.5 };
        if doc.render_page(p, scale).is_ok() {
            rendered += 1;
        }
    }
    let scroll_ms = ms(t);
    // Full text extraction (indexing path).
    let t = Instant::now();
    let mut text_chars = 0usize;
    for p in 0..pages as u32 {
        if let Some(info) = doc.page_text(p) {
            text_chars += info.text.len();
        }
    }
    let extract_all_ms = ms(t);
    serde_json::json!({
        "file": name,
        "bytes": size,
        "pages": pages,
        "open_ms": open_ms,
        "render_first_ms": render_first_ms,
        "render_first_scale": first_scale,
        "tile_ms": tile_ms,
        "scroll_pages_rendered": rendered,
        "scroll_ms": scroll_ms,
        "scroll_per_page_ms": if rendered > 0 { scroll_ms / rendered as f64 } else { 0.0 },
        "extract_all_ms": extract_all_ms,
        "text_chars": text_chars,
    })
}

fn over_budget(report: &serde_json::Value) -> Vec<String> {
    let mut bad = Vec::new();
    for row in report["corpus"].as_array().into_iter().flatten() {
        let Some(file) = row["file"].as_str() else {
            continue;
        };
        if let Some(v) = row["render_first_ms"].as_f64()
            && v > BUDGET_RENDER_FIRST_MS
        {
            bad.push(format!(
                "{file}: render_first {v:.1}ms > {BUDGET_RENDER_FIRST_MS}ms"
            ));
        }
        if let Some(v) = row["scroll_per_page_ms"].as_f64()
            && v > BUDGET_SCROLL_PER_PAGE_MS
        {
            bad.push(format!(
                "{file}: scroll/page {v:.1}ms > {BUDGET_SCROLL_PER_PAGE_MS}ms"
            ));
        }
    }
    bad
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut corpus = PathBuf::from("tests/fixtures/pdf/spike");
    let mut out: Option<PathBuf> = None;
    let mut scroll_pages = 30usize;
    let mut strict = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--corpus" if i + 1 < args.len() => {
                corpus = PathBuf::from(&args[i + 1]);
                i += 1;
            }
            "--out" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--scroll-pages" if i + 1 < args.len() => {
                scroll_pages = args[i + 1].parse().unwrap_or(scroll_pages);
                i += 1;
            }
            "--strict" => strict = true,
            "-h" | "--help" => {
                println!(
                    "usage: hippo-bench [--corpus DIR] [--out FILE] \
                     [--scroll-pages N] [--strict]"
                );
                return;
            }
            other => {
                eprintln!("hippo-bench: unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let rows: Vec<serde_json::Value> = CORPUS
        .iter()
        .map(|f| {
            let p = corpus.join(f);
            if p.exists() {
                bench_one(&p, scroll_pages)
            } else {
                serde_json::json!({ "file": f, "skipped": "not present in corpus dir" })
            }
        })
        .collect();
    let report = serde_json::json!({
        "generated_at_unix": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        "scroll_pages_per_doc": scroll_pages,
        "budgets_ms": {
            "render_first": BUDGET_RENDER_FIRST_MS,
            "scroll_per_page": BUDGET_SCROLL_PER_PAGE_MS,
        },
        "corpus": rows,
    });
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    match &out {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &text) {
                eprintln!("hippo-bench: cannot write {}: {e}", p.display());
                std::process::exit(1);
            }
            println!("wrote {}", p.display());
        }
        None => println!("{text}"),
    }
    let bad = over_budget(&report);
    for b in &bad {
        eprintln!("OVER BUDGET: {b}");
    }
    if strict && !bad.is_empty() {
        std::process::exit(1);
    }
}
