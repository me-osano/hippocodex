# Changelog

All notable changes to Hippocodex are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/)
(pre-1.0 policy in `docs/RELEASING.md`). Dates are release dates.

This file is the source of truth for release notes: when publishing a
GitHub release for a `vX.Y.Z` tag, copy that version's section below
into the release description.

## [0.4.0] - 2026-12-26

### Added

- **Notes split view**: two notes can now sit side by side — from a
  note's row menu, the editor toolbar's ⋯ menu (“Open in split
  view”), by dragging note tabs together, or the split picker; a
  note can also split beside a document.
- **Table options for multi-cell selections**: selecting cells opens
  the table options menu instead of the floating formatting bar,
  with text formatting (bold/italic/strikethrough/underline/code)
  applied across every selected cell.
- **Table alignment icon toggles**: vertical and horizontal cell
  alignment are icon toggles in the table options menu, highlighting
  the selected cells' current values.
- **Post-update changelog wizard**: the first launch after an update
  walks through what changed, one page per skipped release.
- **Storage settings**: Settings → App gains a Storage group with
  accurate on-device totals (databases, library files, attachments,
  page cache) and a per-workspace breakdown; the search-index rebuild
  and library-storage verification moved here from About. The About
  tab is redesigned around the brand banner with structured info rows
  and a “What's new” shortcut.
- **Adjustable editor bottom padding**: trailing space below the last
  line in the notes editor is now a setting (default 72px);
  typewriter mode's trailing space totals exactly 50vh including it.
- **OCR quality controls (engine)**: minimum word-confidence filtering
  and configurable contrast-stretch percentiles for scanned pages,
  plus projection-profile deskew estimation/rotation helpers.
- **PDF engine**: Hayro dual-engine groundwork (tiles, text geometry)
  wired into the desktop worker behind the hybrid engine selector.

### Changed

- **Math popup**: added sin/cos/tan function snippets and ≥ beside ≤,
  removed the Insert/Cancel footer (Enter/Esc and click-away still
  apply), snippet hints now use the standard app tooltip, the preview
  only appears once LaTeX is typed, and the Pi snippet is gone
  (Binomial now sits beside Matrix).
- **List and table line spacing**: lists and tables now sit 0.2
  tighter than the (renamed) body line spacing setting, derived
  automatically from it.
- **OCR language label**: Settings → Reading now displays
  “English (en-US)” instead of the internal `eng` code (preserved
  for Tesseract compatibility).
- **Search highlighting**: PDF find results now highlight matched
  text like library search, the active hit stays in view while
  stepping (repeated Enter advances), and note-list previews use
  themed match highlighting.
- **Documentation layout**: root markdown documents moved into
  `docs/` (README, CHANGELOG, and the release flow stay put);
  the welcome note import follows.

### Fixed

- **Table reopen**: the paragraph after a table is no longer absorbed
  into the table as an extra row on save/reopen.
- **Typewriter mode**: caret centring (“jumping”) now only happens
  while editing the last line; normal mode gains slightly more
  bottom padding.
- **New note button**: its themed solid background (white in dark
  themes, black in light themes) applies again in the notes list
  header.
- **Document tabs setting**: opening views (sections, notes) no
  longer forces the tab strip on when “Show document tabs” is
  disabled; only explicit new-tab/split actions reveal it.
- **Library checkboxes**: ghost selection checkboxes no longer
  linger on list entries after bulk actions complete.

## [0.3.6] - 2026-12-23

### Added

- **Rich table cell persistence**: lists, tasks, quotes, headings, code, and
  multi-block cell content now survive save/reopen (stored in a
  `hippocodex:cells=` payload above the table, with a readable GFM fallback).
- **Table cell alignment**: Table options now include vertical alignment
  (top/middle/bottom) and horizontal alignment (start/center/end) for the
  selected cells, persisted with the note.
- **Compact note version labels**: revisions display as cycling
  `001aaa` … `999zzz` labels in Version History and Note Properties, while
  the raw revision remains the storage/concurrency token.
- **Component organization**: frontend components are grouped into
  `shell/`, `library/`, `notes/`, `reader/`, `tools/`, `dialogs/`, and
  `shared/` folders (mechanical refactor, no behavior change).

### Fixed

- **Document tabs setting**: disabling “Show document tabs” now hides the
  strip immediately by clearing the session-only override; the persisted
  setting is authoritative again.
- **Typewriter mode parity**: clicking below content appends/reuses the
  trailing empty paragraph just like normal mode, toggling no longer jumps,
  and a single scroll owner centers the caret without competing scrolls.
- **Native webview pinch zoom**: Linux tray handling now uses the dedicated
  mono-mark tray icon and the KSNI StatusNotifier backend instead of the
  deprecated libappindicator path.

### Changed

