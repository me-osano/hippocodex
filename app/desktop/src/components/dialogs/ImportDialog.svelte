<script lang="ts">
	import { onMount } from "svelte";
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import FileTypeIcon from "../shared/FileTypeIcon.svelte";
	import MenuSelect from "../shared/MenuSelect.svelte";
	import type { ImportPreviewItem } from "../../lib/api";
	import { formatBytes } from "../../lib/format";

	import "../../styles/document.css";

	export interface ImportProgress {
		label: string;
		current: number;
		total: number;
	}

	interface ImportDialogProps {
		items: ImportPreviewItem[];
		collections: Array<{ id: string; name: string }>;
		busy: boolean;
		progress: ImportProgress | null;
		onClose: () => void;
		onPickFiles: () => void;
		onPickFolder: () => void;
		onRemoveFile: (path: string) => void;
		onConfirm: (collectionId: string | null) => void;
	}

	let {
		items,
		collections,
		busy,
		progress,
		onClose,
		onPickFiles,
		onPickFolder,
		onRemoveFile,
		onConfirm,
	}: ImportDialogProps = $props();

	const KIND_LABELS: Record<string, string> = {
		pdf: "PDF",
		markdown: "Markdown",
		text: "Text",
		code: "Code",
		image: "Image",
	};

	let collectionId = $state("");
	let dialogEl: HTMLDivElement | null = $state(null);
	let chooseFilesEl: HTMLButtonElement | null = $state(null);
	let importEl: HTMLButtonElement | null = $state(null);

	const reviewMode = $derived(items.length > 0);
	const importable = $derived(items.filter((item) => item.status === "new"));
	const collectionOptions = $derived([
		{ value: "", label: "Unassigned" },
		...collections.map((collection) => ({ value: collection.id, label: collection.name })),
	]);
	const progressPct = $derived.by(() => {
		if (!progress || progress.total <= 0) return null;
		return Math.max(0, Math.min(100, Math.round((progress.current / progress.total) * 100)));
	});

	// A vanished collection selection falls back to Unassigned.
	$effect(() => {
		if (collectionId && !collections.some((c) => c.id === collectionId)) {
			collectionId = "";
		}
	});

	onMount(() => {
		(reviewMode ? importEl : chooseFilesEl)?.focus();
	});

	function onKeyDown(event: KeyboardEvent) {
		if (event.key !== "Escape" || busy) return;
		// An open MenuSelect menu owns Escape (it closes the menu first).
		if (document.activeElement?.closest('[role="menu"]')) return;
		event.preventDefault();
		onClose();
	}

	function statusLabel(item: ImportPreviewItem): string {
		switch (item.status) {
			case "new":
				return "New";
			case "exists":
				return "In library";
			case "unsupported":
				return "Unsupported";
			default:
				return "Error";
		}
	}
</script>

<svelte:window onkeydown={onKeyDown} />

<div
	class="import-review-backdrop"
	role="presentation"
	onpointerdown={(event) => {
		if (!busy && event.target === event.currentTarget) onClose();
	}}
