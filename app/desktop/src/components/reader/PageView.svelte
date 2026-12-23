<script lang="ts">
  import {
    pageUrl,
    tileUrl,
    type Annotation,
    type NormalizedPoint,
    type NormalizedRect,
    type TextChar,
    type TextLine,
    type TileRect,
  } from "../../lib/api";
  import { MARK_PALETTE, markColorWithOpacity } from "../../lib/marks";
  import { getCurrentWindow } from "@tauri-apps/api/window";

  import "../../styles/viewer.css";

  interface Props {
    page: number;
    /** Display zoom; the rendered image is re-requested when it changes. */
    zoom: number;
    /** Clockwise quarter-turns 0..3 applied by the renderer. */
    rotation: number;
    width: number;
    height: number;
    top: number;
    left: number;
    /** Annotations on this page (normalized rects, rendered as overlays). */
    annotations: Annotation[];
    /** Active annotate-mode kind ("sticky_note" places by click). */
    annotateKind?: string;
    annotateMode: boolean;
    annotateLabel?: string;
    onCreateAnnotation: (
      rect: NormalizedRect,
      text: string | null,
      color?: string,
      opacity?: number,
      strokes?: NormalizedPoint[],
    ) => void;
    /** Group rows selected for the mark popover (all pages); rendered
     *  only on the page of its first row. */
    selectedMarks?: Annotation[] | null;
    onSelectMark?: (ann: Annotation) => void;
    onUpdateMarks?: (
      ids: string[],
      patch: { color?: string; opacity?: number; note?: string | null },
    ) => void;
    onDeleteMarks?: (ids: string[]) => void;
    onCloseMarkPopover?: () => void;
    /** Colour/opacity defaults for the drag-draft editor. */
    draftMarkDefaults?: { color: string; opacity: number };
    /** Worker priority: 1 = in core viewport, 2 = overscan. */
    priority?: number;
    /** Render epoch (server mirror); changing it regenerates image URLs. */
    epoch?: number;
    /** Extracted text lines for the selectable/search overlay (unrotated rects). */
    textLines?: TextLine[];
    /** Active find query; matching line segments are highlighted. */
    highlightQuery?: string;
    /** Custom-selection boxes for this page (display space, normalized). */
    selectionRects?: NormalizedRect[];
    /** Visible portion of this page in display points (final rotation
     *  space); drives the tile plane when the full-page render
     *  under-supplies device pixels (deep zoom past the pixel cap). */
    visibleRect?: TileRect | null;
  }

  let {
    page,
    zoom,
    rotation,
    width,
    height,
    top,
    left,
    annotations,
    annotateMode,
    annotateKind = "",
    onCreateAnnotation,
    selectedMarks = null,
    onSelectMark,
    onUpdateMarks,
    onDeleteMarks,
    onCloseMarkPopover,
    draftMarkDefaults,
    priority = 2,
    epoch = 0,
    textLines = [],
    highlightQuery = "",
    selectionRects = [],
    annotateLabel = "Highlight",
    visibleRect = null,
  }: Props = $props();

  let loUrl = $state<string | null>(null);
  let hiUrl = $state<string | null>(null);
  let hiReady = $state(false);
  let error = $state<string | null>(null);
  let retryTick = $state(0);
  /** Device px per point of the loaded hi-res bitmap (0 = unknown). */
  let suppliedScale = $state(0);

  // Hi-res render scale: WebKitGTK can under-report
  // devicePixelRatio (wrong initial monitor scaling), starving the
  // bitmap below device pixels and making pages look soft next to
  // native viewers. Take the better of JS DPR and Tauri's native
  // window scale factor, plus a 1.25× supersample the browser
  // downscales (downscaling sharpens; upscaling blurs). The pixel
  // budget in the renderer still caps total size. Kept in sync with
  // the bucket mirror in PdfReader.svelte.
  const RENDER_SUPERSAMPLE = 1.25;
  let cachedScaleFactor: Promise<number> | null = null;
  let lastScaleFactor = 1;
  function nativeScaleFactor(): Promise<number> {
    cachedScaleFactor ??= getCurrentWindow()
      .scaleFactor()
      .then((sf) => (typeof sf === "number" && sf > 0 ? sf : 1))
      .catch(() => 1);
    return cachedScaleFactor;
  }

  // Monitor/scale changes (window dragged to another display) should
  // re-request the hi-res bitmap at the new factor.
  $effect(() => {
    const onResize = async () => {
      cachedScaleFactor = null;
      const sf = await nativeScaleFactor();
      if (sf !== lastScaleFactor) {
        lastScaleFactor = sf;
        retryTick++;
      }
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  });

  // Progressive render: request a low-res bucket first (priority+1) so the
  // page paints fast, then swap in the full-res bucket when it loads.
  // The epoch is an effect dep: after a bump, URLs are regenerated with
  // the new epoch embedded (stale-epoch renders are dropped by the worker).
  $effect(() => {
    const p = page;
    const z = zoom;
    const r = rotation;
    const prio = priority;
    void epoch;
    void retryTick;
    // Keep the previous bitmap on screen while the new scale renders
    // (it stretches briefly, like pdf.js viewers) instead of blanking
    // to the placeholder on every zoom change.
    error = null;
    suppliedScale = 0;
    let cancelled = false;
    (async () => {
      try {
        const dpr = window.devicePixelRatio || 1;
        const sf = await nativeScaleFactor();
        if (cancelled) return;
        lastScaleFactor = sf;
        const hiScale = z * Math.max(dpr, sf) * RENDER_SUPERSAMPLE;
        const loScale = Math.max(0.25, hiScale / 4);
        const [lo, hi] = await Promise.all([
          pageUrl(p, loScale, r, Math.min(3, prio + 1)),
          pageUrl(p, hiScale, r, prio),
        ]);
        if (cancelled) return;
        loUrl = lo;
        hiUrl = hi;
        hiReady = lo === hi;
      } catch (e) {
        if (!cancelled) error = String(e);
      }
    })();
    return () => {
      cancelled = true;
    };
  });

  function onHiError() {
    // Stale-epoch drop (404) races self-heal by regenerating fresh URLs.
    if (retryTick < 2) retryTick++;
    else error = "Image failed to load";
  }

  function onHiLoad(e: Event) {
    hiReady = true;
    const nw = (e.currentTarget as HTMLImageElement).naturalWidth;
    const ptW = zoom > 0 ? width / zoom : 0;
    if (nw > 0 && ptW > 0) suppliedScale = nw / ptW;
  }

  // --- Tile plane -------------------------------------------------------
  // The full-page render is pixel-budget capped; past that cap (deep
  // zoom) tiles at the exact demand scale sharpen the visible region.
  // Engagement is measured, not assumed: suppliedScale comes from the
  // loaded bitmap's natural width, demand from zoom × device ratio.
  // Caveat: tiles carry no AcroForm data (matrix path), so on form
  // pages a tile covering a filled field hides its value (the sharp
  // base underneath would show it). Skipping tiles on form pages
  // needs an engine-side detection signal — TODO if forms matter.
  const TILE_PX = 512;
  interface PaintTile {
    ix: number;
    iy: number;
    rect: TileRect;
  }
  let tiles = $state<(PaintTile & { url: string })[]>([]);
  let tileReady = $state<Record<string, boolean>>({});

  const tileGrid = $derived.by((): { key: string; demand: number; tiles: PaintTile[] } | null => {
    if (!visibleRect || suppliedScale <= 0 || zoom <= 0) return null;
    const demand = zoom * Math.max(window.devicePixelRatio || 1, lastScaleFactor);
    if (suppliedScale >= demand * 0.98) return null;
    const pagePtW = width / zoom;
    const pagePtH = height / zoom;
    const span = TILE_PX / demand;
    const bleed = 1 / demand;
    const range = (margin: number) => ({
      ix0: Math.max(0, Math.floor(visibleRect.x / span) - margin),
      iy0: Math.max(0, Math.floor(visibleRect.y / span) - margin),
      ix1: Math.floor((visibleRect.x + visibleRect.width) / span) + margin,
      iy1: Math.floor((visibleRect.y + visibleRect.height) / span) + margin,
    });
    let r = range(1);
    if ((r.ix1 - r.ix0 + 1) * (r.iy1 - r.iy0 + 1) > 64) r = range(0);
    const list: PaintTile[] = [];
    for (let iy = r.iy0; iy <= r.iy1; iy++) {
      for (let ix = r.ix0; ix <= r.ix1; ix++) {
        const x0 = Math.max(0, ix * span - bleed);
        const y0 = Math.max(0, iy * span - bleed);
        const x1 = Math.min(pagePtW, (ix + 1) * span + bleed);
        const y1 = Math.min(pagePtH, (iy + 1) * span + bleed);
        if (x1 > x0 && y1 > y0) {
          list.push({ ix, iy, rect: { x: x0, y: y0, width: x1 - x0, height: y1 - y0 } });
        }
      }
    }
    if (!list.length) return null;
    return {
      key: `${page}|${rotation}|${demand.toFixed(3)}|${r.ix0}-${r.ix1}|${r.iy0}-${r.iy1}`,
      demand,
      tiles: list,
    };
  });

  $effect(() => {
    void epoch;
    void retryTick;
    const grid = tileGrid;
    if (!grid) {
      tiles = [];
      return;
    }
    let cancelled = false;
    (async () => {
      try {
        const urls = await Promise.all(
          grid.tiles.map((t) => tileUrl(page, t.rect, grid.demand, rotation, priority, t.ix, t.iy)),
        );
        if (cancelled) return;
        tiles = grid.tiles.map((t, i) => ({ ...t, url: urls[i] }));
        tileReady = {};
      } catch {
        if (!cancelled) tiles = [];
      }
    })();
    return () => {
      cancelled = true;
    };
  });

  // --- Text layer -------------------------------------------------------
  // TextLine rects are in unrotated-page space; rotate them into the
  // displayed orientation (x right, y down, origin top-left).
  function rotateRect(r: NormalizedRect, rot: number): NormalizedRect {
    const { x, y, width: w, height: h } = r;
    switch (((rot % 4) + 4) % 4) {
      case 1:
        return { x: 1 - (y + h), y: x, width: h, height: w };
      case 2:
        return { x: 1 - (x + w), y: 1 - (y + h), width: w, height: h };
      case 3:
        return { x: y, y: 1 - (x + w), width: h, height: w };
      default:
        return r;
    }
  }

  const rotatedLines = $derived(
    textLines.map((l) => ({
      rect: rotateRect(l.rect, rotation),
      text: l.text,
      chars: (l.chars ?? []).map((c) => ({
        rect: rotateRect(c.rect, rotation),
        text: c.text,
      })),
    })),
  );

  // Find matches are boxed from per-character geometry — the same
  // source custom selection uses — instead of <mark> inside
  // scaleX-stretched spans, whose glyph drift in proportional fonts
  // could offset the highlight from the rendered page text.
  const findBoxes = $derived.by((): NormalizedRect[] => {
    const needle = [...highlightQuery.trim().toLowerCase()];
    if (!needle.length) return [];
    const out: NormalizedRect[] = [];
    for (const line of rotatedLines) {
      const chars: TextChar[] = line.chars.length
        ? line.chars
        : [...line.text].map((text, i, arr) => {
            const w = line.rect.width / Math.max(1, arr.length);
            return {
              rect: { x: line.rect.x + i * w, y: line.rect.y, width: w, height: line.rect.height },
              text,
            };
          });
      // Code-point search with per-char index mapping (char texts are
      // normally single code points, but astral chars span two
      // UTF-16 units and the flattened mapping keeps them aligned).
      const cps: string[] = [];
      const cpToChar: number[] = [];
      chars.forEach((c, ci) => {
        for (const cp of c.text) {
          cps.push(cp.toLowerCase());
          cpToChar.push(ci);
        }
      });
      for (let i = 0; i + needle.length <= cps.length; ) {
        let hit = true;
        for (let k = 0; k < needle.length; k++) {
          if (cps[i + k] !== needle[k]) {
            hit = false;
            break;
          }
        }
        if (!hit) {
          i++;
          continue;
        }
        const from = cpToChar[i];
        const to = cpToChar[i + needle.length - 1];
        let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
        for (let ci = from; ci <= to; ci++) {
          const r = chars[ci].rect;
          x0 = Math.min(x0, r.x);
          y0 = Math.min(y0, r.y);
          x1 = Math.max(x1, r.x + r.width);
          y1 = Math.max(y1, r.y + r.height);
        }
        if ([x0, y0, x1, y1].every(Number.isFinite)) {
          const bx = Math.min(1, Math.max(0, x0));
          const by = Math.min(1, Math.max(0, y0));
          const bw = Math.min(1 - bx, Math.max(0, x1 - x0));
          const bh = Math.min(1 - by, Math.max(0, y1 - y0));
          if (bw > 0 && bh > 0) out.push({ x: bx, y: by, width: bw, height: bh });
        }
        i += needle.length;
      }
    }
    return out;
  });

  // PDF.js-style glyph alignment: stretch each line's browser text to
  // the PDF line width via scaleX, measured from the laid-out span.
  // Transforms don't affect scrollWidth, so re-running is idempotent.
  let pageEl: HTMLDivElement | undefined = $state();
  $effect(() => {
    void rotatedLines;
    void width;
    void height;
    const root = pageEl;
    if (!root) return;
    const spans = root.querySelectorAll<HTMLElement>(".tline");
    spans.forEach((el, i) => {
      const line = rotatedLines[i];
      const natural = el.scrollWidth;
      if (!line || natural <= 0) return;
      const target = line.rect.width * width;
      if (target <= 0) return;
      const scale = Math.min(2.5, Math.max(0.4, target / natural));
      el.style.transform = `scaleX(${scale.toFixed(4)})`;
    });
  });

  // --- Highlight creation by dragging on the page ----------------------
  let draft = $state<NormalizedRect | null>(null);
  let noteText = $state("");
  let showEditor = $state(false);
  let dragStart: { x: number; y: number } | null = null;
  // Freehand ink: points captured live, then the drag-draft editor
  // (colour/opacity/note) confirms it as a Drawing mark.
  let inkPoints = $state<NormalizedPoint[] | null>(null);
  let pendingInk = $state<NormalizedPoint[] | null>(null);

  function toNormalized(e: PointerEvent, el: HTMLElement): { x: number; y: number } {
    const rect = el.getBoundingClientRect();
    return {
      x: Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width)),
      y: Math.min(1, Math.max(0, (e.clientY - rect.top) / rect.height)),
    };
  }

  // Click (not drag) hit-testing for existing marks: marks stay
  // pointer-events:none so text selection starting on highlighted
  // glyphs keeps working; a stationary click picks the topmost mark
  // box under the pointer instead.
  let downPos: { x: number; y: number } | null = null;
  let draftColor = $state("#7FD3FF");
  let draftOpacity = $state(0.4);

  $effect(() => {
    if (showEditor) {
      draftColor = draftMarkDefaults?.color ?? "#7FD3FF";
      draftOpacity = draftMarkDefaults?.opacity ?? 0.4;
    }
  });

  function onPointerDown(e: PointerEvent) {
    downPos = { x: e.clientX, y: e.clientY };
    if (!annotateMode || e.button !== 0) return;
    const el = e.currentTarget as HTMLElement;
    const pos = toNormalized(e, el);
    // Freehand drawing: capture the stroke live, confirm on release.
    if (annotateKind === "drawing") {
      draftColor = draftMarkDefaults?.color ?? "#FF8A80";
      draftOpacity = draftMarkDefaults?.opacity ?? 1;
      inkPoints = [pos];
      pendingInk = null;
      showEditor = false;
      el.setPointerCapture(e.pointerId);
      return;
    }
    // Sticky notes place by click: fixed 18px box, editor opens at once.
    if (annotateKind === "sticky_note" || annotateKind === "note") {
      const rect = el.getBoundingClientRect();
      draft = {
        x: pos.x,
        y: pos.y,
        width: rect.width > 0 ? 18 / rect.width : 0.03,
        height: rect.height > 0 ? 18 / rect.height : 0.02,
      };
      noteText = "";
      showEditor = true;
      return;
    }
    dragStart = pos;
    draft = { x: pos.x, y: pos.y, width: 0, height: 0 };
    showEditor = false;
    el.setPointerCapture(e.pointerId);
  }

  function handleMarkClick(e: PointerEvent) {
    const target = e.target as HTMLElement | null;
    if (target?.closest(".ann-popover, .ann-editor")) return;
    const root = pageEl;
    if (!root) return;
    const els = [...root.querySelectorAll<HTMLElement>(".ann[data-ann-id]")].reverse();
    for (const el of els) {
      const r = el.getBoundingClientRect();
      if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
        const ann = annotations.find((a) => a.id === el.dataset.annId);
        if (ann) onSelectMark?.(ann);
        return;
      }
    }
    onCloseMarkPopover?.();
  }

  function onPointerMove(e: PointerEvent) {
    if (inkPoints) {
      const el = e.currentTarget as HTMLElement;
      const pos = toNormalized(e, el);
      const last = inkPoints[inkPoints.length - 1];
      if (Math.hypot(pos.x - last.x, pos.y - last.y) > 0.0012) {
        inkPoints = [...inkPoints, pos];
      }
      return;
    }
    if (!dragStart || !draft) return;
    const el = e.currentTarget as HTMLElement;
    const pos = toNormalized(e, el);
    draft = {
      x: Math.min(dragStart.x, pos.x),
      y: Math.min(dragStart.y, pos.y),
      width: Math.abs(pos.x - dragStart.x),
      height: Math.abs(pos.y - dragStart.y),
    };
  }

  function onPointerUp(e: PointerEvent) {
    if (inkPoints) {
      const pts = inkPoints.length === 1 ? [inkPoints[0], inkPoints[0]] : inkPoints;
      inkPoints = null;
      pendingInk = pts;
      const pad = 0.003;
      const xs = pts.map((p) => p.x);
      const ys = pts.map((p) => p.y);
      const x0 = Math.max(0, Math.min(...xs) - pad);
      const y0 = Math.max(0, Math.min(...ys) - pad);
      draft = {
        x: x0,
        y: y0,
        width: Math.min(1 - x0, Math.max(...xs) + pad - x0),
        height: Math.min(1 - y0, Math.max(...ys) + pad - y0),
      };
      noteText = "";
      showEditor = true;
      return;
    }
    if (!annotateMode) {
      const down = downPos;
      downPos = null;
      if (down && Math.hypot(e.clientX - down.x, e.clientY - down.y) < 5) {
        handleMarkClick(e);
      }
      return;
    }
    if (!draft) return;
    dragStart = null;
    if (draft.width < 0.005 || draft.height < 0.002) {
      draft = null;
      return;
    }
    noteText = "";
    showEditor = true;
  }

  function saveDraft() {
    if (!draft) return;
    onCreateAnnotation(
      draft,
      noteText.trim() ? noteText.trim() : null,
      draftColor,
      draftOpacity,
      pendingInk ?? undefined,
    );
    draft = null;
    pendingInk = null;
    showEditor = false;
  }

  function cancelDraft() {
    draft = null;
    pendingInk = null;
    showEditor = false;
  }

  function cancelInk() {
    inkPoints = null;
    pendingInk = null;
    draft = null;
    showEditor = false;
  }

  function pct(v: number): string {
    return `${(v * 100).toFixed(3)}%`;
  }

  // Render boxes per quad when geometry carries quads (one div per
  // line quad), else the single envelope rect.
  function annBoxes(
    ann: Annotation,
  ): { rect: NormalizedRect; quad: import("../../lib/api").NormalizedQuad | null }[] {
    if (ann.quads && ann.quads.length > 0) {
      return ann.quads.map((q) => {
        const xs = [q.x1, q.x2, q.x3, q.x4];
        const ys = [q.y1, q.y2, q.y3, q.y4];
        const x = Math.min(...xs);
        const y = Math.min(...ys);
        return {
          rect: { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y },
          quad: q,
        };
      });
    }
    return [{ rect: ann.rect, quad: null }];
  }

  function quadClip(
    q: import("../../lib/api").NormalizedQuad,
    env: NormalizedRect,
  ): string {
    const px = (x: number) => `${(((x - env.x) / env.width) * 100).toFixed(2)}%`;
    const py = (y: number) => `${(((y - env.y) / env.height) * 100).toFixed(2)}%`;
    // CSS polygon needs boundary order (UL → UR → LR → LL), not the
    // PDF spec's QuadPoints order (UL, UR, LL, LR) — the spec order
    // would self-intersect into a bowtie.
    return `polygon(${px(q.x1)} ${py(q.y1)}, ${px(q.x2)} ${py(q.y2)}, ${px(q.x4)} ${py(q.y4)}, ${px(q.x3)} ${py(q.y3)})`;
  }

  // Mark popover: shown on this page when the selected group starts here.
  const popoverMarks = $derived(
    selectedMarks && selectedMarks[0]?.page === page ? selectedMarks : null,
  );
  const popoverKey = $derived(
    popoverMarks ? (popoverMarks[0].group_id ?? popoverMarks[0].id) : null,
  );
  let popNote = $state("");
  let popNoteFor: string | null = null;
  $effect(() => {
    if (popoverKey && popoverKey !== popNoteFor) {
      popNoteFor = popoverKey;
      popNote = popoverMarks?.[0]?.note ?? "";
    }
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={pageEl}
  data-page={page}
  class="page"
  class:annotating={annotateMode}
  style="top: {top}px; left: {left}px; width: {width}px; height: {height}px;"
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  onpointercancel={cancelInk}
>
  {#if error}
    <div class="page-error">Could not render page {page + 1}: {error}</div>
  {:else if loUrl}
    <img
      class="lo"
      src={loUrl}
      alt="Page {page + 1}"
      draggable="false"
      onerror={(e) => {
        const img = e.currentTarget as HTMLImageElement;
        error = `Image failed to load (naturalWidth=${img.naturalWidth}): ${loUrl}`;
      }}
    />
    {#if hiUrl && hiUrl !== loUrl}
      <img
        class="hi"
        class:ready={hiReady}
        src={hiUrl}
        alt=""
        draggable="false"
        onload={onHiLoad}
        onerror={onHiError}
      />
    {/if}
    {#each tiles as t (t.ix + "," + t.iy)}
      <img
        class="tile"
        class:ready={tileReady[t.ix + "," + t.iy]}
        src={t.url}
        alt=""
        draggable="false"
        style="left: {t.rect.x * zoom}px; top: {t.rect.y * zoom}px; width: {t.rect.width *
          zoom}px; height: {t.rect.height * zoom}px;"
        onload={() => (tileReady = { ...tileReady, [t.ix + "," + t.iy]: true })}
      />
    {/each}
  {:else}
    <div class="page-placeholder">Rendering page {page + 1}…</div>
  {/if}

  {#if rotatedLines.length > 0}
    <div class="text-layer" class:off={annotateMode}>
      {#each rotatedLines as line, li (li)}
        <span
          class="tline"
          style="left: {pct(line.rect.x)}; top: {pct(line.rect.y)}; width: {pct(
            line.rect.width,
          )}; height: {pct(line.rect.height)}; font-size: {Math.max(
            6,
            line.rect.height * height,
          )}px;"
        >{line.text}</span>
      {/each}
      {#each findBoxes as fb, fi (fi)}
        <div
          class="find-box"
          style="left: {pct(fb.x)}; top: {pct(fb.y)}; width: {pct(fb.width)}; height: {pct(
            fb.height,
          )};"
        ></div>
      {/each}
    </div>
  {/if}

  {#each selectionRects as sr, si (si)}
    <div
      class="sel-box"
      style="left: {pct(sr.x)}; top: {pct(sr.y)}; width: {pct(sr.width)}; height: {pct(
        sr.height,
      )};"
    ></div>
  {/each}

  {#each annotations as ann (ann.id)}
    {#if ann.kind === "drawing" && (ann.strokes?.length ?? 0) > 0}
      <svg class="ann-ink" viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
        <polyline
          points={ann.strokes!.map((p) => `${p.x},${p.y}`).join(" ")}
          fill="none"
          stroke={markColorWithOpacity(ann.color, ann.opacity ?? 1)}
          stroke-width="2"
          vector-effect="non-scaling-stroke"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    {/if}
    {#each annBoxes(ann) as box, bi (bi)}
      <div
        class="ann"
        class:kind-drawing={ann.kind === "drawing"}
        class:kind-underline={ann.kind === "underline"}
        class:kind-strikethrough={ann.kind === "strikethrough"}
        class:kind-squiggly={ann.kind === "squiggly"}
        class:kind-note={ann.kind === "sticky_note" || ann.kind === "note"}
        class:is-selected={selectedMarks?.some((m) => m.id === ann.id)}
        data-ann-id={ann.id}
        style="left: {pct(box.rect.x)}; top: {pct(box.rect.y)}; width: {pct(
          box.rect.width,
        )}; height: {pct(box.rect.height)}; {ann.kind === 'highlight'
          ? `background: ${markColorWithOpacity(ann.color, ann.opacity ?? 1)};`
          : ''} border-color: {markColorWithOpacity(ann.color, ann.opacity ?? 1)}; --ann-color: {markColorWithOpacity(ann.color, ann.opacity ?? 1)}; {ann.kind ===
        'highlight' && box.quad
          ? `clip-path: ${quadClip(box.quad, box.rect)};`
          : ''}"
        title={ann.text ?? `${ann.kind} on page ${ann.page + 1}`}
      ></div>
    {/each}
  {/each}

  {#if popoverMarks}
    {@const first = popoverMarks[0]}
    {@const popIds = popoverMarks.map((m) => m.id)}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="ann-popover"
      role="dialog"
      tabindex="-1"
      aria-label="Mark settings"
      style="left: {pct(Math.min(first.rect.x + first.rect.width, 0.55))}; top: {pct(
        Math.min(first.rect.y + first.rect.height, 0.82),
      )};"
      onpointerdown={(e) => e.stopPropagation()}
    >
      <div class="ann-popover-row">
        <span class="ann-popover-kind">{first.kind}</span>
        {#each MARK_PALETTE as c (c)}
          <button
            type="button"
            class={`pdf-sel-swatch-btn ${first.color === c ? "is-active" : ""}`}
            style={`background: ${c}`}
            aria-label={`Mark colour ${c}`}
            aria-pressed={first.color === c}
            onclick={() => onUpdateMarks?.(popIds, { color: c })}
          ></button>
        {/each}
      </div>
      <label class="ann-popover-opacity">
        Opacity
        <input
          type="range"
          min="10"
          max="100"
          value={Math.round((first.opacity ?? 1) * 100)}
          aria-label="Mark opacity"
          onchange={(e) =>
            onUpdateMarks?.(popIds, {
              opacity: Number((e.currentTarget as HTMLInputElement).value) / 100,
            })}
        />
      </label>
      <textarea
        class="ann-popover-note"
        bind:value={popNote}
        placeholder="Note (optional)…"
        rows="2"
        aria-label="Mark note"
      ></textarea>
      <div class="ann-popover-row">
        <button
          type="button"
          onclick={() =>
            onUpdateMarks?.(popIds, { note: popNote.trim() ? popNote : null })}
        >
          Save note
        </button>
        <button
          type="button"
          class="is-danger"
          onclick={() => onDeleteMarks?.(popIds)}
        >
          Delete mark
        </button>
        <button type="button" onclick={() => onCloseMarkPopover?.()}>Done</button>
      </div>
    </div>
  {/if}

  {#if inkPoints && inkPoints.length > 0}
    <svg class="ann-ink" viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
      <polyline
        points={inkPoints.map((p) => `${p.x},${p.y}`).join(" ")}
        fill="none"
        stroke={markColorWithOpacity(draftColor, draftOpacity)}
        stroke-width="2"
        vector-effect="non-scaling-stroke"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  {/if}

  {#if draft && annotateKind !== "drawing"}
    <div
      class="ann draft"
      style="left: {pct(draft.x)}; top: {pct(draft.y)}; width: {pct(
        draft.width,
      )}; height: {pct(draft.height)};"
    ></div>
  {/if}

  {#if showEditor && draft}
    <div
      class="ann-editor"
      style="left: {pct(Math.min(draft.x + draft.width, 0.55))}; top: {pct(
        Math.min(draft.y + draft.height, 0.9),
      )};"
    >
      <input
        bind:value={noteText}
        placeholder="Note (optional)…"
        onkeydown={(e) => {
          if (e.key === "Enter") saveDraft();
          if (e.key === "Escape") cancelDraft();
        }}
      />
      <span class="ann-draft-style">
        {#each MARK_PALETTE as c (c)}
          <button
            type="button"
            class={`pdf-sel-swatch-btn ${draftColor === c ? "is-active" : ""}`}
            style={`background: ${c}`}
            aria-label={`Mark colour ${c}`}
            aria-pressed={draftColor === c}
            onclick={() => (draftColor = c)}
          ></button>
        {/each}
        <input
          class="pdf-sel-opacity"
          type="range"
          min="10"
          max="100"
          value={Math.round(draftOpacity * 100)}
          aria-label="Mark opacity"
          oninput={(e) =>
            (draftOpacity = Number((e.currentTarget as HTMLInputElement).value) / 100)}
        />
      </span>
      <button onclick={saveDraft}>{annotateLabel}</button>
      <button onclick={cancelDraft}>Cancel</button>
    </div>
  {/if}
</div>
