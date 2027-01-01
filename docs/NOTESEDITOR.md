# Notes editor — structured document engine (`hippo-notes`)

Status: **accepted 2026-12-28** (ADR-0004) for the persistence model and
engine direction; engine adoption remains gated by the §11 phase-0 spike
(own skeleton vs. gpdoc). This supersedes the Markdown-canonical notes
assumption in `DATA_MODEL.md`/`FEATURES.md` (§14 amendments applied).
References by pattern, not code:
ProseMirror (schema/transaction architecture), Zorite (native GPUI editing
techniques), gpdoc (Rust plugin catalog, pulldown-cmark import with
warnings). Fresh Rust code per ADR-0002; v1 behaviour specs (round-trip and
Enter-key suites) are ported as tests, v1 code only where its MIT/Apache
licence clearly allows.

## 1. Decision summary

| Question | Decision |
|---|---|
| What is the document? | A tree of typed nodes and marks (`hippo-notes`) |
| Canonical storage | Versioned JSON document (`notes.body_json`, schema v1) in SQLite; Markdown is import/export, never canonical for notes |
| Markdown files opened from disk/library | Still files/blobs, viewed via `hippo-md`; disk opens are read-only, library opens edit via the linked-note twin (§9) |
| Editor engine | Our own headless Rust crate; GPUI is one frontend (`hippo-ui` view) |
| ProseMirror compatibility | Document-JSON level only: Tiptap/gpdoc-style camelCase node/mark names and attrs. Transaction/step formats are internal, not PM-compatible |
| Markdown dialect | `hippo-md` (pulldown-cmark, pinned GFM extension set) is the single parser for files, import, export validation, and FTS text extraction |

## 2. Why structured-first here

V1 shipped a rich notes editor; users will expect its surface back:
task lists, editable tables, inline math, text colour/highlight, aligned
images, slash/bubble menus. In a Markdown-first editor each of those is
either impossible or an HTML side-channel (v1's `hc-color-*` spans,
`hippocodex:cols=`/`<cells=>` comment payloads). In a structured model
they are ordinary nodes/marks/attrs — `colwidth`, cell alignment, and
`checked` are just attributes, persisted for free. Structured-first also
gives stable block IDs, which backlinks, block references, citations, and
PDF embeds (planned knowledge features) need. The accepted costs are
§12's: we own an editor engine, Markdown round-trips normalise, and
portability is via export, not by construction.

Non-goals: a Notion clone, programme-level plugin API compatible with
ProseMirror's, collaborative editing/CRDT (the position/mapping design
leaves the door open; nothing is built), a web/mobile companion, and
WYSIWYG slide/table-*layout* editing beyond the ops in §6.

## 3. Crate boundary

One crate, not ten — module boundaries first, crate splits only when a
boundary proves itself (anti-sprawl rule, `FEATURES.md`).

```
hippo-notes        headless engine — deps: hippo-core, hippo-md, serde. No GPUI/SQLite.
  doc        Node/Mark/Attrs/Content, Document { root, meta }, JSON (de)serialisation
  schema     Node/Mark specs, content expressions, validation + repair
  position   DocPos linear space, mapping through steps
  step       Step primitives, Slice (fragment + open depths)
  transaction  Transaction { steps, selection }, apply/invert
  selection  Text / Node / All selections, affinity
  history    Grouped undo/redo over inverse steps
  commands   Toggle-mark, wrap/unwrap, split/merge, list/table/math ops
  plugins    Decorations provider, input rules, keymap hooks (plain fn lists)
  markdown   hippo-md Document → Doc (import, warnings); Doc → Markdown (export)
  extract    plain_text(), heading outline, FTS chunk projection
hippo-ui     GPUI view only: custom Element rendering, IME, hit-testing,
             node views (image/math/code/table/task), menus issuing commands
hippo-store  Persists body_json + schema_version + FTS projection (§9)
```

`hippo-md` stays the parser for standalone `.md` files and PDF→Markdown
validation; `hippo-notes/markdown` is the adapter between its block tree
and the document tree. No circular deps: notes → hippo-md → hippo-core.

## 4. Document model