- **Notes math is inline-only**: the separate “Math block” display
  node is gone — there is one inline math node in the text flow.
  Existing `$$…$$` display equations migrate to it on load and
  re-save as `$…$`. Editing is unified: double-click (or Enter on a
  selected equation) opens an in-place editor with live preview, a
  snippet palette, and an unsupported-command hint; the `/math` and
  Insert → Math popup gained the same preview/snippets, Cancel /
  Insert buttons, viewport clamping, and click-away commit. The
  offline renderer now handles common function names (`\sin`, `\log`,
  …), accents (`\hat`, `\vec`, …), `\binom`, font commands
  (`\mathbb`, `\mathbf`, …), `\left\langle`-style delimiters, root
  indices as math, and simple matrix/cases environments; dollar
  amounts such as “$5 and $10” are no longer mistaken for math.

## [0.3.5] - 2026-12-23

### Added

- **High-resolution PDF tiles**: deep-zoom rendering now draws exact-scale
  tiles over the capped full-page image, with dedicated memory/disk caches.
- **Document-only pinch zoom**: trackpad/Ctrl-wheel gestures inside the PDF
  reader preview smoothly and commit the document zoom, while native
  whole-window zoom is reset automatically.
- **Command palette previews**: grouped hit badges, richer result metadata,
  scope tabs, recent searches, recency-grouped recents, and a plain-text
  preview windowed to ±20 lines around the active match with cycling.
- **Floating notes table of contents**: right-edge outline button/panel with
  active-heading tracking and one-click jumps, configurable in Settings.
- **Advanced note filters**: inline collection, updated-date range, and
  multi-tag filters below note search.
- **Converter performance and progress**: faster PDF/image conversion paths,
  batching, and cancellation/progress feedback in Tools.

- **Notes toolbar font family toggle**: switch the editor font
  (System, Sans, Inter, Geist, Manrope, Google Sans, Serif,
  Handwriting, Mono) from the toolbar, between Text style and
  Font size; the style/size menus no longer show hover tooltips.
  Note body text now defaults to a slightly heavier weight (500).
- **Geist and Manrope fonts**: bundled as latin-subset variable
  woff2 (Geist 100–900 + italic, Manrope 200–800), selectable as
  the interface font (Settings → Appearance) and as note editor
  fonts. Geist is the brand sans recommended for the Hippocodex
  identity.
- **“Hippocodex” theme (Obsidian Plum)**: the brand palette as a
  seventh appearance theme — `#1B102B` main background, `#241638`
  sidebar/titlebar, `#302044` cards, `#6A3FB0` primary buttons,
  `#A98CFF` active selections and focus, `#F5F0FF`/`#B9A9D0` text.
  A restrained teal (`#62C7B7`) is reserved for search matches and
  successful indexing/document-processing status, keeping the
  reading surfaces distraction-free. Primary buttons now fill from
  a `--brand` token (falling back to `--accent` in other themes) so
  buttons and selections can carry different brand violets.

### Fixed

- **Table column resizes persist**: drag-resized column widths are
  saved with the note (as a `hippocodex:cols=` comment above the
  table, restored onto cells on load) instead of being dropped by
  GFM serialization, so reopening a note shows the resized table.
- **Library details: Origin for notes**: note-backed documents now
  show an Origin row (“Created in Hippocodex Notes” / “Imported”)
  instead of the synthesized `Untitled.md` original name; plain
  imported files keep theirs. Backed by a new derived `origin`
  field on library documents (surrogate entries vs imports).
- **Note rename → Library sync**: saving a note now notifies the
  shell (`onNotesChanged`), so Library rows pick up the new
  derived title immediately instead of staying stale until an
  unrelated refresh. Table column-separator hover no longer pops
  scrollbars in and rewraps cell text (see title-section styling
  in the notes editor).

### Changed

- **Brand identity**: assets moved from `assets/logo/` to
  `assets/brand/` — app-icon tile (source for the regenerated
  Tauri/tray icon set), mono mark (titlebar + favicon), and the
  wordmark lockup with the “Read · Search · Explore” tagline
  (Settings → About banner, README/docs). Removed assets were
  only referenced by the titlebar import and docs, now repointed.

## [0.3.0] - 2026-12-19

### Added

- **Notes editing fixes**: Enter on an empty heading turns it into a
  paragraph; Enter on an empty blockquote, list, or task item exits
  that block (nested lists step out one level per Enter); Enter inside
  a task item starts a new unchecked task; Enter on a code block's
  trailing empty line exits to a following paragraph.
- **Reliable note deep links**: focus commands are consumed once per
  mount (nonce-guarded), so opening a note from the Library no longer
  traps the note list on that note, and overlapping note loads can no
  longer resurrect a superseded selection.
- **Checklist behavior**: checkboxes stay synced with the document (no
  more tick/strikethrough 3-state desync) and toggle with keyboard or
  Space; checked items render struck-through and dimmed without
  writing `~~` into the Markdown.
- **Responsive notes toolbar**: the toolbar stays on one line and
  progressively hides lower-value controls at narrow pane widths
  (reading width, font size, style/lists, highlight/redo, color,
  history), with aligned toolbar controls.
- **Built-in avatars**: eight preset avatars (Star, Heart, Leaf, Sun,
  Moon, Wave, Mountain, Book), rasterized to PNG and stored through
  the same avatar pipeline as uploaded pictures.
