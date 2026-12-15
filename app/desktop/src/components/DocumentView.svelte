<script lang="ts">
	import { marked } from "marked";
	import DOMPurify from "dompurify";
	import hljs from "highlight.js/lib/common";
	import FocusModeButton from "./FocusModeButton.svelte";
	import PresentationView from "./PresentationView.svelte";
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import MenuSelect, { type MenuSelectOption } from "./MenuSelect.svelte";
	import { docFileUrl, type OpenFileResult } from "../lib/api";
	import { formatBytes } from "../lib/format";
	import {
		READING_WIDTHS,
		type DocumentSurfaceTheme,
		type ReadingWidth,
	} from "../lib/theme";

	import "../styles/document.css";

	// External links in rendered Markdown open in the system browser with
	// rel protection, never in a new app window.
	DOMPurify.addHook("afterSanitizeAttributes", (node) => {
		if (node.tagName === "A") {
			node.setAttribute("target", "_blank");
			node.setAttribute("rel", "noopener noreferrer");
		}
	});

	interface DocumentViewProps {
		result: OpenFileResult;
		onAddToLibrary?: () => void;
		/** Library Markdown: open the linked editable note. */
		onOpenInNotes?: () => void;
		onClose: () => void;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
		/** Reading backgrounds (Settings → Reading): word/sheet page surfaces. */
		wordTheme?: DocumentSurfaceTheme;
		sheetTheme?: DocumentSurfaceTheme;
		/** Split-pane host: the pane bar already shows title/focus/close,
		 *  so the duplicated toolbar title block and buttons are hidden. */
		inSplit?: boolean;
	}

	let {
		result,
		onAddToLibrary,
		onOpenInNotes,
		onClose,
		focusMode = false,
		onToggleFocusMode,
		wordTheme = "light",
		sheetTheme = "light",
		inSplit = false,
	}: DocumentViewProps = $props();
	const wordDark = $derived(wordTheme === "dark");
	const sheetDark = $derived(sheetTheme === "dark");

	const KIND_LABELS: Record<string, string> = {
		markdown: "Markdown",
		text: "Text",
		code: "Code",
		image: "Image",
		word: "Word",
		csv: "CSV",
		xlsx: "Excel",
		pptx: "PowerPoint",
		epub: "EPUB",
		html: "HTML",
	};

	const title = $derived(result.title ?? result.path.split("/").pop() ?? "Document");
	const lineCount = $derived(result.text ? result.text.split("\n").length : 0);
	const isBlockKind = $derived(
		result.kind === "word" || result.kind === "epub" || result.kind === "html",
	);

	// Reading width + font size for block documents (previous-build
	// parity), persisted locally across sessions.
	const DOC_FONT_SIZES = [13, 15, 17, 19, 21];
	function storedReadingWidth(): ReadingWidth {
		try {
			const v = window.localStorage.getItem("hippocodex.doc.readingWidth.v1");
			return v === "wide" || v === "full" ? v : "comfortable";
		} catch {
			return "comfortable";
		}
	}
	function storedDocFontSize(): number {
		try {
			const n = Number(window.localStorage.getItem("hippocodex.doc.fontSize.v1"));
			return DOC_FONT_SIZES.includes(n) ? n : 15;
		} catch {
			return 15;
		}
	}
	let readingWidth = $state<ReadingWidth>(storedReadingWidth());
	let docFontSize = $state<number>(storedDocFontSize());
	const DOC_WIDTH_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "comfortable", label: "Comfortable", description: "Centred readable column ≈ 896px" },
		{ value: "wide", label: "Wide", description: "Expanded centred width ≈ 1152px" },
		{ value: "full", label: "Full width", description: "Uses the whole viewer pane" },
	];
	const DOC_FONT_OPTIONS: MenuSelectOption<string>[] = DOC_FONT_SIZES.map((n) => ({
		value: String(n),
		label: `${n} px`,
	}));
	$effect(() => {
		try {
			window.localStorage.setItem("hippocodex.doc.readingWidth.v1", readingWidth);
			window.localStorage.setItem("hippocodex.doc.fontSize.v1", String(docFontSize));
		} catch {
			/* storage may be unavailable */
		}
	});

	// Table state (CSV/XLSX): active sheet + how many rows to mount.
	// Parsers cap at 10k rows; mounting all of them would freeze the
	// webview, so rows page in on demand.
	let activeSheet = $state(0);
	let tableRowLimit = $state(250);
	const sheets = $derived(result.table?.sheets ?? []);
	const activeSheetIndex = $derived(Math.min(activeSheet, Math.max(0, sheets.length - 1)));
	const activeSheetData = $derived(sheets[activeSheetIndex]);
	const tableRowTotal = $derived(sheets.reduce((sum, s) => sum + s.rows.length, 0));
	$effect(() => {
		result.document_id;
		result.path;
		activeSheet = 0;
		tableRowLimit = 250;
	});

	// Sanitised Markdown HTML. marked renders; DOMPurify is the security
	// boundary between untrusted documents and the webview.
	const markdownHtml = $derived.by(() => {
		if (result.kind !== "markdown" || result.text === null) return "";
		const rendered = marked.parse(result.text, { async: false }) as string;
		return DOMPurify.sanitize(rendered);
	});

	// Highlighted code HTML (hljs escapes the source; DOMPurify is a second
	// pass so the {@html} sink only ever receives sanitised markup).
	const highlightedHtml = $derived.by(() => {
		if ((result.kind !== "code" && result.kind !== "text") || result.text === null) {
			return null;
		}
		const language = result.language;
		if (language && hljs.getLanguage(language)) {
			return DOMPurify.sanitize(hljs.highlight(result.text, { language }).value);
		}
		return null;
	});

	let wrap = $state(false);
	let showNumbers = $state(true);
	const lineNumbers = $derived(
		Array.from({ length: lineCount }, (_, index) => index + 1),
	);

	// Image zoom state.
	type ImageFit = "fit-width" | "fit-page" | "custom";
	let imageFit = $state<ImageFit>("fit-width");
	let imageZoom = $state(1);
	let stageW = $state(0);
	let stageH = $state(0);
	let naturalW = $state(0);
	let naturalH = $state(0);
	const imageW = $derived(result.width ?? naturalW);
	const imageH = $derived(result.height ?? naturalH);
	const imageStyle = $derived.by(() => {
		if (imageW <= 0 || imageH <= 0) return "width:100%;height:auto";
		if (imageFit === "fit-width") {
			return `width:${Math.max(50, stageW - 40)}px;height:auto`;
		}
		if (imageFit === "fit-page") {
			const scale = Math.min((stageW - 40) / imageW, (stageH - 40) / imageH);
			return `width:${Math.max(50, imageW * scale)}px;height:auto`;
		}
		return `width:${Math.max(50, imageW * imageZoom)}px;height:auto`;
	});
	const imageZoomPercent = $derived.by(() => {
		if (imageW <= 0 || stageW === 0) return Math.round(imageZoom * 100);
		if (imageFit === "fit-width") return Math.round(((stageW - 40) / imageW) * 100);
		if (imageFit === "fit-page" && stageH > 0) {
			return Math.round(Math.min((stageW - 40) / imageW, (stageH - 40) / imageH) * 100);
		}
		return Math.round(imageZoom * 100);
	});

	function stepImageZoom(factor: number) {
		const base = imageFit === "custom" ? imageZoom : imageZoomPercent / 100;
		imageFit = "custom";
		imageZoom = Math.min(8, Math.max(0.05, base * factor));
	}

	// One magnification menu (previous-build parity): the trigger shows
	// the current zoom and toggles every resize action — zoom steps,
	// fit modes, and percentage presets.
	const IMAGE_ZOOM_PRESETS = [25, 50, 67, 75, 100, 125, 150, 200, 300, 400];
	const imageZoomOptions: MenuSelectOption<string>[] = [
		{ value: "__zoom-out", label: "Zoom out" },
		{ value: "__zoom-in", label: "Zoom in" },
		{ value: "__fit-width", label: "Fit width" },
		{ value: "__fit-page", label: "Fit page" },
		...IMAGE_ZOOM_PRESETS.map((p) => ({
			value: String(p),
			label: `${p}%`,
			...(p === 100 ? { description: "Actual size" } : {}),
		})),
	];
	const imageZoomValue = $derived(
		IMAGE_ZOOM_PRESETS.includes(imageZoomPercent) ? String(imageZoomPercent) : "__current",
	);
	function handleImageZoomMenu(value: string) {
		if (value === "__zoom-out") stepImageZoom(1 / 1.25);
		else if (value === "__zoom-in") stepImageZoom(1.25);
		else if (value === "__fit-width") imageFit = "fit-width";
		else if (value === "__fit-page") imageFit = "fit-page";
		else {
			const preset = Number(value);
			if (!Number.isNaN(preset)) {
				imageFit = "custom";
				imageZoom = preset / 100;
			}
		}
	}

	function handleKeys(event: KeyboardEvent) {
		if (event.key !== "Escape") return;
		if (focusMode) onToggleFocusMode?.();
		else onClose();
	}
