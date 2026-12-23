<script lang="ts">
	interface SearchSnippetProps {
		text: string;
	}

	let { text }: SearchSnippetProps = $props();

	// FTS5 snippets carry private-use markers around matches (\uE000 / \uE001,
	// set in hippo-storage's snippet() call), so highlighting needs no
	// HTML parsing — odd split parts are the matched spans.
	const parts = $derived(text.split(/[\uE000\uE001]/));
</script>

{#each parts as part, index (index)}
	{#if index % 2 === 1}<mark>{part}</mark>{:else}{part}{/if}
{/each}