```rust
pub enum Content { Text(TextRun), Inline(Vec<Node>), Blocks(Vec<Node>), Leaf(Vec<Mark>) }
pub struct Node   { kind: NodeKind, attrs: Attrs, content: Content }
pub struct TextRun{ text: Arc<str>, marks: Vec<Mark> }
pub struct Mark   { kind: MarkKind, attrs: Attrs }
pub enum AttrValue{ Null, Bool(bool), Int(i64), Str(String), List(Vec<AttrValue>) }
```

Design rules:

- **Content is an enum, not `Vec<Node>` + optional text.** Text blocks
  hold inline content; containers hold blocks; leaves (image, math,
  hardBreak, horizontalRule) hold neither. This makes invalid shapes
  unrepresentable in Rust types before schema validation even runs.
- **Schema is data.** Each node spec: content expression (`block+`,
  `paragraph block*`, `inline*`, `text*`, leaf), attrs spec
  (name → type + default), allowed/excluded marks, group (`block`/
  `inline`). Validation runs on every transaction apply; an invalid
  result is rejected, never partially applied. Repair fills gaps the
  way ProseMirror's `createAndFill` does (e.g. an empty paragraph
  wrapper inside a table cell — v1's hardest-won bug).
- **Stable block IDs.** Every block node carries `attrs.id`
  (`"n17"`-style), allocated from a counter persisted in `doc.meta`,
  remapped on paste, freshly allocated for the second half of a split.
  Inline nodes/text have no IDs. IDs are the anchor for backlinks and
  block references.
- **Unknown preservation.** A node/mark kind not in the schema — or
  attrs a future schema version added — loads as `Raw(serde_json::Value)`
  and serialises back byte-for-byte. Version skew must never corrupt a
  note (§9 migrations handle *known* renames).
- **`rawMarkdown` node.** Constructs the schema cannot represent
  (unsupported HTML blocks, exotic Markdown) import as a block holding
  the exact source slice and export verbatim. Frontmatter is not a
  node: it lives in `doc.meta.frontmatter: Option<String>` (raw,
  preserved verbatim) and is re-emitted first on Markdown export.
- **Run normalisation invariant** after each transaction: adjacent text
  runs with equal mark sets merge; empty runs drop (empty textblocks
  have empty inline content).

Initial schema = v1 parity: `paragraph`, `heading{level}`,
`blockquote`, `bulletList`, `orderedList{start}`, `listItem`,
`taskList`, `taskItem{checked}`, `codeBlock{language}`,
`horizontalRule`, `table`/`tableRow`/`tableHeader`/`tableCell`
(`colspan`, `rowspan`, `align`, `colwidth`), `image{src,alt,title,
align,widthPct}`, `mathInline{latex}`, `mathBlock{latex}`,
`hardBreak`, `text`; marks `strong`, `em`, `strike`, `code`,
`link{href,title}`, `underline`, `textColor{color}`,
`highlight{color}` (palette keys, never raw colours — §8 themes).

## 5. Positions, transactions, history

- **Linear position space** (ProseMirror-style): every text char counts
  1, every leaf node counts 1, block boundaries count via depth.
  `DocPos` arithmetic, `resolve(pos)` → depth/path/offset, and
  `map(pos, assoc)` through steps are the core algorithms; everything
  else (selection rendering, decorations, search hits) builds on them.
- **Steps are the only way to change a document.** Immutable `Rc` tree:
  applying a transaction builds a new root sharing untouched subtrees.
  Primitives: `Replace { from, to, slice }` (insert/delete/split/join
  are all replaces — commands compose these), `AddMark`, `RemoveMark`,
  `SetAttrs`. A `Slice` is a fragment plus open-start/open-end depths,
  which is what makes cross-block paste and list splitting tractable.
- **Selection** lives in the transaction (`Text { anchor, head }` first;
  `Node` selection for image/math atoms; `All` later). Commands return
  a gpdoc-style outcome: `Applied` / `NotApplicable` / `Rejected`.
- **History** stores inverse steps, grouped (typing coalesces per
  word/pause; discrete commands are their own group), capped. Undo of a
  custom-node op works because every step inverts.
- **Commands** are plain Rust functions over (doc, selection) — the v1
  behaviours are the spec: Enter continuations/exits for
  heading/quote/list/task incl. middle-of-block cases, task split,
  code-block Enter/ArrowDown exits, table cell navigation and
  row/column insert/delete, mark toggles. Port v1's
  `check-editor-roundtrip.mjs` Enter cases as unit tests (§13).

