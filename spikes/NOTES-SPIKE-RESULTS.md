# hippo-notes phase-0 spike — results & go/no-go

Spike code: `crates/hippo-ui/examples/notes_spike.rs` (690 lines, commit
`4f5a454`). Run: `cargo run -p hippo-ui --example notes_spike`;
tests: `cargo test -p hippo-ui --example notes_spike` (5 pass).

## What the spike proved

- **Document JSON round-trips exactly** (typed model → PM-style JSON →
  back), including marks/attrs; unknown node kinds preserve verbatim as
  `Raw(Value)` (§4 unknown preservation is cheap with serde_json Value).
- **Schema validation subset** works as data-driven checks (doc/block
  rules, list children, leaf rules); invalid results are rejectable
  before apply.
- **One Replace step + invert + grouped history** (typing coalesces,
  undo/redo identity) works on flat paragraphs; 5 unit tests cover
  apply∘invert, grouping, validation, unknown preservation.
- **GPUI demo renders** a paragraph with a visible caret at the linear
  cursor position (screenshot-verified), reusing the key-capture pattern
  already in the reader. Focus via `track_focus`/`window.focus` works.

## What it did not prove (phase-1/2 risks, honestly)

- **Positions**: only same-paragraph resolution implemented. The
  off-by-two (doc token + block token) bit the spike twice — full
  `resolve`/`map` over nested schema is the real phase-1 cost.
- **Marks survive edits?** No: spike replace rebuilds the block from
  plain text, losing runs/marks. Phase 1 must do run-segment surgery.
- **IME/CJK**: demo captures finished `key_char` events only; proper
  composition needs GPUI `EntityInputHandler` (phase 2) — untested, the
  largest unknown. Interactive typing itself was not exercised
  (Wayland blocks scripted input in this environment).
- **Cross-block ops** (list split/merge, table cells, paste slices):
  untouched; these are where PM-style Slice/open-depths earn their keep.

## Decision: GO own engine (phase 1), NO-GO gpdoc adoption now

1. **gpdoc is on the wrong GPUI line**: it pins upstream `gpui 0.3.0`,
   we standardised on `gpui-pre 0.3.12` for the vendored PDF layer —
   types don't unify, so adoption means switching the whole app's GPUI
   line (NOTESEDITOR §12 already flagged this; nothing changed).
2. The skeleton's hard parts that *are* proven (JSON, schema checks,
   step/invert/history shape) came cheap; the unproven parts (positions,
   IME) are equally unproven in gpdoc-as-dependency (its IME story on
   our line is unknown and untestable without the switch).
3. Licence/dependency hygiene: own engine keeps ADR-0001/0002 purity
   (MIT/Apache, no weekly-breaking snapshot dependency).

**Phase 1 scope** (per NOTESEDITOR §11): extract the model from the spike
into `crates/hippo-notes` (headless: hippo-core/hippo-md/serde deps), full
position/resolve/map, steps (Replace/AddMark/RemoveMark/SetAttrs),
selection, commands for the §4 schema subset, property tests
(apply∘invert = identity, always-valid results, v1 Enter cases).
Revisit gpdoc only at 1.0 / if GPUI lines unify.
