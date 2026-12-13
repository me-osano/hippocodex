# Library

Your local document library: import files once (by content hash),
organize them, and find them again. Nothing leaves the device.

## Getting documents in

- **Import** (heading button, top right of the Library view, or
  drag-and-drop / Open file): add files or a folder. Duplicates are
  detected by content hash — importing the same file twice is a no-op.
- **Drag a file onto the window**, or open it from your file manager
  (the app is registered for common document types). Files opened
  from disk preview read-only; use **Add to library** in the reader
  to copy them in permanently.
- **Hippobundle**: export/import a whole-library bundle (optionally
  encrypted) for backup or moving workspaces — see the button next
  to Import.

## Names, authors, and the list

Rows and cards show the **original filename** — the name you imported
it under — not metadata embedded in the file. To give a document a
different display name, select it and rename it in the detail pane (right
rail); the rename sticks across re-imports. Author is shown in the
detail pane only, not in the list. Row meta shows kind, pages/size,
opened date, and collection/tag chips; row checkboxes appear on hover
(and stay visible while anything is selected).

## Collections and tags

Virtual folders (**Collections**) and free topics (**Tags**) in the
left overview card. Click one to filter; combine both (AND). Create,
rename (inline), and delete them from the overview card; assign them
per document from the detail pane, or in bulk from the selection bar
(**Add to collection… / Add tag…**).

## Selection bar

Checking rows (hover to reveal) opens the selection bar:
**Select all** (filtered rows), bulk add-to-collection/tag,
Move to trash / Restore, and **Clear selection**.

## Detail pane (right rail)

Selecting a row opens details on the right: rename, Open, Export a
copy…, metadata (pages, size, author, extraction quality, original
name, dates), live indexing progress, collection/tag toggles, and
trash/restore/delete actions. On narrow windows it slides over as an
overlay; × closes it.

## Trash & permanent deletion

**Move to trash** (row menu, detail pane, or bulk) always asks first;
trashed items keep everything for 30 days, then are purged at startup.
Restore from the Trash view. **Delete forever** and **Empty trash**
also confirm modally and cannot be undone — stored copies are removed
only when no surviving document references them. Every deletion is
content-hash addressed: trashing one copy never affects another
workspace sharing the same file.

## Workspaces

Independent libraries (documents, notes, settings per workspace).
Switch from the sidebar; create (optionally encrypted — see
[vault](vault.md)) from **Add workspace**. Settings → Workspaces
manages rename (flags), activation, and deletion behind each row’s ⋯
menu; the active/last workspace can’t be deleted.

## Where things live

`LibraryView.svelte` (+ `library.css`) over `Storage` in
`crates/storage` (`documents.rs`, `labels.rs`); bundles in
`crates/operations` (`bundle.rs`); design detail in `../LIBRARY.md`.
