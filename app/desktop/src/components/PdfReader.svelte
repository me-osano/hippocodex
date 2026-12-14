<script lang="ts">
	import { untrack } from "svelte";
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import FocusModeButton from "./FocusModeButton.svelte";
	import MenuSelect from "./MenuSelect.svelte";
	import Thumbnails from "./Thumbnails.svelte";
	import Viewer from "./Viewer.svelte";
	import {
		addBookmark,
		createAnnotation,
		deleteAnnotation,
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
	} from "../lib/api";

	import "../styles/reader.css";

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


	const ZOOM_OPTIONS = [
		{ value: "fit-page", label: "Fit page" },
		{ value: "fit-width", label: "Fit width" },
		{ value: "automatic", label: "Automatic" },
		{ value: "custom:75", label: "75%" },
		{ value: "custom:100", label: "100%" },
		{ value: "custom:125", label: "125%" },
		{ value: "custom:150", label: "150%" },
		{ value: "custom:175", label: "175%" },
		{ value: "custom:200", label: "200%" },
	] as const;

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
		{ id: "highlight", label: "Highlight", color: "#7FD3FF" },
		{ id: "underline", label: "Underline", color: "#6BA8E8" },
		{ id: "strikethrough", label: "Strikeout", color: "#E56B6F" },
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

	const zoomValue = $derived(
		fitMode === "custom" ? `custom:${Math.round(customZoom * 100)}` : fitMode,
	);
	const zoomOptions = $derived(
		ZOOM_OPTIONS.some((option) => option.value === zoomValue)
			? ZOOM_OPTIONS
			: [...ZOOM_OPTIONS, { value: zoomValue, label: `${Math.round(customZoom * 100)}%` }],
	);

	$effect(() => {
		pageInput = String(currentPage + 1);
	});

	let lastBucket: number | null = null;
	$effect(() => {
		const bucket = bucketOf(effectiveZoom * (window.devicePixelRatio || 1));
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
		const percent = Number(value.replace("custom:", ""));
		if (Number.isFinite(percent)) {
			fitMode = "custom";
			customZoom = Math.min(8, Math.max(0.1, percent / 100));
		}
	}

	function togglePane(next: PaneId) {
		pane = pane === next ? null : next;
		if (pane === "search") {
			requestAnimationFrame(() => searchInputEl?.focus());
		}
	}

	async function reloadAnnotations() {
		try {
			annotations = await listAnnotations(info.id);
		} catch {
			annotations = [];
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

	async function handleCreateAnnotation(
		page: number,
		rect: NormalizedRect,
		text: string | null,
		kindOverride?: string,
		groupId?: string,
	) {
		const now = Math.floor(Date.now() / 1000);
		const kind = (MARK_KINDS.find((k) => k.id === kindOverride)?.id ?? markKind) as Annotation["kind"];
		const annotation: Annotation = {
			id: crypto.randomUUID(),
			document_id: info.id,
			page,
			kind,
			rect,
			color: MARK_KINDS.find((k) => k.id === kind)?.color ?? "#7FD3FF",
			text,
			group_id: groupId ?? null,
			created_at: now,
			updated_at: now,
		};
		try {
			await createAnnotation(annotation);
			annotations = [...annotations, annotation];
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	async function removeAnnotation(id: string) {
		try {
			await deleteAnnotation(id);
			annotations = annotations.filter((annotation) => annotation.id !== id);
		} catch (cause) {
			onToast(String(cause), "error");
		}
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
		try {
			for (const id of ids) await deleteAnnotation(id);
			annotations = annotations.filter((annotation) => !ids.includes(annotation.id));
		} catch (cause) {
			onToast(String(cause), "error");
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
			if (pane) pane = null;
			else if (annotateMode) annotateMode = false;
			else if (focusMode) onToggleFocusMode?.();
			return;
		}
		if (typing) return;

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
						class={`tool-text-button ${pane === "annotations" ? "is-active" : ""}`}
						onclick={() => togglePane("annotations")}
						aria-label="Show annotations"
						aria-pressed={pane === "annotations"}
						label="Marks"
					>
						<Icon name="highlight" size={14} /> Marks
						{#if annotationGroups.length > 0}
							<span class="pdf-mark-count">{annotationGroups.length}</span>
						{/if}
					</TooltipButton>
				{/if}
			</div>

			{#if managed}
				<span class="pdf-toolbar-divider" aria-hidden="true"></span>

				<div class="toolbar-group annotation-tools" role="group" aria-label="PDF annotations">
					{#each MARK_KINDS as mark (mark.id)}
						<TooltipButton
							class={`tool-text-button ${annotateMode && markKind === mark.id ? "is-active" : ""}`}
							onclick={() => setMarkKind(mark.id)}
							aria-label={`${mark.label} text`}
							aria-pressed={annotateMode && markKind === mark.id}
							label={`${mark.label}: drag on a page`}
						>
							<Icon name="highlight" size={14} /> {mark.label}
						</TooltipButton>
					{/each}
				</div>

				<span class="pdf-toolbar-divider" aria-hidden="true"></span>
			{/if}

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
				<TooltipButton class="tool-button" onclick={() => zoomBy(1 / 1.15)} aria-label="Zoom out" label="Zoom out">
					<Icon name="zoom-out" size={17} />
				</TooltipButton>
				<MenuSelect
					class="zoom-select"
					value={zoomValue}
					options={zoomOptions}
					onChange={applyZoom}
					label="Magnification"
					buttonClass="zoom-value"
					align="right"
					hideChevron
				/>
				<TooltipButton class="tool-button" onclick={() => zoomBy(1.15)} aria-label="Zoom in" label="Zoom in">
					<Icon name="zoom-in" size={17} />
				</TooltipButton>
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
									<button
										type="button"
										class="annotation-delete"
										title="Remove bookmark"
										aria-label={`Remove bookmark on page ${bookmark.page + 1}`}
										onclick={() => void removeBookmark(bookmark.id)}
									>
										<Icon name="trash" size={14} />
									</button>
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
							void runSearch();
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
					<div class="pane-scroll search-results">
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
								class={`search-hit ${index === hitIndex ? "is-active" : ""}`}
								aria-current={index === hitIndex ? "location" : undefined}
								onclick={() => {
									hitIndex = index;
									gotoPage(hit.page);
								}}
							>
								<span class="search-hit-page">Page {hit.page + 1}</span>
								<span class="search-hit-snippet">{hit.snippet}</span>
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
					<div class="pane-scroll">
						{#if annotationGroups.length === 0}
							<p class="pane-empty">No marks yet. Select text on a page and highlight it, or turn on Highlight and drag.</p>
						{:else}
							{#each annotationGroups as group (group.key)}
								{@const annotation = group.first}
								<div class="annotation-row">
									<button type="button" class="annotation-row-main" onclick={() => gotoPage(annotation.page)}>
										<span class="annotation-swatch" style="background: {annotation.color}"></span>
										<span class="annotation-row-body">
											<span class="annotation-row-kind">Page {annotation.page + 1} · {annotation.kind}{group.items.length > 1 ? ` · ${group.items.length} lines` : ""}</span>
											<span class="annotation-row-text">{annotation.text ?? MARK_LABELS[annotation.kind] ?? "Mark"}</span>
										</span>
									</button>
									<button
										type="button"
										class="annotation-delete"
										title="Delete annotation"
										aria-label={`Delete annotation on page ${annotation.page + 1}`}
										onclick={() => void removeAnnotationGroup(group.items.map((a) => a.id))}
									>
										<Icon name="trash" size={14} />
									</button>
								</div>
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
								</div>
							{/each}
						{/if}
					</div>
				{/if}
			</aside>
		{/if}

		<div class="pdf-stage" bind:clientWidth={viewportW} bind:clientHeight={viewportH}>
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
				canMark={managed}
				{epoch}
				highlightQuery={pane === "search" ? searchQuery : ""}
			/>
		</div>
	</div>
</div>
