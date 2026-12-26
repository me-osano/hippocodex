# hippo-pdf

> Placeholder — crate lands in M1 (after the gpui-pdf spike, SPIKE_GPUI_PDF.md).

The PDF engine boundary — the only crate touching both Hayro and lopdf:

- **Hayro (read):** parse once on a worker, page sizes/outline/links,
  `render_page_rgb` / `render_tile_rgb`, custom text `Device` → per-char
  boxes for selection/search/marks, password unlock (locked-state event).
- **lopdf (write):** form normalisation (`NeedAppearances`, `/AS` state
  dicts), annotation writing, merge/split/rotate/compress tools.
  Every lopdf write is re-parsed by Hayro before it can be displayed/exported.

Rules: no GPUI types leak in (textures are the UI crate's job — spike
decides whose); all entry points take byte caps and produce typed errors,
never panics on hostile input (fuzz targets live here).