- **Library rename**: rename documents from the row menu or F2 via a
  dialog (replacing the inline detail-panel field). Note-backed
  entries (standalone notes and Markdown twins) are excluded so the
  linked note remains authoritative. The detail pane is hidden at
  ≤900px instead of overlaying the list.
- **Tab settings**: Appearance → Tabs container/border choices now
  drive the titlebar tab strip.

### Changed

- **Notes settings**: autosave delay is configurable (100–10000 ms,
  default 1000), and a unified line-spacing setting also applies
  inside tables; the separate table line-spacing option was removed.
  The default line spacing is 1.5 (existing stored values are kept).
- **Matte lavish**: elevated surface brightened from near-black to
  `#16171b` for better panel separation.
- **Interface text scale**: the control is right-aligned in its row.

### Fixed

- Note list no longer snaps back to a deep-linked note after every
  selection; rapid switches can't be overwritten by stale responses.
- Checklist toggling no longer cycles through an
  unchecked/unchecked/checked desync, and keyboard activation works.
- Library content titles no longer use trashed notes (they can no
  longer mark a Markdown document as having a linked note or supply
  its title).
- Table column resize handles are clearly visible on hover/drag.

## [0.2.4] - 2026-12-17

### Added

- **Table options menu**: right-clicking a table in a note opens its
  options menu at the cursor (position measured and clamped
  on-screen), with plus/minus/trash item icons, a danger-tinted
  hover, and the first column's left border visible under
  `border-collapse: collapse`.

### Fixed

- **Note navigation and cross-view sync**: clicking a note in the
  list with unsaved changes now goes through the shell's
  unsaved-changes dialog (the internal dialog could appear dead, so
  the click seemed to do nothing). Notes created, trashed, deleted,
  or retagged in one view now refresh everywhere — Library
  trashed-notes/search state and peer Notes panes stay accurate,
  and a note trashed or deleted in another view closes its editor
  instead of lingering as a zombie whose saves can only fail.

## [0.2.5] - 2026-12-17

### Added

- **Convention-aware Library titles**: notes linked to library documents
  by the `note:<uuid>` convention now display their actual title in
  the Library row instead of falling back to "Untitled".
- **Hash/size/blob drift healing**: startup sweep (`resync_note_entry_hashes`)
  and workspace-switch materialization compare `sha256_hex(note.body)` against
  the stored `content_hash`; on drift, the blob and document row are rewritten.
- **Notes navigation from Library**: opening a note from the Library list
  now correctly selects that note; clicking other notes in the list
  navigates smoothly without phantom dialogs or zombie focus.
- **Duplicate-twin dedupe**: `dedupe_convention_twins()` sweep removes stale
  twin notes minted before convention adoption existed, keeping the newer
  note and adopting it as the entry's link.
- **Frontend refactor**: note system modules extracted into dedicated files
  (`notesTable.ts`, `notesCommands.ts`, `notesNodeViews.ts`, `notesSlash.ts`,
  `markdownHtml.ts`, `NotesListPane.svelte`); `ensure_document_note_id` fast-path
  avoids re-reading the blob on every open; `pendingNoteClose` latest-wins
  and `pendingNoteFocus` cleared on cancel for reliable navigation guard.

### Fixed

- Table cell padding symmetry: first/last-child margins zeroed so text doesn't
  have asymmetric top/bottom space inside table cells.
- Table corner radius defaults to 4px via `var(--note-table-radius, 4px)`.

## [0.2.3] - 2026-12-16

### Changed

- **Light theme**: Whitish is renamed to Light (stylesheet block and
  stored id `whitish` → `light`; the previous Light palette is
  removed). Stored Whitish preferences migrate automatically.
- **Matte lavish theme**: AMOLED black is renamed to Matte lavish
  (id `amoled` → `matte-lavish`, matte true black with a lavish
  violet highlight); the separate deep-purple Matte lavish palette
  is removed. Stored AMOLED preferences migrate automatically.
- **Settings sidebar**: the settings navigation now follows the main
  window sidebar palette (`--sidebar-bg`) — darker than the settings
  content panel in every theme.

### Added

- **Structured PDF → Markdown**: the tools converter now rebuilds
  lines from content-stream geometry — size-ratio headings, inline
  styles, mono code blocks, detected tables, two-column ordering, and
  running header/footer stripping — with the previous line heuristic
  as a per-page fallback.
- **Compress levels**: lossy image-aware compression (200/150/120 dpi
  at bounded JPEG quality, optional grayscale scan mode) beside the
  lossless mode, with per-page progress events and cancellation; a
  result that is not smaller keeps the original bytes.
- **Watermark and page-number tools**: stamp text on every page
  (diagonal optional, Latin-1) or rotation-aware page numbers.
- **Thumbnail organize editor**: page thumbnails (first 120 pages)
  with drag-to-reorder alongside the existing move/rotate/remove
  controls.
- **Freehand drawing marks**: draw on a PDF page with the new Draw
  tool; strokes persist (schema v13) and export as live Ink
  annotations or flattened paths.
