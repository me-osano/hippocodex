# PowerPoint Support: Design Notes for Reimplementation

> **Status: implemented (native viewer, §4), with limits.** Hippocodex
> ships a guarded native presentation viewer: opening/importing a
> `.pptx` parses it in `hippo-document` (`presentation/` modules) into
> a slide model rendered by `PresentationView.svelte` (continuous
> scroll, thumbnail pages rail, find-in-slides, speaker notes,
> fullscreen slide show + presenter view, print stylesheet), and
> indexes one FTS row per slide (`pptx-v2`) so search hits jump to
> the responsible slide. Imports can alternatively be stored as
> LibreOffice-converted PDFs (Settings → Library, default on, only
> when a system LibreOffice is detected). Fidelity limits: preset
> geometries beyond the common set fall back to rectangles, charts
> render bar/line/pie/area/doughnut from caches (others as data
> listings), SmartArt uses the saved drawing cache, EMF/WMF/TIFF
> media and >16 MiB single images degrade to placeholders, and there
> is no legacy binary `.ppt` support. Tools → PowerPoint/Excel → PDF
> (and preferred Word → PDF) use the feature-detected LibreOffice
> converter from §3. This document remains the design record for
> extending fidelity.
>
> 1. **LibreOffice converter** (§3): convert the deck to PDF with a
>    headless LibreOffice process at open/import time, then use the
>    existing PDF pipeline unchanged.
> 2. **Native presentation viewer** (§4): a purpose-built slide
>    renderer (the archive1/Paperwren approach), for when decks are a
>    core use case and external converters are unacceptable.
>
> §5 briefly covers the third route that was tried here
> (office2pdf convert-first) and why it was removed. §6 is a
> side-by-side comparison; §7–§9 collect the format primer, testing
> methodology, and a decision checklist.

---

## 1. Goals and non-goals

**Goal:** a user can open/import `.pptx` files and read them in the
app, with text searchable through the existing FTS5 library search.

**Non-goals** (for any future implementation):

- Editing presentations. Hippocodex documents are read-only; editors
  exist only for notes.
- Animations, transitions, narration, and slide-show playback from
  the *file's* timeline. A static render (PDF page or drawn slides)
  shows final slide state only. (A *viewer-side* slide show over
  rendered slides is in scope for the native route, §4.6.)
- Legacy binary `.ppt`/`.pps`/`.pot` (OLE compound files) beyond
  optional best-effort text recovery (§2.3). Legacy `.doc` is likewise
  rejected today.
- Pixel-identical output to Microsoft PowerPoint. No third-party
  renderer achieves this; LibreOffice itself diverges (see §3.5).

**Fidelity tiers** used throughout this document:

| Tier | Meaning |
|---|---|
| T1 | Text correct and readable (titles, bullets, tables as text) |
| T2 | Layout-faithful: positions, colours, shapes, images, fonts close to PowerPoint on typical decks |
| T3 | PowerPoint-parity on a defined corpus, measured (§8) |

The removed text-only parser reached T1. The archive1 visual stack
reached most of T2 with known gaps. LibreOffice export is T2-to-T3
depending on deck features. Nobody reaches full T3 on arbitrary decks.

## 2. PPTX format primer (what any implementation must handle)

A `.pptx` is a ZIP (OPC) package. The parts that matter:

### 2.1 Package structure

| Part | Role |
|---|---|
| `ppt/presentation.xml` | Slide size (`p:sldSz` in EMU), slide order (`p:sldIdLst` → `r:id` refs) |
| `ppt/_rels/presentation.xml.rels` | `r:id` → part targets (slides, masters, theme) |
| `ppt/slides/slideN.xml` | Slide content (`p:cSld/p:spTree`): shapes, pictures, tables, chart/diagram frames |
| `ppt/slides/_rels/slideN.xml.rels` | Slide → layout, notes slide, chart/diagram/media parts |
| `ppt/slideLayouts/*.xml` | Layouts: placeholder geometry, background, decorative shapes |
| `ppt/slideMasters/*.xml` | Masters: backgrounds, theme text styles (`txStyles`), colour map (`clrMap`) |
| `ppt/theme/theme1.xml` | `clrScheme` (dk1/lt1/dk2/lt2/accent1–6/hlink/folHlink), `fontScheme` (major/minor × latin/ea/cs), `fmtScheme` (fill/line/effect style matrices) |
| `ppt/charts/chartN.xml` | ChartML: plot type, series (with cached values `c:numCache`/`c:strCache`), axes, legend, titles |
| `ppt/diagrams/dataN.xml`, `drawingN.xml` | SmartArt data model + the **saved drawing cache** (see §4.4) |
| `ppt/notesSlides/*.xml` | Speaker notes (body placeholder text) |
| `ppt/media/*` | Images (png/jpg/gif/bmp/tif/emf/wmf/svg), video, audio |
| `ppt/embeddings/*` | Embedded workbooks/OLE objects behind charts |
| `docProps/core.xml` | Title/author/dates metadata |
| `ppt/fonts/*.fntdata` | Embedded fonts (obfuscated, GUID-XOR scheme; rare) |

