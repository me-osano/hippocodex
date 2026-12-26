# Hippocodex Roadmap — new build

> **Status:** authoritative plan for the rebuilt project.
> **Date:** 2026-12-10 · **Status snapshot updated:** 2026-12-12
> **Reference only:** `~/Projects/hippocodex/` is a read-only parts bin. Its `ROADMAP.md`, `TODO.md`, `REVIEW.md`, `ARCHITECTURE.md` and `FILELIBRARY.md` explain how the previous build worked and why decisions were made. They are not the plan for this rebuild.

**Tagline:** Your sources, remembered and quoted.

**Rebuild principle:** slowly, one phase at a time. **Phase 1 is a fully functional document viewer.** No phase starts until the previous phase's exit criteria are met.

> **Status snapshot (2026-12-16, v0.2.0):** Phases 0–2 complete; library (Phase 3), tools (Phase 4) and local spaces/settings (Phase 6) shipped; offline search (Phase 7) has shipped Stages 1–3 (chunking, typo tolerance, eval-gated FTS5 retention); editing (Phase 5) has shipped versioned notes with a rich-text (vanilla ProseMirror) editor — task lists, tables, slash/bubble menus, image attachments — with callout/math/Mermaid and imported-record editing still pending. Format breadth (CSV/XLSX/PPTX/EPUB/HTML bounded viewers), focus mode, and encrypted vaults (Phase 12 vault subset) shipped 2026-12-13. §4 below is the original plan text — phase headings and appended status notes carry what actually shipped, and `TODO.md` is the checklist authority for done/not-done.
>
> **Phase-number mapping:** `TODO.md` numbers differ from this file from Phase 3 on — ROADMAP 3 Library = TODO 2, ROADMAP 4 Tools = TODO 3, ROADMAP 5 Editing = TODO 4, ROADMAP 6 Spaces = TODO 5, ROADMAP 7 Search = TODO 6. Later phases align again (evidence/study/Android/packs/trust).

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
6. **Small surface.** Every format is a parser attack surface. Core viewer formats ship first; Office/CSV are gated additions, not implied by "document viewer".
7. **Boring underneath, calm on top.** A thin Rust shell, one platform boundary, pure TypeScript/Svelte domain logic with unit tests, restrained theming, honest empty and error states.

---

## 3. Intended system shape

For Phase 1, only the first two blocks exist:

```text
hippocodexv2/
├─ Cargo.toml              virtual workspace (members below)
├─ crates/
│  ├─ core/                shared types, traits (DocumentRenderer/Search/Storage), errors
│  ├─ document/            PDFium renderer + lopdf extraction (feature `pdfium`); scheduling: scale ladder, visible range, LRU, epochs
│  ├─ storage/             SQLite (rusqlite) per workspace: documents, labels, page_texts, FTS5 index, notes, jobs
│  ├─ search/              in-document search over extracted text
│  ├─ operations/          Hippobundle v1 export/import (+ encryption)
│  └─ tools/               pure-Rust document converters
├─ app/desktop/            Tauri 2 shell + Svelte 5 frontend (viewer, library, tools, notes, settings)
│  ├─ src/                 Svelte components, styles, TypeScript API
│  └─ src-tauri/           worker/protocol/commands; per-platform tauri.<platform>.conf.json bundle libpdfium
├─ scripts/                fetch-pdfium.sh
├─ docs/                   ARCHITECTURE / LIBRARY / SEARCH / DOCTOOLS
├─ TODO.md                 working checklist
└─ ROADMAP.md              this file
```

Later phases add Rust workspace crates only when a phase needs them: `ingest` (extraction), `index` (BM25), `answer` (quote-only assembly), `study`, `packs`, and `cli`. (As built: bundles landed in `operations`, converters in `tools`, and BM25 lives in `storage` as FTS5 — no separate ingest/index crates exist.) The webview never parses untrusted archives or chooses arbitrary filesystem paths; the native side owns both.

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

Core formats: **PDF, Markdown, plain text/code, images**. Optional, gated later in this phase: CSV/TSV, Excel, DOCX.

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
- Six restrained themes — Light, Dark, AMOLED, Paper, Darkish, Whitish — plus Reduce effects (and a settings text-scale); visible focus, labelled controls, reduced motion support
- No cross-document search yet; search inside the open document is enough

