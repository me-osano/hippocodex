# Changelog

All notable changes to Hippocodex are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/)
(pre-1.0 policy in `docs/RELEASING.md`). Dates are release dates.

This file is the source of truth for release notes: when publishing a
GitHub release for a `vX.Y.Z` tag, copy that version's section below
into the release description.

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
