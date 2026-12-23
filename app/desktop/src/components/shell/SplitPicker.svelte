<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import FileTypeIcon from "../shared/FileTypeIcon.svelte";
	import type { LibraryDocument, NoteSummary } from "../../lib/api";

	interface SplitPickerProps {
		documents: LibraryDocument[];
		notes: NoteSummary[];
		onPickDocument: (id: string) => void;
		onPickNote: (note: NoteSummary) => void;
	}

	let { documents, notes, onPickDocument, onPickNote }: SplitPickerProps = $props();

	const KIND_LABELS: Record<string, string> = {
		pdf: "PDF",
		word: "Word",
		excel: "Excel",
		powerpoint: "PowerPoint",
		text: "Text",
		code: "Code",
		image: "Image",
		markdown: "Markdown",
	};

	let query = $state("");
	const q = $derived(query.trim().toLowerCase());
	const visibleDocs = $derived(
		q
			? documents.filter((d) =>
					`${d.title ?? ""} ${d.author ?? ""} ${d.original_name}`.toLowerCase().includes(q),
				)
			: documents,
	);
	const visibleNotes = $derived(
		q
			? notes.filter(
					(n) =>
						n.title.toLowerCase().includes(q) ||
						n.tags.some((t) => t.toLowerCase().includes(q)),
				)
			: notes,
	);
</script>

<div class="split-picker">
	<div class="split-picker-head">
		<h3>Open beside this document</h3>
		<p>Pick a document or a note for the other half of split view.</p>
		<label class="split-picker-search">
			<Icon name="search" size={14} />
			<input
				type="search"
				placeholder="Search library and notes…"
				aria-label="Search documents and notes"
				bind:value={query}
			/>
		</label>
	</div>
	<div class="split-picker-list">
		{#if visibleDocs.length > 0}
			<h4>Documents</h4>
			{#each visibleDocs as doc (doc.id)}
				<button
					type="button"
					class="split-picker-row"
					onclick={() => onPickDocument(doc.id)}
				>
					<FileTypeIcon kind={doc.kind} size={16} />
					<span class="split-picker-title">{doc.title ?? doc.original_name}</span>
					<span class="split-picker-meta">
						{KIND_LABELS[doc.kind] ?? doc.kind}{doc.page_count > 0 ? ` · ${doc.page_count}pp` : ""}
					</span>
				</button>
			{/each}
		{/if}
		{#if visibleNotes.length > 0}
			<h4>Notes</h4>
			{#each visibleNotes as note (note.id)}
				<button
					type="button"
					class="split-picker-row"
					onclick={() => onPickNote(note)}
				>
					<Icon name="note" size={16} />
					<span class="split-picker-title">{note.title || "Untitled note"}</span>
					<span class="split-picker-meta">Note</span>
				</button>
			{/each}
		{/if}
		{#if visibleDocs.length === 0 && visibleNotes.length === 0}
			<p class="split-picker-empty">
				{query.trim() ? "No documents or notes match." : "Your library is empty. Import a document first."}
			</p>
		{/if}
	</div>
</div>

<style>
	.split-picker {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-height: 0;
		background: var(--bg-elevated);
	}

	.split-picker-head {
		padding: 16px 18px 10px;
	}

	.split-picker-head h3 {
		margin: 0 0 4px;
		font-family: var(--font-serif);
		font-size: 17px;
		font-weight: 600;
	}

	.split-picker-head p {
		margin: 0 0 12px;
		color: var(--ink-soft);
		font-size: 12px;
		line-height: 1.5;
	}

	.split-picker-search {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 7px 10px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink-faint);
	}

	.split-picker-search input {
		flex: 1;
		min-width: 0;
		border: 0;
		background: transparent;
		color: var(--ink);
		font-size: 13px;
		outline: none;
	}

	.split-picker-list {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 4px 10px 14px;
	}

	.split-picker-list h4 {
		margin: 10px 6px 6px;
		color: var(--ink-faint);
		font-size: 10px;
		font-weight: 650;
		letter-spacing: 0.09em;
		text-transform: uppercase;
	}

	.split-picker-row {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		padding: 8px 10px;
		border: 0;
		border-radius: 8px;
		background: transparent;
		color: var(--ink-soft);
		font-size: 12.5px;
		text-align: left;
		cursor: pointer;
	}

	.split-picker-row:hover {
		background: var(--accent-soft);
		color: var(--ink);
	}

	.split-picker-title {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.split-picker-meta {
		flex: 0 0 auto;
		color: var(--ink-faint);
		font-size: 11px;
	}

	.split-picker-empty {
		margin: 18px 6px;
		color: var(--ink-faint);
		font-size: 12px;
		line-height: 1.5;
	}
</style>
