//! Perf smoke suites (ignored in normal runs):
//!   cargo test --release -p hippo-store --test perf -- --ignored --nocapture
//! Budgets (PERFORMANCE.md): library search p95 < 300 ms at 10k docs.
//! Timing assertions only apply to release builds; debug runs print timings.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use hippo_store::{ImportMeta, Store};

fn temp_workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hippo-perf-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(n: usize, label: &str) {
    let dir = temp_workspace(label);
    let mut store = Store::open(&dir).unwrap();

    let t0 = Instant::now();
    for i in 0..n {
        let meta = ImportMeta {
            display_name: format!("doc-{i}.pdf"),
            title: Some(format!("Doc {i}")),
            mime: Some("application/pdf".into()),
            page_count: Some(3),
            page_texts: vec![
                (0, "alpha common terms on every page".into()),
                (1, "alpha filler text for indexing depth".into()),
                (2, format!("alpha unique-needle-{i} tail")),
            ],
        };
        store
            .import_bytes(format!("payload-{i}").as_bytes(), meta)
            .unwrap();
    }
    let import_elapsed = t0.elapsed();

    // Common-term search (worst case: matches every document).
    let t0 = Instant::now();
    let hits = store.search("alpha", 20).unwrap();
    let common_elapsed = t0.elapsed();
    assert_eq!(hits.len(), 20);

    // Rare-term search.
    let t0 = Instant::now();
    let hits = store.search("unique-needle-4242", 20).unwrap();
    let rare_elapsed = t0.elapsed();
    if n > 4242 {
        assert_eq!(hits.len(), 1);
    }

    eprintln!(
        "[perf {label}] n={n} import={import_elapsed:?} common_search={common_elapsed:?} rare_search={rare_elapsed:?}"
    );
    #[cfg(not(debug_assertions))]
    {
        assert!(
            common_elapsed.as_millis() < 300,
            "common search {} ms exceeds 300 ms budget at n={n}",
            common_elapsed.as_millis()
        );
        assert!(
            rare_elapsed.as_millis() < 300,
            "rare search {} ms exceeds 300 ms budget at n={n}",
            rare_elapsed.as_millis()
        );
    }
    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "perf smoke: run with --release --ignored"]
fn perf_1k_docs() {
    run(1_000, "1k");
}

#[test]
#[ignore = "perf smoke: run with --release --ignored"]
fn perf_10k_docs() {
    run(10_000, "10k");
}