>
	<div
		bind:this={dialogEl}
		class="import-review-dialog import-dialog"
		role="dialog"
		aria-modal="true"
		aria-labelledby="import-dialog-title"
		aria-describedby="import-dialog-description"
		tabindex="-1"
	>
		<div class="import-review-head">
			<div>
				<span class="import-dialog-eyebrow">{reviewMode ? "Import review" : "Import"}</span>
				<h2 id="import-dialog-title">{reviewMode ? "Review documents" : "Import documents"}</h2>
			</div>
			<Tooltip label="Close">
					<button
				type="button"
				class="library-detail-close"
				aria-label="Close"
				disabled={busy}
				onclick={onClose}
			>
				<Icon name="close" size={15} />
			</button>
				</Tooltip>
		</div>

		<p id="import-dialog-description" class="import-review-sub">
			Choose files or a folder, review the selection, then import into your local library.
			Documents already present are skipped.
		</p>

		<div class="import-dialog-choices" aria-label="Import source">
			<button
				bind:this={chooseFilesEl}
				type="button"
				class="import-dialog-choice"
				disabled={busy}
				onclick={onPickFiles}
			>
				<span class="import-dialog-choice-icon" aria-hidden="true">
					<Icon name="folder" size={18} />
				</span>
				<span class="import-dialog-choice-copy">
					<span class="import-dialog-choice-title">Choose files</span>
					<span class="import-dialog-choice-meta">Select one or more supported documents.</span>
				</span>
			</button>
			<button
				type="button"
				class="import-dialog-choice"
				disabled={busy}
				onclick={onPickFolder}
			>
				<span class="import-dialog-choice-icon" aria-hidden="true">
					<Icon name="folder-open" size={18} />
				</span>
				<span class="import-dialog-choice-copy">
					<span class="import-dialog-choice-title">Choose folder</span>
					<span class="import-dialog-choice-meta">Import supported documents found in a folder.</span>
				</span>
			</button>
		</div>

		<div class="import-dialog-collection-field">
			<span class="import-dialog-field-label">Import to collection</span>
			<MenuSelect
				value={collectionId}
				options={collectionOptions}
				label="Import to collection"
				class="import-dialog-collection"
				buttonClass="import-dialog-collection-button"
				disabled={busy}
				onChange={(value) => (collectionId = value)}
			/>
		</div>

		<div class="import-review-count">
			{items.length} document{items.length === 1 ? "" : "s"} selected
		</div>

		{#if items.length > 0}
			<ul class="import-review-list" aria-label="Selected documents">
				{#each items as item (item.path)}
					<li class="import-review-row">
						<span class="library-doc-icon" aria-hidden="true">
							<FileTypeIcon kind={item.kind ?? "text"} size={18} />
						</span>
						<span class="library-doc-copy">
							<span class="library-doc-title" title={item.path}>{item.original_name}</span>
							<span class="library-doc-meta">
								{item.kind ? (KIND_LABELS[item.kind] ?? item.kind) : "Unknown"}
								{#if item.size !== null}· {formatBytes(item.size)}{/if}
								{#if item.message}· {item.message}{/if}
							</span>
						</span>
						<span class={`import-review-chip is-${item.status}`}>{statusLabel(item)}</span>
						<button
							type="button"
							class="import-review-remove"
							aria-label={`Remove ${item.original_name}`}
							disabled={busy}
							onclick={() => onRemoveFile(item.path)}
						>
							<Icon name="close" size={14} />
						</button>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="import-review-empty">
				No documents selected yet. You can add files, then add more before importing.
			</p>
		{/if}

		{#if busy && progress}
			<div class="dialog-progress" role="status" aria-live="polite">
				<span class="progress-circle" aria-hidden="true"></span>
				<div class="dialog-progress-copy">
					<div>
						{progress.label}{progressPct !== null ? ` (${progressPct}%)` : ""}
					</div>
					<div class="progress-track" aria-hidden="true">
						<span style={progressPct !== null ? `width:${progressPct}%` : undefined}></span>
					</div>
					{#if progress.total > 0}
						<div class="import-review-count dialog-progress-count">
							{Math.min(progress.current, progress.total)} / {progress.total}
						</div>
					{/if}
				</div>
			</div>
		{/if}

		<div class="import-review-actions">
			<button type="button" class="btn-secondary" disabled={busy} onclick={onClose}>
				Cancel
			</button>
			<button
				bind:this={importEl}
				type="button"
				class="btn-primary"
				disabled={busy || importable.length === 0}
				onclick={() => onConfirm(collectionId || null)}
			>
				{busy && progress
					? "Importing…"
					: `Import ${importable.length} document${importable.length === 1 ? "" : "s"}`}
			</button>
		</div>
	</div>
</div>
