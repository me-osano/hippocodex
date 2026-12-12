# Hippocodex Roadmap — new build

> **Status:** authoritative plan for the rebuilt project.
> **Date:** 2026-12-10
> **Reference only:** `~/Projects/hippocodex/` is a read-only parts bin. Its `ROADMAP.md`, `TODO.md`, `REVIEW.md`, `ARCHITECTURE.md` and `FILELIBRARY.md` explain how the previous build worked and why decisions were made. They are not the plan for this rebuild.

**Tagline:** Your sources, remembered and quoted.

**Rebuild principle:** slowly, one phase at a time. **Phase 1 is a fully functional document viewer.** No phase starts until the previous phase's exit criteria are met.

---

## 1. What we are building

Hippocodex is a local-first study vault. Students import the PDFs, guidelines and case law they already own, read them offline, and eventually ask questions that are answered only with verbatim quotes traced to a page. If the sources are silent, the app says so.

The long-term promise is *offline, quote-only, verifiable evidence*. The way to earn it is not to build search and answers first. It is to build a reader that opens files correctly, preserves page anchors, never phones home, and survives malformed input. Everything later depends on that foundation.

The archive proves the idea is buildable. This rebuild deliberately reuses its good parts instead of rewriting them, and deliberately leaves its scope creep behind.

---

## 2. Constraints that shape the plan

1. **Offline is the product.** No account, no telemetry, no required downloads, no network calls in core flows.
2. **Zero budget.** No paid APIs, hosted servers or project-owned keys. Free CI and open-source tooling only.
3. **No model through v1.** No LLM, embeddings, vector index, learned reranker or online AI in the core. AI is a post-1.0, feature-gated experiment behind a measured decision gate.
4. **Evidence first, eventually.** A result is a quote with provenance. The "answer" is a layout of quotes. This is why the viewer must preserve page and character provenance from the start.
5. **Port, do not rewrite.** The archive contains tested code for the viewer. Copy the small pieces; rebuild the shell surface rather than porting a 4,700-line command file.
6. **Small surface.** Every format is a parser attack surface. Core viewer formats ship first; Office/CSV/PPTX are gated additions, not implied by "document viewer".
7. **Boring underneath, calm on top.** A thin Rust shell, one platform boundary, pure TypeScript/Svelte domain logic with unit tests, restrained theming, honest empty and error states.

---

## 3. Intended system shape

For Phase 1, only the first two blocks exist:

```text
hippocodexv2/
├─ Cargo.toml              virtual workspace, trimmed to crates that exist
├─ crates/
│  ├─ core/                shared types, traits (DocumentRenderer/Search/Storage), errors
│  ├─ pdf-engine/          PDFium renderer + lopdf text extraction (feature `pdfium`)
│  ├─ viewer/              pure scheduling logic: scale bucketing, visible range, tiles, LRU, epochs
│  ├─ storage/             SQLite (rusqlite): documents, reading progress, bookmarks, annotations
│  └─ search/              in-document search over extracted text
├─ app/
│  ├─ desktop/             Tauri 2 shell + Svelte 5 frontend (virtualized viewer)
│  │  ├─ src/              Svelte components, styles, TypeScript API
│  │  └─ src-tauri/        minimal Tauri 2 shell: pick, read, dialogs, CSP
│  └─ package.json         pinned web dependencies
├─ scripts/                fetch-pdfium.sh
├─ docs/                   current contracts and research notes
├─ TODO.md                 working checklist
└─ ROADMAP.md              this file
```

Later phases add Rust workspace crates only when a phase needs them: `ingest` (extraction), `index` (BM25), `answer` (quote-only assembly), `bundle`, `study`, `packs`, and `cli`. The webview never parses untrusted archives or chooses arbitrary filesystem paths; the native side owns both.

---

## 4. Phases

### Phase 0 — Foundations *(complete)*

**Goal:** a committed, buildable baseline with no ambiguity about what is authoritative.

- Initial git commit of the new scaffold
- Trim the workspace to members that actually exist; scaffold the Tauri 2 shell with a tiny command set: picker, bounded read, native save dialog
- Strict CSP; no network capability; no plugin surface
- This `ROADMAP.md` and `TODO.md` become the only working plan in the new root