**1.4 Optional formats gate**
- CSV/TSV as a bounded text-table preview ✅ shipped (table viewer, auto-delimiter, FTS-indexed)
- DOCX as a read-only text preview behind a guarded native ZIP boundary ✅ shipped (text blocks). XLSX (worksheets), PPTX (native drawn-slide viewer, `docs/PRESENTATION.md`), EPUB (spine-ordered chapters) and HTML (text blocks) also shipped bounded/text-only behind the same guarded ZIP extractor, all FTS-indexed; legacy OLE `.doc` remains rejected
- Presentation viewer shipped natively (drawn slides, text mode, notes, find, slide show); fidelity limits and the LibreOffice-converter alternative are recorded in `docs/PRESENTATION.md`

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

### Phase 3 — Library and storage *(v0.2, complete)*

**Goal:** imported sources become durable, inspectable records.

- SQLite schema (stable content-hash IDs, soft-delete tombstones, per-page extraction quality + parser version); schema versioning is minimal — `PRAGMA user_version` over idempotent DDL, not a step-migration framework. Vault workspaces carry encryption outside the schema (`vault.json` envelope + SQLCipher file format, decision #16); plain workspaces have no marker and open identically
- Content-addressed immutable copies of original bytes; content-hash dedup; soft delete with trash and undo
- Per-page extraction quality, character counts and parser version stored as bounded native records; page text stays in the viewer
- Library view and notes; virtual folders/tags if needed; two-phase native import with allowlist re-check
- Versioned portable hippobundle export/import with native pickers and round-trip restore

**Exit criteria:** import → reopen → trash → undo works; originals are never modified; restore from an export works; no network calls. **Status:** met for the document library; permanent delete also reclaims blob files (shipped later).

### Phase 3a — Distribution basics *(shipped with Phase 3/4)*

- libpdfium bundled via Tauri `bundle.resources` (per-platform config overlays; resolver probes the resource dir first) and real generated app icons. Linux `.deb` build verified to contain the library; macOS/Windows bundles unverified.

### Phase 4 — Local document tools *(v0.2, complete)*

**Goal:** keep common PDF, image and Word conversions on-device without weakening the library's immutability or no-network rules.

- A Tools workspace holds eleven local converters: the nine from the mature archive plus PDF to Markdown and Markdown to PDF, with a searchable catalog, category filters and an explicit local workflow
- The Tools toggle sits in the bottom sidebar section directly above Trash in both the expanded sidebar and the collapsed rail; the command palette can also open it
- Native pickers and content-hash library IDs are the handles (file inputs send picker-approved paths to read bytes at run time). Pure Rust converters read no paths and write no files; PDF-to-JPG renders through the single native PDFium worker (not the webview) and returns JPEG bytes to native code. Markdown to PDF reads picked/library Markdown documents by ID; a notes-by-ID source is still pending.
- Outputs are written through native save/folder dialogs. Writes refuse vault originals, recorded source paths and the content-addressed files directory.
- Inputs are capped at 128 MB each / 200 MB per run, 64 files, 5,000 pages, 500 outputs and 32 MB per rendered JPEG. Encrypted PDFs are rejected and no OCR or model runtime is used.

**Exit criteria:** sources are unchanged; library inputs cross IPC as IDs only; every output uses a native dialog; automated converter, handle and no-network checks pass. **Status:** met (see `docs/DOCTOOLS.md`).

### Phase 5 — Library editing and notes *(v0.3, rich-text shipped)*

**Goal:** make Hippocodex a place to write and mark up as well as read, without turning disk originals into editable documents.

- Editing is a library-only capability. Created notes are Markdown-only from the moment of creation; imported text records can also be edited. Opened disk originals are never edited in place.
- The library creates notes, opens text records in a bounded editor/preview, and saves each change as a new immutable version through native commands by library ID. The webview sends only IDs and bounded text, never a path.
- Open documents show a toolbar for the capabilities they actually have: text/code/CSV records get a Reading/Editing mode control with Save/Cancel in Editing mode; Markdown also gets an independent Reading/Source view control; library PDFs get colour and highlight/underline/strikeout/note tools; other records get no edit controls.
- Notes gets a dedicated two-pane workspace: a searchable note list beside the editor. As built: rich-text only (vanilla ProseMirror, Markdown canonical; Editing/Reading toggle locks editing — no Source/Preview modes by design decision 2026-12-13), list-pane toggle, default mode from editor settings; sort/view menus, imported-text editing, and disk-note import remain pending.
- PDF marks stay in app-private, page-scoped overlays with normalised page coordinates. They are not flattened into exported PDFs or written into vault originals; soon-to-come study tools can anchor provenance to them later.
- Each library row gains an **Export** action in its three-dot menu. The native side reads the record by ID and writes it through a save dialog using a safe filename; this is the current filesystem escape hatch for notes and other library documents.
- Notes **Export as PDF** appears in the row menu and the editor's **More note actions** menu.
- Canvas/freeform notes are deliberately deferred until text versions and PDF overlays have stable IDs, provenance and export round-trips.

**Exit criteria:** create → edit → reopen → export works for new `.md` notes, while existing `.txt` library files remain editable; imported originals and stored blobs remain immutable; text and annotation records stay within native bounds; no network call is added. **Status:** rich-text slice shipped — created notes are separate versioned records (`notes`/`note_versions`, revision-checked saves, `.md` export, image attachments) rather than library documents, because document IDs are content hashes; PDF mark creation covers highlight/underline/strikeout. Imported-record editing, colour picker, Export-as-PDF, and callout/math/Mermaid nodes remain pending. See `TODO.md` Phase 4.

### Phase 6 — Local spaces and settings *(v0.4, mostly shipped)*

**Goal:** give one device several independent libraries without adding an account service or any network flow.

- A dedicated settings panel replaces inline sidebar settings. Its own sidebar has Appearance, Editor, Reading, Workspaces, Account and About sections. As built: gear button in the sidebar footer utilities (plus Ctrl+, and a palette entry) opens it; the account/workspace switcher sits at the bottom of the sidebar. A Shortcuts panel is **not** built — shortcuts appear as hints on controls and in the palette. The settings panel takes focus on open; general focus-restore is partial.
- A local profile is display identity only: a bounded display name and optional small picture stored app-privately outside every library and every backup. No login, password, sync, telemetry or upload is added.
- The existing vault is adopted as the default **Personal** workspace. Further top-level workspaces (Study, Hobbies, Research, and so on) each own a separate app-private vault and content-addressed blob tree. Ordinary library commands resolve the active workspace natively; the webview sends only IDs and names.
- Workspaces scope the library only. The home view remains global and greets the saved display name instead of a generic placeholder. Library recents are workspace-scoped so equal numeric IDs in different vaults cannot cross.
- Export/tool destination guards cover every registered workspace, not just the active one, so a stored original in any library stays immutable. Hippobundles stay v1 and remain local to the active workspace; profile data is never archived.
- Collections and Tags are flat, local labels on library documents. Native commands canonicalize names, resolve case-insensitively and own every label change; the webview sends only display names and record IDs. A Hippobundle can be scoped to one Collection without exposing any storage path.

**Exit criteria:** default Personal workspace opens existing data; creating and switching workspaces isolates libraries; settings tabs work keyboard-only; display name reaches the home greeting; no network call is added. **Status:** met except the full keyboard-only audit, per-workspace settings persistence (settings are global localStorage today), and the avatar picture chooser (display supported, chooser not wired).

### Phase 7 — Offline search *(v0.5, Stages 1–3 shipped)*

**Goal:** find a passage in the whole vault, fast.

- Structure-aware chunking with page and character provenance; tables kept intact; extraction quality stored per page
- FTS5 BM25 index inside SQLite (decided over Tantivy — see `docs/SEARCH.md`): disposable and rebuildable from `page_texts`, versioned schema (`user_version`), storage-level rebuild command; Tantivy is revisited only on a measured Stage-3 benchmark deficit
- Search-as-you-type shipped (150 ms debounce in Library and palette; frontend generation-guard cancellation, backend interrupt still open). Typo tolerance shipped in Stage 3 (trigram candidates + bounded edit distance, only-on-miss fallback). Porter stemming since Stage 1; phrase/field query syntax since Stage 2; offline domain dictionaries remain gated.
- Snippets with "open at page"; retrieval eval harness (recall@k, MRR, latency)
- FTS5 shipped behind the library-search signature (former SQL `LIKE` kept as in-code fallback): Stage 1 page rows → Stage 2 query syntax + notes (`origin` column) → Stage 3 per-chunk rows with char provenance + trigram typo fallback. Eval harness: recall@10/MRR 1.000 (synthetic); Tantivy gate evaluated — FTS5 retained (release 10k worst-case 198 ms < 300 ms goal).

**Exit criteria:** a hit opens the exact page; search stays responsive on a 10k-document vault; index rebuild is deterministic and tested. **Status:** hit→page ✅, deterministic rebuild tested ✅, 10k-doc latency measured (198 ms worst-case in release; 1k-doc worst case 42 ms).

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

Passphrase-protected encrypted vaults and encrypted backup/restore, with an explicit offline migration path for existing plaintext vaults — **vault subset shipped 2026-12-13** (SQLCipher database + HCBL blobs/attachments, Argon2id-wrapped data key, resumable in-place conversion; see decision #16). Remaining: full accessibility pass; installers for Windows/macOS/Linux; signed optional updates off by default; dependency audits, parser fuzzing and an updated threat model. Encryption covers SQLite, content blobs and attachments (versions live in the DB).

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
| 9 | Search engine | **FTS5 first** behind the storage search API; Tantivy only on a measured Stage-3 deficit (supersedes #8 for search) | 2026-12-12 |
| 10 | Notes storage | Created notes are separate versioned records (`notes`/`note_versions`), not library documents — content-hash IDs cannot survive edits | 2026-12-12 |
| 11 | Distribution | Bundle libpdfium via per-platform Tauri resource overlays; Linux `.deb` verified, macOS/Windows unverified | 2026-12-12 |
| 12 | Word support | `.docx` viewer via guarded native ZIP/XML text-block parsing (as in the archive build); legacy OLE `.doc` rejected | 2026-12-12 |
| 13 | Stored kind | Explicit `documents.kind` (schema v3); blob-path opens must never overwrite stored filename/kind | 2026-12-12 |
| 14 | Format breadth | CSV/XLSX/PPTX/EPUB/HTML bounded viewers behind guarded extractors; FTS corpus indexing; packages routed by content | 2026-12-13 |
| 15 | Focus mode | Ctrl+Shift+F fills the window with the open document (reader/document/notes); Esc exits context-aware | 2026-12-13 |
| 16 | Encrypted vault | SQLCipher DB + HCBL blobs/attachments, Argon2id-wrapped data key (`vault.json`), resumable in-place conversion, unlock screen/lock/change-passphrase | 2026-12-13 |

---

## 8. Milestone summary

| Version | Theme | Headline | Requires model? | Status (2026-12-12) |
|---|---|---|---|---|
| v0.1 | Viewer | Open, read and navigate documents offline | No | Complete |
| v0.2 | Library | Durable imported vault, notes, trash/undo, backup format | No | Complete (incl. tools) |
| v0.3 | Editing | Versioned text edits, created notes, PDF annotation overlays | No | Rich-text shipped |
| v0.4 | Local spaces | Dedicated settings, local profile, independent workspace vaults | No | Mostly shipped |
| v0.5 | Search | Offline page-anchored BM25 search | No | Stages 1–3 shipped |
| v0.6 | Evidence | Quote-only answers with verified provenance | No |
| v0.7 | Study | Verified spans, flashcards, spaced repetition, quizzes | No |
| v0.8 | Android | Offline bundle reader, no network permission | No |
| v0.9 | Packs | Medicine and law as declarative data | No |
| v1.0 | Trust | Encryption, accessibility, installers, audits | No |
| Post-1.0 | Experiments | Online/AI/sync ideas, each separately gated | Optional |

**Rule:** optional AI must never weaken the quote-only Tier 0 guarantee, and the Tier 0 build must keep passing with those dependencies absent.