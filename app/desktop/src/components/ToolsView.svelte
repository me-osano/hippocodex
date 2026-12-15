<script lang="ts">
	import Icon from "./Icons.svelte";
	import FileTypeIcon from "./FileTypeIcon.svelte";
	import {
		exportDocumentDialog,
		openDocumentsDialog,
		pickDirectoryDialog,
		toolCompress,
		toolImagesToPdf,
		toolMarkdownToPdf,
		toolMerge,
		toolOrganize,
		toolPdfPageCount,
		toolPdfToJpg,
		toolPdfToMarkdown,
		toolPdfToText,
		toolRotate,
		toolSplit,
		libreofficeInfo,
		type LibreOfficeInfo,
		toolPptxToPdf,
		toolWordToPdf,
		toolXlsxToPdf,
		type LibraryDocument,
		type ToolSource,
	} from "../lib/api";
	import { formatBytes } from "../lib/format";
	import {
		DEFAULT_LIBRARY_SETTINGS,
		type LibrarySettings,
	} from "../lib/librarySettings";

	import "../styles/tools.css";

	type ToolId =
		| "merge"
		| "organize"
		| "split"
		| "rotate"
		| "compress"
		| "images-pdf"
		| "pdf-jpg"
		| "word-pdf"
		| "pptx-pdf"
		| "xlsx-pdf"
		| "pdf-text"
		| "pdf-md"
		| "md-pdf";

	interface ToolDef {
		id: ToolId;
		title: string;
		category: string;
		description: string;
		icon: "copy" | "list-ordered" | "grid" | "rotate" | "fit" | "image" | "doc" | "pencil";
		multi: boolean;
		dest: "file" | "dir";
		defaultName: (stem: string) => string;
		accepts: (doc: LibraryDocument) => boolean;
	}

	const isPdf = (doc: LibraryDocument) => doc.kind === "pdf";
	const isImage = (doc: LibraryDocument) => doc.kind === "image";
	const isMarkdown = (doc: LibraryDocument) => doc.kind === "markdown";
	const isDocx = (doc: LibraryDocument) =>
		doc.kind === "word" || doc.original_name.toLowerCase().endsWith(".docx");
	const isPptx = (doc: LibraryDocument) =>
		doc.kind === "pptx" || doc.original_name.toLowerCase().endsWith(".pptx");
	const isXlsx = (doc: LibraryDocument) =>
		doc.kind === "xlsx" || doc.original_name.toLowerCase().endsWith(".xlsx");

	const TOOL_DEFS: ToolDef[] = [
		{
			id: "merge",
			title: "Merge PDFs",
			category: "PDF",
			description: "Combine several PDFs into one document, in the order selected.",
			icon: "copy",
			multi: true,
			dest: "file",
			defaultName: () => "merged.pdf",
			accepts: isPdf,
		},
		{
			id: "organize",
			title: "Organize pages",
			category: "PDF",
			description: "Reorder, remove, and rotate pages of a PDF, then save the result.",
			icon: "list-ordered",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-organized.pdf`,
			accepts: isPdf,
		},
		{
			id: "split",
			title: "Split PDF",
			category: "PDF",
			description: "Extract page ranges into separate PDF files in a chosen folder.",
			icon: "grid",
			multi: false,
			dest: "dir",
			defaultName: (stem) => stem,
			accepts: isPdf,
		},
		{
			id: "rotate",
			title: "Rotate pages",
			category: "PDF",
			description: "Rotate every page of a PDF by 90°, 180°, or 270°.",
			icon: "rotate",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-rotated.pdf`,
			accepts: isPdf,
		},
		{
			id: "compress",
			title: "Compress PDF",
			category: "PDF",
			description: "Recompress streams and drop unused objects. Lossless; gains vary by file.",
			icon: "fit",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-compressed.pdf`,
			accepts: isPdf,
		},
		{
			id: "pdf-jpg",
			title: "PDF → JPG",
			category: "Convert",
			description: "Render each page to a JPG image in a chosen folder.",
			icon: "image",
			multi: false,
			dest: "dir",
			defaultName: (stem) => stem,
			accepts: isPdf,
		},
		{
			id: "images-pdf",
			title: "Images → PDF",
			category: "Convert",
			description: "Place images (JPEG/PNG/GIF/WebP/BMP) one per page in a new PDF.",
			icon: "image",
			multi: true,
			dest: "file",
			defaultName: () => "images.pdf",
			accepts: isImage,
		},
		{
			id: "word-pdf",
			title: "Word → PDF",
			category: "Convert",
			description:
				"Convert a .docx document to PDF — faithful layout via LibreOffice when available, otherwise a simple laid-out PDF.",
			icon: "doc",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.pdf`,
			accepts: isDocx,
		},
		{
			id: "pptx-pdf",
			title: "PowerPoint → PDF",
			category: "Convert",
			description:
				"Convert a .pptx presentation to PDF via LibreOffice (one page per visible slide). Requires LibreOffice installed.",
			icon: "doc",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.pdf`,
			accepts: isPptx,
		},
		{
			id: "xlsx-pdf",
			title: "Excel → PDF",
			category: "Convert",
			description:
				"Convert an .xlsx workbook to PDF via LibreOffice. Requires LibreOffice installed.",
			icon: "doc",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.pdf`,
			accepts: isXlsx,
		},
		{
			id: "md-pdf",
			title: "Markdown → PDF",
			category: "Convert",
			description: "Render a Markdown file to a simple laid-out PDF (headings, lists, code blocks).",
			icon: "pencil",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.pdf`,
			accepts: isMarkdown,
		},
		{
			id: "pdf-text",
			title: "PDF → Text",
			category: "Text",
			description: "Extract the text layer of every page into a plain-text file.",
			icon: "doc",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.txt`,
			accepts: isPdf,
		},
		{
			id: "pdf-md",
			title: "PDF → Markdown",
			category: "Text",
			description: "Heuristic Markdown from the text layer: paragraphs, bullets, detected headings.",
			icon: "doc",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}.md`,
			accepts: isPdf,
		},
	];

	const CATEGORIES = [...new Set(TOOL_DEFS.map((d) => d.category))];

	interface ToolsViewProps {
		documents: LibraryDocument[];
		onToast: (message: string, tone?: "info" | "error") => void;
		toolSettings?: LibrarySettings;
		onToolSettingsChange?: (next: LibrarySettings) => void;
	}

	let {
		documents,
		onToast,
		toolSettings = DEFAULT_LIBRARY_SETTINGS,
		onToolSettingsChange,
	}: ToolsViewProps = $props();

	let toolId = $state<ToolId>("merge");
	let catalogQuery = $state("");
	let selectedLibIds = $state<string[]>([]);
	let externalPaths = $state<string[]>([]);
	let busy = $state(false);
	let loInfo = $state<LibreOfficeInfo | null>(null);
	let loProbed = $state(false);
	$effect(() => {
		void libreofficeInfo()
			.then((v) => {
				loInfo = v;
				loProbed = true;
			})
			.catch(() => {
				loProbed = true;
			});
	});
	const setToolSetting = (patch: Partial<LibrarySettings>) =>
		onToolSettingsChange?.({ ...toolSettings, ...patch });

	let splitSpec = $state("1-3, 5");
	let rotateQuarter = $state(1);
	let jpgScale = $state(1.5);

	let orgOrder = $state<number[] | null>(null);
	let orgRotations = $state<Record<number, number>>({});

	const tool = $derived(TOOL_DEFS.find((d) => d.id === toolId) ?? TOOL_DEFS[0]);
	const toolAvailable = (id: ToolId) =>
		id !== "pptx-pdf" || toolSettings.pptxToolEnabled
			? id !== "xlsx-pdf" || toolSettings.xlsxToolEnabled
			: false;
	const visibleTools = $derived(
		TOOL_DEFS.filter((def) => {
			if (!toolAvailable(def.id)) return false;
			const q = catalogQuery.trim().toLowerCase();
			return (
				!q ||
				`${def.title} ${def.description} ${def.category}`.toLowerCase().includes(q)
			);
		}),
	);
	$effect(() => {
		if (!toolAvailable(toolId)) toolId = "merge";
	});
	const eligibleDocs = $derived(documents.filter((doc) => tool.accepts(doc)));
	const sources = $derived<ToolSource[]>([
		...selectedLibIds.map((id) => ({ kind: "library" as const, id })),
		...externalPaths.map((path) => ({ kind: "file" as const, path })),
	]);
	const firstSourceName = $derived.by(() => {
		const first = sources[0];
		if (!first) return "document";
		if (first.kind === "library") {
			const doc = documents.find((d) => d.id === first.id);
			return doc?.original_name ?? "document";
		}
		return first.path.split("/").pop() ?? "document";
	});
	const firstStem = $derived(
		firstSourceName.replace(/\.[^.]+$/, "") || "document",
	);

	// Changing tool resets tool-specific transient state.
	$effect(() => {
		void toolId;
		orgOrder = null;
		orgRotations = {};
	});

	function pickLibrary(doc: LibraryDocument) {
		if (!tool.multi) {
			selectedLibIds = selectedLibIds.includes(doc.id) ? [] : [doc.id];
			externalPaths = [];
			return;
		}
		selectedLibIds = selectedLibIds.includes(doc.id)
			? selectedLibIds.filter((id) => id !== doc.id)
			: [...selectedLibIds, doc.id];
	}

	async function pickExternal() {
		try {
			const paths = await openDocumentsDialog();
			if (paths.length === 0) return;
			if (tool.multi) {
				externalPaths = [...externalPaths, ...paths];
			} else {
				externalPaths = [paths[0]];
				selectedLibIds = [];
			}
		} catch (cause) {
			onToast(String(cause), "error");
		}
	}

	function removeExternal(path: string) {
		externalPaths = externalPaths.filter((p) => p !== path);
	}

	async function loadOrganizePages() {
		const source = sources[0];
		if (!source) return;
		busy = true;
		try {
			const count = await toolPdfPageCount(source);
			orgOrder = Array.from({ length: count }, (_, i) => i + 1);
			orgRotations = {};
		} catch (cause) {
			onToast(String(cause), "error");
		} finally {
			busy = false;
		}
	}

	function movePage(index: number, delta: number) {
		if (!orgOrder) return;
		const target = index + delta;
		if (target < 0 || target >= orgOrder.length) return;
		const next = [...orgOrder];
		[next[index], next[target]] = [next[target], next[index]];
		orgOrder = next;
	}

	function deletePage(page: number) {
		if (!orgOrder || orgOrder.length <= 1) return;
		orgOrder = orgOrder.filter((p) => p !== page);
	}

	function cycleRotation(page: number) {
		orgRotations = {
			...orgRotations,
			[page]: ((orgRotations[page] ?? 0) + 1) % 4,
		};
	}

	async function run() {
		if (busy || sources.length === 0) return;
		if (toolId === "organize" && (!orgOrder || orgOrder.length === 0)) {
			onToast("Load the pages first, then reorder them.", "error");
			return;
		}
		busy = true;
		try {
			let report;
			if (tool.dest === "dir") {
				const dir = await pickDirectoryDialog();
				if (!dir) return;
				report =
					toolId === "split"
						? await toolSplit(sources[0], splitSpec, dir)
						: await toolPdfToJpg(sources[0], dir, jpgScale);
			} else {
				const dest = await exportDocumentDialog(tool.defaultName(firstStem));
				if (!dest) return;
				switch (toolId) {
					case "merge":
						report = await toolMerge(sources, dest);
						break;
					case "organize":
						report = await toolOrganize(
							sources[0],
							orgOrder ?? [],
							Object.entries(orgRotations)
								.filter(([, q]) => q > 0)
								.map(([p, q]) => [Number(p), q] as [number, number]),
							dest,
						);
						break;
					case "rotate":
						report = await toolRotate(sources[0], rotateQuarter, dest);
						break;
					case "compress":
						report = await toolCompress(sources[0], dest);
						break;
					case "pdf-text":
						report = await toolPdfToText(sources[0], dest);
						break;
					case "pdf-md":
						report = await toolPdfToMarkdown(sources[0], dest);
						break;
					case "md-pdf":
						report = await toolMarkdownToPdf(sources[0], dest);
						break;
					case "word-pdf":
						report = await toolWordToPdf(sources[0], dest);
						break;
					case "pptx-pdf":
						report = await toolPptxToPdf(sources[0], dest);
						break;
					case "xlsx-pdf":
						report = await toolXlsxToPdf(sources[0], dest);
						break;
					case "images-pdf":
						report = await toolImagesToPdf(sources, dest);
						break;
					default:
						return;
				}
			}
			onToast(report.message);
		} catch (cause) {
			onToast(String(cause), "error");
		} finally {
			busy = false;
		}
	}
</script>

<div class="tools-view">
	<aside class="tools-catalog" aria-label="Document tools">
		<label class="tools-search">
			<Icon name="search" size={15} />
			<input
				bind:value={catalogQuery}
				type="search"
				placeholder="Search tools"
				aria-label="Search tools"
			/>
		</label>

		<div class="tools-lo-card">
			<div class="tools-lo-head">
				<Icon name="presentation" size={15} />
				<span>LibreOffice tools</span>
				<span class="tools-lo-dot" class:is-on={loInfo != null} aria-hidden="true"></span>
			</div>
			<p class="tools-lo-sub">
				{#if loInfo}
					{loInfo.version || "Detected"} · {loInfo.path}
				{:else if !loProbed}
					Checking this system…
				{:else}
					Not detected — PowerPoint/Excel tools unavailable; Word uses simple layout.
				{/if}
			</p>
			<div class="tools-switch-row">
				<span>PowerPoint → PDF</span>
				<button
					type="button"
					role="switch"
					aria-checked={toolSettings.pptxToolEnabled}
					aria-label="PowerPoint to PDF tool"
					class={`tools-switch ${toolSettings.pptxToolEnabled ? "is-on" : ""}`}
					onclick={() => setToolSetting({ pptxToolEnabled: !toolSettings.pptxToolEnabled })}
				>
					<span class="tools-switch-thumb"></span>
				</button>
			</div>
			<div class="tools-switch-row">
				<span>Excel → PDF</span>
				<button
					type="button"
					role="switch"
					aria-checked={toolSettings.xlsxToolEnabled}
					aria-label="Excel to PDF tool"
					class={`tools-switch ${toolSettings.xlsxToolEnabled ? "is-on" : ""}`}
					onclick={() => setToolSetting({ xlsxToolEnabled: !toolSettings.xlsxToolEnabled })}
				>
					<span class="tools-switch-thumb"></span>
				</button>
			</div>
			<div class="tools-switch-row">
				<span>Word via LibreOffice</span>
				<button
					type="button"
					role="switch"
					aria-checked={toolSettings.wordLibreOfficePreferred}
					aria-label="Prefer LibreOffice for Word to PDF"
					class={`tools-switch ${toolSettings.wordLibreOfficePreferred ? "is-on" : ""}`}
					onclick={() =>
						setToolSetting({
							wordLibreOfficePreferred: !toolSettings.wordLibreOfficePreferred,
						})}
				>
					<span class="tools-switch-thumb"></span>
				</button>
			</div>
			<p class="tools-lo-note">Import conversion: Settings → Tools.</p>
		</div>

		{#each CATEGORIES as category (category)}
			{#if visibleTools.some((d) => d.category === category)}
				<h3 class="tools-category">{category}</h3>
				{#each visibleTools.filter((d) => d.category === category) as def (def.id)}
					<button
						type="button"
						class={`tools-tool-button ${toolId === def.id ? "is-active" : ""}`}
						aria-pressed={toolId === def.id}
						onclick={() => (toolId = def.id)}
					>
						<Icon name={def.icon} size={16} />
						<span>{def.title}</span>
					</button>
				{/each}
			{/if}
		{/each}
	</aside>

	<section class="tools-panel" aria-label={tool.title}>
		<div class="tools-panel-head">
			<h1>{tool.title}</h1>
			<p>{tool.description}</p>
		</div>

		<div class="tools-section">
			<h2>{tool.multi ? "Documents (in order)" : "Document"}</h2>
			<div class="tools-doc-list" role="group" aria-label="Library documents">
				{#if eligibleDocs.length === 0}
					<p class="tools-empty-note">
						No matching documents in this workspace's library yet. Open one from disk, or
						choose files below.
					</p>
				{:else}
					{#each eligibleDocs as doc (doc.id)}
						<button
							type="button"
							class={`tools-doc-row ${selectedLibIds.includes(doc.id) ? "is-selected" : ""}`}
							aria-pressed={selectedLibIds.includes(doc.id)}
							onclick={() => pickLibrary(doc)}
						>
							<FileTypeIcon kind={doc.kind} size={16} />
							<span class="tools-doc-name">{doc.title ?? doc.original_name}</span>
							<span class="tools-doc-meta">
								{#if doc.file_size !== null}{formatBytes(doc.file_size)}{/if}
							</span>
						</button>
					{/each}
				{/if}
			</div>

			<div class="tools-field" style="margin-top:10px">
				<button type="button" class="library-action" disabled={busy} onclick={pickExternal}>
					<Icon name="folder-open" size={14} /> Choose files…
				</button>
				{#if externalPaths.length > 0}
					<div class="tools-external-chips">
						{#each externalPaths as path (path)}
							<span class="tools-chip">
								<span title={path}>{path.split("/").pop() ?? path}</span>
								<button
									type="button"
									aria-label={`Remove ${path.split("/").pop() ?? path}`}
									onclick={() => removeExternal(path)}
								>
									<Icon name="close" size={11} />
								</button>
							</span>
						{/each}
					</div>
				{/if}
			</div>
		</div>

		{#if toolId === "split"}
			<div class="tools-section">
				<h2>Page ranges</h2>
				<div class="tools-field">
					<label for="tools-split-spec">Ranges</label>
					<input
						id="tools-split-spec"
						type="text"
						bind:value={splitSpec}
						placeholder="1-3, 5, 7-9"
					/>
				</div>
				<p class="tools-field-hint">Each range becomes one PDF in the folder you choose.</p>
			</div>
		{:else if toolId === "rotate"}
			<div class="tools-section">
				<h2>Rotation</h2>
				<div class="tools-field">
					<label for="tools-rotate-angle">Turn every page</label>
					<select
						id="tools-rotate-angle"
						bind:value={rotateQuarter}
						aria-label="Rotation angle"
					>
						<option value={1}>90° clockwise</option>
						<option value={2}>180°</option>
						<option value={3}>270° clockwise</option>
					</select>
				</div>
			</div>
		{:else if toolId === "pdf-jpg"}
			<div class="tools-section">
				<h2>Render scale</h2>
				<div class="tools-field">
					<label for="tools-jpg-scale">Scale</label>
					<select id="tools-jpg-scale" bind:value={jpgScale} aria-label="Render scale">
						<option value={1}>1× (72 dpi)</option>
						<option value={1.5}>1.5×</option>
						<option value={2}>2×</option>
						<option value={3}>3×</option>
					</select>
				</div>
				<p class="tools-field-hint">Each page becomes one JPG in the folder you choose.</p>
			</div>
		{:else if toolId === "organize"}
			<div class="tools-section">
				<h2>Pages</h2>
				{#if orgOrder === null}
					<button
						type="button"
						class="library-action"
						disabled={busy || sources.length !== 1}
						onclick={loadOrganizePages}
					>
						Load pages from selected document
					</button>
				{:else}
					<div class="tools-page-list">
						{#each orgOrder as page, index (page)}
							<div class="tools-page-row">
								<span class="tools-page-num">Page {page}</span>
								{#if (orgRotations[page] ?? 0) > 0}
									<span class="tools-page-rot">↻ {(orgRotations[page] ?? 0) * 90}°</span>
								{/if}
								<span style="flex:1"></span>
								<button
									type="button"
									class="tools-icon-button"
									aria-label={`Move page ${page} up`}
									disabled={index === 0 || busy}
									onclick={() => movePage(index, -1)}
								>
									<Icon name="chevron-left" size={14} />
								</button>
								<button
									type="button"
									class="tools-icon-button"
									aria-label={`Move page ${page} down`}
									disabled={index === orgOrder.length - 1 || busy}
									onclick={() => movePage(index, 1)}
								>
									<Icon name="chevron-right" size={14} />
								</button>
								<button
									type="button"
									class="tools-icon-button"
									aria-label={`Rotate page ${page}`}
									disabled={busy}
									onclick={() => cycleRotation(page)}
								>
									<Icon name="rotate" size={14} />
								</button>
								<button
									type="button"
									class="tools-icon-button"
									aria-label={`Remove page ${page}`}
									disabled={busy || orgOrder.length <= 1}
									onclick={() => deletePage(page)}
								>
									<Icon name="trash" size={14} />
								</button>
							</div>
						{/each}
					</div>
					<p class="tools-field-hint">
						Arrows reorder, ↻ rotates this page, trash removes it. Removed pages are only
						excluded from the output copy — your original is untouched.
					</p>
				{/if}
			</div>
		{/if}

		{#if loProbed && !loInfo && (toolId === "pptx-pdf" || toolId === "xlsx-pdf")}
			<p class="tools-field-hint">
				LibreOffice wasn't detected on this system — install it to use this conversion, or
				export to PDF from PowerPoint/Excel directly.
			</p>
		{:else if loInfo && toolId === "pptx-pdf"}
			<p class="tools-field-hint">
				Tip: with Settings → Tools → “Convert presentations to PDF on import” on,
				imported decks are already stored as PDFs — this tool is for one-off files.
			</p>
		{:else if loProbed && !loInfo && toolId === "word-pdf"}
			<p class="tools-field-hint">
				LibreOffice wasn't detected — Word documents will use the simple layout converter.
			</p>
		{/if}

		<div class="tools-run-row">
			<button
				type="button"
				class="library-action library-action-primary"
				style="height:34px"
				disabled={busy || sources.length === 0}
				onclick={run}
			>
				<Icon name="tools" size={15} />
				{busy ? "Working…" : tool.title}
			</button>
			<p class="tools-safety-note">
				Outputs are always written where you choose — never over a source file or inside the
				library storage. Encrypted PDFs are rejected.
			</p>
		</div>
	</section>
</div>