**Exit criteria:** `cargo test` and `npm test` green; empty app window opens on desktop; baseline committed.

### Phase 1 — The document viewer *(v0.1, complete)*

**Goal:** a viewer that is genuinely pleasant and dependable for everyday reading.

Core formats: **PDF, Markdown, plain text/code, images**. Optional, gated later in this phase: CSV/TSV, Excel, DOCX, PPTX.

**1.1 Shell and boundary**
- Native file picker and OS drag-and-drop on desktop
- One platform boundary: approved paths only. The webview sends IDs or paths the native side has already approved, never arbitrary locations.
- Recents with local persistence; clear read-only indication for files opened from disk but not stored. Multiple-document tabs are opt-in in app settings and off by default; when enabled their strip sits in the title bar between the brand and the right-side actions. With tabs off, opening a file replaces the active document.

**1.2 PDF first**
- PDFium in the webview via `pdfium-render` with a pinned native lib; lazy page rendering; zoom/fit; continuous scroll; page navigation and jump-to-page
- Text layer, text selection, in-document search with hit highlighting, document outline
- Keyboard shortcuts, loading and failure states, error boundary that isolates one broken document instead of killing the app
- Password-protected PDF detection + unlock prompt
- Two-page book-spread view, rotation (0/90/180/270), fullscreen (F11)

**1.3 Light formats and reading comfort**
- Markdown (sanitised HTML, code highlighting), text/code with language hints, images with zoom/fit
- Content-based format detection: magic bytes win over extensions
- Four restrained themes — Light, Dark, Sepia, AMOLED — plus Reduce effects; visible focus, labelled controls, reduced motion support
- No cross-document search yet; search inside the open document is enough

**1.4 Optional formats gate**
- CSV/TSV as a bounded text-table preview
- DOCX, XLSX and PPTX as read-only text previews behind a guarded native ZIP boundary
- Defer the archive's visual PPTX stack, slide show, charts and legacy PPT recovery until there is a concrete reason to carry that weight

**Exit criteria for Phase 1**
- Open any core-format file from picker or drag-and-drop
- PDF jump-to-page works from a requested page; in-document search finds hits
- Recents persist; themes and keyboard shortcuts work; core flows usable keyboard-only
- Malformed, empty, textless and wrong-extension files produce useful messages, not crashes
- Automated tests cover detection, page jump, error states and no-network behaviour; CI green on desktop targets

### Phase 2 — Complete reading experience *(v0.1+, complete)*

- Text selection + copy (text layer positioned over rendered pages; PDFium char geometry via `page_text_lines`)
- Highlight annotations (drag-to-create with note, overlay, Notes sidebar tab, delete)
- Bookmarks UI (commands + panel, Ctrl+D / 🔖 button, delete)
- Table of contents (PDFium outline → sidebar Outline tab, indent by level)
- Two-page layout (book spreads), rotation (0/90/180/270), fullscreen (F11/⛶)
- Password-protected PDF detection (lopdf) + unlock prompt
- Search result highlighting overlay on pages (char geometry positions via text layer `<mark>` elements)

### Phase 3 — Library and storage *(v0.2)*

**Goal:** imported sources become durable, inspectable records.

- SQLite schema with migrations, stable IDs, tombstones, `updated_at`, extraction/parser version fields and an `encryption_mode` marker
- Content-addressed immutable copies of original bytes; content-hash dedup; soft delete with trash and undo
- Per-page extraction quality, character counts and parser version stored as bounded native records; page text stays in the viewer
- Library view and notes; virtual folders/tags if needed; two-phase native import with allowlist re-check
- Versioned portable hippobundle export/import with native pickers and round-trip restore

**Exit criteria:** import → reopen → trash → undo works; originals are never modified; restore from an export works; no network calls.

### Phase 4 — Local document tools *(v0.2)*

**Goal:** keep common PDF, image and Word conversions on-device without weakening the library's immutability or no-network rules.

