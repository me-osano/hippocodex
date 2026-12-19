# Performance

Hippocodex startup and interaction budgets, modelled on Paperwren's
`PERFORMANCE.md` practice: measure first, budget the entry bundle,
keep background work off the critical path, and log changes here so
regressions are attributable.

## 1. Startup anatomy (where the time goes)

Launch → first useful frame passes through, in order:

1. **Process + WebView creation** (Tauri/WebKitGTK). Not ours to
   compress much; the floor on Linux.
2. **Rust `setup()`** (`app/desktop/src-tauri/src/lib.rs`): resolve
   paths, open workspace storage, spawn the PDF worker, `manage`
   state. Everything else (trash purge, attachment GC, indexer scan,
   document-note backfill) runs on spawned threads *after* this —
   never synchronously in setup.
3. **Frontend bundle parse** (`dist/assets/index-*.js`): the entry
   chunk must stay small; heavy screens load as separate chunks.
4. **Window restore + show**: saved geometry is applied (size and
   position invokes in parallel), then the hidden window shows —
   no wrong-size/wrong-colour first frame.
5. **First data**: library list via parallel commands
   (`list_library`/`list_collections`/`list_tags`).

Background work that must never block the above: trash purge,
attachment GC, indexer scan, document-note backfill (each on its own
thread, started after first paint; the indexer scan and backfill
additionally delay ~750 ms so first paint wins the storage lock).

## 2. Budgets

| Item | Budget | Measured (2026-12-15) | Note |
| --- | --- | --- | --- |
| Entry JS (`index-*.js`) | ≤ 400 KB (≤130 KB gzip) | **343 KB (110 KB gzip)** | Was 1.1 MB / 368 KB gzip before lazy screens |
| Entry CSS (`index-*.css`) | ≤ 140 KB | **117 KB (19 KB gzip)** | Was 162 KB |
| Lazy chunks | load on first use, warmed at idle ~1.5 s after launch | NotesView 464 KB, DocumentView 103 KB, shared `common` 166 KB, SettingsPanel 39 KB, ToolsView 12 KB | Warming uses `requestIdleCallback` (4 s timeout) |
| Rust setup before `manage()` | storage open + worker spawn only | `[startup]` marks under `HIPPO_DEBUG_LOG` | Purge/GC/indexer/backfill are threaded |
| Window first frame | saved geometry applied before show | — | Frontend restores, then shows; Rust 4 s fallback timer |

Re-measure after any change that touches `App.svelte` imports,
`NotesView`/`DocumentView` dependencies, or `lib.rs` setup:
`npm run build` and read the chunk table; set `HIPPO_DEBUG_LOG=1`
for the `[startup]` phase marks (storage open → state managed →
indexer scan/GC/purge done).

## 3. Storage notes

- `PRAGMA journal_mode=WAL; synchronous=NORMAL` (set in
  `Storage::init`): background indexing no longer serializes UI
  reads on a rollback journal.
- Schema fast-path: the full DDL batch runs only when
  `user_version` is stale or the schema is absent; warm opens run
  just the additive column repair + version stamp.
- Startup scans count, they don't load: `count_page_texts` for the
  indexer scan, `all_note_bodies` (one query) for attachment GC.

## 4. Optimization log

| Change | Effect |
| --- | --- |
| Lazy screens (`NotesView`, `DocumentView`, `ToolsView`, `SettingsPanel` dynamic imports) + idle warm at 1.5 s | Entry JS 1.1 MB → 343 KB (−69%), entry CSS 162 KB → 117 KB; cold start no longer parses ProseMirror/highlight.js/markdown-it |
| Attachment GC + trash purge moved off `setup()` onto spawned threads | First library reads no longer queue behind note-body scans under the storage mutex |
| `scan_unindexed` uses `COUNT(*)` instead of loading all page texts per document | Startup scan cost O(docs) queries instead of O(corpus text) |
| WAL + schema-version fast-path in `Storage::init` | Warm opens skip the DDL batch; indexer/UI lock contention reduced |
| Window restore: size+position invokes in parallel | Small first-frame saving; maximise still applied last |
| Indexer scan + note backfill delayed 750 ms | UI first paint wins the storage lock uncontested |

## 5. Document tools (release, indicative)

Measured with ignored perf spikes (`cargo test -p hippo-tools --release -- --ignored perf_ --nocapture`);
debug numbers are 10–30× slower and not comparable. Fixtures are
synthetic (gradient images, generated text) — treat as regression
signals, not budgets:

| Operation | Fixture | Measured |
|---|---|---|
| `markdown_to_pdf` | 0.73 MB md, 6000 paras | ~38 ms |
| `pdf_to_text` / `pdf_to_markdown` | 334 pp / 1.25 MB | ~82 / ~182 ms (pre-optimization) |
| `merge_pdfs` / `split_pdf` | 10×334 pp / 20×10 pp | ~162 / ~168 ms |
| `compress_pdf_options` Balanced | 1× / 4× 2400×1800 JPEG | ~173 ms / ~308 ms (parallel chunks) |
| `images_to_pdf` PNG | 6×2000×1500 PNG | ~1468 ms before, ~192 ms/img after (JPEG path) |
| `docx_to_pdf` | 4000 paras | ~24 ms |

## 6. Considered, not adopted

- **`build.removeUnusedCommands`** (Paperwren uses it, −800 KB on
  their exe): our capabilities audit against the full handler list
  hasn’t been done; the saving is negligible on a ~120 MB AppImage
  and a wrong pruning breaks commands at runtime only. Revisit with
  a permission audit.
- **Window placement restore in Rust `setup()`** (Paperwren): our
  saved geometry lives in webview localStorage; moving it requires
  a state-file migration. Frontend restore is already gated before
  show, so the only cost is a few IPC round-trips (now parallel).
- **Splash screens**: mask lag instead of removing it; rejected.

## 6. Measurement

- Chunk sizes: `npm run build` output table (this file §2).
- Phase timings: `HIPPO_DEBUG_LOG=1` on stderr (`[startup] …` from
  Rust; `[timing]` render lines from the engine).
- Behavioural regressions: browser harnesses in `/tmp/opencode/repro`
  (batch17 PDF selection, batch18/22 notes, batch24 library,
  batch25 typewriter, batch27 fonts/settings) — not committed.
