<script lang="ts">
	import { onMount, onDestroy } from "svelte";
	import Icon from "./Icons.svelte";

	export interface PaletteEntry {
		id: string;
		label: string;
		hint: string;
		group: string;
		run: () => void;
		snippet?: string;
	}

	interface CommandPaletteProps {
		open: boolean;
		entries: PaletteEntry[];
		onClose: () => void;
		searchDocumentText?: (query: string) => Promise<PaletteEntry[]>;
	}

	let { open, entries, onClose, searchDocumentText }: CommandPaletteProps = $props();

	let query = $state("");
	let activeIndex = $state(0);
	let documentResults = $state<PaletteEntry[]>([]);
	let searching = $state(false);
	let previewOpen = $state(true);
	let searchSequence = 0;
	let inputRef: HTMLInputElement | null = $state(null);
	let dialogRef: HTMLDivElement | null = $state(null);
	let resultsRef: HTMLDivElement | null = $state(null);
	let optionRefs: (HTMLButtonElement | null)[] = $state([]);

	const DOCUMENT_TEXT_QUERY_MIN = 3;
	const MAX_DOCUMENT_TEXT_RESULTS = 30;
	const DOCUMENT_SEARCH_DEBOUNCE_MS = 200;

	function filterPaletteEntries(entries: PaletteEntry[], query: string): PaletteEntry[] {
		const trimmed = query.trim().toLowerCase();
		if (!trimmed) return entries;
		return entries.filter((entry) =>
			entry.label.toLowerCase().includes(trimmed) || entry.hint.toLowerCase().includes(trimmed)
		);
	}

	function paletteFilterTokens(query: string): { kind: string; label: string }[] {
		const tokens: { kind: string; label: string }[] = [];
		const regex = /(tag|collection|has):(\S+)/gi;
		let match;
		while ((match = regex.exec(query)) !== null) {
			tokens.push({ kind: match[1], label: `${match[1]}:${match[2]}` });
		}
		return tokens;
	}

	const actionResults = $derived.by(() => filterPaletteEntries(entries, query));
	const filterTokens = $derived.by(() => paletteFilterTokens(query));
	const results = $derived.by(() => [...actionResults, ...documentResults]);
	const activeEntry = $derived.by(() => results[activeIndex] ?? null);

	function handleKeyDown(event: KeyboardEvent) {
		if (event.key === "ArrowDown" && results.length > 0) {
			event.preventDefault();
			activeIndex = (activeIndex + 1) % results.length;
		} else if (event.key === "ArrowUp" && results.length > 0) {
			event.preventDefault();
			activeIndex = (activeIndex - 1 + results.length) % results.length;
		} else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "p") {
			event.preventDefault();
			previewOpen = !previewOpen;
		} else if (event.key === "Enter") {
			const selected = results[activeIndex];
			if (selected) {
				event.preventDefault();
				selected.run();
				onClose();
			}
		}
	}

	function runSearch() {
		const trimmed = query.trim();
		if (!searchDocumentText || trimmed.length < DOCUMENT_TEXT_QUERY_MIN) {
			documentResults = [];
			searching = false;
			return;
		}
		const sequence = ++searchSequence;
		searching = true;
		const timer = setTimeout(async () => {
			try {
				const hits = await searchDocumentText(trimmed);
				if (searchSequence !== sequence) return;
				documentResults = hits.slice(0, MAX_DOCUMENT_TEXT_RESULTS);
				activeIndex = 0;
			} catch {
				if (searchSequence !== sequence) return;
				documentResults = [];
			} finally {
				if (searchSequence === sequence) searching = false;
			}
		}, DOCUMENT_SEARCH_DEBOUNCE_MS);
		return () => clearTimeout(timer);
	}

	$effect(() => {
		if (!open) return;
		const container = dialogRef;
		const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		const keepFocusInside = (event: KeyboardEvent) => {
			if (event.key !== "Tab") return;
			event.preventDefault();
			inputRef?.focus();
		};
		document.addEventListener("keydown", keepFocusInside, true);
		return () => {
			document.removeEventListener("keydown", keepFocusInside, true);
			if (container?.contains(document.activeElement) && previous?.isConnected) previous.focus();
		};
	});

	$effect(() => {
		if (!open) return;
		searchSequence++;
		query = "";
		activeIndex = 0;
		documentResults = [];
		searching = false;
		inputRef?.focus();
	});

	$effect(() => {
		if (!open || activeIndex < results.length) return;
		activeIndex = Math.max(0, results.length - 1);
	});

	$effect(() => {
		if (!open) return;
		const trimmed = query.trim();
		if (trimmed.length >= DOCUMENT_TEXT_QUERY_MIN) {
			runSearch();
		} else {
			documentResults = [];
			searching = false;
		}
	});

	$effect(() => {
		if (!open) return;
		const list = resultsRef;
		const active = results[activeIndex];
		const option = active ? optionRefs[activeIndex] : null;
		if (!list || !option) return;
		const listRect = list.getBoundingClientRect();
		const optionRect = option.getBoundingClientRect();
		if (optionRect.top < listRect.top) list.scrollTop -= listRect.top - optionRect.top;
		else if (optionRect.bottom > listRect.bottom) list.scrollTop += optionRect.bottom - listRect.bottom;
	});
