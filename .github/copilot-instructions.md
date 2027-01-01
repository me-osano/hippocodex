# Hippocodex repository guidance

## Start with the design docs

- This is an offline-first desktop document library and reader, built with Rust, GPUI, Hayro, lopdf, and SQLite/FTS5.
- Read `docs/ARCHITECTURE.md` before changing code that crosses crate boundaries. `docs/DATA_MODEL.md` defines storage invariants, and `docs/SECURITY.md` defines hostile-document and privacy rules.
- `docs/README.md` is the documentation index; `TODO.md` and `ROADMAP.md` show live implementation status. The docs directory is authoritative where older research notes conflict.

## Build and run

The workspace requires Rust `1.99.0` and is pinned in `rust-toolchain.toml`. On Linux, GPUI builds need `libwayland-dev`, `libxkbcommon-dev`, `libfontconfig1-dev`, and `libdbus-1-dev`.

```bash
cargo run -p hippo-ui --                    # open the library
cargo run -p hippo-ui -- path/to/file.pdf   # open a file directly
cargo run --release -p hippo-ui -- path/to/file.pdf

cargo run -p hippo-cli -- --help
cargo run -p hippo-cli -- info path/to/file.pdf
cargo run -p hippo-cli -- library import --workspace /tmp/hippo-ws path/to/file.pdf
```

Encrypted PDF fixture password is supplied through `SPIKE_PDF_PASSWORD` for the UI or `HIPPO_PDF_PASSWORD` for the CLI.

## Test, lint, and hygiene

```bash
cargo test --workspace
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
python3 scripts/check_source.py
cargo deny check
```

Run one Rust test by package and test name:

```bash
cargo test -p hippo-md parses_full_sample
cargo test -p hippo-cli --test cli library_import_list_search_roundtrip
cargo test -p hippo-store --test store import_search_and_dedupe
```

Run one integration test target without filtering all tests:

```bash
cargo test -p hippo-cli --test cli
cargo test -p hippo-store --test store
cargo test -p hippo-pdf --test corpus
```

The store performance smoke tests are ignored in normal runs:

```bash
cargo test --release -p hippo-store --test perf -- --ignored --nocapture
```

## Architecture and crate boundaries

- `hippo-core` contains format-independent models, locators, hashes, and traits. It must not depend on GPUI, PDF engines, or SQLite.
- `hippo-pdf` owns Hayro rendering/text extraction and lopdf writing/tools. Hayro is authoritative for display/search. Lopdf output must be re-opened through `PdfDocument::open` for the Hayro re-parse and sanity-check gate before display.
- `hippo-store` owns one SQLite database per workspace, content-addressed immutable blobs, migrations, FTS5, and bundles. Blob bytes live in a CAS; database rows reference blob hashes.
- `hippo-formats` is for guarded ZIP/XML format parsers (DOCX/XLSX/EPUB/PPTX text extraction). `hippo-md` parses Markdown and produces sanitised blocks/highlighting.
- `hippo-notes` is a headless structured-document engine. Canonical note bodies are versioned JSON; Markdown is import/export only. `hippo-store` enforces the note JSON and revision constraints.
- `hippo-ui` is the only normal GPUI application layer; it owns shell, tabs, reader, library, notes, and paint-time state. `hippo-print` is the OS-print boundary and the sole crate allowed to shell out.
- `hippo-cli` shares core crates and remains headless. `hippo-bench` is for baseline measurements and is not shipped.

## Rendering and threading

- Keep GPUI input and paint work off the blocking path. Rendering, indexing, hashing, and saving belong on background executors.
- PDF jobs should be keyed by document, page, scale bucket, and rotation. Preserve a stale bitmap during zoom until a crisp result lands.
- Virtualise rendering: use low-scale previews and visible-region sharp tiles under pixel and byte budgets. Untrusted render/parse jobs need catch-unwind and quarantine behavior.
- The UI must not blank a displayed page on zoom or other transient state.

## Storage and immutability rules

- Originals and imported blobs are immutable. Never write back to an original or mutate a blob.
- Direct-disk tabs are read-only in the UI. Library documents may expose editing only through notes or mark overlays.
- Marks and search hits use locators `(document, page, quote/char range)`, not permanent pixel rectangles; derive rectangles from the text layer at paint time.
- Page text and FTS rows commit together. FTS indexes are disposable and rebuildable from `page_texts` and notes.
- Never place PDF passwords, vault keys, or secrets in SQLite, bundles, backups, logs, or crash dumps.
- New migrations must remain forward-only and version-gated. Preserve or add historical schema snapshots and migration tests.

## Security and source conventions

- Treat every document as hostile: enforce size, page, file/part, pixel, and note/JSON caps; preflight ZIP central directories and reject traversal or disallowed parts before decompression.
- Markdown output must use the sanitised HTML allow-list. Do not execute PDF JavaScript or ship network behavior in core flows.
- GPUI/UI colour literals belong only in `hippo-theme`; `scripts/check_source.py` rejects literals elsewhere.
- `unsafe_code` is denied workspace-wide. Source hygiene additionally rejects unsafe blocks outside `hippo-print` and source files over 1,500 lines.
- Keep note/mark JSON and ZIP/bundle validation at the store/border crate rather than in GPUI or CLI parsing.
- Prefer the vendored GPUI/PDF dependencies already pinned by the workspace and `hippo-ui/Cargo.toml`. Do not mix the `gpui-pre` 0.3 line with crates.io `gpui` 0.2.2 API assumptions.
- Do not copy AGPL/Kitab source or MuPDF/AGPL implementation code. Kitab and the older Hippocodex implementation are design references only.