## 6. Markdown interop

Import: `hippo-md` parses to its ranged block tree; the adapter maps
blocks/spans to nodes/marks. Unrepresentable constructs produce
`Warning { source_range, message }` (surfaced non-modally in the UI)
and, where possible, a `rawMarkdown` node instead of degradation.
Our own inline HTML is recognised by `hippo-md` and imported as marks:
`<u>` → `underline`, `<span data-hippo-color="…">` → `textColor`,
`==…==` → `highlight`. Other raw HTML becomes literal text (visible,
never executed — there is no HTML sink anywhere in v2).

Export is a deterministic serializer (same input → same Markdown),
the contract external tools rely on:

| Node/mark | Markdown export |
|---|---|
| heading/paragraph/quote/lists/tasks/code/hr | standard CommonMark/GFM |
| table | GFM pipe table; alignment from spec; **blank line after the table, always** (v1 lesson: a tight paragraph is re-parsed as a row); `colwidth` is JSON-only, dropped here |
| image | `![alt](attachment:<blob-hex>)` (`src` is a CAS ref, never a path) |
| mathInline / mathBlock | `$…$` / `$$…$$` |
| callout (later) | GitHub alert `> [!NOTE]` family; unmappable variants export as blockquote + warning |
| textColor / highlight / underline | own-span / `==…==` / `<u>…</u>` as above |
| unknown / rawMarkdown | verbatim source |

Accepted loss, stated plainly: export normalises (bullet markers,
tight/loose lists, spacing). Notes are portable *through* export;
they are not byte-stable Markdown.

## 7. GPUI frontend (`hippo-ui`, the only GPUI-aware layer)

- Custom `Element` over the document tree: one shaped line run per
  textblock via GPUI `shape_line`, heading sizes from theme tokens,
  block-node views for leaves. Shaped lines cached by
  (node version, width bucket) — the PDF scale-bucket discipline.
  Hit-testing (`pos_at_point`) and caret bounds come from the last
  paint's layout cache (Zorite's technique); IME via
  `EntityInputHandler` with grapheme segmentation.
- Node views are host providers, engine-agnostic: image (async decode
  under pixel caps, attachment refs resolved by `hippo-store`),
  math (GPUI layout port of v1 `math.ts` semantics — P2-sized, §12),
  code (highlight decorations from the §3 plugin hook, capped/cached
  per block, runs verified to reconstruct source), table grid widget
  (cell navigation is engine commands; the widget only paints and
  hit-tests), task checkbox (click → `SetAttrs` command).
- Menus (slash, bubble, toolbar, table ops) are host GPUI overlays
  issuing commands — the engine knows nothing about popovers.
- Colours: view reads `hippo-theme` tokens at paint time. Marks carry
  palette *keys*; the engine never sees an RGB value.

## 8. Clipboard

One internal payload, three flavours written together: internal JSON
fragment (schema-checked on paste, IDs remapped, unknown kinds →
`rawMarkdown`/text with a warning), Markdown (the §6 serializer over
the fragment), plain text. Paste order: internal → Markdown (parsed
via §6 import) → plain text as paragraphs. Image-file paste is a host
operation: bytes → CAS blob → `image` node transaction.

## 9. Persistence, search, linked twins

- `notes` gains `body_json` (was `body_md`), `schema_version` per note;
  `note_versions` stores `body_json` per revision. Saves stay
  revision-checked (optimistic token), body cap 2 MiB of JSON,
  enforced in `hippo-store`. Autosave/manual save is host policy;
  the engine only produces transactions.
- FTS: `extract::plain_text()` + heading-chunk projection computed at
  save and committed in the same SQLite transaction. Search hits map
  back to headings/blocks by node ID, not char offsets — better
  provenance than v1's heuristics.
- Schema migrations are pure `body_json → body_json` transforms,
  version-gated, with a snapshot test per version (same discipline as
  DB migrations): rename node, split attr, add default.
- Bundles carry `body_json` **and** the exported Markdown per note,
  so a bundle is readable without v2.
- Linked twins: a library `.md` blob stays immutable and
  viewable in `hippo-md`; its linked note is a JSON document derived
  at import. Editing the note does **not** rewrite the twin blob
  (v1 synced hash/size; v2 exports Markdown on demand instead —
  one source of truth, the tree).
