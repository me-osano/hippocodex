<script lang="ts">
	import Icon from "./Icons.svelte";

	type FileKind =
		| "pdf"
		| "markdown"
		| "text"
		| "code"
		| "image"
		| "csv"
		| "docx"
		| "word"
		| "pptx";

	interface FileTypeIconProps {
		kind: FileKind;
		size?: number;
		class?: string;
	}

	let { kind, size = 16, class: className = "" }: FileTypeIconProps = $props();

	const kindToIcon: Record<FileKind, "file-pdf" | "code" | "doc" | "image" | "table"> = {
		pdf: "file-pdf",
		markdown: "code",
		text: "doc",
		code: "code",
		image: "image",
		csv: "table",
		docx: "doc",
		word: "doc",
		pptx: "doc"
	};
</script>

<Icon name={kindToIcon[kind]} size={size} class={className} />