Coordinates are EMU (914400 per inch; 12700 per PDF point). Slide
`show="0"` marks a hidden slide. Namespaces: `p:` presentationml,
`a:` drawingml main, `r:` relationships, `c:` chart, `dgm:` diagram.

### 2.2 Inheritance (the core algorithm)

Every visual property resolves through layers, lowest priority first:

1. Presentation defaults (`p:defaultTextStyle`, theme style matrices)
2. Slide master (background, decorative shapes, `txStyles`
   title/body/other text styles, `clrMap`)
3. Slide layout (placeholder geometry/text, background)
4. Slide (placeholder instances, shapes)
5. Shape `p:style` refs (`fillRef`/`lnRef`/`effectRef`/`bgRef` index
   into the theme style matrices)
6. Direct shape properties (`spPr`, paragraph/run properties)

Colour values can be `srgbClr`, `sysClr`, `schemeClr` (resolved
through the master's `clrMap` aliasing), `prstClr`, `scrgbClr`,
`hslClr`, each optionally transformed (`a:alpha`, `tint`, `shade`,
`lumMod`/`lumOff`, `satMod`, `hueMod`, … — HSL-space math).
Placeholder types: `title`, `ctrTitle`, `subTitle`, `body`, `obj`,
`dt`, `ftr`, `sldNum`, `pic`, `clipArt`, etc., matched between
layout/slide by `idx`.

### 2.3 Legacy binary PPT

OLE compound files (`.ppt/.pps/.pot`) contain `TextCharsAtom`
(0x0FA0, UTF-16) / `TextBytesAtom` (0x0FA8, ANSI) records grouped by
`SlideContainer` records (0x03EE). Archive1 recovered text by
scanning for these headers in either byte order (first text = title,
deduped per slide) — layout/images/notes unavailable, order
imperfect. Visual rendering of binary PPT is out of scope for any
route except LibreOffice (which reads it natively).

## 3. Option A — LibreOffice converter (recommended near-term)

Convert the deck to PDF with headless LibreOffice at open/import,
then treat the result exactly like an imported PDF. This was the
architecture implemented here with office2pdf (§5); swapping the
converter engine is the only change.

### 3.1 Architecture

```
user opens/imports .pptx
  → detect presentation by content (ZIP entry ppt/presentation.xml)
  → convert bytes → PDF bytes        (LibreOffice process, §3.2)
  → open/import proceeds as the existing PDF pipeline:
      external open  → PDF engine on a cached temp PDF file
      library import → PDF blob + kind=pdf row, per-page FTS indexing
```

Why this works well in Hippocodex specifically:

- The PDF pipeline is the most mature part of the app: tiled
  rendering, zoom/rotation, thumbnails, per-page text extraction
  (PDFium XY-cut + lopdf fallback), OCR, annotations, reading
  positions, and PDF document tools all apply for free.
- Slides are fixed-size pages, so slide *N* ↔ PDF page *N* mapping
  is clean. Search hits can jump to the right slide; citations are
  per-page.
- Implementation surface is small: no renderer to maintain.

### 3.2 Invoking LibreOffice

```text
soffice --headless --norestore \
        --convert-to 'pdf:impress_pdf_Export:{...options...}' \
        --outdir <tmpdir> \
        -env:UserInstallation=file://<unique-profile-dir> \
        <input.pptx>
```

Details that matter:

- **Filter options** (JSON after the filter name in recent LO;
  older versions use `--convert-to pdf:"impress_pdf_Export:{...}"`
  variants — pin and test against the LO versions you support):
  - PDF version / PDF/A level (`SelectPdfVersion`, `PDFSecurity`…)
  - `UseTaggedPDF` for accessibility tagging
  - Hidden slides: LO's presentation PDF export has options for
    including hidden slides and notes pages — decide policy
    explicitly (PowerPoint export omits hidden slides; notes pages
    are a separate export mode). Document the choice; don't inherit
    a profile default accidentally.
- **Input must be a real file** (LO converts paths, not bytes): write
  the package to the temp dir first, read the PDF back, delete both.
- **Validate output**: exit codes are unreliable. Check the output
  file exists, starts with `%PDF-`, and parses (the app's lopdf
  page-count/`pdf_page_count` tools suffice); treat anything else as
  conversion failure with LO's stderr tail in the error message.

### 3.3 Process management (the hard part)

This, not the command line, is where the engineering lives:

- **Profile singleton lock.** One LO user profile = one process.
  Concurrent conversions collide ("another instance is running").
  Use a unique `-env:UserInstallation` per job, *or* serialize all
  conversions behind a mutex/semaphore. Unique profiles cost a few
  seconds of first-run profile creation each; serialization is
  simpler and adequate for a single-user desktop app.
- **Timeouts and process trees.** `std::process::Command::wait`
  has no timeout. Poll `try_wait`, and on expiry kill the whole
  process group (Unix: `setsid` + negative-pgid kill; Windows:
  job object). The real worker is the `soffice.bin` child —
  killing only the launcher orphans it. Corrupt or
  password-protected decks can hang headless LO forever; the
  timeout is not optional (suggest 120 s, scaled by input size).
- **Stale state.** Kill -9 mid-conversion leaves lock files
  (`.lock`, `~/.config/libreoffice/...`) and recovery data. Unique
  per-job profile dirs + `Drop`-guarded recursive cleanup contain
  this. `--norestore` prevents recovery dialogs wedging headless runs.
- **Concurrency cap** of 1–2 regardless of profile strategy.

### 3.4 Availability, detection, packaging

- End-user machines (especially Windows/macOS) usually **do not**
  have LibreOffice, and Windows installs often omit it from PATH.
  Detection must probe, in order: `PATH` (`soffice`, `libreoffice`),
  macOS app bundle (`/Applications/LibreOffice.app/Contents/MacOS/soffice`),
  Windows install dirs (`Program Files\LibreOffice\program\soffice.exe`,
  x86 variant), Linuxbrew/snap/flatpak locations. Feature-detect at
  runtime; if absent, the PPTX open/import paths error with an
  actionable message ("install LibreOffice or export the deck to PDF
  first") — do **not** silently fall back to a text-only view unless
  that is an explicit product decision.
- **Bundling LibreOffice is a packaging project, not a feature**:
  ~300 MB+, macOS nested-code signing/notarization of every bundled
  binary, Windows installer size, MPL-2.0 obligations, and owning
  LO updates forever. Only bundle if presentations become a headline
  feature and the size/signing budget is approved.
- **Determinism**: output varies with LO version and fonts installed
  on the host (Calibri typically substituted). Accept this, or pin
  fonts by shipping metric-compatible substitutes (Carlito for
  Calibri, Caladea for Cambria, Liberation family) in a font dir the
  LO profile is configured to use. Record the LO version in the
  conversion cache key (§3.6).

### 3.5 Fidelity notes (measured expectations)

From the prototype work behind this document (office2pdf spike,
LibreOffice cross-checks, archive1 audits):

- LibreOffice re-renders charts in its *own* chart engine: 3D
  surface charts become bars, negative stacked ranges are lost,
  chartex types (treemap, waterfall, funnel, box-whisker, sunburst)
  show LO's "unsupported chart type" placeholder, histogram bins are
  LO-computed. Common bar/line/pie decks are fine.
- SmartArt: released LO imports the replacement drawing
  (`ppt/diagrams/drawing1.xml`), not a re-layout — layouts it does
  compute itself are partial (rules/constraints incomplete). In
  practice the cache makes most decks look right.
- Table-style fills, Cameo/picture aspect handling, and decorative
  SVG placement occasionally differ from PowerPoint (sometimes
  office2pdf matched PowerPoint *better* than LO on the same deck).
- EMF/WMF metafiles render natively (a genuine LO advantage — no
  pure-Rust EMF renderer exists).
- Fonts: LO uses host fonts + substitution tables. PPTX-embedded
  fonts are generally ignored by LO import.

**LibreOffice is not ground truth** — it is a rival converter. Any
acceptance testing must compare against PowerPoint exports where
possible (§8), not against LO.

### 3.6 Identity, caching, vaults (convert-on-import bookkeeping)

Learned from the office2pdf implementation that preceded this
document; identical bookkeeping applies to the LO engine:

- **Stable identity**: register the library row under the
  *presentation's* content hash (SHA-256 of the `.pptx` bytes), with
  the blob file containing the converted PDF. Dedup ("already in
  library?") and vault blob encryption are keyed by that hash, so
  importing the same deck twice must not create duplicates — keying
  identity off the (non-deterministic, timestamp-bearing) PDF bytes
  would break dedup.
- **Registration**: `kind='pdf'`, `page_count` = converted pages,
  `original_name` = `<stem>.pdf` (so exports/renames behave), title
  from the deck filename or `docProps/core.xml`.
- **External opens**: convert to a cache file
  `<cache>/pptx-conversions/<pptx-hash>-<engineVersion>.pdf`
  (atomic temp+rename; bump the version suffix when the converter
  changes). Reuse if present. Open the cache file with the PDF
  engine, but present the deck's original title/path in the UI.
- **Vaults**: converted PDFs are sensitive plaintext. In vault
  workspaces put cache files in the session vault-temp dir (wiped
  on lock); the library blob itself goes through the normal
  vault-aware blob writer. The LO temp input/output files likewise
  belong in that wiped dir, permissioned `0600` on Unix.
- **Legacy rows**: documents imported by an earlier pptx-native
  build (`kind='pptx'`, blob = package) migrate in place on first
  open: convert blob bytes → overwrite blob → upsert row as PDF →
  clear stored page texts so the PDF indexer repopulates per-page.
  Conversion failure leaves the row untouched (retryable). Unopened
  legacy rows simply stay unindexed until opened.

### 3.7 Security analysis

Converting with LO reverses the tools crate's documented posture
("shells out to nothing — no LibreOffice", `docs/DOCTOOLS.md`).
Adopting this route requires explicitly amending that decision:

- **Attack surface**: a hostile `.pptx` is parsed by a large C++
  suite (OOXML filters, font parsers, EMF/WMF, chart engine) instead
  of Hippocodex's small guarded Rust parsers. LO's import filters
  are fuzzed (OSS-Fuzz) but historically CVE-prone. Mitigations:
  dedicated throwaway LO profile with macros disabled, no network
  namespace/profile config downloads, `--convert-to` only (no
  UNO scripting surface exposed), dedicated low-privilege temp dirs,
  hard timeouts, output size caps.
- **Preflight anyway**: apply the existing ZIP guard (entry count,
  declared sizes, ratio, encryption) to the input *before* invoking
  LO — it rejects zip bombs cheaply and keeps error messages sane.
  Note LO also imports legacy binary PPT and ODP/ODP-adjacent files;
  decide whether convert-on-open should accept those too (detection
  is by OLE magic + extension, §2.3) or stay PPTX-only.
- **Argv safety**: build the command from fixed strings + temp paths
  (no shell), so filenames can't inject options. Use `--` before
  the input path.

### 3.8 Integration map (current codebase)

Where the hooks live today (post-purge tree):

| Concern | Touch point |
|---|---|
| Kind | Re-add `DocumentKind::Pptx` in `crates/core/src/types.rs` (enum, `as_str`/`label`, `kind_for_path`, string parse) — or *don't*: detect by content and never materialise the kind (recommended: rows are `pdf`) |
| Detection | `app/desktop/src-tauri/src/formats.rs`: new `is_pptx_package(bytes)` central-directory scan for `ppt/presentation.xml` |
| Open (external) | `reader.rs::open_any_path_blocking` (startup/file-association) and `formats.rs::open_any_blocking` Zip branch (open command) → convert → PDF outcome |
| Import (single) | `library.rs::import_document` |
| Import (batch) | `library.rs::import_to_library` + `preview_one` (preview classifies as PDF by content, no conversion during preview) |
| Library open/migration | `library.rs::open_library_document` |
| Engine | `hippo_tools::pptx_to_pdf(bytes) -> Result<Vec<u8>, String>` in `crates/tools/src/convert.rs`, called from the Tauri layer (process spawning must **not** live in the pure tools crate — put the LO invocation in `app/desktop/src-tauri/src/tools.rs` or a sibling host module) |
| Frontend | File-picker filters (`app/desktop/src/lib/api.ts`), `SUPPORTED_EXTENSIONS` + PDF-path routing (`App.svelte`), `FileTypeIcon` if the kind is re-added |
| Indexing | Nothing: converted PDFs use the existing per-page indexer |

### 3.9 Effort estimate

Prototype (Linux, LO installed): ~½ day. Feature-detected,
timeout/profile/temp-hardened, cross-platform probing: 1–2 weeks
including tests. Bundled distribution: open-ended packaging work
(§3.4) — treat as a separate product decision.

## 4. Option B — Native presentation viewer

### 4.1 What archive1 proves existed

The archived Hippocodex (`~/Projects/hippocodex-archive1`) shipped a
Paperwren-derived visual stack (~4,900 lines of presentation-specific
TypeScript, MIT-noticed in `THIRD_PARTY_NOTICES.md`):

| Component | Size | Role |
|---|---|---|
| `app/src/lib/slides/parse.ts` | 1,801 lines | OOXML → positioned model: master→layout→slide inheritance, theme colours/fonts, EMU geometry, group matrices, preset/custom shapes, gradients/shadows, pictures+crop, tables, notes, hidden |
| `app/src/lib/slides/chart.ts` | 374 lines | ChartML cached values → chart model |
| `app/src/lib/slides/{bullets,bidi,numbering,picture,transform,xml}.ts` | ~190 lines | Bullet glyphs/numbering, RTL/bidi detection, crop/effects, matrices |
| `app/src/lib/pptx.ts` | 438 lines | Text-first projection: presentation-order slides, title/body placeholders, bullet cascade (paragraph→shape→layout→master), notes, hidden |
| `app/src/lib/presentation.ts` + `ppt.ts` | ~215 lines | Container dispatch (ZIP vs OLE) + legacy binary text recovery |
| `app/src/lib/safeZip.ts` | 302 lines | 3-stage ZIP guard (§4.5) |
| `app/src/components/slides/SlideCanvas.tsx` | 477 lines | Positioned HTML/SVG renderer |
| `app/src/components/slides/SlideChart.tsx` | 552 lines | SVG chart renderer |
| `app/src/components/slides/SlideShow.tsx` | 275 lines | Fullscreen show: hidden-skip, presenter view, laser pointer, touch/keyboard |
| `app/src/components/PresentationViewer.tsx` | 484 lines | Rail, zoom/fit, find-in-slides, Notes toggle, Drawn/Text modes with graceful fallback |

Known fidelity limits of that stack (do not rediscover these):

- Preset geometries: only ~9 hand-drawn (`ellipse`, `line`,
  connectors, `triangle`, `rtTriangle`, `diamond`, `rightArrow`,
  `chevron`, `homePlate`); everything else fell back to a rectangle.
- Charts: bounded type set drawn; others labelled placeholders.
- SmartArt: drawn from the saved drawing cache only.
- No animations (deliberate).

A Rust reimplementation should treat this stack as a *specification
and parsing reference*, not a ceiling: preset geometry (§4.3) and
charts (§4.4) are where fidelity beyond archive1 must be earned.

### 4.2 Architecture

```
package layer    guarded ZIP (central-directory preflight, §4.5);
                 rels graph resolution; part allowlist per consumer
theme layer      Palette: scheme colours + transforms, font scheme,
                 fmtScheme style matrices, clrMap aliasing
model layer      Slide { background, elements[], notes, hidden }
                 Element = Shape | Picture | Table | Chart | Placeholder
                 (port archive1's SlideElement model directly)
geometry layer   xfrm/group matrices; preset-geometry evaluator;
                 custGeom path builder
text layer       runs/paragraphs with full DrawingML styling;
                 layout via a shaping engine (§4.3)
render layer     ONE of: (a) SVG/DOM in the webview (archive1 route),
                 (b) rasterise slides with a 2D canvas (tiny-skia)
                 behind the existing image/PDF surfaces,
                 (c) vector PDF output (krilla) — i.e. a viewer that
                 also *is* a converter
viewer shell    rail, zoom/fit, find, notes, slide show (§4.6)
```

Recommendation within this option: **(a) SVG-in-webview for the
interactive viewer** (fastest to T2, reuses archive1 logic most
directly), with the model layer kept renderer-agnostic so (c) —
krilla vector output — can follow for print/PDF/export sharing the
same parser. Rust-vs-TS placement: archive1 parsed in TS inside the
webview (DOMParser + JSZip behind safeZip). In current Hippocodex
the backend owns document parsing (guarded Rust in
`hippo-document`); a Rust model builder serialised to the frontend
keeps the security posture (§4.5) and avoids DOMParser quirks, at
the cost of a larger serde surface. Either is viable; do not put
untrusted XML parsing in the webview without the safeZip preflight.

### 4.3 The hard parts, ranked

1. **Text layout.** DrawingML text is the fidelity frontier:
   9-level `lstStyle` cascade, bullet types
   (`buChar`/`buAutoNum` with `startAt`, `buNone`, `buBlip`),
   hanging indents, tab stops, `lnSpc`/`spcBef`/`spcAft`, run
   properties (size ×0.01 pt, b/i/u/strike, baseline %, caps,
   tracking, colour/highlight), fields (`slidenum`, datetime),
   `bodyPr` insets/anchor/columns/wrap, vertical text (`vert`,
   `eaVert`, `wordArtVert`), autofit (`normAutofit` fontScale
   iteration, `spAutofit`), script-aware typefaces
   (`a:latin/ea/cs`, theme `+mj-lt` etc.), and BiDi/RTL paragraph
   direction with complex-script shaping (Arabic joining, Indic
   reordering, ligatures/kerning).
   - Rust stack that can do this: `cosmic-text` (fontdb discovery,
     rustybuzz→harfrust shaping, BiDi, line breaking) — bullets/
     tabs/autofit/vertical still need custom paragraph machinery
     around it. Known gaps: no Arabic *fallback* shaper in
     rustybuzz/harfrust, no `avar2` variable-font interpolation.
   - TS stack (archive1 route): browser text layout does shaping/
     wrapping natively (the webview *is* a text engine), which is
     why archive1 could reach T2 quickly. Font availability is the
     host's, same caveat as LO.
2. **Preset geometries.** ~180 shapes defined by ECMA-376 adjustment
   formulas (`x`, `y`, `w`, `h`, `ss`, and `adj` values with formula
   strings: `val`, `*/`, `+-`, `min/max`, `avg`, `sqrt`, trig…).
   Requires a formula evaluator (~100 lines) plus a shape-definition
   dataset. Strategy: implement the top ~40 by corpus frequency
   (rect/roundRect/ellipse/arrows/chevrons/stars/flowchart basics),
   rectangle-fallback with correct text the rest — measure with the
   corpus harness (§8) rather than transcribing all 180 up front.
   `custGeom` is comparatively easy: `moveTo/lnTo/cubicBezTo/
   quadBezTo/arcTo/close` with `w`/`h` formula substitution into a
   path builder (`kurbo` on the Rust side).
3. **Charts.** Render from chartML *caches* (`numCache`/`strCache`
   — ignore embedded workbooks/formulas; caches are present in
   virtually all real decks): bar/column (clustered/stacked/percent,
   `gapWidth`/`overlap`), line/area (smooth), pie/doughnut
   (`holeSize`), scatter, radar first; axis scaling (min/max/major
   unit, crosses), gridlines, legend, titles, data labels, theme
   accent colours per series. Bubble/stock/3-D/surface → labelled
   data-table fallback. Budget ~1–1.5k lines.
4. **Effects.** Outer shadow (approximate: offset translucent copy
   of the painted shape; true blur needs rasterisation or PDF
   masks), inner shadow/glow/reflection (approximate or omit),
   gradients (linear angle/stops; radial; path fills with focus
   rect), pattern fills (tile approximation), alpha everywhere
   (fill/line/text → ExtGState-style opacity).
5. **Tables.** Grid spans, cell fills/borders/margins/anchor,
   text per cell. Full table-*style* semantics (the GUID style
   parts) are a long tail: implement banding/first-row for the
   common Office defaults, structure always.
6. **Pictures.** `blipFill` stretch vs tile, `srcRect` crop
   (incl. negative/extension crops), picture-frame geometry
   (ellipse/roundRect clips), opacity/filters. EMF/WMF media has
   no pure-Rust renderer — placeholder (LO route handles these).
7. **SmartArt.** Use the saved drawing cache (§4.4) — always.
8. **Connectors/groups.** Straight/bent/elbow connectors between
   connection sites; group `chOff/chExt` matrix composition
   (archive1 did group matrices; connectors were lines).

### 4.4 SmartArt shortcut (applies to every route)

PowerPoint always saves a fully laid-out drawing cache
(`ppt/diagrams/drawingN.xml`) beside the diagram data model,
intended for older renderers. Resolved via slide rels →
`dgm:dataModel` → `dataModelExt` rel → drawing part. Drawing those
cached shapes (they're ordinary DrawingML shapes) reproduces the
author's layout exactly. Re-implementing SmartArt layout algorithms
is out of scope — LibreOffice's own partial layout engine is
evidence of the cost. Cache missing → labelled placeholder box
(archive1) or node list (office2pdf).

### 4.5 Security model for a native parser

Archive1 borrowed Paperwren's three-stage `safeZip` discipline,
which current Hippocodex already implements natively for text
extraction (`crates/document/src/zipguard.rs`) — reuse its limits
and extend the allowlist per consumer (text needs slides only;
visual needs layouts/masters/theme/charts/diagrams/media):

1. Read the central directory *before* inflating anything: refuse
   ZIP64, multi-disk, excess entries, per-entry/total declared-size
   and ratio violations, unsupported compression, encrypted entries.
2. Inflate only allowlisted parts, each charged against a byte
   budget (entries never read cost nothing — media-heavy decks stay
   safe).
3. Verify decoded size equals declared size after inflation.

Plus: XML node/depth caps if building a DOM (`roxmltree`), pixel
caps on image decode, slide/block caps (archive1: 500 slides with a
user-visible truncation notice — always surface truncation, never
silent). Fuzz the package parser (`cargo-fuzz` on the zip/XML
entry points) before calling it done.

### 4.6 Viewer UX (from archive1, keep)

- Slide rail (number + title, match highlighting, hidden badge)
- Prev/next + arrow keys, slide counter, go-to
- Fit/zoom controls (0.25×–2.5×), resize-aware fit
- Find-in-slides: match count, Enter cycles, `<mark>` highlighting
  in both drawn and text modes
- Notes toggle (speaker notes per slide)
- Hidden slides shown in viewer (badged), skipped in slide show;
  truncation/hidden-count notices in a dismissible bar
- Drawn/Text mode toggle; visual-parse failure falls back to text
  (never a dead end)
- Slide show: Fullscreen API, keyboard/touch/wheel navigation,
  presenter view (current + next + notes + elapsed clock), laser
  pointer toggle — all local, no network

### 4.7 Integration map (current codebase)

| Concern | Touch point |
|---|---|
| Kind | Re-add `DocumentKind::Pptx` (`crates/core/src/types.rs`), storage `kind_of`, picker filters + `SUPPORTED_EXTENSIONS` (frontend), `FileTypeIcon` badge |
| Detection/open | `formats.rs::open_any_blocking` Zip branch → new `parse_pptx_model` in `hippo-document`; `reader.rs::open_any_path_blocking` routing (File outcome suffices — no engine involvement) |
| Viewer | New `components/PresentationView.svelte`, lazy-loaded like archive1's lazy viewers; archive1's `PresentationViewer.tsx` is the functional spec |
| Search/citations | Prefer per-slide chunks (one FTS row per slide with slide-number provenance) over the old single page-0 corpus — archive1's Rust ingest (`crates/ingest/src/office.rs`) kept per-slide pages for exactly this reason |
| Legacy PPT | Optional: port archive1 `ppt.ts` text-atom recovery behind the same viewer (text mode only) |

### 4.8 Effort estimate

Port archive1's parser+viewer (TS route): fidelity ceiling =
archive1 as-is; the work is adaptation to current scaffolding, not
research. Rust model builder + SVG frontend: MVP (text, shapes,
images, tables, masters) 4–6 weeks; practical parity (presets-top-80,
gradients/effects, common charts, bullets/autofit/RTL polish)
2–4 months single-dev. Full-corpus T3 is unbounded — chase corpus
failures (§8), not spec completeness.

## 5. Option C — office2pdf convert-first (tried, removed)

For completeness: support shipped here briefly used the pure-Rust
`office2pdf` crate (OOXML → IR → Typst → krilla PDF, Apache-2.0) for
both DOCX→PDF and PPTX→PDF tools, then a convert-on-open/import
flow (§3.6 bookkeeping was built for it). It worked — real decks
converted, warnings (font fallbacks, chart-as-data-table) surfaced
in the UI — but it was then purged along with all presentation
support at maintainer request. Known characteristics if revisited:

- Pros: library API (`convert_bytes`) fits the pure bytes→bytes
  tools contract; no processes/temp files; deterministic per
  version; font-subsetting, tagged PDF, PDF/A levels; extracts
  PPTX-embedded fonts; hidden slides omitted by default.
- Cons: pre-1.0 with frequent breaking releases; large dependency
  tree (Typst) inflating build times/binary size; bubble/stock
  charts fall back to data tables; cache-less SmartArt degrades to
  a node list; native build performs system-font discovery
  internally (audit needed vs the bytes-in/bytes-out contract);
  its own ZIP handling must be pre-guarded by Hippocodex's guard.
- Revisit criteria: pin the version, run the §8 harness against
  LO on your corpus, and only adopt if chart/SmartArt gaps are
  acceptable for your decks.

## 6. Comparison

| | A. LibreOffice converter | B. Native viewer | C. office2pdf convert-first |
|---|---|---|---|
| Output | PDF (existing pipeline) | Drawn slides (+ optional text mode) | PDF (existing pipeline) |
| Fidelity | T2–T3 typical; chart engine diverges; EMF strong; SmartArt via cache | T2 (archive1-proven); presets/charts bounded | T2 typical; bubble/stock→table; SmartArt via cache |
| Search/citations | Per-page (slide) ✓ | Per-slide if designed in ✓ | Per-page ✓ |
| Packaging | Absent on user machines; bundling huge | In-app, no deps beyond libraries | In-app; +Typst tree size/build time |
| Security posture | Shell-out to large C++ suite; amend `DOCTOOLS.md` decision | Small guarded Rust parser ✓ | Pure Rust ✓ (audit font discovery) |
| Determinism | Host/version dependent | Deterministic | Deterministic per pinned version |
| Performance | 3–15 s cold per conversion | Instant open; parse cost only | ~sub-second–seconds per deck |
| Effort to ship | ½ day prototype; 1–2 wks hardened | 4–6 wks MVP (port), months to parity | Days (dependency) + harness |
| Maintenance | External project (stable) | Ours forever | Upstream churn (pre-1.0) |
| Legacy `.ppt` | Native ✓ | Text recovery only | ✗ |

## 7. Decision guidance

- **Decks are a viewing use case** (lectures, reference slides) and
  most users are on desktop/LibreOffice-available platforms →
  **Option A**, feature-detected, §3 rules.
- **Decks are a core, offline-first use case** (every user, no
  converter assumption, slide show/presenter features wanted) →
  **Option B**, starting from the archive1 spec.
- **Fastest in-app PDF conversion with acceptable chart gaps** →
  re-spike **Option C** under §5 criteria.
- **Never** convert-and-discard the original: keep the presentation
  bytes (or at minimum its content-hash identity, §3.6) so the
  library copy remains addressable and re-convertible as engines
  improve.

## 8. Testing methodology (any route)

1. **Corpus**: archive1 fixtures survive at
   `~/Projects/hippocodex-archive1/app/fixtures/` (`sample.pptx`,
   `viewer-regressions/{charts,effects,rtl}.pptx`) — reuse them.
   Add generated matrix decks (each preset geom, gradient kind,
   table span/border case, chart type, RTL/Arabic text, vertical
   text, autofit overflow, hidden slide, notes) and a few
   real-world decks you're licensed to keep as fixtures.
2. **Ground truth**: PowerPoint PDF exports where available;
   LibreOffice (pinned version + pinned fonts) as secondary
   reference — never as the definition of correct (§3.5).
3. **Metrics per slide**: rasterise both PDFs at 150 dpi (PDFium via
   the existing engine), pixel-diff % with cluster analysis (thin
   rules need a small-cluster floor, not just a global %), plus
   hard checks: page count/size, extractable-text equality vs the
   native PPTX text layer, embedded-font presence, slide order.
   Suggested acceptance for "parity": ≥95% of corpus slides under
   2% differing pixels, zero missing-text slides.
4. **Corpus failures drive the roadmap** — fix clusters by
   frequency, not by spec completeness.
5. **Security tests**: zip-bomb/ratio/encrypted fixtures must be
   refused by the preflight before any parser/converter runs;
   fuzz entry points (§4.5).

## 9. Appendix: source material

- Archive1 visual stack: `~/Projects/hippocodex-archive1/app/src/lib/slides/`,
  `app/src/lib/pptx.ts`, `app/src/lib/presentation.ts`,
  `app/src/lib/ppt.ts`, `app/src/lib/safeZip.ts`,
  `app/src/components/slides/`, `app/src/components/PresentationViewer.tsx`;
  design rationale in its `REVIEW.md` ("PPTX handling comparison")
  and `THIRD_PARTY_NOTICES.md` (Paperwren attribution — carry the
  notices forward if code is adapted).
- Removed convert-first implementation (this repo's git history):
  `hippo_tools::pptx_to_pdf` guard + `store_converted_pptx`/
  `migrate_pptx_document` bookkeeping in `formats.rs` — §3.6
  describes the design generically.
- Current integration anchors: `crates/core/src/types.rs`
  (`DocumentKind`), `crates/document/src/zipguard.rs` (guard),
  `app/desktop/src-tauri/src/formats.rs` (sniff/parse routing),
  `app/desktop/src-tauri/src/library.rs` (import/preview/open),
  `app/desktop/src/components/DocumentView.svelte` (block viewer),
  `app/desktop/src/lib/api.ts` (picker filters).
