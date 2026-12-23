<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import { listNoteVersions, type NoteVersionEntry } from "../../lib/api";
	import { formatNoteVersion } from "../../lib/format";

	interface NoteVersionsDialogProps {
		open: boolean;
		noteId: string | null;
		noteTitle: string;
		currentRevision: number;
		onClose: () => void;
		onRestore: (revision: number) => void;
	}

	let {
		open,
		noteId,
		noteTitle,
		currentRevision,
		onClose,
		onRestore,
	}: NoteVersionsDialogProps = $props();

	let versions = $state<NoteVersionEntry[]>([]);
	let loading = $state(false);
	let error = $state<string | null>(null);

	$effect(() => {
		if (!open || !noteId) return;
		let cancelled = false;
		loading = true;
		error = null;
		listNoteVersions(noteId)
			.then((rows) => {
				if (!cancelled) versions = [...rows].reverse();
			})
			.catch((cause) => {
				if (!cancelled) error = String(cause);
			})
			.finally(() => {
				if (!cancelled) loading = false;
			});
		return () => {
			cancelled = true;
		};
	});

	function handleWindowKeys(event: KeyboardEvent) {
		if (open && event.key === "Escape") onClose();
	}

	function formatWhen(unixSecs: number): string {
		return new Date(unixSecs * 1000).toLocaleString(undefined, {
			month: "short",
			day: "numeric",
			year: "numeric",
			hour: "2-digit",
			minute: "2-digit",
		});
	}
</script>

<svelte:window onkeydown={handleWindowKeys} />

{#if open}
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
			aria-label="Version history"
		>
			<div class="notes-dialog-header">
				<div>
					<span class="library-eyebrow">Note</span>
					<h2>Version history</h2>
				</div>
				<Tooltip label="Close">
					<button type="button" class="notes-dialog-close" aria-label="Close" onclick={onClose}>
					<Icon name="close" size={15} />
				</button>
				</Tooltip>
			</div>
			<p class="notes-dialog-copy">
				{noteTitle} — every save keeps a version. Restoring one loads it as a draft that
				saves as a new version.
			</p>
			{#if error}
				<p class="notes-dialog-error" role="alert">{error}</p>
			{/if}
			<div class="notes-versions-list">
				{#if loading}
					<p class="notes-versions-empty">Loading versions…</p>
				{:else if versions.length === 0}
					<p class="notes-versions-empty">No versions yet.</p>
				{:else}
					{#each versions as version (version.revision)}
						<button
							type="button"
							class="notes-version-item"
							disabled={version.revision === currentRevision}
							onclick={() => {
								onRestore(version.revision);
								onClose();
							}}
						>
							<span class="notes-menu-check" aria-hidden="true">
								{#if version.revision === currentRevision}
									<Icon name="check" size={12} />
								{/if}
							</span>
							<span class="notes-version-copy">
								<span>
									Version {formatNoteVersion(version.revision)} · {formatWhen(version.created_at)}
									{#if version.revision === currentRevision}
										<span class="notes-version-current">(current)</span>
									{/if}
								</span>
								<small>{version.preview}</small>
							</span>
						</button>
					{/each}
				{/if}
			</div>
			<div class="notes-dialog-actions">
				<button type="button" class="btn-secondary" onclick={onClose}>Close</button>
			</div>
		</div>
	</div>
{/if}
