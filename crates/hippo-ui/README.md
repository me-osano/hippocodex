# hippo-ui

> Placeholder — crate lands in M1, *after* the GPUI-version decision in
> `docs/SPIKE_GPUI_PDF.md` (gpui-pre 0.3 vs crates.io gpui 0.2.2).

All GPUI views: shell/tabs, reader (virtualised pages, tiles, selection,
find), library/home, notes editor, settings, command palette, sidebar
(TOC/thumbnails/bookmarks/marks).

Rules: split by view from day one (shell/reader/library/notes/settings
modules); ~1,500-line file budget with recorded exceptions only (anti-patterns:
v1 `App.svelte` 3.7k lines, Kitab `shell.rs` 9.8k lines); no rendering or I/O
on the UI thread; colours only via `hippo-theme`.