- A Tools workspace holds eleven local converters: the nine from the mature archive plus PDF to Markdown and Markdown to PDF, with a searchable catalog, category filters and an explicit local workflow
- The Tools toggle sits in the bottom sidebar section directly above Trash in both the expanded sidebar and the collapsed rail; the command palette can also open it
- Native pickers and numeric library IDs become opaque handles. Pure Rust converters read no paths and write no files; PDF-to-JPG is the single webview-rendered step and returns only base64 JPEG bytes to native code. Markdown to PDF reads the current saved note text by ID inside native code.
- Outputs are written through native save/folder dialogs. Writes refuse vault originals, recorded source paths and the content-addressed files directory.
- Inputs are capped at 128 MB each / 200 MB per run, 64 files, 5,000 pages, 500 outputs and 32 MB per rendered JPEG. Encrypted PDFs are rejected and no OCR or model runtime is used.

**Exit criteria:** sources are unchanged; no path crosses the IPC boundary; every output uses a native dialog; automated converter, handle and no-network checks pass.

### Phase 5 — Library editing and notes *(v0.3)*

**Goal:** make Hippocodex a place to write and mark up as well as read, without turning disk originals into editable documents.

- Editing is a library-only capability. Created notes are Markdown-only from the moment of creation; imported text records can also be edited. Opened disk originals are never edited in place.
- The library creates notes, opens text records in a bounded editor/preview, and saves each change as a new immutable version through native commands by library ID. The webview sends only IDs and bounded text, never a path.
- Open documents show a toolbar for the capabilities they actually have: text/code/CSV records get a Reading/Editing mode control with Save/Cancel in Editing mode; Markdown also gets an independent Reading/Source view control; library PDFs get colour and highlight/underline/strikeout/note tools; other records get no edit controls.
- Notes gets a dedicated two-pane workspace: a searchable note list with create, sort and view menus beside separate Reading/Source view and Reading/Editing mode controls. The default is Reading view with Editing mode for library notes; unimported disk notes stay read-only until imported.
- PDF marks stay in app-private, page-scoped overlays with normalised page coordinates. They are not flattened into exported PDFs or written into vault originals; soon-to-come study tools can anchor provenance to them later.
- Each library row gains an **Export** action in its three-dot menu. The native side reads the record by ID and writes it through a save dialog using a safe filename; this is the current filesystem escape hatch for notes and other library documents.
- Notes **Export as PDF** appears in the row menu and the editor's **More note actions** menu.
- Canvas/freeform notes are deliberately deferred until text versions and PDF overlays have stable IDs, provenance and export round-trips.

**Exit criteria:** create → edit → reopen → export works for new `.md` notes, while existing `.txt` library files remain editable; imported originals and stored blobs remain immutable; text and annotation records stay within native bounds; no network call is added.

### Phase 6 — Local spaces and settings *(v0.4)*

**Goal:** give one device several independent libraries without adding an account service or any network flow.

- A dedicated settings panel replaces inline sidebar settings. Its own sidebar has Appearance, Notes, Workspaces, Account and About sections. The account toggle at the top of the main sidebar shows the local profile picture, display name and active workspace; the independent Settings button uses a gear icon, sits beside Shortcuts in the bottom-right corner and opens the panel. A Shortcuts panel lists grouped keycaps like the mature archive. Menus, dialogs and panels take focus while open and restore it when they close.
- A local profile is display identity only: a bounded display name and optional small picture stored app-privately outside every library and every backup. No login, password, sync, telemetry or upload is added.
- The existing vault is adopted as the default **Personal** workspace. Further top-level workspaces (Study, Hobbies, Research, and so on) each own a separate app-private vault and content-addressed blob tree. Ordinary library commands resolve the active workspace natively; the webview sends only IDs and names.
- Workspaces scope the library only. The home view remains global and greets the saved display name instead of a generic placeholder. Library recents are workspace-scoped so equal numeric IDs in different vaults cannot cross.
- Export/tool destination guards cover every registered workspace, not just the active one, so a stored original in any library stays immutable. Hippobundles stay v1 and remain local to the active workspace; profile data is never archived.
- Collections and Tags are flat, local labels on library documents. Native commands canonicalize names, resolve case-insensitively and own every label change; the webview sends only display names and record IDs. A Hippobundle can be scoped to one Collection without exposing any storage path.

