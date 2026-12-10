<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { listen } from "@tauri-apps/api/event";
  import {
    addBookmark,
    closeDocument,
    createAnnotation,
    deleteAnnotation,
    deleteBookmark,
    engineStatus,
    getOutline,
    listAnnotations,
    listBookmarks,
    listRecent,
    openDocument,
    openDocumentDialog,
    saveReadingPosition,
    searchDocument,
    setRenderEpoch,
    type Annotation,
    type Bookmark,
    type DocumentInfo,
    type EngineStatus,
    type NormalizedRect,
    type OpenResult,
    type OutlineItem,
    type SearchHit,
  } from "./lib/api";
  import Viewer from "./components/Viewer.svelte";
  import Thumbnails from "./components/Thumbnails.svelte";

  type Theme = "light" | "dark" | "sepia";
  type FitMode = "fit-width" | "fit-page" | "custom";
  type Tab = "pages" | "outline" | "bookmarks" | "notes";

  let doc = $state<DocumentInfo | null>(null);
  let currentPage = $state(0);
  let fitMode = $state<FitMode>("fit-width");
  let customZoom = $state(1.0);
  let rotation = $state(0); // clockwise quarter-turns
  let twoPage = $state(false);
  let annotateMode = $state(false);
  let tab = $state<Tab>("pages");
  let showSidebar = $state(true);
  let showFind = $state(false);
  let findQuery = $state("");
  let hits = $state<SearchHit[]>([]);
  let hitIndex = $state(0);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let engine = $state<EngineStatus | null>(null);
  let recent = $state<DocumentInfo[]>([]);
  let outline = $state<OutlineItem[]>([]);
  let bookmarks = $state<Bookmark[]>([]);
  let annotations = $state<Annotation[]>([]);
  let isFullscreen = $state(false);
  let theme = $state<Theme>((localStorage.getItem("hippo-theme") as Theme) || "light");
  let gotoSignal = $state<{ page: number; nonce: number } | null>(null);
  let initialPage = $state(0);
  let initialOffset = $state(0);
  let mainW = $state(0);
  let mainH = $state(0);
  let pageInput = $state("");
  let findInput: HTMLInputElement | undefined = $state();
  let passwordPath = $state<string | null>(null);
  /** Mirror of the server render epoch; bumped to cancel stale queued renders. */
  let epoch = $state(0);
  let passwordInput = $state("");

  function effSize(s: { width: number; height: number }): { w: number; h: number } {
    return rotation % 2 === 1 ? { w: s.height, h: s.width } : { w: s.width, h: s.height };
  }

  /** Width (in pt) the fit-width layout must accommodate. */
  const columnPtW = $derived.by(() => {
    if (!doc || doc.page_sizes.length === 0) return 1;
    const widths = doc.page_sizes.map((s) => effSize(s).w);
    if (!twoPage) return Math.max(...widths);
    // Book spreads: [0], [1+2], [3+4]… — widest spread rules.
    let widest = widths[0];
    for (let i = 1; i < widths.length; i += 2) {
      widest = Math.max(widest, widths[i] + (widths[i + 1] ?? 0));
    }
    return widest;
  });

  const effectiveZoom = $derived.by(() => {
    if (!doc || mainW === 0) return customZoom;
    if (fitMode === "fit-width") return Math.max(0.1, (mainW - 48) / columnPtW);
    if (fitMode === "fit-page") {
      const size = doc.page_sizes[currentPage] ?? doc.page_sizes[0];
      if (!size) return customZoom;
      const e = effSize(size);
      return Math.max(0.1, Math.min((mainW - 48) / e.w, (mainH - 48) / e.h));
    }
    return customZoom;
  });

  const zoomPercent = $derived(Math.round(effectiveZoom * 100));

  /** Bump the server render epoch and mirror it locally (propagates to
   *  PageView/ThumbItem, which regenerate their pdfpage:// URLs). */
  async function bumpEpoch() {
    try {
      epoch = await setRenderEpoch();
    } catch {
      /* worker unavailable; URLs keep the previous epoch */
    }
  }

  // Bump the epoch only when the zoom *bucket* changes (discrete render
  // commits), not on every paging/zoom gesture.
  const SCALE_LADDER = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0];
  function bucketOf(scale: number): number {
    return SCALE_LADDER.reduce(
      (best, b) => (Math.abs(b - scale) < Math.abs(best - scale) ? b : best),
      SCALE_LADDER[0],
    );
  }
  let lastBucket: number | null = null;
  $effect(() => {
    const z = effectiveZoom;
    if (!doc) {
      lastBucket = null;
      return;
    }
    const b = bucketOf(z * (window.devicePixelRatio || 1));
    if (lastBucket !== null && b !== lastBucket) void bumpEpoch();
    lastBucket = b;
  });

  function gotoPage(page: number) {
    if (!doc) return;
    const target = Math.min(Math.max(0, page), doc.page_count - 1);
    // No epoch bump on paging: the worker requeues stale renders at the
    // current epoch, so in-flight images complete instead of 404ing.
    gotoSignal = { page: target, nonce: (gotoSignal?.nonce ?? 0) + 1 };
  }

  let startupAdoptedId: string | null = null;

  /** Adopt a successfully opened document (command result or startup event). */
  async function adoptOpenResult(result: OpenResult) {
    doc = result.info;
    passwordPath = null;
    passwordInput = "";
    currentPage = result.position?.page ?? 0;
    initialPage = result.position?.page ?? 0;
    initialOffset = result.position?.scroll_offset ?? 0;
    rotation = 0;
    annotateMode = false;
    tab = "pages";
    if (result.position) {
      fitMode = "custom";
      customZoom = result.position.zoom;
    } else {
      fitMode = "fit-width";
    }
    hits = [];
    findQuery = "";
    showFind = false;
    void bumpEpoch();
    // Sidecar data for the sidebar tabs (best-effort, non-blocking: the
    // document is already readable; guards against a newer doc winning).
    const docId = result.info.id;
    void Promise.all([
      getOutline().catch(() => [] as OutlineItem[]),
      listBookmarks(docId).catch(() => [] as Bookmark[]),
      listAnnotations(docId).catch(() => [] as Annotation[]),
    ]).then(([o, b, a]) => {
      if (doc?.id !== docId) return;
      outline = o;
      bookmarks = b;
      annotations = a;
    });
  }

  async function openPath(path: string, password?: string) {
    error = null;
    busy = true;
    try {
      const result = await openDocument(path, password);
      await adoptOpenResult(result);
    } catch (e) {
      const msg = String(e);
      if (msg.includes("password protected")) {
        passwordPath = path;
        error = null;
      } else {
        error = msg;
      }
    } finally {
      busy = false;
    }
  }

  async function pickAndOpen() {
    const path = await openDocumentDialog();
    if (path) await openPath(path);
  }

  async function closeCurrent() {
    await closeDocument().catch(() => undefined);
    doc = null;
    hits = [];
    outline = [];
    bookmarks = [];
    annotations = [];
    await refreshRecent();
  }

  async function refreshRecent() {
    try {
      recent = await listRecent(8);
    } catch {
      recent = [];
    }
  }

  function zoomBy(factor: number) {
    fitMode = "custom";
    customZoom = Math.min(8, Math.max(0.1, effectiveZoom * factor));
  }

  function cycleTheme() {
    theme = theme === "light" ? "dark" : theme === "dark" ? "sepia" : "light";
    localStorage.setItem("hippo-theme", theme);
  }

  async function addBookmarkAtCurrent() {
    if (!doc) return;
    const bm: Bookmark = {
      id: crypto.randomUUID(),
      document_id: doc.id,
      page: currentPage,
      label: null,
      created_at: Math.floor(Date.now() / 1000),
    };
    try {
      await addBookmark(bm.id, bm.document_id, bm.page, bm.label);
      bookmarks = [...bookmarks, bm].sort((x, y) => x.page - y.page);
      tab = "bookmarks";
      showSidebar = true;
    } catch (e) {
      error = String(e);
    }
  }

  async function removeBookmark(id: string) {
    try {
      await deleteBookmark(id);
      bookmarks = bookmarks.filter((b) => b.id !== id);
    } catch (e) {
      error = String(e);
    }
  }

  async function handleCreateAnnotation(page: number, rect: NormalizedRect, text: string | null) {
    if (!doc) return;
    const now = Math.floor(Date.now() / 1000);
    const ann: Annotation = {
      id: crypto.randomUUID(),
      document_id: doc.id,
      page,
      kind: "highlight",
      rect,
      color: "#F5D76E",
      text,
      created_at: now,
      updated_at: now,
    };
    try {
      await createAnnotation(ann);
      annotations = [...annotations, ann];
    } catch (e) {
      error = String(e);
    }
  }

  async function removeAnnotation(id: string) {
    try {
      await deleteAnnotation(id);
      annotations = annotations.filter((a) => a.id !== id);
    } catch (e) {
      error = String(e);
    }
  }

  async function toggleFullscreen() {
    if (!("__TAURI_INTERNALS__" in window)) return;
    try {
      const win = getCurrentWindow();
      const next = !(await win.isFullscreen());
      await win.setFullscreen(next);
      isFullscreen = next;
    } catch {
      /* ignore */
    }
  }

  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  function scheduleSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void runSearch(), 300);
  }

  async function runSearch() {
    if (!doc) return;
    try {
      hits = await searchDocument(findQuery);
      hitIndex = 0;
      if (hits.length > 0) gotoPage(hits[0].page);
    } catch (e) {
      error = String(e);
    }
  }

  function stepHit(delta: number) {
    if (hits.length === 0) return;
    hitIndex = (hitIndex + delta + hits.length) % hits.length;
    gotoPage(hits[hitIndex].page);
  }

  function handleKeys(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey;
    const target = e.target as HTMLElement | null;
    const typing =
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target?.isContentEditable;

    if (mod && e.key.toLowerCase() === "o") {
      e.preventDefault();
      void pickAndOpen();
      return;
    }
    if (mod && e.key.toLowerCase() === "f") {
      e.preventDefault();
      showFind = true;
      requestAnimationFrame(() => findInput?.focus());
      return;
    }
    if (e.key === "Escape") {
      showFind = false;
      annotateMode = false;
      return;
    }
    if (e.key === "F11") {
      e.preventDefault();
      void toggleFullscreen();
      return;
    }
    if (!doc || typing) return;

    if (mod && e.key.toLowerCase() === "d") {
      e.preventDefault();
      void addBookmarkAtCurrent();
    } else if (mod && (e.key === "+" || e.key === "=")) {
      e.preventDefault();
      zoomBy(1.25);
    } else if (mod && e.key === "-") {
      e.preventDefault();
      zoomBy(0.8);
    } else if (mod && e.key === "0") {
      e.preventDefault();
      fitMode = "fit-page";
    } else if (mod && e.shiftKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      fitMode = "fit-width";
    } else if (!mod && e.key === "ArrowRight") {
      gotoPage(currentPage + 1);
    } else if (!mod && e.key === "ArrowLeft") {
      gotoPage(currentPage - 1);
    } else if (!mod && e.key === "Home") {
      gotoPage(0);
    } else if (!mod && e.key === "End") {
      gotoPage(doc.page_count - 1);
    }
  }

  onMount(() => {
    void engineStatus()
      .then((s) => (engine = s))
      .catch(() => undefined);
    void refreshRecent();
    if ("__TAURI_INTERNALS__" in window) {
      // Startup hook (HIPPO_OPEN_ON_START) and future file-association opens.
      void listen<OpenResult>("hippo:document-opened", (event) => {
        // The backend re-emits a few times (events are not replayed);
        // adopt each startup document only once.
        if (startupAdoptedId === event.payload.info.id) return;
        startupAdoptedId = event.payload.info.id;
        void adoptOpenResult(event.payload);
      }).catch(() => undefined);
      void getCurrentWindow()
        .onDragDropEvent((event) => {
          if (event.payload.type === "drop") {
            const first = event.payload.paths.find((p) => p.toLowerCase().endsWith(".pdf"));
            if (first) void openPath(first);
          }
        })
        .catch(() => undefined);
    }
  });
