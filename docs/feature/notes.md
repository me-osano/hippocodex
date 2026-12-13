# Notes

Versioned Markdown notes with a rich-text editor. Notes are separate
records from library documents (document identity is a content hash);
Markdown files open in the Notes workspace as linked, editable notes
whose blob stays immutable.

## Writing

- The editor is rich-text only (Editing/Reading toggle — no raw
  source mode). **Ctrl/Cmd+S** saves manually; autosave is a Settings
  option (off by default for new installs).
- **Slash menu:** type `/` at the start of a paragraph (or after a
  space) to insert headings, lists, tables, quotes, code, dividers,
  links, and images. ↑↓ + Enter applies; Esc dismisses.
- **Selection bubble:** select text to bold/italic/strike/code/link
  it without reaching for the toolbar. Text color and highlight use
  the split A/marker toolbar pickers.
- **Tables:** insert via the toolbar grid picker or `/table` (3×3).
  Tables span the reading width with equal columns; drag a column
  border to resize (widths are session-only — Markdown carries no
  column widths). +Row/+Column appenders and the ⋯ menu appear while
  the caret is inside the table; Tab moves through cells.
- **Task lists, images:** checkboxes are clickable; paste/drag or
  Insert → Image attaches files to the workspace attachment store
  (they ride along in bundles and are garbage-collected with notes).

## Versions, tags, properties

Every save creates a **version** (capped in Settings). History and
Properties live in the toolbar ⋯ menu and each note row’s ⋯ menu;
restoring a version loads it as a draft that saves as a new version.
**Tags** live in the footer tag editor (also the list filter input).
Linked document notes inherit the document’s tags and collections.

## Closing with unsaved changes

Switching notes, creating a new one, leaving the Notes workspace,
opening a document, switching workspace, or closing the window with
unsaved edits asks **Save & close / Don’t save / Cancel** first.

## List & search

The left list filters by collection, sorts, and searches — the search
box matches titles, tags, and note **bodies** (via the library FTS
index; body-only matches show a snippet in the row). Drag the
resizer (or use ←/→) to widen the list; hide it with the header
chevron and bring it back from the toolbar.

## Where things live

`NotesView.svelte` + `lib/editor.ts` (vanilla ProseMirror schema and
Markdown round-trip), `crates/storage/src/notes.rs`; details in
`../LIBRARY.md` §11.4.
