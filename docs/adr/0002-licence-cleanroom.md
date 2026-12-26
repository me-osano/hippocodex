# ADR-0002: MIT OR Apache-2.0; Kitab as clean-room design reference

Status: accepted.

## Decision

- v2 ships under **MIT OR Apache-2.0** (v1 Hippocodex licence, permissive).
- **Kitab (AGPL-3.0) code is never copied** — not source, not test fixtures
  with creative content, not long identifier sequences. Its *designs* are
  studied (docs, behaviour, measured numbers) and **reimplemented fresh**.
  This is a clean-room policy adopted as engineering hygiene; it is not
  legal advice.
- Hippocodex v1 code (MIT/Apache-2.0, same author lineage) may be ported
  with attribution as its licence requires.
- External deps must be permissive (MIT/Apache/BSD): `hayro`, `lopdf`,
  `gpui`, `gpui-pdf` (MIT), `rusqlite` (bundled SQLite is public domain).
  Enforced by `cargo deny` licence allowlist in CI (TESTING.md). Any future
  dep review that fails the allowlist needs a new ADR *before* merging.

## Consequences

- Kitab features we want (worker pools, tile caches, CLI shape, theme token
  discipline, oracle tests) arrive as fresh implementations — budgeted in
  ROADMAP phases, not “ported”. Schedule accordingly: M1 is slower than a
  copy would be, and that's the accepted cost of the licence.
- MuPDF/PDFium may be linked only into throwaway fixture-generation tools
  outside the shipped workspace (excluded members or a separate repo), so
  no AGPL/native code can leak into distribution artifacts.
- `NOTICE` file at first release listing deps + the Kitab-patterns
  acknowledgement ("inspired by the design of…", no code).