**Exit criteria:** default Personal workspace opens existing data; creating and switching workspaces isolates libraries; settings tabs work keyboard-only; display name reaches the home greeting; no network call is added.

### Phase 7 — Offline search *(v0.5)*

**Goal:** find a passage in the whole vault, fast.

- Structure-aware chunking with page and character provenance; tables kept intact; extraction quality stored per page
- Tantivy BM25 index treated as disposable and rebuildable; versioned schema; documented rebuild command
- Search-as-you-type with debounce and cancellation, plus bounded edit-distance-1 typo tolerance through native deletion keys and Rust reranking. Phrase queries, field filters, stemming and offline domain dictionaries remain gated.
- Snippets with "open at page"; retrieval eval harness (recall@k, MRR, latency)
- SQLite FTS5 is the fallback if a second index lifecycle proves too costly; the first shipped slice uses it for notes and PDF text layers while the Tantivy decision stays open.

**Exit criteria:** a hit opens the exact page; search stays responsive on a 10k-document vault; index rebuild is deterministic and tested.

### Phase 8 — Extractive answers and evidence *(v0.6)*

**Goal:** feel like an answer engine without generating a word.

- Rule-based query classification and passage scoring; answer templates that arrange verbatim sentences only
- Quote records with document, page, exact offsets, slot, support label and rule version; verifier fails closed on drift, empty or cross-page spans
- Explicit "Not found in your sources" path; evidence panel with support labels (supported / partial / contradicted / not found)
- Visible source scope on every answer; "show retrieved but unused passages"
- Gold set with refusal, false-premise and conflicting-source cases

**Exit criteria:** 100% of displayed answer text resolves to stored source text; zero fabricated citations; support precision and refusal targets met on the gold set.

### Phase 9 — Study tools *(v0.7)*

Highlights with page anchors; quote-only flashcards; spaced repetition; cloze deletion; quiz mode; weak-topic tracking; Anki import/export and Markdown export; citation export (BibTeX/RIS/CSL-JSON).

### Phase 10 — Android companion *(v0.8)*

**Goal:** read and search a desktop-built vault offline on a phone without turning Android into a second full library manager.

**Approach:** Tauri 2 Android. Reuse the Svelte UI, TypeScript domain logic and Rust store behind the existing ID-only boundary. Add a thin Android capability layer for Storage Access Framework import, share/export and app-private storage. Do not start a Kotlin or React Native rewrite, add Tantivy, or enable OCR/models on the phone.

- Ship a signed 64-bit AAB/APK with the mobile capability schema, release CSP and no dev-server origin. Audit the manifest and Tauri config so the offline build has no network permission or network capability.
- Import desktop Hippobundles through the local picker or USB file transfer. Rust validates entries, hashes and caps, copies bytes into app-private storage, and deduplicates by content hash; the webview never sees a desktop path.
- Reuse SQLite, content-addressed originals, versioned notes/annotations and the FTS5 prefix/fuzzy index. No second mobile database, vector index or prebuilt search index until a measured benchmark justifies it.
- Provide a touch-first Library / Notes / Search / Settings shell with larger targets, compact rows and a Performance mode that lowers PDF canvas DPR and lazy-rendering work.
- First-release readers: PDF with page jump, Markdown, text/code and images. Keep Office/ZIP parsing, local converters, OCR and heavy tools desktop-only or hidden.
- Keep note editing behind the same ID + bounded text + revision rule if it is enabled; test stale revisions explicitly on device.

**Exit criteria:** import → open → page jump → full-text search → fuzzy query → note open → share/export works on an emulator and a low-end physical device with network disabled; 10k-chunk search latency, cold start and memory ceilings are recorded with hardware/version details; no `INTERNET` permission, network capability or localhost release CSP; no OCR, model runtime or heavy parser is present in the Android build.

### Phase 11 — Domain packs *(v0.9)*

Medicine first, law second. Packs are declarative data — source lists, section rules, dictionaries, evidence labels, templates, disclaimers, eval sets — never executable code. Guardrails: "study aid, not advice"; freshness warnings; jurisdiction and as-of dates for law.

### Phase 12 — Trust and distribution *(v1.0)*

