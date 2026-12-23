<script lang="ts">
	import FileTypeIcon from "../shared/FileTypeIcon.svelte";
	import { documentThumbnail, type DocumentKind } from "../../lib/api";

	interface DocThumbnailProps {
		documentId: string;
		kind: DocumentKind;
		/** "tile": small library row icon slot; "cover": grid card banner. */
		variant?: "tile" | "cover";
	}

	let { documentId, kind, variant = "tile" }: DocThumbnailProps = $props();

	// Only PDFs (first page) and images (first frame) have thumbnails;
	// everything else keeps the file-type badge without an IPC call.
	const supported = $derived(kind === "pdf" || kind === "image");

	let src = $state<string | null>(null);
	let failed = $state(false);
	let rootEl: HTMLSpanElement | null = $state(null);
	let lastId: string | null = null;

	// A reused component instance (list re-sorts) drops the old thumb.
	$effect(() => {
		if (lastId !== documentId) {
			lastId = documentId;
			src = null;
			failed = false;
		}
	});

	// Lazy-load when the thumbnail scrolls near the viewport (same
	// pattern as the PDF sidebar's ThumbItem).
	$effect(() => {
		if (!rootEl || !supported || src || failed) return;
		const id = documentId;
		const observer = new IntersectionObserver(
			(entries) => {
				if (entries.some((e) => e.isIntersecting)) {
					observer.disconnect();
					void documentThumbnail(id)
						.then((url) => {
							if (url) src = url;
							else failed = true;
						})
						.catch(() => {
							failed = true;
						});
				}
			},
			{ rootMargin: "300px" },
		);
		observer.observe(rootEl);
		return () => {
			observer.disconnect();
		};
	});
</script>

<span bind:this={rootEl} class={`doc-thumb doc-thumb-${variant}`}>
	{#if src}
		<img
			class="doc-thumb-img"
			{src}
			alt=""
			draggable="false"
			loading="lazy"
			onerror={() => {
				src = null;
				failed = true;
			}}
		/>
	{:else}
		<span class="doc-thumb-fallback">
			<FileTypeIcon {kind} size={variant === "cover" ? 34 : 19} />
		</span>
	{/if}
</span>