- **Search facets**: kind/collection/tag counts over the current text
  matches in the Library, with one-click filters.
- **Image OCR indexing**: standalone image documents are OCR'd in the
  background (OCR builds with tessdata) into searchable page-0 rows.
- **Storage verification**: Settings → About → Library storage →
  Verify re-hashes every blob against its document id and reports
  missing/corrupt/orphaned files plus database/blob/cache usage.

### Performance

- **Images → PDF output fixed and faster**: image streams are now
  proper indirect objects (previously inline in the page dictionary —
  lopdf-based tools dropped the page on re-parse, and compress could
  prune the file to an empty PDF). Large opaque PNG/GIF/WebP/BMP
  images re-encode as JPEG instead of raw-RGB Flate (~2× faster,
  ~10× smaller measured).
- **PDF → Markdown**: single PDF parse (fallback texts come from the
  already-loaded document), no whole-document span clones, and
  table detection no longer clones the remaining lines per row.
- **Compress**: pixel budget enforced before decoding, owned-image
  encode path without extra RGB copies, and parallel chunked
  decode/resize/encode (≤4 threads).
- **PDF → JPG**: raw-RGB worker renders (no PNG encode/decode
  round-trip), pipelined one page ahead.
- **Merge**: sources are loaded, copied, and dropped one at a time
  (bounded peak memory); the object copier moves cloned objects
  instead of cloning stream bytes twice. Split bounds total copied
  pages across overlapping ranges.
- **Organize**: library page counts come from the stored row instead
  of parsing the whole PDF. Layout assembly shares one default
  resources object across pages.
- **Batch presentation import**: picked `.pptx` files convert through
  a single LibreOffice process (`libreoffice_convert_many`) instead
  of one soffice startup per deck; per-file failures don't abort the
  batch. Bundle imports batch-convert still-native presentations the
  same way. Merge and Images → PDF read inputs lazily one at a time;
  Images → PDF and PDF → JPG gained per-item progress and
  cancellation. Watermark/page-number stamping reuses one merged
  resources object for pages that share source resources.

## [0.2.2] - 2026-12-16

### Changed

- **Brand icon**: `assets/logo/hippocodex-icon.svg` is now the single
  logo used across Hippocodex. The tray icon, app/window icon set
  (regenerated PNG/ICO/ICNS — the ICNS is now a proper multi-size
  container), and the favicon all use it instead of the cream-tiled
  `hippocodex-mark.svg` composition, which is removed. The titlebar
  already used it.

### Added

- **Pure black theme**: a neutral true-black palette (pure #000
  surfaces, monochrome white highlight) alongside AMOLED black's
  violet-tinted variant; selectable in Settings → Appearance and
  included in the theme cycle, with pre-paint support.
- **Notes trash**: the note-list ⋮ menu now offers "Move to trash"
  instead of permanent delete. Trashed notes (schema v12
  `deleted_at_unix`) leave search and the notes list but keep their
  body, versions and attachments; they appear in the Trash view's
  notes section with Restore / Delete forever, and Empty trash purges
  them too.

### Fixed

- **Magnification pill**: removed the dropdown chevron beside the
  percentage in the shared `[- | % | +]` pill (PDF, image, and
  presentation viewers); the centre section still opens the
  fit/preset menu.

## [0.2.1] - 2026-12-16

Patch release fixing the v0.2.0 CI/release pipeline. No user-facing
feature changes.

### Fixed