</script>

<svelte:window onkeydown={handleKeys} />

<div class="app" data-theme={theme}>
  <header class="toolbar">
    <div class="toolbar-group">
      <button onclick={pickAndOpen} title="Open PDF (Ctrl+O)">📂 Open</button>
      {#if doc}
        <button onclick={closeCurrent} title="Close document">✕ Close</button>
      {/if}
    </div>

    {#if doc}
      <div class="toolbar-group">
        <button onclick={() => gotoPage(currentPage - 1)} disabled={currentPage <= 0}>‹</button>
        <input
          class="page-input"
          value={pageInput || String(currentPage + 1)}
          onfocus={(e) => (pageInput = (e.currentTarget as HTMLInputElement).value)}
          onchange={(e) => {
            const n = Number((e.currentTarget as HTMLInputElement).value);
            if (Number.isFinite(n)) gotoPage(n - 1);
            pageInput = "";
          }}
          onkeydown={(e) => {
            if (e.key === "Enter") (e.currentTarget as HTMLInputElement).blur();
          }}
          aria-label="Page number"
        />
        <span class="muted">/ {doc.page_count}</span>
        <button onclick={() => gotoPage(currentPage + 1)} disabled={currentPage >= doc.page_count - 1}>›</button>
      </div>

      <div class="toolbar-group">
        <button onclick={() => zoomBy(0.8)} title="Zoom out (Ctrl+-)">−</button>
        <span class="zoom-label">{zoomPercent}%</span>
        <button onclick={() => zoomBy(1.25)} title="Zoom in (Ctrl++)">+</button>
        <button class:active-mode={fitMode === "fit-width"} onclick={() => (fitMode = "fit-width")} title="Fit width (Ctrl+Shift+F)">Fit width</button>
        <button class:active-mode={fitMode === "fit-page"} onclick={() => (fitMode = "fit-page")} title="Fit page (Ctrl+0)">Fit page</button>
      </div>

      <div class="toolbar-group">
        <button class:active-mode={showSidebar} onclick={() => (showSidebar = !showSidebar)} title="Toggle sidebar">▦ Sidebar</button>
        <button class:active-mode={twoPage} onclick={() => { twoPage = !twoPage; void bumpEpoch(); }} title="Two-page view">📖 Two-page</button>
        <button onclick={() => { rotation = (rotation + 1) % 4; void bumpEpoch(); }} title="Rotate clockwise ({rotation * 90}°)">⟳ {rotation * 90}°</button>
        <button class:active-mode={annotateMode} onclick={() => (annotateMode = !annotateMode)} title="Highlight tool: drag on a page">🖍 Highlight</button>
        <button onclick={addBookmarkAtCurrent} title="Bookmark this page (Ctrl+D)">🔖</button>
        <button class:active-mode={showFind} onclick={() => (showFind = !showFind)} title="Find (Ctrl+F)">🔍 Find</button>
        <button onclick={toggleFullscreen} title="Fullscreen (F11)">{isFullscreen ? "⛶−" : "⛶"}</button>
      </div>

      <div class="doc-title" title={doc.title ?? doc.id}>
        {doc.title ?? doc.id.split("/").pop()}
      </div>
    {/if}

    <div class="toolbar-group right">
      <button onclick={cycleTheme} title="Theme: {theme}">{theme === "light" ? "☀️" : theme === "dark" ? "🌙" : "📜"}</button>
    </div>
  </header>

  {#if error}
    <div class="error-banner">
      {error}
      <button onclick={() => (error = null)}>Dismiss</button>
    </div>
  {/if}

  {#if passwordPath}
    <div class="warn-banner password-bar">
      <span>🔒 This PDF is password-protected:</span>
      <input
        type="password"
        bind:value={passwordInput}
        placeholder="Password"
        onkeydown={(e) => {
          if (e.key === "Enter" && passwordPath) void openPath(passwordPath, passwordInput);
        }}
      />
      <button onclick={() => passwordPath && void openPath(passwordPath, passwordInput)}>Unlock</button>
      <button onclick={() => (passwordPath = null)}>Cancel</button>
    </div>
  {:else if engine && !engine.library_path}
    <div class="warn-banner">
      No libpdfium found next to the app. Run <code>scripts/fetch-pdfium.sh</code> from the
      project root, or set <code>PDFIUM_LIB_PATH</code>, then restart. Opening may still
      work if a system libpdfium is installed.
    </div>
  {/if}

  {#if showFind && doc}
    <div class="find-bar">
      <input
        bind:this={findInput}
        bind:value={findQuery}
        placeholder="Search in document…"
        oninput={scheduleSearch}
        onkeydown={(e) => {
          if (e.key === "Enter") void runSearch();
        }}
      />
      <button onclick={runSearch}>Search</button>
      {#if hits.length > 0}
        <span class="muted">{hitIndex + 1} / {hits.length} match{hits.length === 1 ? "" : "es"}</span>
        <button onclick={() => stepHit(-1)}>↑ Prev</button>
        <button onclick={() => stepHit(1)}>↓ Next</button>
      {:else if findQuery}
        <span class="muted">No matches</span>
      {/if}
      <button onclick={() => (showFind = false)}>✕</button>
      {#if hits.length > 0}
        <div class="hits">
          {#each hits.slice(0, 60) as hit, i}
            <button class="hit" class:active={i === hitIndex} onclick={() => { hitIndex = i; gotoPage(hit.page); }}>
              <span class="hit-page">p.{hit.page + 1}</span>
              <span class="hit-snippet">{hit.snippet}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <div class="body">
    {#if doc}
      {#if showSidebar}
        <aside class="sidebar">
          <div class="tabs">
            <button class:active-tab={tab === "pages"} onclick={() => (tab = "pages")}>Pages</button>
            <button class:active-tab={tab === "outline"} onclick={() => (tab = "outline")}>Outline</button>
            <button class:active-tab={tab === "bookmarks"} onclick={() => (tab = "bookmarks")}>Bookmarks</button>
            <button class:active-tab={tab === "notes"} onclick={() => (tab = "notes")}>Notes ({annotations.length})</button>
          </div>

          {#if tab === "pages"}
            <Thumbnails info={doc} {currentPage} onSelect={gotoPage} {epoch} />
          {:else if tab === "outline"}
            <div class="side-list">
              {#if outline.length === 0}
                <p class="muted pad">No outline in this PDF.</p>
              {:else}
                {#each outline as item}
                  {#if item.page !== null}
                    <button
                      class="side-row"
                      style="padding-left: {8 + item.level * 16}px"
                      onclick={() => item.page !== null && gotoPage(item.page)}
                    >
                      <span class="side-main">{item.title || "(untitled)"}</span>
                      <span class="muted">p.{item.page + 1}</span>
                    </button>
                  {:else}
                    <div class="side-row static" style="padding-left: {8 + item.level * 16}px">
                      <span class="side-main">{item.title}</span>
                    </div>
                  {/if}
                {/each}
              {/if}
            </div>
          {:else if tab === "bookmarks"}
            <div class="side-list">
              {#if bookmarks.length === 0}
                <p class="muted pad">No bookmarks yet — press Ctrl+D or 🔖 on a page.</p>
              {:else}
                {#each bookmarks as bm (bm.id)}
                  <div class="side-row">
                    <button class="side-main-btn" onclick={() => gotoPage(bm.page)}>
                      🔖 {bm.label ?? `Page ${bm.page + 1}`}
                    </button>
                    <button class="icon-btn" title="Remove bookmark" onclick={() => void removeBookmark(bm.id)}>✕</button>
                  </div>
                {/each}
              {/if}
            </div>
          {:else}
            <div class="side-list">
              {#if annotations.length === 0}
                <p class="muted pad">No highlights yet — enable 🖍 Highlight and drag on a page.</p>
              {:else}
                {#each annotations as ann (ann.id)}
                  <div class="side-row">
                    <button class="side-main-btn" onclick={() => gotoPage(ann.page)}>
                      <span class="swatch" style="background: {ann.color}"></span>
                      p.{ann.page + 1} · {ann.kind}{ann.text ? ` — ${ann.text}` : ""}
                    </button>
                    <button class="icon-btn" title="Delete highlight" onclick={() => void removeAnnotation(ann.id)}>✕</button>
                  </div>
                {/each}
              {/if}
            </div>
          {/if}
        </aside>
      {/if}
      <main class="main" bind:clientWidth={mainW} bind:clientHeight={mainH}>
        <Viewer
          info={doc}
          zoom={effectiveZoom}
          {rotation}
          {twoPage}
          {annotations}
          {annotateMode}
          {gotoSignal}
          {initialPage}
          {initialOffset}
          onPageChange={(p) => (currentPage = p)}
          onPosition={(page, within) => {
            if (doc) void saveReadingPosition(doc.id, page, effectiveZoom, within).catch(() => undefined);
          }}
          onCreateAnnotation={handleCreateAnnotation}
          {epoch}
          highlightQuery={showFind ? findQuery : ""}
        />
      </main>
    {:else}
      <div class="empty">
        <h1>Hippocodex</h1>
        <p>Open a PDF to start reading — or drag &amp; drop one onto this window.</p>
        <button class="primary" onclick={pickAndOpen} disabled={busy}>
          {busy ? "Opening…" : "Open PDF (Ctrl+O)"}
        </button>
        {#if recent.length > 0}
          <h2>Recent</h2>
          <ul class="recent">
            {#each recent as item}
              <li>
                <button onclick={() => item.source_path && void openPath(item.source_path)}>
                  {item.title ?? item.id.split("/").pop()} <span class="muted">({item.page_count} pp.)</span>
                </button>
              </li>
            {/each}
          </ul>
        {/if}
        <p class="muted small">
          Shortcuts: Ctrl+O open · Ctrl+F find · Ctrl+D bookmark · Ctrl+± zoom ·
          Ctrl+0 fit page · Ctrl+Shift+F fit width · F11 fullscreen · ←/→ page · Home/End
        </p>
      </div>
    {/if}
  </div>

  {#if doc}
    <footer class="statusbar">
      <span>Page {currentPage + 1} / {doc.page_count}</span>
      <span>{zoomPercent}%</span>
      {#if rotation !== 0}<span>{rotation * 90}°</span>{/if}
      {#if annotateMode}<span>✏️ Highlight: drag on page</span>{/if}
      {#if doc.author}<span>{doc.author}</span>{/if}
      <span class="spacer-flex"></span>
      <span>Phase 2 viewer</span>
    </footer>
  {/if}
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100vh;
    overflow: hidden;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 12px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    color: var(--text);
    flex-wrap: wrap;
  }
  .toolbar-group {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .toolbar-group.right {
    margin-left: auto;
  }
  .toolbar button,
  .find-bar button,
  .password-bar button {
    background: var(--bg-button);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 10px;
    cursor: pointer;
    font-size: 13px;
  }
  .toolbar button:hover:not(:disabled),
  .find-bar button:hover,
  .password-bar button:hover {
    background: var(--hover);
  }
  .toolbar button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .toolbar button.active-mode {
    background: var(--accent-soft);
    border-color: var(--accent);
  }
  .page-input {
    width: 52px;
    text-align: center;
    background: var(--bg-input);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 4px;
  }
  .zoom-label {
    min-width: 46px;
    text-align: center;
    font-size: 13px;
  }
  .muted {
    color: var(--text-muted);
    font-size: 13px;
  }
  .doc-title {
    font-size: 13px;
    color: var(--text-muted);
    max-width: 320px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .error-banner {
    background: #b3261e;
    color: #fff;
    padding: 8px 12px;
    display: flex;
    gap: 12px;
    align-items: center;
    font-size: 13px;
  }
  .error-banner button {
    margin-left: auto;
  }
  .warn-banner {
    background: var(--accent-soft);
    color: var(--text);
    padding: 8px 12px;
    font-size: 13px;
    border-bottom: 1px solid var(--border);
  }
  .password-bar {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .password-bar input {
    background: var(--bg-input);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 8px;
  }
  .find-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    flex-wrap: wrap;
    position: relative;
  }
  .find-bar input {
    background: var(--bg-input);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 10px;
    width: 280px;
  }
  .hits {
    position: absolute;
    top: 100%;
    right: 12px;
    width: 420px;
    max-height: 320px;
    overflow-y: auto;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 8px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.3);
    z-index: 20;
    display: flex;
    flex-direction: column;
    padding: 6px;
    gap: 2px;
  }
  .hit {
    all: unset;
    cursor: pointer;
    display: flex;
    gap: 10px;
    padding: 6px 8px;
    border-radius: 6px;
    text-align: left;
  }
  .hit:hover,
  .hit.active {
    background: var(--hover);
  }
  .hit-page {
    color: var(--accent);
    font-size: 12px;
    white-space: nowrap;
    padding-top: 1px;
  }
  .hit-snippet {
    font-size: 13px;
    color: var(--text);
  }
  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .sidebar {
    width: 260px;
    flex: none;
    background: var(--bg-panel);
    border-right: 1px solid var(--border);
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 8px 8px 0;
    flex-wrap: wrap;
  }
  .tabs button {
    background: transparent;
    border: 1px solid transparent;
    border-bottom: none;
    color: var(--text-muted);
    border-radius: 6px 6px 0 0;
    padding: 5px 8px;
    cursor: pointer;
    font-size: 12px;
  }
  .tabs button.active-tab {
    background: var(--hover);
    color: var(--text);
    border-color: var(--border);
  }
  .side-list {
    overflow-y: auto;
    padding: 6px 4px;
    min-height: 0;
  }
  .side-list .pad {
    padding: 10px;
  }
  .side-row {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    all: unset;
    cursor: pointer;
    padding: 6px 8px;
    border-radius: 6px;
    color: var(--text);
    font-size: 13px;
    box-sizing: border-box;
  }
  .side-row:hover {
    background: var(--hover);
  }
  .side-row.static {
    cursor: default;
    color: var(--text-muted);
  }
  .side-row.static:hover {
    background: transparent;
  }
  .side-main {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  .side-main-btn {
    all: unset;
    cursor: pointer;
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  .icon-btn {
    all: unset;
    cursor: pointer;
    color: var(--text-muted);
    padding: 2px 6px;
    border-radius: 4px;
  }
  .icon-btn:hover {
    color: var(--text);
    background: var(--bg-button);
  }
  .swatch {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
    border: 1px solid rgba(0, 0, 0, 0.25);
    margin-right: 6px;
    vertical-align: -1px;
  }
  .main {
    flex: 1;
    display: flex;
    min-width: 0;
  }
  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    color: var(--text);
    padding: 24px;
    text-align: center;
  }
  .empty h1 {
    margin: 0;
  }
  .empty h2 {
    margin: 18px 0 4px;
    font-size: 16px;
  }
  .primary {
    background: var(--accent);
    color: #fff;
    border: none;
    border-radius: 8px;
    padding: 10px 22px;
    font-size: 15px;
    cursor: pointer;
  }
  .recent {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .recent button {
    all: unset;
    cursor: pointer;
    padding: 6px 10px;
    border-radius: 6px;
    font-size: 14px;
  }
  .recent button:hover {
    background: var(--hover);
  }
  .small {
    font-size: 12px;
  }
  .statusbar {
    display: flex;
    gap: 16px;
    align-items: center;
    padding: 5px 12px;
    background: var(--bg-panel);
    border-top: 1px solid var(--border);
    color: var(--text-muted);
    font-size: 12px;
  }
  .spacer-flex {
    flex: 1;
  }
</style>
