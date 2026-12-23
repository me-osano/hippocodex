<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import FileTypeIcon from "../shared/FileTypeIcon.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import type { DocumentInfo } from "../../lib/api";
	import { basename, displayPath, greetingForTime } from "../../lib/format";

	import "../../styles/welcome.css";

	const FORMATS = [
		{ kind: "pdf" as const, label: "PDF" },
		{ kind: "markdown" as const, label: "Markdown" },
		{ kind: "code" as const, label: "Code" },
		{ kind: "image" as const, label: "Image" },
		{ kind: "word" as const, label: "Word" },
		{ kind: "csv" as const, label: "CSV/Excel" },
		{ kind: "pptx" as const, label: "PowerPoint" },
		{ kind: "epub" as const, label: "EPUB" },
	];

	const KIND_LABELS: Record<string, string> = {
		pdf: "PDF",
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

	interface HomeViewProps {
		recents: DocumentInfo[];
		accountName: string;
		onOpen: () => void;
		onOpenRecent: (document: DocumentInfo) => void;
		onOpenRecentSplit?: (document: DocumentInfo) => void;
		/** Import files into the library (same dialog as Library → Import). */
		onImport?: () => void;
	}

	let { recents, accountName, onOpen, onOpenRecent, onOpenRecentSplit, onImport }: HomeViewProps = $props();

	function documentName(document: DocumentInfo): string {
		return document.title ?? basename(document.source_path ?? document.id);
	}

	function documentMeta(document: DocumentInfo): string {
		const label = KIND_LABELS[document.kind] ?? "Document";
		const parts = [label];
		if (document.kind === "pdf") {
			parts.push(`${document.page_count} ${document.page_count === 1 ? "page" : "pages"}`);
		}
		return parts.join(" · ");
	}
</script>

<div class="welcome-scroll">
	<div class="welcome">
		<header class="welcome-hero">
			<span class="welcome-eyebrow">{greetingForTime(new Date(), accountName)}</span>
			<h1>
				A quieter place
				<br />
				to read.
			</h1>
			<p class="welcome-lede">
				Open a paper, a chapter, or a page of notes. Hippocodex renders it here, on this
				device, without uploading a word.
			</p>
		</header>

		<button type="button" class="welcome-dropzone" onclick={onOpen}>
			<span class="welcome-dropzone-icon">
				<Icon name="open" size={26} />
			</span>
			<span class="welcome-dropzone-title">Open a document</span>
			<span class="welcome-dropzone-hint">
				Choose a file, or drop one anywhere in this window
			</span>
			<span class="welcome-formats">
				{#each FORMATS as format (format.label)}
					<span class="welcome-format">
						<FileTypeIcon kind={format.kind} size={16} />
						{format.label}
					</span>
				{/each}
			</span>
		</button>

		{#if onImport}
			<button type="button" class="welcome-import" onclick={onImport}>
				<Icon name="plus" size={15} />
				Import into your library
				<span>Keep an immutable copy on this device</span>
			</button>
		{/if}

		{#if recents.length > 0}
			<section class="welcome-recents" aria-labelledby="welcome-recents-heading">
				<div class="welcome-section-heading">
					<h2 id="welcome-recents-heading">Recently opened</h2>
					<span>Pick up where you left off</span>
				</div>
				<div class="welcome-recent-grid">
					{#each recents.slice(0, 6) as recent (recent.id)}
						<div class="welcome-recent-wrap">
							<Tooltip label={displayPath(recent.source_path ?? undefined) ?? documentName(recent)}>
								<button type="button" class="welcome-recent-card" onclick={() => onOpenRecent(recent)}>
									<span class="welcome-recent-icon">
										<FileTypeIcon kind={recent.kind} size={20} />
									</span>
									<span class="welcome-recent-body">
										<span class="welcome-recent-name">{documentName(recent)}</span>
										<span class="welcome-recent-meta">{documentMeta(recent)}</span>
										<span class="welcome-recent-path">
											{recent.source_path
												? displayPath(recent.source_path)
												: "In your library"}
										</span>
									</span>
								</button>
							</Tooltip>
							{#if onOpenRecentSplit}
								<TooltipButton
									class="welcome-recent-split"
									aria-label={`Open ${documentName(recent)} in split view`}
									label="Open in split view"
									onclick={(event) => {
										event.stopPropagation();
										onOpenRecentSplit?.(recent);
									}}
								>
									<Icon name="grid" size={14} />
								</TooltipButton>
							{/if}
						</div>
					{/each}
				</div>
			</section>
		{/if}

		<footer class="welcome-footer">
			<span>Local identity only. No uploads. No telemetry.</span>
			<span class="welcome-footer-dot" aria-hidden="true"></span>
			<span>PDF text search and bookmarks work offline.</span>
		</footer>
	</div>
</div>
