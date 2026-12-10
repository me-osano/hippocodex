<script lang="ts">
  import {
    pageUrl,
    type Annotation,
    type NormalizedRect,
    type TextLine,
  } from "../lib/api";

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
    annotateMode: boolean;
    onCreateAnnotation: (rect: NormalizedRect, text: string | null) => void;
    /** Worker priority: 1 = in core viewport, 2 = overscan. */
    priority?: number;
    /** Render epoch (server mirror); changing it regenerates image URLs. */
    epoch?: number;
    /** Extracted text lines for the selectable/search overlay (unrotated rects). */
    textLines?: TextLine[];
    /** Active find query; matching line segments are highlighted. */
    highlightQuery?: string;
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
    onCreateAnnotation,
    priority = 2,
    epoch = 0,
    textLines = [],
    highlightQuery = "",
  }: Props = $props();

  let loUrl = $state<string | null>(null);
  let hiUrl = $state<string | null>(null);
  let hiReady = $state(false);
  let error = $state<string | null>(null);
  let retryTick = $state(0);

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
    loUrl = null;
    hiUrl = null;
    hiReady = false;
    error = null;
    let cancelled = false;
    (async () => {
      try {
        const dpr = window.devicePixelRatio || 1;
        const hiScale = z * dpr;
        const loScale = Math.max(0.25, hiScale / 4);
        const [lo, hi] = await Promise.all([
          pageUrl(p, loScale, r, Math.min(3, prio + 1)),
          pageUrl(p, hiScale, r, prio),
        ]);
        if (cancelled) return;
        loUrl = lo;
        hiUrl = hi;
        if (lo === hi) hiReady = true;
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

  interface Seg {
    text: string;
    match: boolean;
  }

  function segments(text: string, query: string): Seg[] {
    const q = query.trim().toLowerCase();
    if (!q) return [{ text, match: false }];
    const lower = text.toLowerCase();
    const out: Seg[] = [];
    let i = 0;
    while (i < text.length) {
      const hit = lower.indexOf(q, i);
      if (hit < 0) {
        out.push({ text: text.slice(i), match: false });
        break;
      }
      if (hit > i) out.push({ text: text.slice(i, hit), match: false });
      out.push({ text: text.slice(hit, hit + q.length), match: true });
      i = hit + q.length;
    }
    return out.length > 0 ? out : [{ text, match: false }];
  }

  const rotatedLines = $derived(
    textLines.map((l) => ({ rect: rotateRect(l.rect, rotation), text: l.text })),
  );

  // --- Highlight creation by dragging on the page ----------------------
  let draft = $state<NormalizedRect | null>(null);
  let noteText = $state("");
  let showEditor = $state(false);
  let dragStart: { x: number; y: number } | null = null;

  function toNormalized(e: PointerEvent, el: HTMLElement): { x: number; y: number } {
    const rect = el.getBoundingClientRect();
    return {
      x: Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width)),
      y: Math.min(1, Math.max(0, (e.clientY - rect.top) / rect.height)),
    };
  }

  function onPointerDown(e: PointerEvent) {
    if (!annotateMode || e.button !== 0) return;
    const el = e.currentTarget as HTMLElement;
    const pos = toNormalized(e, el);
    dragStart = pos;
    draft = { x: pos.x, y: pos.y, width: 0, height: 0 };
    showEditor = false;
    el.setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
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

  function onPointerUp() {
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
    onCreateAnnotation(draft, noteText.trim() ? noteText.trim() : null);
    draft = null;
    showEditor = false;
  }

  function cancelDraft() {
    draft = null;
    showEditor = false;
  }

  function pct(v: number): string {
    return `${(v * 100).toFixed(3)}%`;
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="page"
  class:annotating={annotateMode}
  style="top: {top}px; left: {left}px; width: {width}px; height: {height}px;"
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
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
        onload={() => (hiReady = true)}
        onerror={onHiError}
      />
    {/if}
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
          )}%; height: {pct(line.rect.height)}%; font-size: {Math.max(
            6,
            line.rect.height * height,
          )}px;"
        >{#each segments(line.text, highlightQuery) as seg}{#if seg.match}<mark
              >{seg.text}</mark
            >{:else}{seg.text}{/if}{/each}</span>
      {/each}
    </div>
  {/if}

  {#each annotations as ann (ann.id)}
    <div
      class="ann"
      class:kind-underline={ann.kind === "underline"}
      class:kind-strikethrough={ann.kind === "strikethrough"}
      style="left: {pct(ann.rect.x)}; top: {pct(ann.rect.y)}; width: {pct(
        ann.rect.width,
      )}%; height: {pct(ann.rect.height)}%; background: {ann.color}59; border-color: {ann.color};"
      title={ann.text ?? `${ann.kind} on page ${ann.page + 1}`}
    ></div>
  {/each}

  {#if draft}
    <div
      class="ann draft"
      style="left: {pct(draft.x)}; top: {pct(draft.y)}; width: {pct(
        draft.width,
      )}%; height: {pct(draft.height)}%;"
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
      <button onclick={saveDraft}>Highlight</button>
      <button onclick={cancelDraft}>Cancel</button>
    </div>
  {/if}
</div>

<style>
  .page {
    position: absolute;
    background: #fff;
    box-shadow: 0 2px 14px rgba(0, 0, 0, 0.35);
    border-radius: 2px;
    overflow: hidden;
    user-select: none;
  }
  .page.annotating {
    cursor: crosshair;
    touch-action: none;
  }
  .page img {
    width: 100%;
    height: 100%;
    display: block;
    pointer-events: none;
  }
  .page img.hi {
    position: absolute;
    inset: 0;
    opacity: 0;
    transition: opacity 120ms ease-out;
  }
  .page img.hi.ready {
    opacity: 1;
  }
  .text-layer {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
  }
  .text-layer.off {
    display: none;
  }
  .tline {
    position: absolute;
    color: transparent;
    pointer-events: auto;
    user-select: text;
    white-space: nowrap;
    overflow: hidden;
    line-height: 1.05;
    padding: 0;
    margin: 0;
  }
  .tline ::selection {
    background: rgba(38, 132, 255, 0.45);
  }
  .tline mark {
    color: transparent;
    background: rgba(255, 183, 0, 0.5);
    border-radius: 2px;
  }
  .page-placeholder {
    height: 100%;
    display: grid;
    place-items: center;
    color: #888;
    font-size: 14px;
    background: #fafafa;
  }
  .page-error {
    height: 100%;
    display: grid;
    place-items: center;
    color: #b3261e;
    padding: 16px;
    text-align: center;
    font-size: 14px;
  }
  .ann {
    position: absolute;
    border: 1px solid transparent;
    pointer-events: none;
  }
  .ann.draft {
    background: rgba(245, 215, 110, 0.45);
    border-color: rgba(180, 140, 20, 0.9);
  }
  .kind-underline {
    border-bottom: 3px solid;
    background: transparent !important;
  }
  .kind-strikethrough {
    border-top: 3px solid;
    background: transparent !important;
  }
  .ann-editor {
    position: absolute;
    display: flex;
    gap: 6px;
    background: #fff;
    border: 1px solid #ccc;
    border-radius: 8px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
    padding: 8px;
    z-index: 5;
    pointer-events: auto;
  }
  .ann-editor input {
    border: 1px solid #ccc;
    border-radius: 6px;
    padding: 5px 8px;
    width: 180px;
  }
  .ann-editor button {
    border: 1px solid #ccc;
    background: #f4f4f6;
    border-radius: 6px;
    padding: 5px 10px;
    cursor: pointer;
  }
</style>