</script>

{#if open}
<div
	class="palette-backdrop"
	role="presentation"
	onmousedown={(event) => {
		if (event.target === event.currentTarget) onClose();
	}}
>
	<div
		bind:this={dialogRef}
		class={`palette-dialog ${previewOpen ? "has-preview" : ""}`}
		role="dialog"
		aria-modal="true"
		aria-label="Search documents or run a command"
		tabindex="-1"
		onkeydown={(event) => {
			if (event.key === "Escape") {
				event.preventDefault();
				onClose();
			}
		}}
	>
		<div class="palette-input-row">
			<Icon name="search" size={17} />
			<input
				bind:this={inputRef}
				type="text"
				role="combobox"
				aria-label="Search documents or run a command"
				aria-controls="palette-results"
				aria-expanded="true"
				aria-activedescendant={results[activeIndex] ? `palette-${results[activeIndex].id}` : undefined}
				placeholder='Search, or try tag:work collection:school has:pdf "exact phrase"'
				value={query}
				oninput={(event) => {
					query = (event.target as HTMLInputElement).value;
					activeIndex = 0;
					documentResults = [];
				}}
				onkeydown={handleKeyDown}
				spellcheck="false"
				autocomplete="off"
			/>
			<button
				type="button"
				class={`palette-preview-toggle ${previewOpen ? "is-active" : ""}`}
				aria-label={previewOpen ? "Hide result preview" : "Show result preview"}
				aria-pressed={previewOpen}
				tabindex="-1"
				onmousedown={(event) => event.preventDefault()}
				onclick={() => (previewOpen = !previewOpen)}
			>
				<Icon name="eye" size={15} />
			</button>
			<kbd>Esc</kbd>
		</div>

		{#if filterTokens.length > 0}
			<div class="palette-filter-row" aria-label="Parsed search filters">
				<span class="palette-filter-label">Filters</span>
				{#each filterTokens as token, index (`${token.kind}-${token.label}-${index}`)}
					<span class={`palette-filter-token is-${token.kind}`}>
						{token.label}
					</span>
				{/each}
			</div>
		{/if}

		{#if searching && results.length > 0}
			<div class="palette-search-status" role="status">Searching document text…</div>
		{/if}

		<div class="palette-body">
			<div bind:this={resultsRef} class="palette-results" id="palette-results" role="listbox">
				{#if results.length === 0}
					<p class="palette-empty" role="status">
						{searching ? "Searching document text…" : "No matching documents or commands. Try a title, an action, or a longer search."}
					</p>
				{:else}
					{#each results as entry, index}
						<div class="palette-result-group">
							{#if index === 0 || entry.group !== results[index - 1].group}
								<div class="palette-group" role="presentation">{entry.group}</div>
							{/if}
							<button
								bind:this={optionRefs[index]}
								id={`palette-${entry.id}`}
								type="button"
								role="option"
								aria-selected={index === activeIndex}
								class={`palette-entry ${index === activeIndex ? "is-active" : ""}`}
								tabindex="-1"
								onmouseenter={() => (activeIndex = index)}
								onmousedown={(event) => event.preventDefault()}
								onclick={() => {
									entry.run();
									onClose();
								}}
							>
								<span class="palette-entry-copy">
									<span class="palette-label">{entry.label}</span>
									<span class="palette-hint">{entry.hint}</span>
								</span>
								<Icon name="arrow-right" size={15} class="palette-entry-arrow" />
							</button>
						</div>
					{/each}
				{/if}
			</div>

			{#if previewOpen}
				<aside class="palette-preview" role="region" aria-label="Result preview" aria-live="polite">
					<div class="palette-preview-heading">
						<Icon name="eye" size={14} />
						<span>Preview</span>
					</div>
					{#if activeEntry}
						<div class="palette-preview-title">{activeEntry.label}</div>
						<div class="palette-preview-meta">{activeEntry.group} · {activeEntry.hint}</div>
						{#if activeEntry.snippet}
							<p class="palette-preview-snippet">{activeEntry.snippet}</p>
						{:else}
							<p class="palette-preview-empty-copy">
								No text excerpt is available for this result. It stays local and opens on Enter.
							</p>
						{/if}
						<div class="palette-preview-action">
							<kbd>Enter</kbd> use this result
						</div>
					{:else}
						<p class="palette-preview-empty-copy">Select a result to see its local preview.</p>
					{/if}
				</aside>
			{/if}
		</div>

		<div class="palette-footer">
			<span><kbd>↑</kbd> <kbd>↓</kbd> move</span>
			<span><kbd>Enter</kbd> run</span>
			<span><kbd>Ctrl</kbd> <kbd>P</kbd> preview</span>
			<span>{DOCUMENT_TEXT_QUERY_MIN}+ characters searches document text</span>
		</div>
	</div>
</div>

{/if}

<style>
	.palette-backdrop {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.4);
		z-index: 1000;
		display: flex;
		align-items: flex-start;
		justify-content: center;
		padding-top: 10vh;
		animation: fadeIn 0.1s ease;
	}
	.palette-dialog {
		background: var(--bg-panel);
		border: 1px solid var(--border);
		border-radius: 10px;
		box-shadow: 0 24px 48px rgba(0, 0, 0, 0.4);
		width: min(720px, 90vw);
		max-height: 70vh;
		display: flex;
		flex-direction: column;
		overflow: hidden;
		animation: slideDown 0.15s ease;
	}
	.palette-dialog.has-preview {
		width: min(960px, 95vw);
	}
	.palette-input-row {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 14px 16px;
		border-bottom: 1px solid var(--border);
		background: var(--bg-elevated);
	}
	.palette-input-row input {
		flex: 1;
		background: var(--bg-input);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: 6px;
		padding: 10px 12px;
		font-size: 15px;
		outline: none;
	}
	.palette-input-row input:focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px var(--accent-soft);
	}
	.palette-preview-toggle {
		background: var(--bg-button);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: 6px;
		padding: 6px 10px;
		cursor: pointer;
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.palette-preview-toggle:hover {
		background: var(--hover);
	}
	.palette-preview-toggle.is-active {
		background: var(--accent-soft);
		border-color: var(--accent);
		color: var(--accent);
	}
	.palette-input-row kbd {
		background: var(--bg-button);
		border: 1px solid var(--border);
		border-radius: 4px;
		padding: 2px 6px;
		font-size: 11px;
		color: var(--text-muted);
	}
	.palette-filter-row {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 8px 16px;
		border-bottom: 1px solid var(--border);
		background: var(--bg-elevated);
		flex-wrap: wrap;
	}
	.palette-filter-label {
		font-size: 11px;
		font-weight: 600;
		color: var(--text-muted);
		text-transform: uppercase;
	}
	.palette-filter-token {
		background: var(--accent-soft);
		color: var(--accent);
		border-radius: 4px;
		padding: 2px 8px;
		font-size: 11px;
	}
	.palette-search-status {
		padding: 8px 16px;
		color: var(--text-muted);
		font-size: 12px;
		border-bottom: 1px solid var(--border);
	}
	.palette-body {
		display: flex;
		flex: 1;
		overflow: hidden;
		min-height: 0;
	}
	.palette-results {
		flex: 1;
		overflow-y: auto;
		padding: 8px;
		min-width: 0;
	}
	.palette-results::-webkit-scrollbar {
		width: 6px;
	}
	.palette-results::-webkit-scrollbar-thumb {
		background: var(--border);
		border-radius: 3px;
	}
	.palette-group {
		padding: 8px 12px 4px;
		font-size: 11px;
		font-weight: 600;
		color: var(--text-muted);
		text-transform: uppercase;
		letter-spacing: 0.5px;
	}
	.palette-entry {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		background: transparent;
		border: none;
		color: var(--text);
		padding: 8px 12px;
		border-radius: 6px;
		cursor: pointer;
		font-size: 13px;
		width: 100%;
		text-align: left;
	}
	.palette-entry:hover,
	.palette-entry.is-active {
		background: var(--hover);
	}
	.palette-entry-copy {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.palette-label {
		font-weight: 500;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.palette-hint {
		font-size: 11px;
		color: var(--text-muted);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.palette-entry-arrow {
		color: var(--text-muted);
		flex-shrink: 0;
	}
	.palette-preview {
		width: 300px;
		border-left: 1px solid var(--border);
		background: var(--bg-elevated);
		padding: 16px;
		overflow-y: auto;
		display: flex;
		flex-direction: column;
		gap: 12px;
	}
	.palette-preview-heading {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 12px;
		font-weight: 600;
		color: var(--text-muted);
		text-transform: uppercase;
		letter-spacing: 0.5px;
	}
	.palette-preview-title {
		font-weight: 600;
		font-size: 14px;
	}
	.palette-preview-meta {
		font-size: 12px;
		color: var(--text-muted);
	}
	.palette-preview-snippet {
		font-size: 13px;
		line-height: 1.5;
		color: var(--text);
	}
	.palette-preview-empty-copy {
		font-size: 13px;
		color: var(--text-muted);
		line-height: 1.5;
	}
	.palette-preview-action {
		margin-top: auto;
		padding-top: 12px;
		border-top: 1px solid var(--border);
		font-size: 11px;
		color: var(--text-muted);
	}
	.palette-preview-action kbd {
		background: var(--bg-button);
		border: 1px solid var(--border);
		border-radius: 3px;
		padding: 1px 5px;
		margin-right: 6px;
	}
	.palette-footer {
		display: flex;
		align-items: center;
		gap: 16px;
		padding: 10px 16px;
		border-top: 1px solid var(--border);
		background: var(--bg-elevated);
		font-size: 11px;
		color: var(--text-muted);
		flex-wrap: wrap;
	}
	.palette-footer kbd {
		background: var(--bg-button);
		border: 1px solid var(--border);
		border-radius: 3px;
		padding: 1px 5px;
		margin: 0 2px;
	}
	.palette-empty {
		padding: 24px;
		text-align: center;
		color: var(--text-muted);
	}
	@keyframes fadeIn {
		from { opacity: 0; }
		to { opacity: 1; }
	}
	@keyframes slideDown {
		from { opacity: 0; transform: translateY(-10px); }
		to { opacity: 1; transform: translateY(0); }
	}
</style>