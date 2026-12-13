<script lang="ts">
	import Icon from "./Icons.svelte";

	type FileKind =
		| "pdf"
		| "markdown"
		| "text"
		| "code"
		| "image"
		| "csv"
		| "xlsx"
		| "docx"
		| "word"
		| "pptx"
		| "epub"
		| "html";

	interface FileTypeIconProps {
		kind: FileKind;
		size?: number;
		class?: string;
	}

	let { kind, size = 16, class: className = "" }: FileTypeIconProps = $props();

	const kindToIcon: Record<
		FileKind,
		"file-pdf" | "code" | "doc" | "image" | "table" | "book"
	> = {
		pdf: "file-pdf",
		markdown: "code",
		text: "doc",
		code: "code",
		image: "image",
		csv: "table",
		xlsx: "table",
		docx: "doc",
		word: "doc",
		pptx: "doc",
		epub: "book",
		html: "code"
	};
</script>

<Icon name={kindToIcon[kind]} size={size} class={className} />