# Document tools

> **Status:** describes the eleven tools **as built** (Phase 3, `TODO.md`
> §3). §10 collects proposed additions and known fidelity limits.
> Companion docs: [LIBRARY.md](LIBRARY.md) (where inputs/outputs live),
> [ARCHITECTURE.md](ARCHITECTURE.md) (shell/threading).

## 1. Overview

Document tools are local, offline converters and PDF surgery operations,
presented in a dedicated **Tools workspace** (sidebar toggle above Trash,
in both expanded sidebar and collapsed rail; also reachable from the
Ctrl+K command palette's "Go to Tools" entry). The catalog has a search box
(substring over title/description/category) and three categories:
**PDF**, **Convert**, **Text**.

| # | Tool | Input → Output | Kind |
|---|---|---|---|
| 1 | Merge PDFs | many PDFs → 1 PDF | PDF surgery |
| 2 | Organize pages | 1 PDF → 1 PDF (reordered/trimmed/rotated) | PDF surgery |
| 3 | Split PDF | 1 PDF + ranges → many PDFs (folder) | PDF surgery |
| 4 | Rotate pages | 1 PDF, 90°/180°/270° → 1 PDF | PDF surgery |
| 5 | Compress PDF | 1 PDF → 1 PDF (lossless, or lossy image downscale by level) | PDF surgery |
| 6 | PDF → JPG | 1 PDF → 1 JPG per page (folder) | Rendered conversion |
| 7 | Images → PDF | many images → 1 PDF (1 image/page) | Conversion |
| 8 | Word → PDF | 1 `.docx` → 1 PDF | Conversion |
| 9 | Markdown → PDF | 1 `.md` → 1 PDF | Conversion |
| 10 | PDF → Text | 1 PDF → `.txt` | Extraction |
| 11 | PDF → Markdown | 1 PDF → `.md` (heuristic) | Extraction |
| 12 | PowerPoint → PDF | 1 `.pptx` → 1 PDF | Conversion (LibreOffice) |
| 13 | Excel → PDF | 1 `.xlsx` → 1 PDF | Conversion (LibreOffice) |
| 14 | Watermark PDF | 1 PDF + text → 1 stamped PDF | PDF surgery |
| 15 | Add page numbers | 1 PDF → 1 numbered PDF | PDF surgery |

Default output names (overridable in the save dialog): `merged.pdf`,
`images.pdf`, `<stem>-organized.pdf`, `<stem>-rotated.pdf`,
`<stem>-compressed.pdf`, `<stem>.pdf` (Word/Markdown), `<stem>.txt`,
`<stem>.md`; split writes `<stem>-part-<n>.pdf`, PDF→JPG writes
`<stem>-p<n>.jpg` (both 1-based) into the chosen folder.

## 2. Architecture: pure converters, guarded shell

The design rule (from `TODO.md` Phase 3) is a strict split:

```
ToolsView.svelte ── ToolSource ──► desktop tools.rs ──► hippo-tools (pure)
(library ids /      resolve+cap    bytes → bytes      lopdf / image / zip
 picked files)      guard dest     no paths, no IO)   + quick-xml / flate2
        │                │
        └── native save/folder dialogs ◄── destination guards (§3)
```

- **`crates/tools` (`hippo-tools`)** is pure byte-in/byte-out Rust: every
  public function takes `&[u8]`/`&[Vec<u8>]` plus parameters and returns
  new bytes or text. It reads no paths, writes no files, touches no
  network, and shells out to nothing — no LibreOffice, Ghostscript, qpdf
  or comrak processes (a deliberate deviation from the TODO sketch,
  §9). Dependencies: `lopdf 0.42`, `image` (png/jpeg/gif/webp/bmp),
  `zip` (deflate), `flate2`, `quick-xml`.
- **`app/desktop/src-tauri/src/tools.rs`** owns everything side-effectful:
  resolving sources, enforcing caps, guarding destinations, running the
  converter on a blocking thread, and writing outputs. PDF→JPG is the one
  tool that needs the PDFium renderer; it goes through the single worker
  (§6) rather than the webview.
- **`ToolsView.svelte`** owns selection and parameters only. Inputs cross
  IPC as `ToolSource`: `{kind:"library", id}` (content-hash id — no path,
  per LIBRARY.md §10) or `{kind:"file", path}` (a picker-approved path,
  used only to read bytes at run time). Commands return
  `ToolReport { outputs, message }`; results surface as toasts, errors as
  actionable strings (e.g. "range 4-9 is outside the document (1-3)").

### 2.1 Module map

| File | Contents |
|---|---|
| `crates/tools/src/lib.rs` | Limits (§4) + public re-exports |
| `crates/tools/src/pdf.rs` | lopdf surgery: copier, merge/split/organize/compress, text extraction, Markdown heuristics |
| `crates/tools/src/convert.rs` | Markdown subset parser, DOCX parser, images→PDF, PNG→JPEG |
| `crates/tools/src/layout.rs` | Shared PDF assembler (`build_pdf`) + paragraph layout (`paras_to_pdf`) |
| `app/desktop/src-tauri/src/tools.rs` | Source resolution, destination guards, 12 commands (11 tools + `tool_pdf_page_count`) |
| `app/desktop/src/components/ToolsView.svelte`, `styles/tools.css` | Catalog, input pickers, per-tool parameters, organize editor |
| `app/desktop/src/lib/api.ts` | `ToolSource`/`ToolReport` types + one wrapper per command |

## 3. Safety model

Sources are immutable and outputs can only land where the user explicitly
chose. Concretely, in `tools.rs`:

- **Sources are read-only.** Library inputs are read from their blob;
  picked files are canonicalized and read. Neither is ever written.
  Tools never add their output to the library by themselves (§10).
- **Destination guards (enforced in code, not just UI):**
  `guard_dest` canonicalizes the destination's parent and refuses (a) any
  path inside `<app-data>/workspaces/` — i.e. inside *any* workspace's
  library storage, including inactive workspaces — and (b) any destination
  equal to a source's guard path (blob path for library inputs, canonical
  picked path for files). `guard_dir` applies the same storage check to
  folder outputs (split/PDF→JPG), and those commands additionally
  re-check each generated filename against the source.
