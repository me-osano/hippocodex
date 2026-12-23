<script lang="ts">
  import { onMount } from "svelte";
  import {
    getPageTextLines,
    type Annotation,
    type DocumentInfo,
    type NormalizedRect,
    type TextChar,
    type TextLine,
  } from "../../lib/api";
  import PageView from "./PageView.svelte";
  import Icon from "../shared/Icons.svelte";
  import TooltipButton from "../shared/TooltipButton.svelte";
  import MenuSelect from "../shared/MenuSelect.svelte";
  import { MARK_PALETTE } from "../../lib/marks";

  import "../../styles/viewer.css";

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
    onCreateAnnotation: (
      page: number,
      rect: NormalizedRect,
      text: string | null,
      kind?: string,
      groupId?: string,
      color?: string,
      opacity?: number,
      quads?: import("../../lib/api").NormalizedQuad[],
      strokes?: import("../../lib/api").NormalizedPoint[],
    ) => void;
    /** Current annotate-mode kind (for sticky-note click placement). */
    annotateKind?: string;
    /** Mark selected on the page (popover target rows, all pages of the group). */
    selectedMarks?: Annotation[] | null;
    onSelectMark?: (ann: Annotation) => void;
    onUpdateMarks?: (ids: string[], patch: { color?: string; opacity?: number; note?: string | null }) => void;
    onDeleteMarks?: (ids: string[]) => void;
    onCloseMarkPopover?: () => void;
    /** Defaults for the drag-draft editor palette (current mark kind). */
    draftMarkDefaults?: { color: string; opacity: number };
    /** Render epoch mirror (from App); forwarded to PageView URLs. */
    epoch?: number;
    /** Active find query for text-layer highlighting. */
    highlightQuery?: string;
    /** Selection mark actions (false for external previews). */
    canMark?: boolean;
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
    annotateKind = "",
    selectedMarks = null,
    onSelectMark,
    onUpdateMarks,
    onDeleteMarks,
    onCloseMarkPopover,
    draftMarkDefaults,
    epoch = 0,
    highlightQuery = "",
    canMark = true,
  }: Props = $props();

  const GAP = 16;
  const UNIT_GAP = 12;
  const OVERSCAN_UNITS = 2;

  let container: HTMLDivElement | undefined = $state();
  let viewportW = $state(0);
  let viewportH = $state(0);
  let scrollTop = $state(0);
  let scrollLeft = $state(0);
  let restoredFor = $state<string | null>(null);

  // Effective (post-rotation) point size of a page.
  function effSize(page: number): { w: number; h: number } {
    const s = info.page_sizes[page] ?? { width: 612, height: 792 };
    return rotation % 2 === 1 ? { w: s.height, h: s.width } : { w: s.width, h: s.height };
  }

  /** Visible portion of a placed page in display points (final rotation
   *  space), for PageView's tile plane. Undefined when off-screen. */
  function visibleRectPtFor(pl: PlacedPage) {
    if (!viewportW || !viewportH || zoom <= 0) return undefined;
    const x0 = Math.max(pl.left, scrollLeft);
    const x1 = Math.min(pl.left + pl.width, scrollLeft + viewportW);
    const y0 = Math.max(pl.top, scrollTop);
    const y1 = Math.min(pl.top + pl.height, scrollTop + viewportH);
    if (x1 <= x0 || y1 <= y0) return undefined;
    return {
      x: (x0 - pl.left) / zoom,
      y: (y0 - pl.top) / zoom,
      width: (x1 - x0) / zoom,
      height: (y1 - y0) / zoom,
    };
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
    selBar = null;
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => {
      rafPending = false;
      if (container) {
        scrollTop = container.scrollTop;
        scrollLeft = container.scrollLeft;
      }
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
      sel = null;
      selBar = null;
      selAnnouncement = "";
    }
  });

  // Text lines only for core-viewport pages: overscan pages get them
  // when scrolled into view, keeping the worker free for renders.
  $effect(() => {
    const docId = info.id;
    for (const p of corePages) {
      if (linesCache[p] !== undefined || linesInflight.has(p)) continue;
      linesInflight.add(p);
      void getPageTextLines(p, info.id)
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
  function textNodesOf(el: Element): Text[] {
    const out: Text[] = [];
    const walk = (n: Node) => {
      if (n.nodeType === 3) out.push(n as Text);
      n.childNodes.forEach(walk);
    };
    el.childNodes.forEach(walk);
    return out;
  }

  // Offset of a range boundary within one line element's text.
  function lineOffset(el: Element, node: Node, offset: number): number {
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
  }

  function handleCopy(event: ClipboardEvent) {
    // Custom char-geometry selection takes precedence over any DOM
    // selection (the text layer is pointer-transparent now).
    if (sel && cmpRef(sel.anchor, sel.focus) !== 0) {
      const parts = partsForRange(sel);
      if (parts.length) {
        const esc = (s: string) =>
          s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
        event.preventDefault();
        event.clipboardData?.setData(
          "text/plain",
          parts.map((p) => p.text).join("\n\n"),
        );
        event.clipboardData?.setData(
          "text/html",
          parts
            .map((p) => p.text.split("\n").map((l) => `<p>${esc(l)}</p>`).join(""))
            .join(""),
        );
        return;
      }
    }
    const domSel = window.getSelection();
    if (!domSel || domSel.isCollapsed || domSel.rangeCount === 0) return;
    const range = domSel.getRangeAt(0);
    const root = container;
    if (!root || !root.contains(range.commonAncestorContainer)) return;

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

  // --- Custom char-geometry selection -------------------------------
  // Pointer hit-testing runs over backend char boxes (nearest line by
  // vertical distance, nearest char by centre) instead of native DOM
  // selection over transformed line spans — a slight pointer veer can
  // no longer jump the selection to a neighbouring line/column.
  // Range model is anchor/focus char refs (page/line/char); storage
  // stays the existing rect+quad annotation rows.
  interface PickedPart {
    page: number;
    boxes: NormalizedRect[];
    text: string;
  }
  interface CharRef {
    page: number;
    line: number;
    ch: number;
  }
  interface SelRange {
    anchor: CharRef;
    focus: CharRef;
  }
  interface FlatChar {
    ref: CharRef;
    rect: NormalizedRect;
    text: string;
  }

  let selBar = $state<{ x: number; y: number; below: boolean; parts: PickedPart[] } | null>(null);
  let sel = $state<SelRange | null>(null);
  let selDragging = false;
  // Screen-reader announcement of the settled selection (custom
  // selections are invisible to AT; see announceSelection).
  let selAnnouncement = $state("");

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

  function synthChars(line: TextLine): TextChar[] {
    const arr = [...line.text];
    const n = arr.length || 1;
    const w = line.rect.width / n;
    return arr.map((text, i) => ({
      rect: { x: line.rect.x + i * w, y: line.rect.y, width: w, height: line.rect.height },
      text,
    }));
  }

  function lineChars(page: number, li: number): { rect: NormalizedRect; text: string }[] {
    const line = linesCache[page]?.[li];
    if (!line) return [];
    const chars = line.chars && line.chars.length > 0 ? line.chars : synthChars(line);
    return chars.map((c) => ({ rect: rotateRect(c.rect, rotation), text: c.text }));
  }

  function flatChars(page: number): FlatChar[] {
    const out: FlatChar[] = [];
    const lines = linesCache[page] ?? [];
    lines.forEach((_line, li) => {
      lineChars(page, li).forEach((c, ci) => {
        out.push({ ref: { page, line: li, ch: ci }, rect: c.rect, text: c.text });
      });
    });
    return out;
  }

  function loadedPages(): number[] {
    return Object.keys(linesCache)
      .map(Number)
      .filter((p) => (linesCache[p]?.length ?? 0) > 0)
      .sort((a, b) => a - b);
  }

  function cmpRef(a: CharRef, b: CharRef): number {
    return a.page - b.page || a.line - b.line || a.ch - b.ch;
  }
  function sameRef(a: CharRef, b: CharRef): boolean {
    return a.page === b.page && a.line === b.line && a.ch === b.ch;
  }
  function orderedRange(r: SelRange): [CharRef, CharRef] {
    return cmpRef(r.anchor, r.focus) <= 0 ? [r.anchor, r.focus] : [r.focus, r.anchor];
  }

  function partsForRange(range: SelRange): PickedPart[] {
    const [lo, hi] = orderedRange(range);
    const parts: PickedPart[] = [];
    for (const page of loadedPages()) {
      if (page < lo.page || page > hi.page) continue;
      const chars = flatChars(page).filter(
        (f) => cmpRef(f.ref, lo) >= 0 && cmpRef(f.ref, hi) <= 0,
      );
      if (!chars.length) continue;
      const byLine = new Map<number, FlatChar[]>();
      for (const f of chars) {
        const arr = byLine.get(f.ref.line) ?? [];
        arr.push(f);
        byLine.set(f.ref.line, arr);
      }
      const boxes: NormalizedRect[] = [];
      const texts: string[] = [];
      for (const [, lineCharsArr] of byLine) {
        let text = "";
        for (const f of lineCharsArr) text += f.text;
        // One box per contiguous run within the line: a large
        // horizontal gap (column gutter / separate text area that the
        // layout merged into one segment) splits runs so each section
        // is boxed independently instead of one box unioning across
        // the gutter. Boxes are clamped/sanitized so degenerate char
        // geometry can never paint a page-covering overlay.
        const size = info.page_sizes[page];
        const aspect =
          size && size.width > 0 && size.height > 0 ? size.height / size.width : 1.3;
        let run: FlatChar[] = [];
        const flush = () => {
          if (!run.length) return;
          let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
          for (const f of run) {
            x0 = Math.min(x0, f.rect.x);
            y0 = Math.min(y0, f.rect.y);
            x1 = Math.max(x1, f.rect.x + f.rect.width);
            y1 = Math.max(y1, f.rect.y + f.rect.height);
          }
          run = [];
          if (![x0, y0, x1, y1].every(Number.isFinite)) return;
          const bx = Math.min(1, Math.max(0, x0));
          const by = Math.min(1, Math.max(0, y0));
          const bw = Math.min(1 - bx, Math.max(0, x1 - x0));
          const bh = Math.min(1 - by, Math.max(0, y1 - y0));
          if (bw > 0 && bh > 0) boxes.push({ x: bx, y: by, width: bw, height: bh });
        };
        for (const f of lineCharsArr) {
          const prev = run[run.length - 1];
          if (prev) {
            const gap = f.rect.x - (prev.rect.x + prev.rect.width);
            const h = Math.max(prev.rect.height, f.rect.height);
            if (gap > Math.max(1.6 * h * aspect, 0.012)) flush();
          }
          run.push(f);
        }
        flush();
        if (text.trim()) texts.push(text);
      }
      if (boxes.length && texts.length) parts.push({ page, boxes, text: texts.join("\n") });
    }
    return parts;
  }

  const selRectsByPage = $derived.by(() => {
    const m = new Map<number, NormalizedRect[]>();
    if (sel && cmpRef(sel.anchor, sel.focus) !== 0) {
      for (const p of partsForRange(sel)) m.set(p.page, p.boxes);
    }
    return m;
  });

  function charAtPoint(page: number, nx: number, ny: number): CharRef | null {
    const lines = linesCache[page];
    if (!lines?.length) return null;
    // Nearest line by true geometric distance to its rect (0 when the
    // point is inside), centre distance as tie-break. Vertical-only
    // scoring would make same-row lines in the other column win every
    // tie-break (they share a y), so a drag starting in the right
    // column would anchor in the left one.
    let bestLine = -1;
    let bestDist = Infinity;
    let bestCentre = Infinity;
    lines.forEach((l, li) => {
      const r = rotateRect(l.rect, rotation);
      const dx = nx < r.x ? r.x - nx : nx > r.x + r.width ? nx - (r.x + r.width) : 0;
      const dy = ny < r.y ? r.y - ny : ny > r.y + r.height ? ny - (r.y + r.height) : 0;
      const dist = dx * dx + dy * dy;
      const centre =
        Math.abs(nx - (r.x + r.width / 2)) + Math.abs(ny - (r.y + r.height / 2));
      if (dist < bestDist - 1e-12 || (Math.abs(dist - bestDist) <= 1e-12 && centre < bestCentre)) {
        bestDist = dist;
        bestCentre = centre;
        bestLine = li;
      }
    });
    if (bestLine < 0) return null;
    const chars = lineChars(page, bestLine);
    if (!chars.length) return null;
    let bestCh = 0;
    let bestDx = Infinity;
    chars.forEach((c, ci) => {
      const dx = Math.abs(nx - (c.rect.x + c.rect.width / 2));
      if (dx < bestDx) {
        bestDx = dx;
        bestCh = ci;
      }
    });
    return { page, line: bestLine, ch: bestCh };
  }

  function pageHit(clientX: number, clientY: number): { page: number; nx: number; ny: number } | null {
    const root = container;
    if (!root) return null;
    let fallback: { page: number; nx: number; ny: number; dy: number } | null = null;
    for (const el of root.querySelectorAll<HTMLElement>(".page")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0) continue;
      const page = Number(el.dataset.page);
      const nx = Math.min(1, Math.max(0, (clientX - r.left) / r.width));
      const ny = Math.min(1, Math.max(0, (clientY - r.top) / r.height));
      if (clientX >= r.left && clientX <= r.right && clientY >= r.top && clientY <= r.bottom) {
        return { page, nx, ny };
      }
      const dy = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0;
      if (!fallback || dy < fallback.dy) fallback = { page, nx, ny, dy };
    }
    return fallback;
  }

  function expandToWord(ref: CharRef): SelRange {
    const flat = flatChars(ref.page);
    const idx = flat.findIndex((f) => sameRef(f.ref, ref));
    if (idx < 0) return { anchor: ref, focus: ref };
    let lo = idx;
    let hi = idx;
    while (lo > 0 && flat[lo - 1].ref.line === ref.line && flat[lo - 1].text !== " ") lo--;
    while (hi < flat.length - 1 && flat[hi + 1].ref.line === ref.line && flat[hi + 1].text !== " ") hi++;
    return { anchor: flat[lo].ref, focus: flat[hi].ref };
  }

  function expandToLine(ref: CharRef): SelRange {
    const flat = flatChars(ref.page).filter((f) => f.ref.line === ref.line);
    if (!flat.length) return { anchor: ref, focus: ref };
    return { anchor: flat[0].ref, focus: flat[flat.length - 1].ref };
  }

  function updateSelBar() {
    const current = sel;
    if (!current || cmpRef(current.anchor, current.focus) === 0 || annotateMode) {
      selBar = null;
      return;
    }
    const parts = partsForRange(current);
    if (!parts.length) {
      selBar = null;
      return;
    }
    const focusChar = flatChars(current.focus.page).find((f) => sameRef(f.ref, current.focus));
    const pageEl = container?.querySelector<HTMLElement>(`.page[data-page="${current.focus.page}"]`);
    if (!focusChar || !pageEl) {
      selBar = null;
      return;
    }
    const pr = pageEl.getBoundingClientRect();
    const cx = pr.left + (focusChar.rect.x + focusChar.rect.width / 2) * pr.width;
    const top = pr.top + focusChar.rect.y * pr.height;
    const bottom = top + focusChar.rect.height * pr.height;
    const halfW = 215;
    const x = Math.min(Math.max(cx, halfW + 8), window.innerWidth - halfW - 8);
    const below = top < 80;
    selBar = { x, y: below ? bottom : top, below, parts };
  }

  // Speak the settled selection into the live region: on pointer
  // release and on shift-extension/Ctrl+A, not per drag move (that
  // would flood assistive tech). Collapsed selections announce as
  // cleared only from the pointer path; bare caret moves stay silent.
  function announceSelection() {
    if (!sel || cmpRef(sel.anchor, sel.focus) === 0) {
      selAnnouncement = "Selection cleared.";
      return;
    }
    const text = partsForRange(sel)
      .map((p) => p.text)
      .join("\n\n")
      .trim();
    if (!text) {
      selAnnouncement = "";
      return;
    }
    selAnnouncement = `Selected: ${text.length > 240 ? `${text.slice(0, 240)}…` : text}`;
  }

  // Refresh the bar when lazily loaded line geometry arrives mid-drag.
  $effect(() => {
    void linesCache;
    if (sel) updateSelBar();
  });

  // Bound the geometry cache: without eviction, every visited page's
  // char boxes accumulate for the whole session (a problem on
  // book-length documents). Evict farthest-from-viewport pages
  // first; core pages are re-fetched on scroll-back, and pages
  // holding the active selection stay pinned.
  const MAX_CACHED_LINE_PAGES = 40;
  $effect(() => {
    const pages = Object.keys(linesCache)
      .map(Number)
      .filter((p) => (linesCache[p]?.length ?? 0) > 0);
    if (pages.length <= MAX_CACHED_LINE_PAGES) return;
    const pinned = new Set(corePages);
    if (sel) {
      const lo = Math.min(sel.anchor.page, sel.focus.page);
      const hi = Math.max(sel.anchor.page, sel.focus.page);
      for (let p = lo; p <= hi; p++) pinned.add(p);
    }
    const evictable = pages.filter((p) => !pinned.has(p));
    if (!evictable.length) return;
    const dist = (p: number) =>
      corePages.length ? Math.min(...corePages.map((c) => Math.abs(c - p))) : Math.abs(p - currentPage);
    evictable.sort((a, b) => dist(b) - dist(a));
    const drop = new Set(evictable.slice(0, pages.length - MAX_CACHED_LINE_PAGES));
    const next = { ...linesCache };
    for (const p of drop) delete next[p];
    linesCache = next;
  });

  // Click-streak detection (PointerEvent.detail is unreliable across
  // WebKitGTK/CDP): 2nd rapid click = word, 3rd = line.
  let clickStreak = 0;
  let lastClickAt = 0;
  let lastClickXY = { x: 0, y: 0 };

  function onSelDown(e: PointerEvent) {
    if (annotateMode || e.button !== 0) return;
    const t = e.target as HTMLElement | null;
    if (t?.closest(".ann-popover, .ann-editor")) {
      // A rapid second click aimed at a marked word should select the
      // word (closing the popover), not be swallowed by it.
      const rapid =
        performance.now() - lastClickAt < 450 &&
        Math.hypot(e.clientX - lastClickXY.x, e.clientY - lastClickXY.y) < 6;
      if (rapid && t.closest(".ann-popover")) onCloseMarkPopover?.();
      else return;
    }
    const cr = container?.getBoundingClientRect();
    if (cr && e.clientX > cr.right - 14) return; // scrollbar gutter
    const hit = pageHit(e.clientX, e.clientY);
    if (!hit) return;
    const ref = charAtPoint(hit.page, hit.nx, hit.ny);
    if (!ref) return;
    // Belt-and-suspenders: the text layer is pointer-transparent, but
    // clear any stray native selection so the browser cannot paint
    // its own (in WebKitGTK, full-page) wash over the custom one.
    window.getSelection()?.removeAllRanges();
    selDragging = true;
    container?.setPointerCapture?.(e.pointerId);
    const now = performance.now();
    clickStreak =
      now - lastClickAt < 450 &&
      Math.hypot(e.clientX - lastClickXY.x, e.clientY - lastClickXY.y) < 6
        ? clickStreak + 1
        : 1;
    lastClickAt = now;
    lastClickXY = { x: e.clientX, y: e.clientY };
    sel =
      clickStreak === 2
        ? expandToWord(ref)
        : clickStreak >= 3
          ? expandToLine(ref)
          : { anchor: ref, focus: ref };
    updateSelBar();
  }

  function onSelMove(e: PointerEvent) {
    if (!selDragging || !sel || !container) return;
    const cr = container.getBoundingClientRect();
    if (e.clientY < cr.top + 28) container.scrollTop -= 14;
    else if (e.clientY > cr.bottom - 28) container.scrollTop += 14;
    const hit = pageHit(e.clientX, e.clientY);
    if (!hit) return;
    const ref = charAtPoint(hit.page, hit.nx, hit.ny);
    if (ref) {
      sel = { anchor: sel.anchor, focus: ref };
      updateSelBar();
    }
  }

  function onSelUp() {
    selDragging = false;
    updateSelBar();
    announceSelection();
  }

  function allRefs(): CharRef[] {
    const out: CharRef[] = [];
    for (const p of loadedPages()) for (const f of flatChars(p)) out.push(f.ref);
    return out;
  }

  function moveRef(ref: CharRef, key: string, mod: boolean): CharRef {
    const refs = allRefs();
    const idx = refs.findIndex((r) => sameRef(r, ref));
    if (idx < 0) return ref;
    const clampIdx = (i: number) => Math.min(refs.length - 1, Math.max(0, i));
    if (key === "arrowleft" || key === "arrowright") {
      const dir = key === "arrowright" ? 1 : -1;
      if (!mod) return refs[clampIdx(idx + dir)];
      // Word jump: skip spaces, then non-spaces.
      let i = idx;
      const step = () => {
        const f = flatChars(refs[i].page).find((x) => sameRef(x.ref, refs[i]));
        return f?.text === " ";
      };
      if (dir > 0) {
        while (i < refs.length - 1 && step()) i++;
        while (i < refs.length - 1 && !step()) i++;
      } else {
        while (i > 0 && step()) i--;
        while (i > 0 && !step()) i--;
      }
      return refs[i];
    }
    if (key === "home" || key === "end") {
      if (mod) return key === "home" ? refs[0] : refs[refs.length - 1];
      const lineRefs = refs.filter((r) => r.page === ref.page && r.line === ref.line);
      return key === "home" ? lineRefs[0] : lineRefs[lineRefs.length - 1];
    }
    // ArrowUp/Down: same char index in the neighbouring line.
    const lines: { page: number; line: number }[] = [];
    for (const p of loadedPages()) (linesCache[p] ?? []).forEach((_l, li) => lines.push({ page: p, line: li }));
    const li = lines.findIndex((x) => x.page === ref.page && x.line === ref.line);
    const target = lines[li + (key === "arrowdown" ? 1 : -1)];
    if (!target) return ref;
    const targetChars = flatChars(target.page).filter((f) => f.ref.line === target.line);
    if (!targetChars.length) return ref;
    return targetChars[Math.min(ref.ch, targetChars.length - 1)].ref;
  }

  function onSelKeyDown(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT")) return;
    const inViewer =
      !!container &&
      (!t || t === container || container.contains(t) || t.contains(container) || t === document.body);
    const k = e.key.toLowerCase();
    const mod = e.ctrlKey || e.metaKey;
    if (mod && k === "a" && inViewer && sel) {
      const refs = allRefs();
      if (refs.length) {
        e.preventDefault();
        e.stopImmediatePropagation();
        sel = { anchor: refs[0], focus: refs[refs.length - 1] };
        updateSelBar();
        announceSelection();
      }
      return;
    }
    if (!sel) return;
    if (!["arrowleft", "arrowright", "arrowup", "arrowdown", "home", "end"].includes(k)) return;
    if (!inViewer) return;
    e.preventDefault();
    // Capture-phase listener: stopImmediatePropagation also blocks the
    // PdfReader's bubble-phase page-navigation keys for the same event.
    e.stopImmediatePropagation();
    const next = moveRef(sel.focus, k, mod);
    sel = e.shiftKey ? { anchor: sel.anchor, focus: next } : { anchor: next, focus: next };
    updateSelBar();
    if (e.shiftKey) announceSelection();
    else selAnnouncement = "";
  }

  onMount(() => {
    window.addEventListener("keydown", onSelKeyDown, true);
    return () => window.removeEventListener("keydown", onSelKeyDown, true);
  });
  // Pending style for the next selection mark: the colour box in the
  // selection bar is the single source of truth (clicked colour is
  // the colour used, per-kind defaults only seed the initial picks).
  let pendingColor = $state<string>("#7FD3FF");
  let pendingOpacity = $state(0.4);
  const OPACITY_OPTIONS = [
    { value: "100", label: "100%" },
    { value: "80", label: "80%" },
    { value: "60", label: "60%" },
    { value: "40", label: "40%" },
    { value: "25", label: "25%" },
  ];

  function markSelection(kind: string) {
    const bar = selBar;
    if (!bar) return;
    const groupId = crypto.randomUUID();
    const color = pendingColor;
    const opacity = pendingOpacity;
    for (const part of bar.parts) {
      for (const box of part.boxes) {
        onCreateAnnotation(part.page, box, part.text, kind, groupId, color, opacity, [
          {
            x1: box.x,
            y1: box.y,
            x2: box.x + box.width,
            y2: box.y,
            x3: box.x,
            y3: box.y + box.height,
            x4: box.x + box.width,
            y4: box.y + box.height,
          },
        ]);
      }
    }
    window.getSelection()?.removeAllRanges();
    sel = null;
    selBar = null;
  }

  async function copySelection() {
    const bar = selBar;
    if (!bar) return;
    const plain = bar.parts.map((p) => p.text).join("\n");
    try {
      await navigator.clipboard.writeText(plain);
    } catch {
      /* clipboard unavailable */
    }
    window.getSelection()?.removeAllRanges();
    sel = null;
    selBar = null;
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
  onpointerdown={onSelDown}
  onpointermove={onSelMove}
  onpointerup={onSelUp}
  onpointercancel={onSelUp}
  role="region"
  aria-label={info.title ?? "Document"}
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
          selectionRects={selRectsByPage.get(page) ?? []}
          {annotateMode}
          {annotateLabel}
          priority={corePageSet.has(page) ? 1 : 2}
          visibleRect={visibleRectPtFor(pl)}
          {epoch}
          textLines={linesCache[page] ?? []}
          {highlightQuery}
          onCreateAnnotation={(rect, text, color, opacity, strokes) =>
            onCreateAnnotation(
              page,
              rect,
              text,
              undefined,
              undefined,
              color,
              opacity,
              undefined,
              strokes,
            )}
          {annotateKind}
          {selectedMarks}
          {draftMarkDefaults}
          {onSelectMark}
          {onUpdateMarks}
          {onDeleteMarks}
          {onCloseMarkPopover}
        />
      {/if}
    {/each}
  </div>
</div>

<div class="sr-only" aria-live="polite" aria-atomic="true">{selAnnouncement}</div>

{#if selBar && !annotateMode}
  <div
    class={`pdf-sel-bar ${selBar.below ? "is-below" : ""}`}
    style="left: {selBar.x}px; top: {selBar.y}px"
    role="toolbar"
    tabindex="-1"
    aria-label="Selection actions"
    onmousedown={(e) => e.preventDefault()}
  >
    <div class="pdf-sel-bar-row">
      {#if canMark}
        <span class="pdf-sel-colorbox" role="group" aria-label="Mark colour and opacity">
          {#each MARK_PALETTE as c (c)}
            <button
              type="button"
              class={`pdf-sel-swatch-btn ${pendingColor === c ? "is-active" : ""}`}
              style={`background: ${c}`}
              aria-label={`Highlight with colour ${c}`}
              aria-pressed={pendingColor === c}
              title={`Highlight ${c}`}
              onclick={() => {
                pendingColor = c;
                markSelection("highlight");
              }}
            ></button>
          {/each}
          <MenuSelect
            value={String(Math.round(pendingOpacity * 100))}
            options={OPACITY_OPTIONS}
            label="Mark opacity"
            buttonClass="pdf-sel-opacity-btn"
            align="right"
            onChange={(v) => (pendingOpacity = Number(v) / 100)}
          />
        </span>
        <TooltipButton
          class="pdf-sel-bar-btn"
          label="Underline"
          aria-label="Underline"
          onclick={() => markSelection("underline")}
        >
          <Icon name="underline" size={15} />
        </TooltipButton>
        <TooltipButton
          class="pdf-sel-bar-btn"
          label="Strikethrough"
          aria-label="Strikethrough"
          onclick={() => markSelection("strikethrough")}
        >
          <Icon name="strikethrough" size={15} />
        </TooltipButton>
        <TooltipButton
          class="pdf-sel-bar-btn"
          label="Squiggly"
          aria-label="Squiggly"
          onclick={() => markSelection("squiggly")}
        >
          <Icon name="squiggly" size={15} />
        </TooltipButton>
      {/if}
      <TooltipButton
        class="pdf-sel-bar-btn"
        label="Copy"
        aria-label="Copy"
        onclick={() => void copySelection()}
      >
        <Icon name="copy" size={15} />
      </TooltipButton>
    </div>
  </div>
{/if}
