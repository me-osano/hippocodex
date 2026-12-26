# hippo-md

> Placeholder — crate lands in M3.

Markdown (pulldown-cmark, GFM) → sanitised block tree for GPUI rendering and
split edit/preview, following Kitab's `kitab-md` *pattern* (fresh code,
ADR-0002): HTML allow-list, frontmatter, slugs/outline, syntect highlighting.
Math and Mermaid are P2 renderer work (see FEATURES.md).

No GPUI types in this crate: it emits styled blocks/spans the UI paints.
Hostile-Markdown fixtures (script/event payloads) are first-class tests.
