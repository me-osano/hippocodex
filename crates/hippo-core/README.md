# hippo-core

> Placeholder — crate lands in M1. Design: `docs/ARCHITECTURE.md`

Format-independent models and traits: document/blob/note/mark types, locators
(doc + page + quote/char-range), search-hit with provenance, engine trait
(render/text/outline) that `hippo-pdf` implements.

Rules: no GPUI, Hayro, lopdf, rusqlite, or filesystem deps. Pure logic,
near-100% unit coverage target. This crate is what makes `hippo-cli` headless
and unit-testable without a display.
