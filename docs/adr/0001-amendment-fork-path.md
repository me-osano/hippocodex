# ADR-0001 amendment: fork gpui-pdf low-level layer, own viewport

Status: **accepted 2026-12-26** (M0 gate close; evidence in
`docs/SPIKE_GPUI_PDF.md` scorecard G1–G10: stable+nightly builds pass,
corpus fidelity/forms/lock pass, G6 requires tiling, G9 lifecycle passes
in automated open/close cycles once the host constrains viewport height,
G10 hayro upgrade = 1-line fork fix). Second-platform build remains an
M1 CI item, not a decision blocker.

## Proposed amendment

The PDF read path is: **our own GPUI viewport in `hippo-ui`, backed by a
vendored fork of `gpui-pdf`'s low-level layer** (parse/render/text/forms/
outline modules), not the published crate as a dependency and not the
ready-made `PdfView` component.

Fork obligations (if adopted):

1. **Minimal-diff vendoring.** Fork at a recorded upstream rev; keep our
   diffs as small named commits on top (hayro/GPUI bumps, rotation fixes,
   per-char offsets). Never silently diverge.
2. **Split the monolith before depending on viewer internals.** Upstream
   `lib.rs` is 126 KB in one file; `text`, `forms`, `outline` already are
   separate modules. The viewport internals stay unused until our own
   viewport replaces them — splitting is owed before `hippo-ui` leans on
   fork internals, not necessarily on day one of vendoring.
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
