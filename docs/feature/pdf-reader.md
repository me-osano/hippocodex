# PDF reader

Render-quality PDF reading with a real text layer: selection,
copy, search highlights, and marks that hug the glyphs you picked.

## Rendering & zoom

Pages render via PDFium at quarter-step quantized scales
(≤ 8×, pixel-budget capped) with a low-res preview swapped for the
sharp render — crisp at every settled zoom (full-range
fit-width/fit-page/custom presets, Ctrl/⌘ +/−/0). Two-page spread,
rotation, page thumbnails, outline, and bookmarks (Ctrl+D) are in
the toolbar/panes. **Focus mode** (Ctrl+Shift+F or the toolbar
button) hides all chrome; Esc exits, as does navigating away.

## Text selection & copy

Selection follows the page layout: multi-column pages select and
copy **column by column** (the extractor reconstructs reading order
geometrically — XY-cut over glyph boxes), and copied text breaks
lines correctly. Rotated and cropped pages are handled in display
space. Selection is drawn in light blue, readable on white pages.

## Highlights & marks

- **Select text** → floating bar: Highlight / Underline / Strikeout /
  Copy. Marks are captured from the selection’s own rects (per line,
  column-split) and grouped as one entry in the Marks pane.
- **Toolbar tools** (Highlight/Underline/Strikeout) drag a rectangle
  anywhere on the page (non-text areas included) with an optional
  note.
- Marks persist per document in the library database (never written
  into the PDF), default highlight colour light blue. The Marks pane
  lists yours grouped, plus annotations **embedded in the file** by
  other tools under “In this file” (read-only; rendered by the
  engine, click to jump).

## Tabs & split view

Every opened document gets a titlebar tab (note tabs work too);
switching tabs restores page/zoom. Tab labels always show the current
name: documents use their library display name (renamed title, else
the original filename — updates live when renamed), notes use their
current title (updates when the heading changes and saves; notes
opened from search results also get a tab), and section tabs carry
their section name (Home). **Split view** pairs two panes
50/50 and shows as **one merged tab** (`A | B`):

- “Open in split view” (row menus/recents): with no document open,
  the item opens as first half and the second half shows a picker
  (searchable document + note list); with a document open, the item
  fills the second half.
- The second half can be a **note** (embedded editor pane).
- **Drag a tab onto another** (dwell ~650 ms or drop) → prompt to
  join them as a split pair; dropping on the merged tab replaces
  its other half. Its × closes the other half only.
- One PDF at a time (single-document PDFium worker): PDF+PDF splits
  are refused with a toast.

## Where things live

`PdfReader.svelte`, `Viewer.svelte`/`PageView.svelte` (virtualized
pages, text layer, selection bar), `crates/document` (PDFium engine,
layout reconstruction in `pdf.rs`), annotation storage in
`crates/storage/src/annotations.rs`.