- **Release (AppImage) build with `--features ocr`** failed with
  `cannot find function resolve_tessdata_dir_in`: the modular split
  had dropped its re-export from `lib.rs` (invisible in
  default-feature builds where the call site is cfg'd out). Added
  the cfg-gated re-export.
- **Fuzz CI job**: `cargo fuzz build` failed with “no such command:
  `fuzz`” — the prebuilt cargo-fuzz install didn't land on PATH.
  The job now uses install-action v2 with an explicit tool input
  plus a verify-or-source-install fallback (audit job hardened the
  same way).
- **Formatting**: `cargo fmt` over the workspace so
  `cargo fmt --check` passes (presentation/Tools code from the
  v0.2.0 round).

## [0.2.0] - 2026-12-16

The presentation round: a native drawn-slide viewer with per-slide
search, LibreOffice-backed PDF conversion in Tools (and optionally
on import), a shared magnification pill across every viewer, and a
math/blockquote polish pass in notes.

### Added

- **Native PowerPoint viewer**: `.pptx` files open as drawn slides
  (masters/layouts/theme inheritance, shapes with gradients and
  shadows, styled text with bullets and autofit, pictures with
  crop, tables, charts from caches, SmartArt from its saved drawing,
  speaker notes, hidden slides) in a continuous-scroll view with a
  thumbnail pages rail (auto-scrolling, toggleable), find-in-slides,
  and a print stylesheet. Parsing is guarded (central-directory
  preflight, part allowlist, size/node caps, larger presentation
  media allowances) in `hippo-document`; see
  `docs/PRESENTATION.md` for design and limits.
- **Fullscreen slide show + presenter view**: real fullscreen via
  the Fullscreen API (graceful overlay fallback), hidden-slide
  skipping, next-slide preview, notes, and an elapsed-time clock.
- **Per-slide presentation search** (`pptx-v2`): one FTS row per
  slide instead of a single page-0 corpus row, so hits jump straight
  to the responsible slide; legacy `pptx-v1` rows reindex
  automatically.
- **LibreOffice-backed conversions (Tools)**: PowerPoint → PDF and
  Excel → PDF via a feature-detected system LibreOffice (probe of
  PATH + known install locations, serialized conversions with
  isolated profiles and timeouts, output validation); Word → PDF
  prefers LibreOffice and falls back to the simple layout writer.
- **Settings → Tools tab**: shows detected LibreOffice presence and
  version (probed executable path + `soffice --version`) in a status
  card, and converts imported presentations to PDF on import
  (default on, only when LibreOffice is detected; stored under the
  presentation's own content hash, native import otherwise,
  including in-place conversion of existing native rows on
  re-import). The Tools view mirrors the detection summary with
  availability toggles for the PowerPoint/Excel tools and the Word
  LibreOffice preference (enforced in the backend commands).
- **Magnification pill**: one shared `- | % | +` pill across the PDF,
  image, and presentation viewers; the centre opens a menu with
  Fit Page, Fit Width, Automatic, and 50–200% presets (with the
  PdfReader, image viewer, and a polished hover/open/focus treatment).
- **Notes math & quoting polish**: `/math` inserts inline math
  (`$…$`) in the text flow; Insert → Math block inserts a displayed
  equation; the math editor gained click-stage flow (click selects,
  next click opens at end, double-click selects all), Enter for
  newlines, arrow-key block exit, note-font-sized inputs with
  darker inset styling, and a hover copy button on code blocks.
  ```` ```lang ```` + space now creates a code block in that language.
  Blockquote is in the Insert menu (with the slash command), the
  style dropdown toggles it off, and quotes render with a tinted
  panel style (multi-paragraph and nested round-trip tested).

### Changed

- **Settings tab order**: Appearance, Account, Editor, Reading,
  Workspaces, Library, Shortcuts, App, About.
- **Slash `/math`** now inserts inline math instead of a math block
  (existing `$$…$$` display blocks are unaffected).

### Fixed

- **Close-to-tray**: window close is intercepted synchronously in
  Rust (no more lost closes from the async JS flush), hides first
  and flushes after; with a tray present but close-to-tray off,
  closing now quits explicitly instead of stranding a windowless
  zombie process; hidden-window geometry can no longer overwrite
  saved window state with zeros.
- **Presentation colours**: theme scheme colours now resolve
  (clrScheme wrapper bug left the palette empty), style-matrix
  `phClr` fills/lines resolve via their referencing element,
  explicit `noFill` is no longer overridden by theme lines, and
  empty `<a:ln/>` elements no longer draw black outlines around
  text boxes.
- **Presentation media**: decks with >8 MiB images (or large
  never-inflated embedded media) no longer fail to import.
- **Presentation rail**: focused page now scrolls into view in the
  pages rail; gradient/pattern IDs no longer collide across slides
  and thumbnails.

## [0.1.5] - 2026-12-15

A startup-and-settings round: Hippocodex can now launch at login
hidden in the tray, be reopened instantly via single-instance
focus, and be detected by other apps through OS file associations.
Settings gains dedicated App and Shortcuts tabs.

### Added

- **Autostart cluster** (Settings → App → Startup, both off by
  default):
  - **Launch at login** — the app registers with the OS
    (`tauri-plugin-autostart`, `--autostart` arg) and starts hidden
    in the tray instead of showing a window.
  - **Tray icon** with Show/Quit; left-click shows the window.
    Quit runs the existing flush-then-exit path (unsaved-notes
    guard included) before exiting the process.
  - **Close to tray** — closing the window hides it (drafts and
    window state flushed first) instead of quitting; quit fully
    from the tray.
  - **Single-instance** — second launches (dock icon, file
    association) focus the running window and forward file paths
    into the existing open pipeline instead of spawning a competing
    process.
  - **File associations** for all supported formats (Alternate
    rank) so installers register Hippocodex in OS “Open With”
    menus; launch paths open through the same validation/sniffing
    as drag-and-drop, without auto-importing into the library.
- **Settings → App tab** (above About): Updates group (check/
  install + startup-check toggle, moved from About) and Startup
  group (launch-at-login + close-to-tray, moved from Appearance).
- **Settings → Shortcuts tab**: the full grouped shortcut
  reference (General, PDF viewer, PDF selection, Notes, Library),
  sharing one data source (`lib/shortcuts.ts`) with the sidebar
  shortcut sheet so the two can’t drift.

### Fixed

- **Sidebar workspace menu when collapsed.** The menu now portals
  to `<body>` with fixed positioning anchored to its trigger, so
  it overlays the main view and stays fully visible from the
  collapsed rail instead of being clipped by the sidebar box.

## [0.1.4] - 2026-12-15

A performance-and-polish round on top of 0.1.3: startup is rebuilt
around lazy screens, idle warming, and background sweeps (entry JS
1.1 MB → 343 KB), fonts are bundled subset webfonts with System as
default, notes gain typewriter mode and a math popup, and the
multi-column selection ordering bug from the field is fixed.

### Added

- **Bundled interface fonts.** System (default), Inter, Google
  Sans, and Roboto ship as ~630 KB of subset woff2 in
  `public/fonts/` with OFL texts; choice lives in
  Settings → Appearance → Typography ("Interface font") and is
  applied pre-paint. Inter and Google Sans are also selectable as
  **editor fonts** for notes.
- **Handwriting notes font** (Edu VIC WA NT Hand, registered as
  "Handwriting") as a new Editor font-family option, plus
  **Autography** registered as `--font-signature` for the future
  PDF/document signature feature.
- **Typewriter mode** for notes (default off): half a viewport of
  trailing space so the last line can rest mid-screen, and the
  caret line stays centred while typing. Toggle via Ctrl+T, the
  toolbar ⋯ menu, or Settings → Editor.
- **Math popup editor** for slash `/math`: write LaTeX in a small
  floating popup with live preview; Enter inserts, Escape cancels
  (restoring the typed text). Math blocks are now left-aligned.
- **`docs/PERFORMANCE.md`** — startup anatomy, bundle budgets,
  measured chunk sizes, and an optimization log (modelled on
  Paperwren's performance practice).
- **Frontend unit tests** (vitest): 21 committed tests covering
  text-scale, UI-font choice, display-name/formatting helpers, and
  theme/notes-settings parsing (`npm run test:unit`).

### Changed

- **Startup.** Heavy screens (Notes, Document, Tools, Settings)
  are lazy chunks loaded on first use and warmed at idle ~1.5 s
  after launch; attachment GC and trash purge no longer block
  `setup()` (spawned threads); the indexer scan counts rows with
  `COUNT(*)` instead of loading page texts; SQLite runs WAL +
  `synchronous=NORMAL` with a schema-version fast-path on warm
  opens; window size+position restore invokes run in parallel.
- **Extraction quality.** U+FFFD replacement chars now count 3× in
  the unusable discount, and the score is scaled by a readable
  (alphanumeric/whitespace) ratio — symbol soup at full density
  scores ~0.65 instead of ~1.0, CJK prose unaffected.
- **Selection geometry.** Per-page char cache is bounded (40
  pages, farthest-first eviction, selection pages pinned); find
  matches render from char boxes; selection rects use tight glyph
  x-extents (layout stays on loose advance boxes — tight widths
  everywhere corrupted word-gap detection in tests); settled
  selections are announced to screen readers via a live region.
- **Library.** Detail pane shows only the selected document's own
  collections/tags; per-document label chips removed from list
  rows and grid cards; detail-pane close (×) button removed.
- **Slash Table** inserts 3×2 by default; slash menu footer
  instructions removed.
- **Appearance settings** reorganised: Typography group holds
  Interface font and Interface text size as standard settings
  rows; the settings close button no longer shows a tooltip.

### Fixed

- **Multi-column selection spanning the page.** On tight textbook
  layouts the ~9pt column gutter fell below the XY-cut acceptance
  threshold and centred running heads bridged it entirely, so
  reading order interleaved row-major and any drag selected both
  columns. Gutter acceptance is now a persistent-channel rule
  (relative width + per-side height coverage) with a
  centre-crossing bridge step; verified on a real textbook page.
- **Blurry pages.** Hi-res bitmaps now request
  `max(devicePixelRatio, native scale factor) × 1.25` supersample
  (WebKitGTK can under-report DPR), with re-request on
  scale-factor change.
- **Grid keyboard navigation.** ArrowUp/Down jumped to the
  first/last document because column counting by `offsetTop`
  degenerated to “all cards in row 1”; now measured by viewport
  rect tops and steps exactly one row.
- **Code highlighting for unlabeled blocks.** Blocks created via
  slash/Insert had no fence language and never highlighted while
  typing; they now auto-detect (curated hljs subset, relevance
  floor, cached).
- **Placeholder in tables.** "Start writing here…" no longer
  decorates empty table cells.

### Removed

- **`assets/fonts/` source trees** (75 MB of full font packages).
  The bundled subsets in `app/desktop/public/fonts/` are canonical,
  with per-file provenance and regeneration notes in its README.

## [0.1.3] - 2026-12-15

A marks-and-selection round: PDF text selection is now driven by
PDFium per-character geometry instead of fragile DOM ranges, and
selections become rich marks (colour, opacity, notes, quad geometry,
exportable to PDF). Notes gained code highlighting, math, and image
formatting; the icon set migrated to Lucide.

### Added

- **Custom PDF text selection.** `TextLine` carries per-character
  boxes (`TextChar`) produced through the layout pipeline (including
  synthesized word-space glyphs, rotation, and OCR subdivision). The
  viewer hit-tests pointer position against that geometry — nearest
  line, then nearest character — so small pointer veers no longer
  jump lines or columns, and multi-column pages select each column
  independently. Double-click selects a word, triple-click a line,
  keyboard arrows/Home/End extend the selection through the same
  range model, and copy serializes from character ranges.
- **Selection-driven marks.** A floating bar on any live selection
  creates highlights (colour box first, with opacity dropdown),
  underlines, strikethrough, and squiggly marks. Marks carry colour,
  opacity, and an attached note; multi-line/multi-page captures are
  grouped (one group id, per-line quad boxes — schema v8–v11);
  clicking a mark opens a popover to recolour, adjust opacity, edit
  its note, or delete the group; creation/deletion/updates are
  undoable, and the Marks pane gained kind filters, search,
  copy-quote, and inline note editing. Embedded PDF annotations are
  listed in the Marks pane and can be adopted as editable marks.
- **Annotated PDF export.** Marks export into a copy of the file —
  as live PDF markup annotations with QuadPoints, or flattened into
  page content with per-page alpha — leaving the original blob
  untouched. Round-trip behaviour (group ids, notes, opacity) is
  covered by tests.
- **Notes: code-block syntax highlighting** via decoration-based
  hljs tokens with a language label, plus caret behaviour (Enter
  stays in the block; ArrowDown on the last line exits it).
- **Notes: math.** A small built-in LaTeX-subset renderer (no
  KaTeX/fonts/network): `$…$` inline, `$$…$$` blocks (including
  whole-paragraph conversion), and a `/math` slash insert.
  Unknown commands render visibly instead of failing.
- **Notes: image formatting.** Images cap at reading width and gain
  align (left/centre/right) and width controls through an overlay;
  non-default formatting round-trips as HTML `<img style=…>` in
  Markdown while defaults stay plain Markdown images.
- **Notes: underline mark**, and settled-only selection bubble —
  the formatter now appears after the pointer is released and the
  selection stops changing, instead of chasing mid-drag endpoints.

### Changed

- **Default highlight colour is now light blue** (`#7FD3FF`) and the
  PDF selection wash softened to 28%; new captures default to 40%.
- **Icons migrated to Lucide** behind the existing façade
  (`@lucide/svelte`, 1.7 stroke), keeping bespoke glyphs for the
  PDF framing set and a few custom marks. File-type badges are
  unchanged.
- **Notes toolbar controls are larger** — 33px buttons/selects,
  12.5px labels, 15px B/I/U glyphs, uniform 18px icons — scoped so
  dropdown menus and chevrons keep their smaller sizes.
- **Code highlighting performance:** decorations now live in plugin
  state (rebuilt only on document changes, mapped for
  selection-only transactions) with stable per-language label
  widgets, alias-aware language resolution (`c++`, `objective-c`),
  and an evict-oldest token cache.
- **Notes polish:** filled new-note button, borderless split colour
  menus with bare colour names, single-row embedded-split toolbar,
  fainter cursor-only empty-line placeholder, bubble order
  Bold/Italic/Strikethrough/Underline/Highlight/Link/Code, and
  archive-accurate colour glyphs.
- **Home:** format chips trimmed (CSV/Excel merged), recents no
  longer show author lines.
- **Updater errors explained:** a missing/invalid release feed
  (e.g. no published release yet) now reports that in plain
  language instead of the plugin's raw “valid release JSON” error.

### Fixed

- **Marks invisible** — a `width:{pct}%` double-percent typo made
  browsers drop the declarations, collapsing mark/text/selection
  boxes to ~2px.
- **Full-page selection wash** — text spans kept
  `pointer-events: auto` under a `pointer-events: none` layer, so
  the browser ran a native selection alongside the custom one and
  WebKitGTK painted it over the whole page on multi-line drags.
  Spans are display-only now, stray DOM ranges are cleared on drag
  start, boxes split per char run at gutter gaps, and degenerate
  geometry can never paint a page-covering box.
- **Columns interleaving** — a full-width title sitting close above
  two columns bridged the XY-cut gutter and forced row-major
  reading order. The gutter is now also detected among non-wide
  segments, with bridging segments emitted band-by-band.
- **Pre-v10 databases** missing the annotation `opacity`/`note`
  columns are repaired in place on open (`ensure_annotation_columns`)
  instead of failing every mark insert.

### Removed

- **PDF toolbar mark-kind buttons** — mark creation lives in the
  selection bar and Marks pane now; the drag-to-draft placement
  buttons were retired with them.

## [0.1.2] - 2026-12-14

A polish-and-usability round: tab behaviour reworked throughout,
library navigation and display names, settings/workspace flow, a
seeded welcome note, document thumbnails, and the new logo — on top
of the 0.1.1 codebase.

### Added

- **Document thumbnails in the library.** PDFs show their first page
  and image documents their first frame (downscaled, generated lazily
  and cached as vault-aware blobs, encrypted inside vaults like
  document bytes); other kinds keep their file-type badge. List rows
  use thumbnail tiles; grid cards get full-bleed covers.
- **Titlebar tabs follow your work.** Opened notes and visited
  sections show as tabs; the first tab changes section in place as
  you navigate (Home ↔ Library ↔ Tools…), and section navigation
  reuses the current tab instead of appending. There is no standalone
  “Notes” tab — notes always open as their specific note tab.
- **Current-tab reuse everywhere.** Opening a document launches in
  the current tab by default (explicit *Open in new tab* still
  appends); switching notes in the Notes view changes the note in
  the current note tab; closing the active note tab activates its
  neighbour, and closing the last one returns Home.
- **Welcome note.** `Welcome.md` ships with the app and seeds as the
  first note of every workspace (once, per workspace), touring
  sections, reading, search, notes tips, workspaces/vaults/bundles,
  and the offline model. Edit or delete it freely afterwards.
- **Library toolbar filters.** Collection and Tag filter selects in
  the search container, plus an in-place **Notes / Library** scope:
  Notes filters the list to documents with a linked editable note
  instead of leaving the library.
- **Keyboard-first library.** Entering the library focuses the first
  document (detail pane populated immediately); ↑/↓ navigate rows
  (by column in grid view, ←/→ sideways) with selection following
  focus.
- **New note button** in the library heading: creates an untitled
  note and opens it.
- **Open in notes** toolbar action for library Markdown documents,
  resolving/registering their linked editable note, plus the
  reading-width control for Markdown in the document viewer.
- **Image magnification menu:** fit width/page, actual size, zoom
  steps and percentage presets consolidated into one menu whose
  trigger shows the current zoom.
- **Encrypt-workspace dialog:** encrypting a workspace now flows
  from its ⋯ menu in Settings into a dedicated dialog (passphrase +
  confirmation, mismatch/length hints, no-recovery warning).
- **Empty-line placeholder** (“Start writing here…”) on new blank
  lines in the notes editor, hidden in reading mode.
- **Database icon** for Hippobundle actions.

### Changed

- **Library display names omit extensions**, and Markdown documents
  take their name from their content (linked note title, else first
  text line) like notes do; explicit renames still win.
- **Default identity is “User”** (legacy stored “Local user” migrates
  automatically).
- **Settings → Workspaces:** the Active-workspace dropdown is gone —
  clicking a workspace row switches to it (with an Active badge and
  encrypted/locked status). The settings panel got a spacing/styling
  pass to match the rest of the app (wider panel, hairline-separated
  rows, roomier cards).
- **Import actions use a folder icon** instead of “+” (library
  Import, empty-library action, import dialog, Add to library).
- **Tooltips standardized** on the central styled `Tooltip`/
  `TooltipButton` everywhere (library label rename/delete, search
  clear, row actions, recents, PDF marks, notes formatting toolbar,
  dialog closes, titlebar) — no native `title=` tooltips remain on
  controls.
- **Logo:** the user-supplied teal brain-over-codex mark is now the
  master across the app icon set, titlebar brand, and favicon; the
  titlebar wordmark is optically leveled with the mark.
- **Library list fits its container:** removed the 880px list cap,
  grid tracks can no longer overflow narrow containers, and side
  panels slim below 1180px so the list keeps a usable width.

### Removed

- Trash toggle from the library toolbar/search container (Trash
  remains in the sidebar).
- Active-workspace dropdown and the inline encrypt form in Settings.
- The archived hand-built seahorse logo draft.

### Fixed

- **Notes with tasks crashed on open** (“Content hole must be the
  only child of its parent node”): the task checkbox now renders via
  a node view instead of an illegal `toDOM` spec.
- **Growing blank gap at the top of notes** on repeated opens (stale
  scroll position carried between notes).
- **Home recents distorted:** cards were squeezed to half width by a
  tooltip wrapper stealing flex space; names truncated as a result.
- **Double border on keyboard-selected library rows** (focus outline
  over the selected row’s own border).
- **Pinch zoom disabled** in the webview (gesture events, ctrl+wheel,
  multi-touch) — zooming stays with the in-app magnifiers.

## [0.1.1] - 2026-12-14

### Fixed

- Orphaned CSS declarations breaking a notes table options menu
  stylesheet rule.
- Release workflow signing-secret handling (sanitization step);
  version bump only otherwise.

## [0.1.0] - 2026-12-14

Initial pre-release. Hippocodex v2 feature set: offline-first library
with content-addressed blobs, trash, collections/tags, import dialog,
Hippobundles, and workspaces; PDF reading (PDFium) with bookmarks,
highlights/marks, outlines, and layout-accurate text selection;
format viewers and indexing for Word, spreadsheets, slides, EPUB,
HTML, CSV, text, code, and images; quote-only full-text search with
page/character provenance; versioned rich-text notes (ProseMirror,
Markdown storage) including linked notes for Markdown documents;
opt-in OCR for scanned PDFs (native Tesseract); encrypted vaults
(SQLCipher + encrypted blobs, Argon2id-wrapped keys); multi-tab
titlebar with split view; command palette, notifications, and
shortcuts sheet; signed auto-updates. See `docs/feature/` for the
per-feature guides and `docs/ARCHITECTURE.md` for the design.
Databases are created fresh at the current schema — there is no
migration path between schema versions (pre-release policy).