- Opening source decides editability (ARCHITECTURE principle 6): a
  `.md` opened directly from disk gets only the read-only `hippo-md`
  view — no note row, no edit controls. Editing begins only once the
  document is in the library; "Add to library" on a disk tab promotes
  it in place (bytes → CAS, twin note created, scroll/selection kept).
  `hippo-ui` derives per-tab capabilities from (source × kind) rather
  than scattering `in_library` checks through views.

## 10. Performance and hostile-input rules

Caps live in the engine, applied on import and on every transaction:
≤2 MiB document JSON (store-enforced), ≤10k nodes, nesting ≤128
(import error, not panic), table ≤256×64 cells. Markdown import runs
off the UI thread (§ARCHITECTURE threading); typing transactions are
O(edit), never O(document) — no serialisation on the keystroke path.
Decorations/highlighting are repaint-only and capped per block.
A document that fails validation three times is quarantined with a
visible error, per the workspace panic rule. Fuzz targets:
Markdown import, JSON load, transaction apply.

## 11. Build order

| Phase | Scope | Exit criteria |
|---|---|---|
| 0. Spike gate | Doc/schema/one Replace step/history stub + GPUI paragraph with caret, typing, CJK IME smoke (time-boxed) | Skeleton edits and renders; go/no-go vs. adopting gpdoc instead |
| 1. Headless core | Full step/selection/history/command set for the §4 schema | Property tests: apply∘invert = identity; result always valid; v1 Enter cases pass |
| 2. Text view | Shaping cache, hit-testing, clipboard, keymaps/input rules, code decorations | 2 MiB note scrolls/types at 60fps in bench; IME test green |
| 3. Block widgets | Table grid ops, task checkbox, image provider, mathInline render | v1 table/task/math round-trip cases pass |
| 4. Host UI | Toolbar, slash/bubble menus, autosave + version-save flow | Notes survive restart; revision conflicts tested |
| 5. Markdown hardening | Import warnings UI, export goldens, schema migrations, bundle | Hostile-Markdown fixture suite passes; migration-from-every-version tests pass |

## 12. Alternatives considered

| Alternative | Why not (now) | Revisit when |
|---|---|---|
| Markdown-first on `zorite-editor` | No rich cells/custom blocks/native colour marks; dialect is a second scanner beside `hippo-md` | Spike proves §11.0 unworkable and portability outranks rich editing |
| Depend on `gpdoc` | 0.4.x weekly breaking releases; pins upstream `gpui 0.3.0`, not our `gpui-pre =0.3.12` fork line; its Markdown subset ≠ our GFM dialect (§6) | gpdoc 1.0 / GPUI line unified |
| `gpui-component` source editor + split preview | Source-code UX only; tree-sitter grammars are native C (ADR-0001 violation) | As the fallback raw-source pane, if ever needed |
| Embedded ProseMirror (webview) | Reintroduces the dropped Tauri/webview stack | Never, without a new ADR reversing ADR-0001 |
| gpui-markdown-editor, Aster, smep… | Days-to-months old; Aster is an app, not a library | Quarterly landscape check; patterns only until mature |

## 13. Acceptance tests

Port from v1 as executable spec: `scripts/check-editor-roundtrip.mjs`
(adapted: JSON round-trip exact, Markdown export containment +
goldens) and its Enter-behaviour cases; gpdoc-style import warnings
for raw HTML/frontmatter/footnotes; hostile fixtures (deep nesting,
link/image payloads, invalid JSON, schema-skew unknown nodes);
property tests over random transactions; bench (type/scroll on the
2 MiB corpus note).

## 14. Amendments required if this is accepted

1. New ADR-0004 recording this decision and §1's compatibility level.
2. `DATA_MODEL.md`: `notes.body_md` → `body_json` + `schema_version`;
   versions likewise; twin-blob sync rule replaced (§9).
3. `FEATURES.md`: notes row — "own structured engine, Markdown
   import/export", replacing "No ProseMirror" wording.
4. `ARCHITECTURE.md`: add `hippo-notes` to the crate graph; Markdown
   row gains "viewer parser" scope (engine import lives in notes).
5. `TODO.md` M3: replace the `hippo-md` editor line with §11 phases.
6. `SECURITY.md`: JSON-load and import caps (§10) added to the table.
