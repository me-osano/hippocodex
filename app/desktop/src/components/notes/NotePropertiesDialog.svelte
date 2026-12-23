<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import type { Note } from "../../lib/api";
	import { formatBytes, formatNoteVersion } from "../../lib/format";

	export interface LinkedDocumentMeta {
		title: string;
		originalName: string;
		kind: string;
		collections: string[];
		tags: string[];
		fileSize: number | null;
	}

	interface NotePropertiesDialogProps {
		open: boolean;
		note: Note | null;
		documentMeta?: LinkedDocumentMeta | null;
		onClose: () => void;
	}

	let { open, note, documentMeta = null, onClose }: NotePropertiesDialogProps = $props();

	function handleWindowKeys(event: KeyboardEvent) {
		if (open && event.key === "Escape") onClose();
	}

	function formatDate(unixSecs: number): string {
		return new Date(unixSecs * 1000).toLocaleDateString(undefined, {
			month: "short",
			day: "numeric",
			year: "numeric",
		});
	}
	function formatDateTime(unixSecs: number): string {
		return new Date(unixSecs * 1000).toLocaleString(undefined, {
			month: "short",
			day: "numeric",
			year: "numeric",
			hour: "2-digit",
			minute: "2-digit",
		});
	}
	const wordCount = $derived(
		note?.body.trim() ? note.body.trim().split(/\s+/).length : 0,
	);
</script>

<svelte:window onkeydown={handleWindowKeys} />

{#if open && note}
	<div
		class="notes-dialog-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget) onClose();
		}}
	>
		<div
			class="notes-dialog"
			role="dialog"
			aria-modal="true"
			aria-label="Note properties"
		>
			<div class="notes-dialog-header">
				<div>
					<span class="library-eyebrow">Note</span>
					<h2>Properties</h2>
				</div>
				<Tooltip label="Close">
					<button type="button" class="notes-dialog-close" aria-label="Close" onclick={onClose}>
					<Icon name="close" size={15} />
				</button>
				</Tooltip>
			</div>
			<dl class="notes-properties-rows">
				<div class="notes-properties-row">
					<dt>Title</dt>
					<dd>{note.title}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Version</dt>
					<dd>{formatNoteVersion(note.revision)}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Words</dt>
					<dd>{wordCount.toLocaleString()}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Characters</dt>
					<dd>{note.body.length.toLocaleString()}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Created</dt>
					<dd>{formatDate(note.created_at)}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Edited</dt>
					<dd>{formatDateTime(note.updated_at)}</dd>
				</div>
				<div class="notes-properties-row">
					<dt>Tags</dt>
					<dd>{note.tags.length ? note.tags.join(" · ") : "—"}</dd>
				</div>
				{#if documentMeta}
					<div class="notes-properties-separator"></div>
					<div class="notes-properties-row">
						<dt>Linked document</dt>
						<dd>{documentMeta.originalName}</dd>
					</div>
					<div class="notes-properties-row">
						<dt>Document title</dt>
						<dd>{documentMeta.title}</dd>
					</div>
					<div class="notes-properties-row">
						<dt>Kind</dt>
						<dd>{documentMeta.kind}</dd>
					</div>
					{#if documentMeta.fileSize !== null}
						<div class="notes-properties-row">
							<dt>File size</dt>
							<dd>{formatBytes(documentMeta.fileSize)}</dd>
						</div>
					{/if}
					<div class="notes-properties-row">
						<dt>Collections</dt>
						<dd>{documentMeta.collections.length ? documentMeta.collections.join(", ") : "—"}</dd>
					</div>
					<div class="notes-properties-row">
						<dt>Document tags</dt>
						<dd>{documentMeta.tags.length ? documentMeta.tags.join(" · ") : "—"}</dd>
					</div>
				{/if}
			</dl>
			<div class="notes-dialog-actions">
				<button type="button" class="btn-secondary" onclick={onClose}>Close</button>
			</div>
		</div>
	</div>
{/if}
