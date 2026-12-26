# ADR-0001: GPUI + Hayro (read) / lopdf (write)

Status: **accepted, amended** by
[0001-amendment-fork-path.md](0001-amendment-fork-path.md) (2026-12-26,
M0 gate close: fork gpui-pdf low-level layer + own GPUI viewport).

## Decision

- UI: **GPUI** (native, GPU-drawn; no webview/Tauri).
- PDF reading/rendering/text: **Hayro** (pure Rust, read-only).
- PDF writing/forms/annotations/tools: **lopdf**.
- Rejected as shipped engines: PDFium (fetched native library, unsafe
  confinement) and MuPDF (AGPL + C toolchain). Both remain allowed in
  *test harnesses only* as oracle generators.

## Rationale

- Licence: keeps v2 MIT OR Apache-2.0; MuPDF's AGPL would force copyleft
  (Kitab accepts this; we choose not to).
- Portability/build: pure-Rust deps — a fresh clone builds with only
  `cargo build` (plus a C compiler for bundled SQLite). No
  `fetch-pdfium.sh`, no `LIBCLANG_PATH`, no GPUI vendor-patch script at day 1.
- Correctness: Hayro's 1,600+ PDF visual-regression suite is the strongest
  available signal for a pure-Rust rasteriser.

## Accepted costs (with mitigations in ARCHITECTURE/PERFORMANCE/SECURITY)

- No exotic PDF features (knockout groups, CMYK blending, 3D); forms need
  lopdf normalisation for bare widgets/`NeedAppearances`.
- Hayro robustness/perf still maturing (no glyph cache; timeout/OOM paths):
  worker isolation, caps, tiling, fuzzing, bench budgets.
- lopdf must never be a display path; all writes re-parsed by Hayro.
- GPUI is pre-1.0 with snapshot-version churn (`gpui` 0.2.2 vs `gpui-pre`
  0.3): pin one line, commit Cargo.lock, treat upgrades as spikes.
