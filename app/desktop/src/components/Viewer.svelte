<script lang="ts">
  import {
    getPageTextLines,
    type Annotation,
    type DocumentInfo,
    type NormalizedRect,
    type TextLine,
  } from "../lib/api";
  import PageView from "./PageView.svelte";

  import "../styles/viewer.css";

  interface Props {
    info: DocumentInfo;
    /** Display zoom: 1.0 = page points shown 1:1 in CSS px. */
    zoom: number;
    /** Clockwise quarter-turns 0..3. */
    rotation: number;
    twoPage: boolean;
    annotations: Annotation[];
    annotateMode: boolean;
    /** Button label for the annotation draft editor (e.g. "Highlight"). */
    annotateLabel?: string;
    gotoSignal: { page: number; nonce: number } | null;
    initialPage: number;
    initialOffset: number;
    onPageChange: (page: number) => void;
    onPosition: (page: number, scrollOffsetWithinPage: number) => void;
    onCreateAnnotation: (page: number, rect: NormalizedRect, text: string | null) => void;
    /** Render epoch mirror (from App); forwarded to PageView URLs. */
    epoch?: number;
    /** Active find query for text-layer highlighting. */
    highlightQuery?: string;
  }

  let {
    info,
    zoom,
    rotation,
    twoPage,
    annotations,
    annotateMode,
    annotateLabel = "Highlight",
    gotoSignal,
    initialPage,
    initialOffset,
    onPageChange,
    onPosition,
    onCreateAnnotation,
    epoch = 0,
    highlightQuery = "",
  }: Props = $props();

  const GAP = 16;
  const UNIT_GAP = 12;
  const OVERSCAN_UNITS = 2;

  let container: HTMLDivElement | undefined = $state();
  let viewportW = $state(0);
  let viewportH = $state(0);
  let scrollTop = $state(0);
  let restoredFor = $state<string | null>(null);

  // Effective (post-rotation) point size of a page.
  function effSize(page: number): { w: number; h: number } {
    const s = info.page_sizes[page] ?? { width: 612, height: 792 };
    return rotation % 2 === 1 ? { w: s.height, h: s.width } : { w: s.width, h: s.height };
  }

  /** Layout units: single pages, or book-style spreads ([0], [1,2], [3,4]…). */
  const units = $derived.by<number[][]>(() => {
    const n = info.page_count;
    if (!twoPage || n === 0) return Array.from({ length: n }, (_, i) => [i]);
    const out: number[][] = [[0]];
    for (let i = 1; i < n; i += 2) {
      out.push(n - i === 1 ? [i] : [i, i + 1]);
    }
    return out;
  });

  interface PlacedPage {
    page: number;
    top: number;
    left: number;
    width: number;
    height: number;
  }

  const placed = $derived.by<PlacedPage[]>(() => {
    const out: PlacedPage[] = [];
    for (const unit of units) {
      const dims = unit.map((p) => {
        const e = effSize(p);
        return { w: e.w * zoom, h: e.h * zoom };
      });
      const unitW = dims.reduce((a, d) => a + d.w, 0) + UNIT_GAP * (dims.length - 1);
      let x = Math.max(GAP, (viewportW - unitW) / 2);
      const top = unitTops[units.indexOf(unit)] ?? 0;
      unit.forEach((p, i) => {
        out[p] = { page: p, top, left: x, width: dims[i].w, height: dims[i].h };
        x += dims[i].w + UNIT_GAP;
      });
    }
    return out;
  });

  const unitHeights = $derived(
    units.map((unit) =>
      Math.max(...unit.map((p) => (effSize(p).h * zoom))),
    ),
  );
  const unitTops = $derived.by(() => {
    const out: number[] = [];
    let y = GAP;
    for (const h of unitHeights) {
      out.push(y);
      y += h + GAP;
    }
    return out;
  });
  const totalHeight = $derived(
    unitHeights.reduce((a, b) => a + b, 0) + GAP * (unitHeights.length + 1),
  );

  /** Units actually intersecting the viewport (priority 1 renders). */
  const coreUnits = $derived.by(() => {
    if (units.length === 0 || viewportH === 0) return { start: 0, end: 0 };
    const viewBottom = scrollTop + viewportH;
    let first = -1;
    let last = -1;
    unitHeights.forEach((h, i) => {
      const top = unitTops[i];
      if (top + h > scrollTop && top < viewBottom) {
        if (first < 0) first = i;
        last = i;
      }
    });
    if (first < 0) {
      return scrollTop <= 0
        ? { start: 0, end: Math.min(OVERSCAN_UNITS + 1, units.length) }
        : {
            start: Math.max(0, units.length - OVERSCAN_UNITS - 1),
            end: units.length,
          };
    }
    return { start: first, end: last + 1 };
  });

  /** Core + overscan units (priority 2 renders). */
  const visibleUnits = $derived.by(() => {
    if (coreUnits.end <= coreUnits.start) return coreUnits;
    return {
      start: Math.max(0, coreUnits.start - OVERSCAN_UNITS),
      end: Math.min(units.length, coreUnits.end + OVERSCAN_UNITS),
    };
  });

  const visiblePages = $derived(
    units.slice(visibleUnits.start, visibleUnits.end).flat(),
  );

  const corePages = $derived(units.slice(coreUnits.start, coreUnits.end).flat());
  const corePageSet = $derived(new Set(corePages));

  const currentUnit = $derived.by(() => {
    const mid = scrollTop + viewportH / 2;
    let best = 0;
    let bestDist = Infinity;
    unitHeights.forEach((h, i) => {
      const centre = unitTops[i] + h / 2;
      const d = Math.abs(centre - mid);
      if (d < bestDist) {
        bestDist = d;
        best = i;
      }
    });
    return best;
  });
  const currentPage = $derived(units[currentUnit]?.[0] ?? 0);

  $effect(() => {
    onPageChange(currentPage);
  });

  function unitOfPage(page: number): number {
    return Math.max(
      0,
      units.findIndex((u) => u.includes(page)),
    );
  }

  // Debounced reading-position reporting.
  let posTimer: ReturnType<typeof setTimeout> | undefined;
  function schedulePosition() {
    clearTimeout(posTimer);
    posTimer = setTimeout(() => {
      const top = placed[currentPage]?.top ?? unitTops[currentUnit] ?? 0;
      const within = Math.max(0, scrollTop - top);
      onPosition(currentPage, within);
    }, 500);
  }

  let rafPending = false;
  function handleScroll() {
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => {
      rafPending = false;
      if (container) scrollTop = container.scrollTop;
      schedulePosition();
    });
  }

  // Restore last position once per document.
  $effect(() => {
    if (restoredFor === info.id || !container || units.length === 0 || viewportH === 0) return;
    restoredFor = info.id;
    const unit = unitOfPage(initialPage);
    const target = (unitTops[unit] ?? 0) + initialOffset;
    container.scrollTop = Math.max(0, target - GAP);
    scrollTop = container.scrollTop;
  });

  // External go-to-page requests (toolbar, thumbnails, search hits…).
  let lastNonce = 0;
  $effect(() => {
    if (!gotoSignal || gotoSignal.nonce === lastNonce || !container) return;
    lastNonce = gotoSignal.nonce;
    const unit = unitOfPage(gotoSignal.page);
    container.scrollTop = Math.max(0, (unitTops[unit] ?? 0) - GAP);
    scrollTop = container.scrollTop;
  });

  // Extracted text lines per page, fetched lazily for visible pages.
  let linesCache = $state<Record<number, TextLine[]>>({});
  let linesForDoc = $state<string | null>(null);
  const linesInflight = new Set<number>();

  $effect(() => {
    if (linesForDoc !== info.id) {
      linesForDoc = info.id;
      linesCache = {};
      linesInflight.clear();
    }
  });

  // Text lines only for core-viewport pages: overscan pages get them
  // when scrolled into view, keeping the worker free for renders.
  $effect(() => {
    const docId = info.id;
    for (const p of corePages) {
      if (linesCache[p] !== undefined || linesInflight.has(p)) continue;
      linesInflight.add(p);
      void getPageTextLines(p)
        .then((lines) => {
          linesInflight.delete(p);
          if (linesForDoc === docId) linesCache = { ...linesCache, [p]: lines };
        })
        .catch(() => {
          linesInflight.delete(p);
          if (linesForDoc === docId) linesCache = { ...linesCache, [p]: [] };
        });
    }
  });

  // Copy serialization: Chromium glues absolutely-positioned text
  // lines together on copy (no line breaks), so selections inside the
  // viewer are serialized here line-by-line in DOM (reading) order —
  // column-major for multi-column pages — as plain text plus simple
  // HTML. Selections elsewhere keep the browser default.
  function handleCopy(event: ClipboardEvent) {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) return;
    const range = sel.getRangeAt(0);
    const root = container;
    if (!root || !root.contains(range.commonAncestorContainer)) return;

    const textNodesOf = (el: Element): Text[] => {
      const out: Text[] = [];
      const walk = (n: Node) => {
        if (n.nodeType === 3) out.push(n as Text);
        n.childNodes.forEach(walk);
      };
      el.childNodes.forEach(walk);
      return out;
    };
    // Offset of a range boundary within one line element's text.
    const lineOffset = (el: Element, node: Node, offset: number): number => {
      let pos = 0;
      for (const t of textNodesOf(el)) {
        if (t === node) return pos + offset;
        pos += t.textContent.length;
      }
      if (node === el) {
        // Element offset: sum text lengths of preceding children.
        let p = 0;
        for (let i = 0; i < offset && i < el.childNodes.length; i++) {
          p += el.childNodes[i].textContent?.length ?? 0;
        }
        return p;
      }
      return node.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING
        ? Number.POSITIVE_INFINITY
        : 0;
    };

    const lines: string[] = [];
    for (const el of root.querySelectorAll(".tline")) {
      if (!range.intersectsNode(el)) continue;
      const nodes = textNodesOf(el);
      const full = nodes.map((n) => n.textContent).join("");
      const start = lineOffset(el, range.startContainer, range.startOffset);
      const end = lineOffset(el, range.endContainer, range.endOffset);
      const slice = full.slice(Math.min(start, end), Math.max(start, end)).trim();
      if (slice) lines.push(slice);
    }
    if (lines.length === 0) return;
    const plain = lines.join("\n");
    const esc = (s: string) =>
      s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const html = lines.map((l) => `<p>${esc(l)}</p>`).join("");
    event.preventDefault();
    event.clipboardData?.setData("text/plain", plain);
    event.clipboardData?.setData("text/html", html);
  }

  const annByPage = $derived.by(() => {
    const map = new Map<number, Annotation[]>();
    for (const ann of annotations) {
      const list = map.get(ann.page) ?? [];
      list.push(ann);
      map.set(ann.page, list);
    }
    return map;
  });
</script>

<div
  class="viewer"
  bind:this={container}
  bind:clientWidth={viewportW}
  bind:clientHeight={viewportH}
  onscroll={handleScroll}
  oncopy={handleCopy}
>
  <div class="spacer" style="height: {totalHeight}px">
    {#each visiblePages as page (page)}
      {@const pl = placed[page]}
      {#if pl}
        <PageView
          {page}
          {zoom}
          {rotation}
          width={pl.width}
          height={pl.height}
          top={pl.top}
          left={pl.left}
          annotations={annByPage.get(page) ?? []}
          {annotateMode}
          {annotateLabel}
          priority={corePageSet.has(page) ? 1 : 2}
          {epoch}
          textLines={linesCache[page] ?? []}
          {highlightQuery}
          onCreateAnnotation={(rect, text) => onCreateAnnotation(page, rect, text)}
        />
      {/if}
    {/each}
  </div>
</div>
