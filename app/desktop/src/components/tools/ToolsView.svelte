<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import FileTypeIcon from "../shared/FileTypeIcon.svelte";
	import { listen } from "@tauri-apps/api/event";
	import {
		exportDocumentDialog,
		openDocumentsDialog,
		pickDirectoryDialog,
		toolCancel,
		importToolOutputs,
		toolTempOutputPath,
		toolCompress,
		toolImagesToPdf,
		toolMarkdownToPdf,
		toolMerge,
		toolOrganize,
		toolPageNumbers,
		toolPdfPageCount,
		toolPdfThumbnails,
		toolPdfToJpg,
		toolPdfToMarkdown,
		toolPdfToText,
		toolRotate,
		toolSplit,
		toolWatermark,
		libreofficeInfo,
		type CompressLevel,
		type LibreOfficeInfo,
		type ToolProgress,
		toolPptxToPdf,
		toolWordToPdf,
		toolXlsxToPdf,
		type LibraryDocument,
		type ToolSource,
	} from "../../lib/api";
	import { formatBytes } from "../../lib/format";
	import {
		DEFAULT_LIBRARY_SETTINGS,
		type LibrarySettings,
	} from "../../lib/librarySettings";

	import "../../styles/tools.css";

	type ToolId =
		| "merge"
		| "organize"
		| "split"
		| "rotate"
		| "compress"
		| "watermark"
		| "page-numbers"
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
		icon:
			| "copy"
			| "list-ordered"
			| "grid"
			| "rotate"
			| "fit"
			| "image"
			| "doc"
			| "pencil"
			| "hash"
			| "text-color";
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
			description:
				"Lossless stream recompression, or downscale embedded images (lossy) at a chosen level. Text and vectors stay sharp.",
			icon: "fit",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-compressed.pdf`,
			accepts: isPdf,
		},
		{
			id: "watermark",
			title: "Watermark PDF",
			category: "PDF",
			description: "Stamp text diagonally (or centred) on every page of a copy.",
			icon: "text-color",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-watermarked.pdf`,
			accepts: isPdf,
		},
		{
			id: "page-numbers",
			title: "Add page numbers",
			category: "PDF",
			description: "Stamp a page number on every page, upright even on rotated pages.",
			icon: "hash",
			multi: false,
			dest: "file",
			defaultName: (stem) => `${stem}-numbered.pdf`,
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

	let splitSpec = $state("1-3, 5");
	let rotateQuarter = $state(1);
	let jpgScale = $state(1.5);
	let compressLevel = $state<CompressLevel>("lossless");
	let compressGrayscale = $state(false);
	let toolProgress = $state<{ done: number; total: number } | null>(null);
	let toolRunId = $state<string | null>(null);
	let watermarkText = $state("DRAFT");
	let watermarkOpacity = $state(25);
	let watermarkDiagonal = $state(true);
	let pnAlign = $state("center");
	let pnAtTop = $state(false);
	let pnShowTotal = $state(true);

	let orgOrder = $state<number[] | null>(null);
	let orgRotations = $state<Record<number, number>>({});
	let orgThumbs = $state<Record<number, string>>({});
	let orgDragIndex = $state<number | null>(null);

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
	// Destination follows origin: library-only inputs save results back
	// into the library; anything external keeps the save dialog.
	const allLibrary = $derived(
		sources.length > 0 && sources.every((src) => src.kind === "library"),
	);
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
		orgThumbs = {};
		orgDragIndex = null;
		toolProgress = null;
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
			orgThumbs = {};
			// Best-effort thumbnails for the first pages (the worker is
			// borrowed briefly and the reader restored afterwards).
			try {
				const thumbs = await toolPdfThumbnails(source, Math.min(count, 120));
				const record: Record<number, string> = {};
				thumbs.forEach((url, i) => {
					if (url) record[i + 1] = url;
				});
				orgThumbs = record;
			} catch {
				// Numbered rows still work without thumbnails.
			}
		} catch (cause) {
			onToast(String(cause), "error");
		} finally {
			busy = false;
		}
	}

	function dropPage(targetIndex: number) {
		if (!orgOrder || orgDragIndex === null) return;
		const from = orgDragIndex;
		orgDragIndex = null;
		if (from === targetIndex) return;
		const next = [...orgOrder];
		const [moved] = next.splice(from, 1);
		next.splice(targetIndex, 0, moved);
		orgOrder = next;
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
		let unlistenProgress: (() => void) | undefined;
		try {
			if (
				(toolId === "compress" && compressLevel !== "lossless") ||
				toolId === "images-pdf" ||
				toolId === "pdf-jpg"
			) {
				toolRunId = crypto.randomUUID();
				toolProgress = { done: 0, total: 0 };
				try {
					unlistenProgress = await listen<ToolProgress>("tool-progress", (event) => {
						if (event.payload.run_id === toolRunId) {
							toolProgress = {
								done: event.payload.done,
								total: event.payload.total,
							};
						}
					});
				} catch {
					// Progress is best-effort; the run still completes.
				}
			}
			let report;
			let libraryToast: string | null = null;
			if (tool.dest === "dir") {
				if (allLibrary) {
					const dir = await toolTempOutputPath("");
					report =
						toolId === "split"
							? await toolSplit(sources[0], splitSpec, dir)
							: await toolPdfToJpg(sources[0], dir, jpgScale, toolRunId ?? undefined);
					const imported = await importToolOutputs(dir);
					libraryToast =
						imported.length === 1
							? `Saved to library as \u201c${imported[0].name}\u201d.`
							: `Saved ${imported.length} files to your library.`;
				} else {
					const dir = await pickDirectoryDialog();
					if (!dir) return;
					report =
						toolId === "split"
							? await toolSplit(sources[0], splitSpec, dir)
							: await toolPdfToJpg(sources[0], dir, jpgScale, toolRunId ?? undefined);
				}
			} else {
				let dest: string;
				if (allLibrary) {
					dest = await toolTempOutputPath(tool.defaultName(firstStem));
				} else {
					const picked = await exportDocumentDialog(tool.defaultName(firstStem));
					if (!picked) return;
					dest = picked;
				}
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
						report = await toolCompress(
							sources[0],
							dest,
							compressLevel,
							compressGrayscale,
							toolRunId ?? undefined,
						);
						break;
					case "watermark":
						report = await toolWatermark(
							sources[0],
							dest,
							watermarkText,
							watermarkOpacity / 100,
							watermarkDiagonal,
						);
						break;
					case "page-numbers":
						report = await toolPageNumbers(
							sources[0],
							dest,
							pnAlign,
							pnAtTop,
							pnShowTotal,
						);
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
						report = await toolImagesToPdf(sources, dest, toolRunId ?? undefined);
						break;
					default:
						return;
				}
				if (allLibrary) {
					const [imported] = await importToolOutputs(dest);
					libraryToast = imported.is_new
						? `Saved to library as \u201c${imported.name}\u201d.`
						: `Identical result already in library as \u201c${imported.name}\u201d.`;
				}
			}
			onToast(libraryToast ?? report.message);
		} catch (cause) {
			onToast(String(cause), "error");
		} finally {
			try {
				unlistenProgress?.();
			} catch {
				// already removed
			}
			toolRunId = null;
			toolProgress = null;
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
			<p class="tools-lo-note">Enable or disable conversions in Settings → Tools.</p>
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
		{:else if toolId === "compress"}
			<div class="tools-section">
				<h2>Compression</h2>
				<div class="tools-field">
					<label for="tools-compress-level">Level</label>
					<select
						id="tools-compress-level"
						bind:value={compressLevel}
						aria-label="Compression level"
					>
						<option value="lossless">Lossless (streams only)</option>
						<option value="quality">High quality — 200 dpi (lossy)</option>
						<option value="balanced">Balanced — 150 dpi (lossy)</option>
						<option value="smallest">Smallest — 120 dpi (lossy)</option>
					</select>
				</div>
				<div class="tools-field" style="margin-top:8px">
					<label>
						<input type="checkbox" bind:checked={compressGrayscale} /> Grayscale images
						(scan mode)
					</label>
				</div>
				<p class="tools-field-hint">
					Lossy levels downscale embedded photos to the target DPI; text and vector artwork
					are kept. If nothing gets smaller, the original is kept.
				</p>
			</div>
		{:else if toolId === "watermark"}
			<div class="tools-section">
				<h2>Watermark</h2>
				<div class="tools-field">
					<label for="tools-watermark-text">Text</label>
					<input
						id="tools-watermark-text"
						type="text"
						bind:value={watermarkText}
						maxlength={80}
						placeholder="DRAFT"
					/>
				</div>
				<div class="tools-field" style="margin-top:8px">
					<label for="tools-watermark-opacity">Opacity ({watermarkOpacity}%)</label>
					<input
						id="tools-watermark-opacity"
						type="range"
						min="5"
						max="100"
						bind:value={watermarkOpacity}
					/>
				</div>
				<div class="tools-field" style="margin-top:8px">
					<label><input type="checkbox" bind:checked={watermarkDiagonal} /> Diagonal</label>
				</div>
				<p class="tools-field-hint">Latin-1 text only (built-in fonts cannot shape other scripts).</p>
			</div>
		{:else if toolId === "page-numbers"}
			<div class="tools-section">
				<h2>Page numbers</h2>
				<div class="tools-field">
					<label for="tools-pn-align">Position</label>
					<select id="tools-pn-align" bind:value={pnAlign} aria-label="Page number alignment">
						<option value="left">Bottom left</option>
						<option value="center">Bottom centre</option>
						<option value="right">Bottom right</option>
					</select>
					<select
						value={pnAtTop ? "top" : "bottom"}
						aria-label="Page number edge"
						onchange={(e) => (pnAtTop = e.currentTarget.value === "top")}
					>
						<option value="bottom">Bottom edge</option>
						<option value="top">Top edge</option>
					</select>
				</div>
				<div class="tools-field" style="margin-top:8px">
					<label><input type="checkbox" bind:checked={pnShowTotal} /> Show total (“2 / 9”)</label>
				</div>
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
							<!-- svelte-ignore a11y_no_static_element_interactions -->
							<div
								class="tools-page-row"
								draggable="true"
								ondragstart={() => (orgDragIndex = index)}
								ondragover={(e) => e.preventDefault()}
								ondrop={(e) => {
									e.preventDefault();
									dropPage(index);
								}}
							>
								{#if orgThumbs[page]}
									<img class="tools-page-thumb" src={orgThumbs[page]} alt="Page {page}" />
								{/if}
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
			{#if busy && toolRunId}
				<button
					type="button"
					class="library-action"
					onclick={() => void toolCancel(toolRunId!)}
				>
					Cancel
				</button>
			{/if}
			{#if toolProgress && toolProgress.total > 0}
				<div
					class="tools-progress"
					role="progressbar"
					aria-label="Compression progress"
					aria-valuemin={0}
					aria-valuemax={toolProgress.total}
					aria-valuenow={toolProgress.done}
				>
					<div
						style={`width: ${Math.round((toolProgress.done / toolProgress.total) * 100)}%`}
					></div>
				</div>
				<p class="tools-field-hint">
					{toolId === "images-pdf"
						? "Converting images"
						: toolId === "pdf-jpg"
							? "Exporting pages"
							: "Compressing"}… {toolProgress.done} of {toolProgress.total}
				</p>
			{/if}
			{#if allLibrary}
				<p class="tools-field-hint">Sources are library documents — results save back into your library.</p>
			{/if}
			<p class="tools-safety-note">
				Library documents save results back into the library as new documents. External files
				save where you choose — never over a source file. Encrypted PDFs are rejected.
			</p>
		</div>
	</section>
</div>
