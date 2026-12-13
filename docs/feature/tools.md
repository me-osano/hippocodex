# Tools

Offline document converters that run entirely in Rust — no uploads,
no external programs. Open the **Tools** workspace from the sidebar,
pick a tool, choose library documents (or files on disk), and pick
an output destination.

## Available tools

| Tool | What it does |
|---|---|
| Merge PDFs | Combine pages from several PDFs in order |
| Split PDF | Extract page ranges / every nth page to separate files |
| Organize | Reorder, rotate, and delete pages of one PDF |
| Rotate | Rotate pages by quarter-turns |
| Compress | Re-encode PDF images smaller (lossy budgets) |
| PDF → Text / Markdown | Extract ordered text (headings/bullets heuristically from the text layer) |
| Markdown → PDF | Render Markdown to a paginated PDF |
| Word → PDF | Render extracted Word blocks to a paginated PDF |
| Images → PDF | Assemble images into a PDF |
| PDF → JPG | Render pages to JPEGs at a chosen scale |

Encrypted PDFs are rejected by tools (open them in the reader to
unlock first for reading; tools operate on stored bytes).

## Where things live

`crates/tools` (pure Rust over lopdf + `hippo-document` rendering),
UI in `ToolsView.svelte`; per-tool limits and implementation notes
in `../DOCTOOLS.md`.
