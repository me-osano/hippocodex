# Fuzz targets

Parser attack surface, fuzzed with libFuzzer via cargo-fuzz:

| Target | What it feeds | Boundary under test |
|---|---|---|
| `zipguard` | raw bytes | ZIP central-directory validation + bounded inflation (`hippo_document::zipguard`) |
| `office` | raw bytes (1st byte selects) | docx / xlsx / pptx / epub text parsers |
| `text_formats` | lossy UTF-8 | CSV auto-parse, HTML text blocks |
| `search_query` | lossy UTF-8 | FTS query DSL parse/translate + provenance chunker |
| `envelope` | raw bytes | Hippobundle + vault key-envelope JSON (validation before Argon2id) |

CI only *compiles* the targets (`cargo fuzz build`, nightly job in
`.github/workflows/ci.yml`). Run campaigns manually:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz   # or: taiki-e install-action cargo-fuzz
cargo fuzz run zipguard -- -max_total_time=300
cargo fuzz run office -- -max_total_time=300
# ...repeat per target; crashes land in fuzz/artifacts/<target>/
```

Seed corpora live in `fuzz/corpus/<target>/` if present (libFuzzer
creates it on first run). A minimized crashing input makes a good
regression test: add it under `crates/document/tests/` or the
owning crate's test module once fixed.
