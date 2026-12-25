<script lang="ts">
	import { untrack } from "svelte";
	import Icon from "../shared/Icons.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import FocusModeButton from "../shared/FocusModeButton.svelte";
	import MagnificationPill from "./MagnificationPill.svelte";
	import SearchSnippet from "../shared/SearchSnippet.svelte";
	import Thumbnails from "./Thumbnails.svelte";
	import Viewer from "./Viewer.svelte";
	import {
		addBookmark,
		createAnnotation,
		deleteAnnotation,
		updateAnnotation,
		exportAnnotatedPdf,
		exportDocumentDialog,
		deleteBookmark,
		getOutline,
		listEmbeddedAnnotations,
		listAnnotations,
		listBookmarks,
		saveReadingPosition,
		searchDocument,
		setRenderEpoch,
		type Annotation,
		type Bookmark,
		type DocumentInfo,
		type EmbeddedAnnotation,
		type NormalizedRect,
		type OutlineItem,
		type ReadingPosition,
		type SearchHit,
	} from "../../lib/api";
	import { MARK_KIND_DEFAULTS } from "../../lib/marks";

	import "../../styles/reader.css";

	type FitMode = "fit-width" | "fit-page" | "automatic" | "custom";
	type PaneId = "pages" | "outline" | "bookmarks" | "search" | "annotations";
	type ToastTone = "info" | "error";

	interface PdfReaderProps {
		info: DocumentInfo;
		position: ReadingPosition | null;
		/** False for external previews: highlights/bookmarks/position are
		 *  library-owned, so those tools stay hidden until imported. */
		managed?: boolean;
		onAddToLibrary?: () => void;
		onClose: () => void;
		onToast: (message: string, tone?: ToastTone) => void;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
		onPositionChange?: (position: ReadingPosition) => void;
	}

	let {
		info,
		position,
		managed = true,
		onAddToLibrary,
		onClose,
		onToast,
		focusMode = false,
		onToggleFocusMode,
		onPositionChange,
	}: PdfReaderProps = $props();



	// Snapshot the resume position once. This reader is remounted per document
	// (see App.svelte's keyed block), so later prop changes should not yank the
	// reader back to an old page.
	const initial = untrack(() => {
		const page = Math.min(position?.page ?? 0, Math.max(0, info.page_count - 1));
		return {
			page,
			// Default magnification is 150% for newly opened PDFs;
			// a saved reading position keeps its own zoom.
			fitMode: "custom" as FitMode,
			zoom: position?.zoom ?? 1.5,
		};
	});

	let currentPage = $state(initial.page);
	let fitMode = $state<FitMode>(initial.fitMode);
	let customZoom = $state(initial.zoom);
	let rotation = $state(0);
	let twoPage = $state(false);
	let annotateMode = $state(false);
	const MARK_KINDS = [
		{ id: "highlight", label: "Highlight", color: MARK_KIND_DEFAULTS.highlight.color },
		{ id: "underline", label: "Underline", color: MARK_KIND_DEFAULTS.underline.color },
		{
			id: "strikethrough",
			label: "Strikeout",
			color: MARK_KIND_DEFAULTS.strikethrough.color,
		},
		{ id: "squiggly", label: "Squiggly", color: MARK_KIND_DEFAULTS.squiggly.color },
		{ id: "sticky_note", label: "Note", color: MARK_KIND_DEFAULTS.sticky_note.color },
		{ id: "drawing", label: "Draw", color: MARK_KIND_DEFAULTS.drawing.color },
	] as const;
	type MarkKind = (typeof MARK_KINDS)[number]["id"];
	const MARK_LABELS: Record<string, string> = {
		highlight: "Highlight",
		underline: "Underline",
		strikethrough: "Strikeout",
		note: "Note",
		sticky_note: "Sticky note",
		drawing: "Drawing",
	};
	let markKind = $state<MarkKind>("highlight");

	function setMarkKind(kind: MarkKind) {
		if (markKind === kind && annotateMode) {
			annotateMode = false;
		} else {
			markKind = kind;
			annotateMode = true;
		}
	}
	let pane = $state<PaneId | null>(null);
	let viewportW = $state(0);
	let viewportH = $state(0);
	let epoch = $state(0);
	let gotoSignal = $state<{ page: number; nonce: number } | null>(null);
	let pageInput = $state(String(initial.page + 1));

	let outline = $state<OutlineItem[]>([]);
	let bookmarks = $state<Bookmark[]>([]);
	let annotations = $state<Annotation[]>([]);

	let searchInput = $state("");
	let searchQuery = $state("");
	let hits = $state<SearchHit[]>([]);
	let hitIndex = $state(0);
	let searching = $state(false);
	let searchInputEl: HTMLInputElement | undefined = $state();
	let pageInputEl: HTMLInputElement | undefined = $state();

	const pageCount = $derived(info.page_count);
	const progress = $derived(pageCount > 0 ? currentPage / Math.max(1, pageCount - 1) : 0);

	function effSize(page: number): { w: number; h: number } {
		const size = info.page_sizes[page] ?? { width: 612, height: 792 };
		return rotation % 2 === 1 ? { w: size.height, h: size.width } : { w: size.width, h: size.height };
	}

	const columnPtW = $derived.by(() => {
		if (info.page_sizes.length === 0) return 1;
		const widths = info.page_sizes.map((_, page) => effSize(page).w);
		if (!twoPage) return Math.max(...widths);
		let widest = widths[0] ?? 1;
		for (let i = 1; i < widths.length; i += 2) {
			widest = Math.max(widest, (widths[i] ?? 0) + (widths[i + 1] ?? 0));
		}
		return widest;
	});

	const effectiveZoom = $derived.by(() => {
		if (viewportW === 0) return customZoom;
		if (fitMode === "fit-width") {
			return Math.max(0.1, (viewportW - 48) / columnPtW);
		}
		if (fitMode === "fit-page") {
			const size = effSize(currentPage);
			if (!size.w || !size.h) return customZoom;
			return Math.max(0.1, Math.min((viewportW - 48) / size.w, (viewportH - 48) / size.h));
		}
		if (fitMode === "automatic") {
			// Automatic prefers readable width (capped at 150%), but falls
			// back to fit-page on small viewports where width-fit would
			// shrink below 100%.
			const widthScale = Math.max(0.1, (viewportW - 48) / columnPtW);
			if (widthScale < 1) {
				const size = effSize(currentPage);
				if (size.w && size.h) {
					return Math.max(
						0.1,
						Math.min((viewportW - 48) / size.w, (viewportH - 48) / size.h),
					);
				}
			}
			return Math.min(widthScale, 1.5);
		}
		return customZoom;
	});

	const MAG_PRESETS = [50, 75, 100, 125, 150, 175, 200];
	const zoomCurrent = $derived(
		fitMode !== "custom"
			? fitMode
			: MAG_PRESETS.includes(Math.round(customZoom * 100))
				? String(Math.round(customZoom * 100))
				: "",
	);

	$effect(() => {
		pageInput = String(currentPage + 1);
	});

	let lastBucket: number | null = null;
	$effect(() => {
		// Mirror of PageView's hi-res scale (×1.25 supersample; the
		// native scale factor term there is approximated by DPR here —
		// epoch bumps are cache hygiene, not correctness).
		const bucket = bucketOf(effectiveZoom * (window.devicePixelRatio || 1) * 1.25);
		if (lastBucket !== null && bucket !== lastBucket) void bumpEpoch();
		lastBucket = bucket;
	});

	// Kept in sync with hippo-document's bucket_scale: round up to the
	// next quarter step, clamped to [0.25, 8].
	function bucketOf(scale: number): number {
		const s = Math.min(8, Math.max(0.05, scale));
		return Math.min(8, Math.max(0.25, Math.ceil(s * 4) / 4));
	}

	async function bumpEpoch() {
		try {
			epoch = await setRenderEpoch();
		} catch {
			/* worker unavailable */
		}
	}

	function gotoPage(page: number) {
		const target = Math.min(Math.max(0, page), Math.max(0, pageCount - 1));
		currentPage = target;
		gotoSignal = { page: target, nonce: (gotoSignal?.nonce ?? 0) + 1 };
	}

	function commitPageInput() {
		const parsed = Number.parseInt(pageInput.replace(/[^\d]/g, ""), 10);
		if (Number.isFinite(parsed)) gotoPage(parsed - 1);
		else pageInput = String(currentPage + 1);
	}

	function zoomBy(factor: number) {
		fitMode = "custom";
		customZoom = Math.min(8, Math.max(0.1, effectiveZoom * factor));
	}

	function applyZoom(value: string) {
		if (value === "fit-page" || value === "fit-width" || value === "automatic") {
			fitMode = value;
			return;
		}
		const percent = Number(value);
		if (Number.isFinite(percent) && percent > 0) {
			fitMode = "custom";
			customZoom = Math.min(8, Math.max(0.1, percent / 100));
		}
	}

	// --- Trackpad pinch zoom (ctrl+wheel / multi-touch) ---
	// DocRust-style: capture a gesture snapshot, preview via a GPU
	// CSS transform on the page spacer (zero re-renders), then commit
	// the real zoom after 140ms idle with scroll anchoring restored.
	// The global ctrl+wheel preventDefault in main.ts still blocks
	// whole-window zoom; this handler (bubble phase on the stage)
	// receives the event first for document zoom only.
	let stageEl = $state<HTMLDivElement | null>(null);
	interface PinchSession {
		baseScale: number;
		liveScale: number;
		spacerEl: HTMLElement;
		viewerEl: HTMLElement;
		anchorX: number;
		anchorY: number;
		fracX: number;
		fracY: number;
		offX: number;
		offY: number;
	}
	let pinchSession: PinchSession | null = null;
	let pinchRaf: number | null = null;
	let pinchCommitTimer: ReturnType<typeof setTimeout> | null = null;
	let lastPinchAt = 0;

	function setPillReadout(scale: number) {
		const btn = stageEl?.querySelector(".mag-pill-center");
		if (btn) btn.textContent = `${Math.round(scale * 100)}%`;
	}

	function startPinchSession(clientX: number, clientY: number): PinchSession | null {
		if (!stageEl) return null;
		const spacerEl = stageEl.querySelector<HTMLElement>(".spacer");
		const viewerEl = stageEl.querySelector<HTMLElement>(".viewer");
		if (!spacerEl || !viewerEl) return null;
		const sr = spacerEl.getBoundingClientRect();
		const vr = viewerEl.getBoundingClientRect();
		const offX = clientX - vr.left;
		const offY = clientY - vr.top;
		const baseScale = effectiveZoom;
		pinchSession = {
			baseScale,
			liveScale: baseScale,
			spacerEl,
			viewerEl,
			anchorX: clientX - sr.left,
			anchorY: clientY - sr.top,
			fracX: (viewerEl.scrollLeft + offX) / Math.max(1, spacerEl.scrollWidth),
			fracY: (viewerEl.scrollTop + offY) / Math.max(1, spacerEl.scrollHeight),
			offX,
			offY,
		};
		return pinchSession;
	}

	function applyPinchFactor(factor: number, clientX: number, clientY: number) {
		lastPinchAt = performance.now();
		const session = pinchSession ?? startPinchSession(clientX, clientY);
		if (!session) return;
		session.liveScale = Math.min(8, Math.max(0.1, session.liveScale * factor));
		setPillReadout(session.liveScale);
		if (pinchRaf === null) {
			pinchRaf = requestAnimationFrame(() => {
				pinchRaf = null;
				const cur = pinchSession;
				if (!cur) return;
				const ratio = cur.liveScale / cur.baseScale;
				const tx = cur.anchorX * (1 - ratio);
				const ty = cur.anchorY * (1 - ratio);
				cur.spacerEl.style.transition = "none";
				cur.spacerEl.style.willChange = "transform";
				cur.spacerEl.style.transformOrigin = "0 0";
				cur.spacerEl.style.transform = `translate3d(${tx}px, ${ty}px, 0) scale(${ratio})`;
			});
		}
		if (pinchCommitTimer) clearTimeout(pinchCommitTimer);
		pinchCommitTimer = setTimeout(commitPinch, 140);
	}

	function commitPinch() {
		if (pinchRaf !== null) {
			cancelAnimationFrame(pinchRaf);
			pinchRaf = null;
		}
		const session = pinchSession;
		pinchSession = null;
		if (!session) return;
		session.spacerEl.style.transform = "";
		session.spacerEl.style.willChange = "";
		session.spacerEl.style.transformOrigin = "";
		session.spacerEl.style.transition = "";
		setPillReadout(effectiveZoom);
		if (Math.abs(session.liveScale - session.baseScale) < 0.0005) return;
		fitMode = "custom";
		customZoom = session.liveScale;
		// Restore the gesture anchor point after the real re-layout.
		requestAnimationFrame(() =>
			requestAnimationFrame(() => {
				const spacer = stageEl?.querySelector<HTMLElement>(".spacer");
				const viewer = stageEl?.querySelector<HTMLElement>(".viewer");
				if (spacer && viewer) {
					viewer.scrollTop = Math.max(0, session.fracY * spacer.scrollHeight - session.offY);
					viewer.scrollLeft = Math.max(0, session.fracX * spacer.scrollWidth - session.offX);
				}
				setPillReadout(customZoom);
			}),
		);
	}

	$effect(() => {
		const el = stageEl;
		if (!el) return;
		const onWheel = (e: WheelEvent) => {
			if (e.ctrlKey || e.metaKey) {
				e.preventDefault();
				e.stopPropagation();
				const norm = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaMode === 2 ? e.deltaY * 400 : e.deltaY;
				applyPinchFactor(Math.exp(-norm * 0.01), e.clientX, e.clientY);
				return;
			}
			// Suppress trailing touchpad scroll momentum right after a pinch.
			if (
				performance.now() - lastPinchAt < 120 &&
				Math.abs(e.deltaY) >= Math.abs(e.deltaX)
			) {
				e.preventDefault();
			}
		};
		el.addEventListener("wheel", onWheel, { passive: false });

		// Multi-touch pinch fallback (drivers that send pointer events
		// instead of ctrl+wheel).
		const touches = new Map<number, { x: number; y: number }>();
		let lastDist: number | null = null;
		const twoFingerDist = () => {
			const pts = [...touches.values()];
			return pts.length === 2 ? Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y) : null;
		};
		const inStage = (x: number, y: number) => {
			const r = el.getBoundingClientRect();
			return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
		};
		const onPointerDown = (e: PointerEvent) => {
			if (e.pointerType !== "touch" || !inStage(e.clientX, e.clientY)) return;
			touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
			lastDist = twoFingerDist();
		};
		const onPointerMove = (e: PointerEvent) => {
			if (e.pointerType !== "touch" || !touches.has(e.pointerId)) return;
			touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
			if (touches.size === 2) {
				const d = twoFingerDist();
				if (d !== null && lastDist !== null && lastDist > 10) {
					const ratio = d / lastDist;
					if (Math.abs(ratio - 1) > 0.005) {
						const pts = [...touches.values()];
						applyPinchFactor(ratio, (pts[0].x + pts[1].x) / 2, (pts[0].y + pts[1].y) / 2);
					}
				}
				lastDist = d;
			}
		};
		const onPointerEnd = (e: PointerEvent) => {
			if (e.pointerType !== "touch") return;
			touches.delete(e.pointerId);
			lastDist = twoFingerDist();
		};
		window.addEventListener("pointerdown", onPointerDown, { passive: true });
		window.addEventListener("pointermove", onPointerMove, { passive: true });
		window.addEventListener("pointerup", onPointerEnd, { passive: true });
		window.addEventListener("pointercancel", onPointerEnd, { passive: true });
		return () => {
			el.removeEventListener("wheel", onWheel);
			window.removeEventListener("pointerdown", onPointerDown);
			window.removeEventListener("pointermove", onPointerMove);
			window.removeEventListener("pointerup", onPointerEnd);
			window.removeEventListener("pointercancel", onPointerEnd);
			if (pinchCommitTimer) clearTimeout(pinchCommitTimer);
			if (pinchRaf !== null) cancelAnimationFrame(pinchRaf);
		};
	});

	function togglePane(next: PaneId) {
		pane = pane === next ? null : next;
		if (pane === "search") {
			requestAnimationFrame(() => searchInputEl?.focus());
		}
	}

	async function reloadAnnotations() {
		try {
			annotations = await listAnnotations(info.id);
		} catch (cause) {
			// Surface load failures instead of silently showing an empty
			// marks list (a broken query once hid every mark).
			annotations = [];
			onToast(`Could not load marks: ${String(cause)}`, "error");
		}
	}

	// Markup embedded in the file by other tools: listed read-only
	// under "In this file" (rendered by the engine into the page).
	let embeddedAnnotations = $state<EmbeddedAnnotation[]>([]);

	async function reloadEmbedded() {
		try {
			embeddedAnnotations = await listEmbeddedAnnotations();
		} catch {
			embeddedAnnotations = [];
		}
	}

	const EMBEDDED_KIND_LABELS: Record<string, { label: string; color: string }> = {
		highlight: { label: "Highlight", color: "#7FD3FF" },
		underline: { label: "Underline", color: "#6BA8E8" },
		strikethrough: { label: "Strikeout", color: "#E56B6F" },
		squiggly: { label: "Squiggly", color: "#9E6BE8" },
		note: { label: "Note", color: "#FFD93B" },
		drawing: { label: "Drawing", color: "#8A8F98" },
		stamp: { label: "Stamp", color: "#8A8F98" },
		caret: { label: "Caret", color: "#8A8F98" },
	};

	async function reloadBookmarks() {
		try {
			bookmarks = await listBookmarks(info.id);
		} catch {
			bookmarks = [];
		}
	}

	async function reloadOutline() {
		try {
			outline = await getOutline();
		} catch {
			outline = [];
		}
	}

	async function addBookmarkAtCurrent() {
		if (!managed) return;
		const bookmark: Bookmark = {
			id: crypto.randomUUID(),
			document_id: info.id,
			page: currentPage,
			label: null,
			created_at: Math.floor(Date.now() / 1000),
		};
		try {
			await addBookmark(bookmark.id, bookmark.document_id, bookmark.page, bookmark.label);
			bookmarks = [...bookmarks, bookmark].sort((a, b) => a.page - b.page);
			onToast(`Bookmarked page ${currentPage + 1}.`, "info");
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function removeBookmark(id: string) {
		try {
			await deleteBookmark(id);
			bookmarks = bookmarks.filter((bookmark) => bookmark.id !== id);
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	// --- Mark ops with undo/redo ------------------------------------
	// One history entry per create call; a selection capture creates
	// its line boxes back-to-back under one group id, and undo
	// coalesces consecutive same-group creates into one step.
	type MarkHistoryOp =
		| { type: "create"; items: Annotation[] }
		| { type: "delete"; items: Annotation[] }
		| { type: "update"; before: Annotation[]; after: Annotation[] };
	let undoStack = $state<MarkHistoryOp[]>([]);
	let redoStack = $state<MarkHistoryOp[]>([]);
	let selectedGroupId = $state<string | null>(null);
	const selectedMarks = $derived(
		selectedGroupId
			? annotations.filter((a) => (a.group_id ?? a.id) === selectedGroupId)
			: null,
	);

	function pushMarkHistory(op: MarkHistoryOp) {
		undoStack = [...undoStack.slice(-99), op];
		redoStack = [];
	}

	async function applyCreateMarks(items: Annotation[]) {
		for (const a of items) await createAnnotation(a);
		annotations = [
			...annotations.filter((x) => !items.some((i) => i.id === x.id)),
			...items,
		];
	}

	async function applyDeleteMarks(items: Annotation[]) {
		for (const a of items) await deleteAnnotation(a.id);
		annotations = annotations.filter((x) => !items.some((i) => i.id === x.id));
	}

	async function applyUpdateMarks(rows: Annotation[]) {
		for (const a of rows) await updateAnnotation(a);
		annotations = annotations.map((x) => rows.find((r) => r.id === x.id) ?? x);
	}

	async function undoMarks() {
		const top = undoStack[undoStack.length - 1];
		if (!top) return;
		try {
			if (top.type === "create") {
				const gid = top.items[0]?.group_id ?? null;
				const items = [...top.items];
				let rest = undoStack.slice(0, -1);
				if (gid) {
					for (;;) {
						const prev = rest[rest.length - 1];
						if (!prev || prev.type !== "create" || prev.items[0]?.group_id !== gid) break;
						items.unshift(...prev.items);
						rest = rest.slice(0, -1);
					}
				}
				await applyDeleteMarks(items);
				undoStack = rest;
				redoStack = [...redoStack, { type: "create", items }];
			} else if (top.type === "delete") {
				await applyCreateMarks(top.items);
				undoStack = undoStack.slice(0, -1);
				redoStack = [...redoStack, top];
			} else {
				await applyUpdateMarks(top.before);
				undoStack = undoStack.slice(0, -1);
				redoStack = [...redoStack, top];
			}
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function redoMarks() {
		const top = redoStack[redoStack.length - 1];
		if (!top) return;
		try {
			if (top.type === "create") await applyCreateMarks(top.items);
			else if (top.type === "delete") await applyDeleteMarks(top.items);
			else await applyUpdateMarks(top.after);
			redoStack = redoStack.slice(0, -1);
			undoStack = [...undoStack, top];
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function updateMarks(
		ids: string[],
		patch: { color?: string; opacity?: number; note?: string | null },
	) {
		const before = annotations.filter((a) => ids.includes(a.id));
		if (before.length === 0) return;
		const now = Math.floor(Date.now() / 1000);
		const after = before.map((a) => ({
			...a,
			...(patch.color ? { color: patch.color } : {}),
			...(patch.opacity !== undefined ? { opacity: patch.opacity } : {}),
			...("note" in patch ? { note: patch.note } : {}),
			updated_at: now,
		}));
		try {
			await applyUpdateMarks(after);
			pushMarkHistory({ type: "update", before, after });
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function deleteMarks(ids: string[]) {
		const items = annotations.filter((a) => ids.includes(a.id));
		if (items.length === 0) return;
		try {
			await applyDeleteMarks(items);
			pushMarkHistory({ type: "delete", items });
			if (
				selectedGroupId &&
				items.some((i) => (i.group_id ?? i.id) === selectedGroupId)
			) {
				selectedGroupId = null;
			}
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	function selectMark(ann: Annotation) {
		selectedGroupId = ann.group_id ?? ann.id;
	}

	async function handleCreateAnnotation(
		page: number,
		rect: NormalizedRect,
		text: string | null,
		kindOverride?: string,
		groupId?: string,
		colorOverride?: string,
		opacityOverride?: number,
		quadsOverride?: import("../../lib/api").NormalizedQuad[],
		strokesOverride?: import("../../lib/api").NormalizedPoint[],
	) {
		const now = Math.floor(Date.now() / 1000);
		const kind = (MARK_KINDS.find((k) => k.id === kindOverride)?.id ?? markKind) as Annotation["kind"];
		const defaults = MARK_KIND_DEFAULTS[kind] ?? MARK_KIND_DEFAULTS.highlight;
		// Selection captures carry the quote in `text`; drag-draft marks
		// (no kind override) carry the user's note instead.
		const isDraft = !kindOverride;
		const annotation: Annotation = {
			id: crypto.randomUUID(),
			document_id: info.id,
			page,
			kind,
			rect,
			color: colorOverride ?? defaults.color,
			opacity: opacityOverride ?? defaults.opacity,
			text: isDraft ? null : text,
			note: isDraft ? text : null,
			group_id: groupId ?? null,
			quads: quadsOverride ?? [
				{
					x1: rect.x,
					y1: rect.y,
					x2: rect.x + rect.width,
					y2: rect.y,
					x3: rect.x,
					y3: rect.y + rect.height,
					x4: rect.x + rect.width,
					y4: rect.y + rect.height,
				},
			],
			strokes: strokesOverride ?? [],
			created_at: now,
			updated_at: now,
		};
		try {
			await createAnnotation(annotation);
			annotations = [...annotations, annotation];
			pushMarkHistory({ type: "create", items: [annotation] });
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function removeAnnotation(id: string) {
		await deleteMarks([id]);
	}

	// Selection-driven marks store one row per line box under a shared
	// group id; the Marks pane lists them as single entries.
	const annotationGroups = $derived.by(() => {
		const map = new Map<string, Annotation[]>();
		for (const ann of annotations) {
			const key = ann.group_id ?? ann.id;
			map.set(key, [...(map.get(key) ?? []), ann]);
		}
		return [...map.values()].map((items) => ({
			key: items[0].group_id ?? items[0].id,
			items,
			first: items[0],
		}));
	});

	async function removeAnnotationGroup(ids: string[]) {
		await deleteMarks(ids);
	}

	// Marks pane: kind filter + text search over quote/note.
	let markKindFilter = $state<string>("all");
	let markSearch = $state("");
	const visibleMarkGroups = $derived(
		annotationGroups.filter((g) => {
			if (markKindFilter !== "all" && g.first.kind !== markKindFilter) return false;
			const q = markSearch.trim().toLowerCase();
			if (!q) return true;
			return g.items.some((a) =>
				`${a.text ?? ""}\n${a.note ?? ""}`.toLowerCase().includes(q),
			);
		}),
	);
	let editingGroupKey = $state<string | null>(null);
	let markNoteDraft = $state("");

	function groupQuote(items: Annotation[]): string {
		const lines: string[] = [];
		for (const a of items) {
			const t = a.text?.trim();
			if (t && lines[lines.length - 1] !== t) lines.push(t);
		}
		return lines.join("\n") || items[0]?.note?.trim() || "";
	}

	// Embedded (in-file) annotations can be adopted into editable
	// sidecar marks, preserving quads/colour defaults/text.
	let adoptedEmbKeys = $state<string[]>([]);
	const ADOPTABLE_KINDS: Record<string, Annotation["kind"]> = {
		highlight: "highlight",
		underline: "underline",
		strikethrough: "strikethrough",
		squiggly: "squiggly",
		note: "sticky_note",
	};
	function embKey(emb: EmbeddedAnnotation, index: number): string {
		return `${emb.page}:${emb.kind}:${index}`;
	}
	async function adoptEmbedded(emb: EmbeddedAnnotation, index: number) {
		const kind = ADOPTABLE_KINDS[emb.kind];
		if (!kind) return;
		const defaults = MARK_KIND_DEFAULTS[kind] ?? MARK_KIND_DEFAULTS.highlight;
		const now = Math.floor(Date.now() / 1000);
		const annotation: Annotation = {
			id: crypto.randomUUID(),
			document_id: info.id,
			page: emb.page,
			kind,
			rect: emb.rect,
			color: defaults.color,
			opacity: defaults.opacity,
			text: emb.text,
			note: null,
			group_id: null,
			quads:
				emb.quads && emb.quads.length > 0
					? emb.quads
					: [
							{
								x1: emb.rect.x,
								y1: emb.rect.y,
								x2: emb.rect.x + emb.rect.width,
								y2: emb.rect.y,
								x3: emb.rect.x,
								y3: emb.rect.y + emb.rect.height,
								x4: emb.rect.x + emb.rect.width,
								y4: emb.rect.y + emb.rect.height,
							},
						],
			created_at: now,
			updated_at: now,
		};
		try {
			await createAnnotation(annotation);
			annotations = [...annotations, annotation];
			pushMarkHistory({ type: "create", items: [annotation] });
			adoptedEmbKeys = [...adoptedEmbKeys, embKey(emb, index)];
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	// Export marks into a copy of the PDF (original stays immutable):
	// live annotations by default, or flattened into page content.
	async function exportMarks(flattened: boolean) {
		const base = info.title?.trim() ? info.title : "document";
		const dest = await exportDocumentDialog(
			flattened ? `${base} (flattened).pdf` : `${base} (annotated).pdf`,
		);
		if (!dest) return;
		try {
			const n = await exportAnnotatedPdf(info.id, dest, flattened);
			onToast(`Exported ${n} ${n === 1 ? "mark" : "marks"} to ${dest}`);
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function copyGroupQuote(items: Annotation[]) {
		const quote = groupQuote(items);
		if (!quote) return;
		try {
			await navigator.clipboard.writeText(quote);
			onToast("Quote copied.");
		} catch {
			onToast("Clipboard unavailable.", "error");
		}
	}

	async function runSearch() {
		const query = searchInput.trim();
		if (!query || searching) return;
		searching = true;
		try {
			const next = await searchDocument(query);
			searchQuery = query;
			hits = next;
			hitIndex = 0;
			if (next.length > 0) gotoPage(next[0].page);
		} catch (cause) {
			onToast(String(cause), "error");
		} finally {
			searching = false;
		}
	}

	function stepHit(delta: number) {
		if (hits.length === 0) return;
		hitIndex = (hitIndex + delta + hits.length) % hits.length;
		gotoPage(hits[hitIndex].page);
	}

	// Keep the active hit visible in the results pane while
	// stepping (Prev/Next, repeated Enter, pager) — the pane is
	// its own scroller, so adjust it directly instead of
	// scrollIntoView (which would also yank the reader pane).
	let searchResultsEl = $state<HTMLDivElement | null>(null);
	$effect(() => {
		void hitIndex;
		void hits.length;
		const container = searchResultsEl;
		if (!container) return;
		const active = container.querySelector<HTMLElement>(
			`[data-hit-index="${hitIndex}"]`,
		);
		if (!active) return;
		const cr = container.getBoundingClientRect();
		const ar = active.getBoundingClientRect();
		if (ar.top < cr.top) container.scrollTop -= cr.top - ar.top;
		else if (ar.bottom > cr.bottom) container.scrollTop += ar.bottom - cr.bottom;
	});

	function savePosition(page: number, within: number) {
		onPositionChange?.({ page, zoom: effectiveZoom, scroll_offset: within });
		if (!managed) return;
		void saveReadingPosition(info.id, page, effectiveZoom, within).catch(() => undefined);
	}

	function handleKeys(event: KeyboardEvent) {
		const mod = event.ctrlKey || event.metaKey;
		const target = event.target as HTMLElement | null;
		const typing =
			target instanceof HTMLInputElement ||
			target instanceof HTMLTextAreaElement ||
			target instanceof HTMLSelectElement ||
			target?.isContentEditable === true;

		if (mod && event.key.toLowerCase() === "f") {
			event.preventDefault();
			pane = "search";
			requestAnimationFrame(() => searchInputEl?.focus());
			return;
		}
		if (mod && event.key.toLowerCase() === "g") {
			event.preventDefault();
			pageInputEl?.focus();
			pageInputEl?.select();
			return;
		}
		if (event.key === "Escape") {
			if (selectedGroupId) selectedGroupId = null;
			else if (pane) pane = null;
			else if (annotateMode) annotateMode = false;
			else if (focusMode) onToggleFocusMode?.();
			return;
		}
		if (typing) return;

		if (mod && event.key.toLowerCase() === "z" && !event.shiftKey) {
			event.preventDefault();
			void undoMarks();
			return;
		}
		if (mod && ((event.key.toLowerCase() === "z" && event.shiftKey) || event.key.toLowerCase() === "y")) {
			event.preventDefault();
			void redoMarks();
			return;
		}

		if (mod && event.key.toLowerCase() === "d") {
			event.preventDefault();
			void addBookmarkAtCurrent();
			return;
		}
		if (mod && (event.key === "+" || event.key === "=")) {
			event.preventDefault();
			zoomBy(1.15);
			return;
		}
		if (mod && event.key === "-") {
			event.preventDefault();
			zoomBy(1 / 1.15);
			return;
		}
		if (mod && event.key === "0") {
			event.preventDefault();
			fitMode = "fit-page";
			return;
		}
		if (event.key === "ArrowRight" || event.key === "PageDown") {
			event.preventDefault();
			gotoPage(currentPage + 1);
			return;
		}
		if (event.key === "ArrowLeft" || event.key === "PageUp") {
			event.preventDefault();
			gotoPage(currentPage - 1);
			return;
		}
		if (event.key === "Home") {
			event.preventDefault();
			gotoPage(0);
			return;
		}
		if (event.key === "End") {
			event.preventDefault();
			gotoPage(pageCount - 1);
		}
	}

	function closeReader() {
		savePosition(currentPage, 0);
		onClose();
	}

	$effect(() => {
		void info.id;
		void bumpEpoch();
		void reloadOutline();
		void reloadBookmarks();
		void reloadAnnotations();
		void reloadEmbedded();
	});
</script>

<svelte:window onkeydown={handleKeys} />

<div class="pdf-viewer">
	<div class="viewer-toolbar pdf-toolbar">
		<div class="pdf-toolbar-left">
			<div class="toolbar-group" role="group" aria-label="Panels">
				<TooltipButton
					class={`tool-button ${pane === "pages" ? "is-active" : ""}`}
					onclick={() => togglePane("pages")}
					aria-label="Page thumbnails"
					aria-pressed={pane === "pages"}
					label="Pages"
				>
					<Icon name="book" size={17} />
				</TooltipButton>
				<TooltipButton
					class={`tool-button ${pane === "outline" ? "is-active" : ""}`}
					onclick={() => togglePane("outline")}
					aria-label="Document outline"
					aria-pressed={pane === "outline"}
					label="Outline"
				>
					<Icon name="list" size={17} />
				</TooltipButton>
				<TooltipButton
					class={`tool-button ${pane === "bookmarks" ? "is-active" : ""}`}
					onclick={() => togglePane("bookmarks")}
					aria-label="Your bookmarks"
					aria-pressed={pane === "bookmarks"}
					label="Bookmarks"
				>
					<Icon name="tag" size={17} />
				</TooltipButton>
				<TooltipButton
					class={`tool-button ${pane === "search" ? "is-active" : ""}`}
					onclick={() => togglePane("search")}
					aria-label="Search document"
					aria-pressed={pane === "search"}
					label="Search (Ctrl+F)"
				>
					<Icon name="search" size={17} />
				</TooltipButton>
				{#if managed}
					<TooltipButton
						class={`tool-button ${pane === "annotations" ? "is-active" : ""}`}
						onclick={() => togglePane("annotations")}
						aria-label="Show annotations"
						aria-pressed={pane === "annotations"}
						label="Marks"
					>
						<Icon name="highlight" size={17} />
						{#if annotationGroups.length > 0}
							<span class="pdf-mark-count">{annotationGroups.length}</span>
						{/if}
					</TooltipButton>
				{/if}
			</div>

			<div class="toolbar-group page-nav">
				<TooltipButton
					class="tool-button"
					onclick={() => gotoPage(currentPage - 1)}
					disabled={currentPage <= 0}
					aria-label="Previous page"
					label="Previous page"
				>
					<Icon name="chevron-left" size={17} />
				</TooltipButton>
				<input
					class="page-input"
					bind:this={pageInputEl}
					bind:value={pageInput}
					onfocus={(event) => event.currentTarget.select()}
					onblur={commitPageInput}
					onkeydown={(event) => {
						if (event.key === "Enter") commitPageInput();
						if (event.key === "Escape") {
							pageInput = String(currentPage + 1);
							event.currentTarget.blur();
						}
					}}
					inputmode="numeric"
					aria-label="Page number (Ctrl+G)"
				/>
				<span class="page-total">/ {pageCount || "—"}</span>
				<TooltipButton
					class="tool-button"
					onclick={() => gotoPage(currentPage + 1)}
					disabled={currentPage >= pageCount - 1}
					aria-label="Next page"
					label="Next page"
				>
					<Icon name="chevron-right" size={17} />
				</TooltipButton>
			</div>
		</div>

		<div class="pdf-toolbar-right">
			<div class="toolbar-group zoom-group">
				<MagnificationPill
					percent={Math.round(effectiveZoom * 100)}
					current={zoomCurrent}
					onZoomOut={() => zoomBy(1 / 1.15)}
					onZoomIn={() => zoomBy(1.15)}
					onSelect={applyZoom}
				/>
			</div>

			<span class="pdf-toolbar-divider" aria-hidden="true"></span>

			<TooltipButton
				class="tool-button"
				onclick={() => (rotation = (rotation + 1) % 4)}
				aria-label="Rotate clockwise"
				label="Rotate"
			>
				<Icon name="rotate" size={17} />
			</TooltipButton>
			<TooltipButton
				class={`tool-button ${twoPage ? "is-active" : ""}`}
				onclick={() => (twoPage = !twoPage)}
				aria-label="Two-page spread"
				aria-pressed={twoPage}
				label="Two-page spread"
			>
				<Icon name="grid" size={17} />
			</TooltipButton>
			{#if managed}
				<TooltipButton
					class="tool-button"
					onclick={() => void addBookmarkAtCurrent()}
					aria-label="Bookmark this page"
					label="Bookmark this page (Ctrl+D)"
				>
					<Icon name="tag" size={17} />
				</TooltipButton>
			{:else}
				<TooltipButton
					class="tool-text-button"
					onclick={() => onAddToLibrary?.()}
					aria-label="Add this document to your library"
					label="Copy into the library and keep highlights/bookmarks here"
				>
					<Icon name="folder" size={14} /> Add to library
				</TooltipButton>
			{/if}
			<FocusModeButton active={focusMode} onToggle={() => onToggleFocusMode?.()} />
			<TooltipButton class="tool-button" onclick={closeReader} aria-label="Close document" label="Close document">
				<Icon name="close" size={15} />
			</TooltipButton>
		</div>
	</div>

	<div class="reader-progress" aria-hidden="true">
		<span class="reader-progress-fill" style="width: {Math.round(progress * 100)}%"></span>
	</div>

	<div class="pdf-body">
		{#if pane}
			<aside
				class="pdf-side-pane"
				aria-label={pane === "search"
					? "Search"
					: pane === "annotations"
						? "Annotations"
						: pane === "pages"
							? "Pages"
							: pane === "bookmarks"
								? "Bookmarks"
								: "Outline"}
			>
				{#if pane === "pages"}
					<div class="pane-heading">
						<h2>Pages</h2>
						<span>{pageCount ? `${pageCount} pages` : ""}</span>
					</div>
					<div class="pane-scroll pdf-thumb-list" aria-label="Page thumbnails">
						<Thumbnails info={info} {currentPage} onSelect={gotoPage} {epoch} />
					</div>
				{:else if pane === "outline"}
					<div class="pane-heading">
						<h2>Outline</h2>
						<span>{outline.length ? `${outline.length} entries` : ""}</span>
					</div>
					<div class="pane-scroll">
						{#if outline.length === 0}
							<p class="pane-empty">This PDF has no outline. Use the page controls to move around.</p>
						{:else}
							<ul class="outline-list">
								{#each outline as item, index (index)}
									<li>
										{#if item.page !== null}
											<button
												type="button"
												class="outline-item"
												style="padding-left: {8 + item.level * 12}px"
												onclick={() => item.page !== null && gotoPage(item.page)}
											>
												<span class="outline-bullet" aria-hidden="true"></span>
												<span>{item.title || "(untitled)"}</span>
											</button>
										{:else}
											<div class="outline-item" style="padding-left: {8 + item.level * 12}px">
												<span class="outline-bullet" aria-hidden="true"></span>
												<span>{item.title || "(untitled)"}</span>
											</div>
										{/if}
									</li>
								{/each}
							</ul>
						{/if}
						<div class="document-facts">
							<h3>Document</h3>
							{#if info.title}
								<div><span>Title</span><p>{info.title}</p></div>
							{/if}
							{#if info.author}
								<div><span>Author</span><p>{info.author}</p></div>
							{/if}
							<div><span>Pages</span><p>{pageCount}</p></div>
						</div>
					</div>
				{:else if pane === "bookmarks"}
					<div class="pane-heading">
						<h2>Bookmarks</h2>
						<span>{bookmarks.length ? `${bookmarks.length} saved` : ""}</span>
					</div>
					<div class="pane-scroll">
						{#if bookmarks.length === 0}
							<p class="pane-empty">No bookmarks yet. Press Ctrl+D or the bookmark button to save this page.</p>
						{:else}
							{#each bookmarks as bookmark (bookmark.id)}
								<div class="annotation-row">
									<button type="button" class="annotation-row-main" onclick={() => gotoPage(bookmark.page)}>
										<span class="annotation-row-body">
											<span class="annotation-row-kind">Page {bookmark.page + 1}</span>
											<span class="annotation-row-text">{bookmark.label ?? "Bookmark"}</span>
										</span>
									</button>
									<TooltipButton
										class="annotation-delete"
										label="Remove bookmark"
										aria-label={`Remove bookmark on page ${bookmark.page + 1}`}
										onclick={() => void removeBookmark(bookmark.id)}
									>
										<Icon name="trash" size={14} />
									</TooltipButton>
								</div>
							{/each}
						{/if}
					</div>
				{:else if pane === "search"}
					<div class="pane-heading">
						<h2>Search</h2>
						{#if searchQuery && !searching}
							<span>
								{hits.length === 0 ? "0 hits" : `${hitIndex + 1} of ${hits.length} hits`}
							</span>
						{/if}
					</div>
					<form
						class="search-form"
						onsubmit={(event) => {
							event.preventDefault();
							// Re-submitting the same query advances to
							// the next hit (find-next), like browsers.
							if (searchInput.trim() === searchQuery && hits.length > 0) {
								stepHit(1);
							} else {
								void runSearch();
							}
						}}
					>
						<div class="search-field">
							<Icon name="search" size={15} />
							<input
								bind:this={searchInputEl}
								bind:value={searchInput}
								placeholder="Search this document"
								aria-label="Search this document"
							/>
							{#if searchInput}
								<button
									type="button"
									class="search-clear"
									onclick={() => {
										searchInput = "";
										searchQuery = "";
										hits = [];
										hitIndex = 0;
									}}
									aria-label="Clear search"
								>
									×
								</button>
							{/if}
						</div>
						<button class="btn-secondary search-submit" type="submit" disabled={!searchInput.trim() || searching}>
							{searching ? "Searching…" : "Search"}
						</button>
					</form>
					<div class="pane-scroll search-results" bind:this={searchResultsEl}>
						{#if searching}
							<p class="pane-empty">Searching the text layer…</p>
						{:else if searchQuery && hits.length === 0}
							<p class="pane-empty">
								No matches for “{searchQuery}”. The text layer may still be indexing, or this
								PDF may be scanned images.
							</p>
						{/if}
						{#each hits as hit, index (`${hit.page}-${hit.offset}-${index}`)}
							<button
								type="button"
								data-hit-index={index}
								class={`search-hit ${index === hitIndex ? "is-active" : ""}`}
								aria-current={index === hitIndex ? "location" : undefined}
								onclick={() => {
									hitIndex = index;
									gotoPage(hit.page);
								}}
							>
								<span class="search-hit-page">Page {hit.page + 1}</span>
								<span class="search-hit-snippet"><SearchSnippet text={hit.snippet} /></span>
							</button>
						{/each}
						{#if hits.length > 1}
							<div class="search-pager">
								<button class="btn-secondary" type="button" onclick={() => stepHit(-1)}>Previous</button>
								<button class="btn-secondary" type="button" onclick={() => stepHit(1)}>Next</button>
							</div>
						{/if}
					</div>
				{:else}
					<div class="pane-heading">
						<h2>Annotations</h2>
						<span>{annotationGroups.length ? `${annotationGroups.length} marks` : ""}</span>
					</div>
					{#if annotationGroups.length > 0}
						<div class="mark-export-row">
							<TooltipButton
								class="annotation-delete"
								label="Write marks into a copy as PDF annotations"
								aria-label="Export annotated PDF copy"
								onclick={() => void exportMarks(false)}
							>
								<Icon name="save" size={14} /> Annotated copy…
							</TooltipButton>
							<TooltipButton
								class="annotation-delete"
								label="Bake marks into the page content (not editable)"
								aria-label="Export flattened PDF"
								onclick={() => void exportMarks(true)}
							>
								<Icon name="save" size={14} /> Flattened…
							</TooltipButton>
						</div>
					{/if}
					{#if annotationGroups.length > 0}
						<div class="mark-filters">
							<button
								type="button"
								class={`mark-filter-chip ${markKindFilter === "all" ? "is-active" : ""}`}
								aria-pressed={markKindFilter === "all"}
								onclick={() => (markKindFilter = "all")}
							>
								All
							</button>
							{#each MARK_KINDS as kind (kind.id)}
								<button
									type="button"
									class={`mark-filter-chip ${markKindFilter === kind.id ? "is-active" : ""}`}
									aria-pressed={markKindFilter === kind.id}
									onclick={() => (markKindFilter = kind.id)}
								>
									{kind.label}
								</button>
							{/each}
							<input
								class="mark-search"
								type="search"
								bind:value={markSearch}
								placeholder="Search marks"
								aria-label="Search marks"
							/>
						</div>
					{/if}
					<div class="pane-scroll">
						{#if annotationGroups.length === 0}
							<p class="pane-empty">No marks yet. Select text on a page and highlight it, or turn on Highlight and drag.</p>
						{:else if visibleMarkGroups.length === 0}
							<p class="pane-empty">No marks match.</p>
						{:else}
							{#each visibleMarkGroups as group (group.key)}
								{@const annotation = group.first}
								<div class="annotation-row">
									<button
										type="button"
										class="annotation-row-main"
										onclick={() => {
											selectedGroupId = group.key;
											gotoPage(annotation.page);
										}}
									>
										<span class="annotation-swatch" style="background: {annotation.color}"></span>
										<span class="annotation-row-body">
											<span class="annotation-row-kind">Page {annotation.page + 1} · {annotation.kind}{group.items.length > 1 ? ` · ${group.items.length} lines` : ""}</span>
											<span class="annotation-row-text">{annotation.note ?? annotation.text ?? MARK_LABELS[annotation.kind] ?? "Mark"}</span>
										</span>
									</button>
									<TooltipButton
										class="annotation-delete"
										label="Copy quote"
										aria-label={`Copy quote from page ${annotation.page + 1}`}
										onclick={() => void copyGroupQuote(group.items)}
									>
										<Icon name="copy" size={14} />
									</TooltipButton>
									<TooltipButton
										class="annotation-delete"
										label="Edit note"
										aria-label={`Edit note for mark on page ${annotation.page + 1}`}
										onclick={() => {
											if (editingGroupKey === group.key) {
												editingGroupKey = null;
											} else {
												editingGroupKey = group.key;
												markNoteDraft = annotation.note ?? "";
											}
										}}
									>
										<Icon name="pencil" size={14} />
									</TooltipButton>
									<TooltipButton
										class="annotation-delete"
										label="Delete annotation"
										aria-label={`Delete annotation on page ${annotation.page + 1}`}
										onclick={() => void removeAnnotationGroup(group.items.map((a) => a.id))}
									>
										<Icon name="trash" size={14} />
									</TooltipButton>
								</div>
								{#if editingGroupKey === group.key}
									<div class="mark-note-editor">
										<textarea
											bind:value={markNoteDraft}
											rows="2"
											placeholder="Note (optional)…"
											aria-label="Mark note"
										></textarea>
										<div class="mark-note-actions">
											<button
												type="button"
												class="btn-primary"
												onclick={async () => {
													await updateMarks(group.items.map((a) => a.id), {
														note: markNoteDraft.trim() ? markNoteDraft : null,
													});
													editingGroupKey = null;
												}}
											>
												Save note
											</button>
											<button
												type="button"
												class="btn-secondary"
												onclick={() => (editingGroupKey = null)}
											>
												Cancel
											</button>
										</div>
									</div>
								{/if}
							{/each}
						{/if}
						{#if embeddedAnnotations.length > 0}
							<h3 class="pane-subheading">In this file</h3>
							{#each embeddedAnnotations as emb, index (`${emb.page}-${emb.kind}-${index}`)}
								{@const meta = EMBEDDED_KIND_LABELS[emb.kind] ?? { label: emb.kind, color: "#8A8F98" }}
								<div class="annotation-row">
									<button type="button" class="annotation-row-main" onclick={() => gotoPage(emb.page)}>
										<span class="annotation-swatch" style="background: {meta.color}"></span>
										<span class="annotation-row-body">
											<span class="annotation-row-kind">Page {emb.page + 1} · {meta.label} · in file</span>
											<span class="annotation-row-text">{emb.text ?? meta.label}</span>
										</span>
									</button>
									{#if emb.kind in ADOPTABLE_KINDS && !adoptedEmbKeys.includes(embKey(emb, index))}
										<TooltipButton
											class="annotation-delete"
											label="Copy into my marks (editable)"
											aria-label={`Adopt annotation on page ${emb.page + 1} into my marks`}
											onclick={() => void adoptEmbedded(emb, index)}
										>
											<Icon name="copy" size={14} />
										</TooltipButton>
									{/if}
								</div>
							{/each}
						{/if}
					</div>
				{/if}
			</aside>
		{/if}

		<div class="pdf-stage" bind:this={stageEl} bind:clientWidth={viewportW} bind:clientHeight={viewportH}>
			<Viewer
				{info}
				zoom={effectiveZoom}
				{rotation}
				{twoPage}
				{annotations}
				{annotateMode}
				annotateLabel={MARK_LABELS[markKind]}
				{gotoSignal}
				initialPage={position?.page ?? 0}
				initialOffset={position?.scroll_offset ?? 0}
				onPageChange={(page) => (currentPage = page)}
				onPosition={savePosition}
				onCreateAnnotation={handleCreateAnnotation}
				{selectedMarks}
				onSelectMark={selectMark}
				onUpdateMarks={(ids, patch) => void updateMarks(ids, patch)}
				onDeleteMarks={(ids) => void deleteMarks(ids)}
				onCloseMarkPopover={() => (selectedGroupId = null)}
				draftMarkDefaults={MARK_KIND_DEFAULTS[markKind]}
				annotateKind={markKind}
				canMark={managed}
				{epoch}
				highlightQuery={pane === "search" ? searchQuery : ""}
			/>
		</div>
	</div>
</div>