</script>

{#snippet readingWidthIcon()}
	<Icon name="reading-width" size={15} />
{/snippet}

{#snippet magnificationLabel()}
	<span>{imageZoomPercent}%</span>
{/snippet}

<svelte:window onkeydown={handleKeys} />

<div class="doc-viewer">
	{#if result.kind === "pptx"}
		{#if result.presentation}
			<PresentationView
				model={result.presentation}
				{title}
				{inSplit}
				{focusMode}
				{onToggleFocusMode}
				{onClose}
			/>
		{:else}
			<div class="doc-scroll">
				<article class="doc-markdown">
					<p>Presentation data is unavailable for this document. Please close and reopen it.</p>
				</article>
			</div>
		{/if}
	{:else}
	<header class="doc-toolbar">
		{#if !inSplit}
		<div class="doc-toolbar-title">
			<h1 title={result.path}>{title}</h1>
			<span class="doc-kind-chip">{KIND_LABELS[result.kind] ?? result.kind}</span>
			{#if result.kind === "code" && result.language}
				<span class="doc-toolbar-meta">{result.language}</span>
			{:else if result.kind === "image" && result.format}
				<span class="doc-toolbar-meta">
					{result.format}{imageW > 0 ? ` · ${imageW}×${imageH}` : ""} · {formatBytes(result.file_size)}
				</span>
			{:else if result.table}
				<span class="doc-toolbar-meta">
					{sheets.length} {sheets.length === 1 ? "sheet" : "sheets"} · {tableRowTotal} rows · {formatBytes(
						result.file_size,
					)}
				</span>
			{:else if isBlockKind}
				<span class="doc-toolbar-meta">
					{result.word_blocks.length} blocks · {formatBytes(result.file_size)}
				</span>
			{:else if result.text !== null}
				<span class="doc-toolbar-meta">
					{lineCount} lines · {formatBytes(result.file_size)}
				</span>
			{/if}
		</div>
		{/if}

		<div class="doc-toolbar-actions">
			{#if result.kind === "markdown" && result.in_library && onOpenInNotes}
				<TooltipButton
					class="doc-tool-button"
					onclick={onOpenInNotes}
					aria-label="Open this Markdown document as an editable note"
					label="Open in notes"
				>
					<Icon name="pencil" size={14} /> Open in notes
				</TooltipButton>
			{/if}
			{#if result.kind === "markdown" || isBlockKind || result.table}
				<!-- Markdown/block/table reading layout is fixed; nothing to toggle. -->
			{:else if result.kind === "image"}
				<MenuSelect
					value={imageZoomValue}
					options={imageZoomOptions}
					onChange={handleImageZoomMenu}
					label="Image magnification"
					buttonClass="doc-tool-button"
					align="right"
					renderValue={magnificationLabel}
				/>
			{:else}
				<button
					type="button"
					class={`doc-tool-button ${showNumbers ? "is-active" : ""}`}
					aria-pressed={showNumbers}
					onclick={() => (showNumbers = !showNumbers)}
				>
					Lines
				</button>
				<button
					type="button"
					class={`doc-tool-button ${wrap ? "is-active" : ""}`}
					aria-pressed={wrap}
					onclick={() => (wrap = !wrap)}
				>
					Wrap
				</button>
			{/if}
			{#if isBlockKind || result.kind === "markdown"}
				<MenuSelect
					value={readingWidth}
					options={DOC_WIDTH_OPTIONS}
					label="Reading width"
					buttonClass="doc-tool-button"
					hideChevron
					align="right"
					renderValue={readingWidthIcon}
					onChange={(v) => (readingWidth = v as ReadingWidth)}
				/>
				{#if isBlockKind}
					<MenuSelect
						value={String(docFontSize)}
						options={DOC_FONT_OPTIONS}
						label="Font size"
						buttonClass="doc-tool-button"
						align="right"
						onChange={(v) => (docFontSize = Number(v))}
					/>
				{/if}
			{/if}
			{#if !inSplit}
				<FocusModeButton
					class="doc-tool-button"
					active={focusMode}
					onToggle={() => onToggleFocusMode?.()}
				/>
			{/if}
			{#if !result.in_library}
				<TooltipButton
					class="doc-tool-button"
					onclick={() => onAddToLibrary?.()}
					aria-label="Add this document to your library"
					label="Copy into the library"
				>
					<Icon name="folder" size={14} /> Add to library
				</TooltipButton>
			{/if}
			{#if !inSplit}
				<TooltipButton
					class="doc-tool-button"
					onclick={onClose}
					aria-label="Close document"
					label="Close document"
				>
					<Icon name="close" size={15} />
				</TooltipButton>
			{/if}
		</div>
	</header>

	{#if result.table}
		<div
			class="doc-scroll doc-table-scroll"
			style={`--office-sheet-bg: ${sheetDark ? "#1b1f24" : "#ffffff"}; --office-sheet-fg: ${sheetDark ? "#f2f4f7" : "#1a1a1a"}; --office-sheet-head-bg: ${sheetDark ? "#2a313a" : "#f3f1ec"}; --office-sheet-row-alt: ${sheetDark ? "#232830" : "#fbfaf8"}; --office-sheet-line: ${sheetDark ? "#3a434f" : "#d8d3cb"}`}
		>
			{#if sheets.length > 1}
				<div class="doc-table-tabs" role="tablist" aria-label="Sheets">
					{#each sheets as sheet, i (sheet.name + i)}
						<button
							type="button"
							role="tab"
							aria-selected={i === activeSheetIndex}
							class={`doc-table-tab ${i === activeSheetIndex ? "is-active" : ""}`}
							onclick={() => {
								activeSheet = i;
								tableRowLimit = 250;
							}}
						>
							{sheet.name}
						</button>
					{/each}
				</div>
			{/if}
			{#if activeSheetData && activeSheetData.rows.length > 0}
				<table class="doc-table">
					<thead>
						<tr>
							{#each activeSheetData.rows[0] as cell, j (j)}
								<th scope="col">{cell}</th>
							{/each}
						</tr>
					</thead>
					<tbody>
						{#each activeSheetData.rows.slice(1, tableRowLimit) as row, i (i)}
							<tr>
								{#each row as cell, j (j)}
									<td>{cell}</td>
								{/each}
							</tr>
						{/each}
					</tbody>
				</table>
				{#if activeSheetData.rows.length > tableRowLimit}
					<div class="doc-table-more">
						<span>
							Showing first {tableRowLimit} of {activeSheetData.rows.length} rows
						</span>
						<button
							type="button"
							class="doc-tool-button"
							onclick={() => (tableRowLimit += 250)}
						>
							Show more rows
						</button>
					</div>
				{/if}
			{:else}
				<p class="doc-table-empty">This sheet is empty.</p>
			{/if}
		</div>
	{:else if isBlockKind}
		<div class="doc-scroll">
			<article
				class="doc-markdown word-doc"
				style={`--doc-reading-width: ${READING_WIDTHS[readingWidth]}; font-size: ${docFontSize}px; --office-word-bg: ${wordDark ? "#1f1f1f" : "#ffffff"}; --office-word-fg: ${wordDark ? "#f2f2f2" : "#1a1a1a"}; --office-word-muted: ${wordDark ? "#cfcfcf" : "#555555"}`}
			>
				{#each result.word_blocks as block, i (`${i}-${block.text.slice(0, 24)}`)}
					{#if block.kind === "heading"}
						<h2>{block.text}</h2>
					{:else if block.kind === "list"}
						<p class="word-list">{block.text}</p>
					{:else}
						<p>{block.text}</p>
					{/if}
				{/each}
			</article>
		</div>
	{:else if result.kind === "markdown"}
		<div class="doc-scroll">
			<article
				class="doc-markdown"
				style={`--doc-reading-width: ${READING_WIDTHS[readingWidth]}`}
			>
				{@html markdownHtml}
			</article>
		</div>
	{:else if result.kind === "image"}
		<div class="doc-image-stage" bind:clientWidth={stageW} bind:clientHeight={stageH}>
			<img
				src={docFileUrl()}
				alt={title}
				style={imageStyle}
				draggable="false"
				onload={(event) => {
					const img = event.currentTarget as HTMLImageElement;
					naturalW = img.naturalWidth;
					naturalH = img.naturalHeight;
				}}
			/>
		</div>
		{#if result.exif}
			<dl class="doc-meta-bar">
				{#if result.exif.date_time}
					<div><dt>Taken</dt><dd>{result.exif.date_time}</dd></div>
				{/if}
				{#if result.exif.make || result.exif.model}
					<div>
						<dt>Camera</dt>
						<dd>{[result.exif.make, result.exif.model].filter(Boolean).join(" ")}</dd>
					</div>
				{/if}
				{#if result.exif.software}
					<div><dt>Software</dt><dd>{result.exif.software}</dd></div>
				{/if}
				{#if result.exif.description}
					<div><dt>Description</dt><dd>{result.exif.description}</dd></div>
				{/if}
			</dl>
		{/if}
	{:else}
		<div class="doc-code-scroll">
			<div class="doc-code-row">
				{#if showNumbers && !wrap && lineCount > 1}
					<div class="doc-code-gutter" aria-hidden="true">
						{#each lineNumbers as n (n)}
							<span>{n}</span>
						{/each}
					</div>
				{/if}
				<pre class={`doc-code ${wrap ? "is-wrap" : ""}`}><code>{#if highlightedHtml}{@html highlightedHtml}{:else}{result.text}{/if}</code></pre>
			</div>
		</div>
	{/if}
	{/if}
</div>
