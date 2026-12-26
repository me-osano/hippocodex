# ADR-0001 amendment (DRAFT — pending M0 gate close)

Status: **draft**. Finalise when G9 + G6-large + stable-build gates close
(evidence in `docs/SPIKE_GPUI_PDF.md`).

## Proposed amendment

The PDF read path is: **our own GPUI viewport in `hippo-ui`, backed by a
vendored fork of `gpui-pdf`'s low-level layer** (parse/render/text/forms/
outline modules), not the published crate as a dependency and not the
ready-made `PdfView` component.

Fork obligations (if adopted):

1. **Minimal-diff vendoring.** Fork at a recorded upstream rev; keep our
   diffs as small named commits on top (hayro/GPUI bumps, rotation fixes,
   per-char offsets). Never silently diverge.
2. **Split the monolith.** Upstream `lib.rs` is 126 KB in one file; when
   vendoring, split by module (`text`, `forms`, `outline` already are;
   viewer internals stay out — we write our own viewport).
3. **MIT attribution retained** (LICENSE/NOTICE) per upstream licence.
4. **Upgrade rehearsals.** Bump hayro/GPUI in the fork on our schedule,
   measured against the oracle corpus (G10 showed hayro 0.10 = 1-line
   `Device` stub fix; expect GPUI snapshot bumps to cost more).
5. **Exit ramp.** The fork must stay deleteable: if upstream GPUI line
   churn makes it a liability, `hippo-pdf` falls back to ordering in
   ADR-0001 (Hayro direct + own adapter) with the text/forms modules as
   reference implementations.

## Why not the alternatives (Day-2 evidence)

- **Dependency as-is:** locks `gpui-pre` snapshot + lags hayro (caret
  excludes 0.10); `PdfView` zoom clamp 3.0, no spread, sealed `PageText`
  geometry, own chrome conflicting with Hippocodex shell.
- **From scratch:** re-derives solved, MIT-licensed work (text Device,
  form normalisation, texture lifecycle, lock flow) for no differentiation.
