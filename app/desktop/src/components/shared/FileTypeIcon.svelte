<script lang="ts">
	import Icon from "./Icons.svelte";
	// Colored file-type badges from the repo-root assets/icons/ set
	// (Vite fs.allow in vite.config.ts covers the dev server; builds
	// bundle them as hashed assets).
	import csvBadge from "../../../../../assets/icons/csv.svg";
	import docBadge from "../../../../../assets/icons/doc.svg";
	import docxBadge from "../../../../../assets/icons/docx.svg";
	import mdBadge from "../../../../../assets/icons/md.svg";
	import pdfBadge from "../../../../../assets/icons/pdf.svg";
	import pptxBadge from "../../../../../assets/icons/pptx.svg";
	import txtBadge from "../../../../../assets/icons/txt.svg";
	import unknownBadge from "../../../../../assets/icons/unknown.svg";
	import xlsxBadge from "../../../../../assets/icons/xlsx.svg";

	type FileKind =
		| "pdf"
		| "markdown"
		| "text"
		| "code"
		| "image"
		| "csv"
		| "xlsx"
		| "pptx"
		| "docx"
		| "word"
		| "epub"
		| "html";

	interface FileTypeIconProps {
		kind: FileKind;
		size?: number;
		class?: string;
	}

	let { kind, size = 16, class: className = "" }: FileTypeIconProps = $props();

	// Kinds with a badge asset; code/image keep the monochrome glyph
	// (no badge in the set), everything else uses its badge.
	const BADGES: Partial<Record<FileKind, string>> = {
		pdf: pdfBadge,
		markdown: mdBadge,
		text: txtBadge,
		csv: csvBadge,
		xlsx: xlsxBadge,
		pptx: pptxBadge,
		docx: docxBadge,
		word: docBadge,
		epub: unknownBadge,
		html: unknownBadge,
	};

	const GLYPHS: Partial<Record<FileKind, "code" | "image">> = {
		code: "code",
		image: "image",
	};

	const badge = $derived(BADGES[kind]);
	// Badges are 48x50 portrait; keep the requested height.
	const badgeHeight = $derived(Math.round((size * 50) / 48));
</script>

{#if badge}
	<img
		src={badge}
		alt=""
		draggable="false"
		class={`file-type-badge ${className}`}
		style="width: {size}px; height: {badgeHeight}px"
	/>
{:else}
	<Icon name={GLYPHS[kind] ?? "doc"} {size} class={className} />
{/if}

<style>
	.file-type-badge {
		display: block;
		flex: 0 0 auto;
		object-fit: contain;
		pointer-events: none;
	}
</style>