- **Native dialogs only.** File outputs go through the save dialog; split
  and PDF→JPG through a folder picker. Cancelling aborts before any work.
- **Encrypted PDFs are rejected** by every lopdf-based tool up front
  (`could not parse PDF` / "encrypted PDFs are not supported by document
  tools"). PDF→JPG opens with no password through the worker, so an
  encrypted source fails that open instead of prompting (§6) — unlock in
  the reader first if needed by decrypting/saving an unprotected copy
  outside the tools (§10 proposes first-class support).
- **Single-flight UI:** the run button disables while busy; each command
  runs on `spawn_blocking`, so the webview never blocks.

## 4. Limits (enforced at both layers)

Constants in `crates/tools/src/lib.rs`, mirrored by the desktop resolver:

| Limit | Value |
|---|---|
| Per input file | 128 MiB |
| Combined inputs per run | 200 MiB |
| Files per run (merge/images) | 64 |
| Pages in a document operation | 5,000 |
| Outputs per run (split ranges, JPG pages) | 500 |
| Per rendered JPEG | 32 MiB |

The desktop layer additionally counts total bytes across mixed
library+file sources before reading everything into memory. Violations
fail before conversion with a message naming the cap.

## 5. Tool-by-tool behavior

### 5.1 Merge PDFs (`merge_pdfs`)

Each input is parsed with lopdf; pages are copied into a fresh document by
an object copier that remaps references, descending into dictionaries,
arrays and stream dictionaries. The desktop merge command streams
inputs lazily (`merge_pdfs_streaming` over a lazy resolver): each
source is loaded, copied, and dropped before the next file is read,
so peak memory is output + one input instead of all inputs retained. Inheritable page attributes (`Resources`,
`MediaBox`, `CropBox`, `Rotate`) are materialized onto each copied page
because the new flat page tree has no ancestors to inherit from. Each
source gets a fresh copier, so resources shared *between* source PDFs are
duplicated once per source (correct, occasionally larger than a
deduplicating merge). Catalog-level features of the sources — outlines,
Info metadata, named destinations, AcroForm — are **not** carried over.
Order = selection order. Combined page count is capped (§4).

### 5.2 Organize pages (`organize_pdf`) + Rotate pages

Organize takes the kept pages as an explicit sequence of original 1-based
page numbers plus per-page clockwise quarter-turn deltas; duplicates,
out-of-range pages, and rotations referring to removed pages are rejected.
Rotation adds to the page's existing `/Rotate` (mod 360). The UI is a
page list: *Load pages* (via `tool_pdf_page_count`), then per-page
move up/down, rotate-cycle (↻), and remove — removed pages are simply
excluded from the output copy; the source is untouched. Loading also
renders thumbnails for the first 120 pages through the PDFium worker
(`tool_pdf_thumbnails`; the previously open document is restored
afterwards, like PDF→JPG) and rows can be drag-reordered as well as
button-reordered. **Rotate pages**
is the same engine with identity order and one delta for all pages
(90°/180°/270° select).

### 5.3 Split PDF (`split_pdf`)

The UI range spec (`1-3, 5, 7-9`) is parsed desktop-side (each range
validated, 1–500 ranges), then each range is built as its own document by
the same page-copier as merge. Outputs `<stem>-part-<n>.pdf` in the chosen
folder. Overlapping ranges are allowed (pages may repeat across parts).

### 5.4 Compress PDF (`compress_pdf` / `compress_pdf_options`)

Four levels: **Lossless** (lopdf `compress()` + `prune_objects()` only),
and three lossy image-aware levels — *High quality* (200 dpi, JPEG q82),
*Balanced* (150 dpi, q72), *Smallest* (120 dpi, q58) — which downscale
embedded raster images to the level DPI relative to each page box and
re-encode them as JPEG, keeping text/vectors untouched. Only
DCTDecode/FlateDecode 8-bit RGB/Gray images are recompressed; masked
(SMask), CMYK and exotic filters are skipped. A cumulative 120 MP
pixel budget is enforced from stream-dict dimensions **before**
decoding; admitted images run in bounded parallel chunks (≤4 threads,
~2× measured on 4×2400×1800). An optional **grayscale (scan
mode)** switch converts recompressed images to grayscale. Per-image,
a re-encode that is not smaller than the stored stream is skipped;
overall, if the result is not smaller than the input the original
bytes are kept. The run reports progress (`tool-progress`
events with a run id; pages for Lossless, admitted images for lossy)
and can be cancelled (`tool_cancel`); cancelling
writes nothing. The report says outcomes honestly (`Compressed X → Y
bytes (balanced)` vs `No smaller result … original kept`).

### 5.5 PDF → Text (`pdf_to_text`)

lopdf `extract_text` per page, trimmed, pages joined by a blank line. No
page markers, no OCR: scanned/image-only PDFs produce empty (or near-empty)
text — check extraction quality in the library (LIBRARY.md §8) before
expecting output.

### 5.6 PDF → Markdown (`pdf_to_markdown` / `text_to_markdown`)

Structure-first recovery from the content stream (lopdf operations):
glyphs are grouped into lines by position, headings are classified by
font-size ratio to the weighted body size, minority bold/italic/mono
spans keep inline markers, mono-dominant runs become fenced code,
bullets/numbered items keep list form, aligned cell gaps become
Markdown tables, two-column pages are ordered left-column then right
(gutter detection), and running headers/footers repeated across pages
plus standalone page numbers are stripped. Pages where structured
extraction yields far less text than the lopdf plain-text path (rotated
text, CID fonts) fall back per-page to the older line heuristic
(`text_to_markdown`: uppercase/Title-Case heading guesses over extracted
lines). Still a reading aid, not a faithful export — but columns,
tables and code now survive in the common cases. Scanned pages yield
nothing here (no OCR in tools; see `docs/OCR.md` for the indexed path).

### 5.7 Markdown → PDF (`markdown_to_pdf`)

A deliberate subset parser feeds the shared layout writer (§7):

- **Supported:** ATX headings `#`–`######` (rendered at levels 1–3 sizes),
  paragraphs, `-`/`*`/`+` and `1.` lists (indented; no bullet glyph is
  emitted), blockquotes (italic, indented), fenced code blocks (mono),
  `---`/`***`/`___` rules (rendered as vertical space).
- **Inline:** links keep their label, images keep alt text, emphasis/code
  markers (`**`, `__`, backtick, `~`, `*`) are stripped to plain text —
  note a literal `*` or `~` in prose is removed too.
- **Not supported:** tables (rows degrade to running text), HTML, footnotes,
  nested lists, images themselves, bold/italic runs.
- Input is decoded lossily as UTF-8.

### 5.8 Word → PDF (`docx_to_pdf`)

The `.docx` ZIP's `word/document.xml` is streamed with quick-xml:
paragraphs (`w:p`) collect `w:t` runs; `Title`/`Heading1–3` paragraph
styles become headings; `w:numPr` paragraphs become `• `-prefixed indented
items; tabs/breaks become spaces. Runs' bold/italic, tables, images,
headers/footers, footnotes and text boxes are not read — a document with
no extractable paragraph text is rejected ("the Word document contains no
text"). There is no LibreOffice dependency; fidelity limits are in §9.

#### LibreOffice conversions (PowerPoint/Excel → PDF, Word preferred path)

`tool_pptx_to_pdf` / `tool_xlsx_to_pdf` (and `tool_word_to_pdf` when
available) convert via a **feature-detected system LibreOffice** —
the one deliberate exception to the no-shell-out rule above, kept in
the host layer (`app/desktop/src-tauri/src/tools.rs`), never in the
pure `hippo-tools` crate. Detection probes `PATH`
(`soffice`/`libreoffice`) and known install locations (Linux
`/usr/bin`, macOS `/Applications/LibreOffice.app`, Windows
`%ProgramFiles%\LibreOffice`); the UI surfaces availability
(`libreoffice_available`) before the user runs a conversion.
Conversion runs serialized behind a lock with a unique
`-env:UserInstallation` profile and `HOME` per job in a wiped temp
dir, a size-scaled timeout (60–180 s single; batch scales with
bytes + file count) with process-group kill, and
output validation (PDF magic + page count via lopdf). Inputs pass a
ZIP preflight (entry/size/encryption) first. Batch import converts
all picked presentations in **one** LibreOffice process
(`libreoffice_convert_many`, results keyed by content hash and
consulted inside `import_to_library`) instead of paying the soffice
startup per deck; single-file tools/open paths still convert singly.
Bundle imports get the same treatment after the fact: still-native
presentation rows are batch-converted before the indexer scan.
DOCX falls back to the
§5.8 text writer when LibreOffice is absent or fails; PPTX/XLSX have
no fallback — the error says to install LibreOffice or export from
the original app. See `docs/PRESENTATION.md` §3 for the full design
history. Detection also reports the installed version
(`libreoffice_info` → path + `soffice --version`), shown in
Settings → Tools. Tool availability toggles
(`set_tool_availability`, mirrored from the Tools view card and
enforced in the commands themselves) can disable the
PowerPoint/Excel tools entirely and turn off the LibreOffice
preference for Word. The same engine backs the optional
**convert presentations to PDF on import** setting
(Settings → Tools, default on):
imported `.pptx` files are stored as converted PDFs under the
presentation's own content hash when LibreOffice is detected, and
natively otherwise — conversion failure always falls back to storing
the original. It is synced to the backend
(`set_convert_pptx_on_import`) because import paths are Rust-side. The presentation viewer's print stylesheet (all slides,
one per printed page) complements this for paper output.

### 5.9 Images → PDF (`images_to_pdf`)

One image per page, fitted (and centered) into a 500×700 pt box on a
Letter page. Formats are sniffed by magic bytes: JPEG, PNG, GIF, WebP,
BMP (not SVG/HEIC/TIFF).

- **JPEG** is embedded byte-for-byte as a `DCTDecode` image XObject —
  no re-encode, no quality loss (inputs are consumed, not cloned).
- **PNG/GIF/WebP/BMP** are decoded with the `image` crate (GIF: first
  frame), then by size/content: **large opaque images** (>2 MP, photos)
  are re-encoded as JPEG (q85, `DCTDecode`) — measured ~2× faster and
  ~10× smaller than raw-RGB Flate; **small or transparent images**
  keep the lossless path (`FlateDecode` at fast zlib level, alpha
  composited over white since RGB embedding has no alpha channel).
  Pixel dimensions are preserved; small images are scaled
  up to the box in placement (the XObject keeps native pixels, viewers
  interpolate). Landscape images sit on portrait Letter pages.
  Image streams are always emitted as proper indirect objects
  (`build_pdf` hoists nested streams), so outputs re-parse cleanly in
  lopdf-based tools (regression-tested). The desktop command streams
  inputs lazily (`images_to_pdf_streaming`) with per-image progress
  events and cancellation, like merge/compress.

### 5.10 PDF → JPG (`png_to_jpeg` + worker) — see §6.

### 5.11 Watermark (`watermark_pdf`) and page numbers (`add_page_numbers_pdf`)

Both append a content stream per page into a copy (lopdf; the shared
resource-merging in `pdf.rs` preserves inherited page resources):
watermark text is stamped centred/diagonal at clamped opacity with a
base-14 Helvetica-Bold font — Latin-1 only, since those fonts cannot
shape other scripts (the tool errors rather than substituting `?`).
Page numbers are stamped upright in display space (rotation-aware
matrix mapping), at a chosen bottom/top alignment, optionally with
the page total (`2 / 9`).

## 6. PDF → JPG rendering path

This is the only tool that needs PDFium, and PDFium handles may only be
owned by the single worker thread — so the webview-render step from the
original TODO sketch became a native worker round-trip instead:

1. The desktop resolves the source bytes and writes them to a temp file
   under the page-cache dir (`tool-input/input-<millis>.pdf`).
2. It submits an open (no password) to the worker, then renders each page
   as a **raw RGB raster** (`render_page_rgb` / worker `RenderRgb` job —
   no PNG encode/decode round-trip) at the requested scale
   (UI: 1×/1.5×/2×/3×; backend defaults 1.5×; round-up quarter-step
   scale quantization applies, and effective scale is capped by the
   render pixel budget so no dimension exceeds 8192 px). Renders are
   pipelined one page ahead: the next page is submitted before the
   current raster is JPEG-encoded.
3. Each raster is encoded to JPEG (RGB8, quality **88**, fixed)
   by `rgb_to_jpeg`, with per-page `tool-progress` events and
   cancellation between pages (already-written pages remain in the
   chosen folder on cancel/failure); >500 pages or a >32 MiB JPEG
   aborts with a message.
   Files are written incrementally as `<stem>-p<n>.jpg` — if page *k*
   fails, pages 1..*k*−1 already written stay on disk (no rollback).
4. The temp input is deleted and, best-effort, the previously open
   document is reopened (managed copy via its blob, external preview via
   its remembered source path) so the reader is undisturbed. Multi-page
   state such as exact scroll position is not guaranteed across the swap.

**Eligibility note:** library inputs are filtered by kind in the UI
(PDFs for PDF tools, images for Images→PDF, Markdown for Markdown→PDF).
Word→PDF accepts library rows with kind `word` (or a `.docx` original
name on older rows) or by picking a file; Word documents are also
readable in the viewer (see LIBRARY.md §4.4).

## 7. Shared layout writer (Markdown/Word → PDF, images → PDF)

`layout.rs` builds minimal valid PDFs without any font files:

- **Pages:** US Letter (612×792 pt), 56 pt margins, new page when the
  cursor passes the bottom margin.
- **Fonts:** standard Type1 base-14 — Helvetica, Helvetica-Bold,
  Helvetica-Oblique, Courier — registered as F1–F4 on every page, with
  `WinAnsiEncoding` declared. In practice `escape_pdf_text` keeps only
  printable ASCII (0x20–0x7E); every other character (accents, CJK,
  emoji — including the `•` DOCX bullet prefix, which renders as `?`)
  becomes `?`. This is the main known fidelity limit (§9).
- **Layout:** approximate char-width metrics (mono 0.60×, bold 0.54×,
  regular 0.52× of font size), word wrap with hard-splitting of overlong
  words, line height 1.45× size, heading sizes 24/19/15.5 pt, body 11 pt,
  code 9.5 pt. No hyphenation, justification, kerning or real font metrics.
- `build_pdf` assembles content streams, fonts, per-page resources
  (image XObjects must be indirect objects — §5.9) and the catalog/pages
  tree; outputs open correctly in the app's own reader and standard tools.

## 8. UI behavior (ToolsView)

- **Catalog:** searchable, grouped PDF / Convert / Text; selecting a tool
  swaps the panel (tool-specific state — organize order/rotations — resets,
  but *selections persist* across tools within the session).
- **Inputs:** a library list filtered to the tool's eligible kinds
  (click to select; multi tools append in click order, single tools
  replace and clear external picks), plus *Choose files…* (multi picker;
  external picks append for multi tools, replace for single tools, shown
  as removable chips). Run order for multi tools is: library picks (click
  order) followed by external picks (picker order) — interleaving between
  the two groups is not preserved.
- **Per-tool parameters:** split range spec (default `1-3, 5`), rotate
  angle, JPG scale, and the organize page editor (§5.2).
- **Run:** opens the save/folder dialog *before* converting; cancelling
  is a no-op. Success/failure arrives as a toast from the command's
  `ToolReport`/error string; the safety note under the button states the
  destination guarantees (§3).

## 9. Known limitations (v1)

- **Layout-engine fidelity:** Word/Markdown→PDF is plain-text layout with
  approximate metrics and ASCII-only glyphs (`?` substitution) — no
  embedded fonts, no Unicode shaping, no tables/images/runs styling.
- **PDF surgery drops document-level features:** merge/split/organize
  rebuild a fresh catalog; outlines, Info metadata, forms, JavaScript and
  attachments in sources do not carry over. Page content, resources and
  annotations reachable from pages are copied.
- **Compress levels skip image types** they cannot safely decode
  (masked, CMYK, CCITT/JBIG2/JPX) and images past the pixel budget
  (§5.4); gains on already-optimized files are accordingly limited.
- **Text extraction is lopdf-only in tools** (the viewer's PDFium path
  is separate): complex encodings and CID fonts without usable maps
  fall back to the plain-text heuristic or extract poorly; no OCR in
  tools (scanned PDFs yield empty text; JPGs still render).
- **Organize thumbnails cover the first 120 pages** (worker-rendered);
  longer documents still reorder numerically beyond that, and merge
  duplicates shared resources per source (§5.1).
- **Progress/cancellation exists only for compression** (§5.4); other
  long conversions are single busy-state with no progress. Batch/
  watch-folder operation and "add output to library" don't exist yet.
- **PDF→JPG side effects:** temp file in the cache dir during the run,
  previously open document reopened afterwards (§6), partial outputs on
  mid-run failure.
- **Encrypted PDFs** are rejected (lopdf tools) or fail to open (JPG).

## 10. Proposed features (not yet implemented)

- **Preserve document-level features** in surgery where feasible (Info
  dictionary, outlines) and a *metadata editor* tool (title/author/subject
  written into the PDF Info dict) — pure lopdf, no new dependencies.
  (Shipped since this list was written: thumbnail organize with drag
  reorder, duplicate-page support is still pending; image-aware
  compression levels, watermark and page-number stamps — §5.2/§5.4/§5.11.)
- **PDF→PNG** alongside JPG (choice of format + JPEG quality), and
  page-range selection for JPG export (today: all pages, ≤500).
- **Richer layout engine:** embedded subset fonts / proper Unicode
  (e.g. a fontdue-free shaping path or embedded DejaVu-class TTF subset),
  A4 page size option, DOCX tables and run bold/italic, Markdown tables
  as ruled text — all still inside `layout.rs`'s no-shell-out constraint.
- **Password-aware tools:** accept the reader's already-unlocked document
  (open by library id with the session password) or a tools-local password
  prompt, decrypting in memory via lopdf/pdfium instead of rejecting.
- **"Add output to library"** checkbox after a successful run (native
  dialog still governs the file; the copy-in would reuse LIBRARY.md §4
  ingestion) and **batch mode** (folder in → folder out with the same
  destination guards), plus progress + cancellation plumbing matching the
  library `jobs` pattern (LIBRARY.md §8).
- **Notes → PDF by id** (Phase 4): the thin notes slice has landed
  (notes are versioned records, not library documents), but Markdown→PDF
  still takes picked/library `.md` *documents* only — a note-id source
  resolved natively would need a tools input kind for notes (TODO §3.2,
  still open).
- Print-to-PDF and `.docx` *export* (PDF→Word) remain out of scope unless
  a pure-Rust writer meeting the caps/no-shell-out rules appears; OCR is
  gated with Phase 6 and would arrive as a separate, opt-in engine, not
  inside these tools.

## 11. Testing

`cargo test -p hippo-tools` (5 tests): synthetic lopdf PDFs exercise
merge/split/organize round-trips (page counts and per-page text assertions,
including that organized output contains exactly the kept pages),
compression, the Markdown subset parser (headings, inline stripping, code
fences) and Markdown→PDF producing `%PDF-` bytes. Desktop-layer guards,
caps and the PDF→JPG worker path are covered by code inspection and live
smoke rather than unit tests; the full workspace suite is 96 passed +
1 ignored (FTS perf spike) and includes the storage/bundle tests these
tools depend on for library inputs.

---

*Implementation anchors:* `crates/tools/src/{lib,pdf,convert,layout}.rs`;
`app/desktop/src-tauri/src/tools.rs`; `app/desktop/src/components/ToolsView.svelte`;
types/wrappers in `app/desktop/src/lib/api.ts`.