Passphrase-protected encrypted vaults and encrypted backup/restore, with an explicit offline migration path for existing plaintext vaults; full accessibility pass; installers for Windows/macOS/Linux; signed optional updates off by default; dependency audits, parser fuzzing and an updated threat model. Encryption must cover SQLite, content blobs and their versions.

### Post-1.0 experiments *(gated, not committed)*

Living vault/RSS, opt-in allowlisted online search, sync, WASM plugin API, knowledge-graph view, lecture transcription. AI tiers are considered only after the decision gate: measure vocabulary-gap failures on the gold set, invest in extraction if extraction is the bottleneck, and require the Tier 0 build to pass with every optional dependency absent.

---

## 5. Cross-cutting commitments

- **Provenance from day one.** Stable IDs, page numbers and character offsets even in the viewer phase; they are the seed of later quote verification.
- **Encryption boundary early.** Decide schema and key handling before real user data exists. An encrypted vault must never silently open as plaintext.
- **Backup is not sync.** A portable, inspectable export is a trust feature; sync is a later, opt-in experiment.
- **Version the pipeline.** Record parser, chunker, index schema, rule and pack versions with derived data so answers can be reproduced or invalidated.
- **Security at boundaries.** Guarded ZIP inflation, HTML sanitisation, bounded reads, strict CSP, fuzz targets for parsers, and a `SECURITY.md` that names residual risks instead of claiming zero risk.
- **Honest evaluation.** State the fixture set, hardware, versions, failures and what was not tested. The headline metric is support precision, not citation validity.
- **Accessibility from Phase 1.** Focus, labels, keyboard access, contrast, text scaling, reduced motion.

---

## 6. Budgets *(goals, not guarantees)*

| Area | Target |
|---|---|
| Cold start, desktop | Window usable in about 1–2 s |
| Search-as-you-type | Under about 200 ms on typical vaults |
| Search at 10k documents | p95 under about 300 ms |
| First answer card, once shipped | Under about 1 s |
| Import | Background, bounded, never freezes the UI |
| Network | Zero calls in core flows |
| Install size | Small; no bundled models, ever |

---

## 7. Decision log

| # | Decision | Choice | Date |
|---|---|---|---|
| 1 | Phase order | Viewer first; no search/answers until Phase 1 exits | 2026-12-10 |
| 2 | Plan authority | New root `ROADMAP.md` + `TODO.md`; archive docs are history | 2026-12-10 |
| 3 | Stack | Tauri 2 + Svelte 5 + PDFium (Rust); settled in archive, not reopened | 2026-12-10 |
| 4 | Viewer formats | PDF, Markdown, text/code, images core; Office/CSV gated | 2026-12-10 |
| 5 | Core v1 | No model, embeddings, vector index, learned reranker or online AI | 2026-12-10 |
| 6 | Rebuild strategy | Port small archive files; do not copy the app shell wholesale | 2026-12-10 |
| 7 | Name | Hippocodex (working codename) | 2026-12-10 |
| 8 | DB/search | `rusqlite` and Tantivy are working defaults; confirm in Phases 3–7 | 2026-12-10 |

---

## 8. Milestone summary

| Version | Theme | Headline | Requires model? |
|---|---|---|---|
| v0.1 | Viewer | Open, read and navigate documents offline | No |
| v0.2 | Library | Durable imported vault, notes, trash/undo, backup format | No |
| v0.3 | Editing | Versioned text edits, created notes, PDF annotation overlays | No |
| v0.4 | Local spaces | Dedicated settings, local profile, independent workspace vaults | No |
| v0.5 | Search | Offline page-anchored BM25 search | No |
| v0.6 | Evidence | Quote-only answers with verified provenance | No |
| v0.7 | Study | Verified spans, flashcards, spaced repetition, quizzes | No |
| v0.8 | Android | Offline bundle reader, no network permission | No |
| v0.9 | Packs | Medicine and law as declarative data | No |
| v1.0 | Trust | Encryption, accessibility, installers, audits | No |
| Post-1.0 | Experiments | Online/AI/sync ideas, each separately gated | Optional |

**Rule:** optional AI must never weaken the quote-only Tier 0 guarantee, and the Tier 0 build must keep passing with those dependencies absent.