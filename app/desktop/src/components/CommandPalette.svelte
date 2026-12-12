<script lang="ts">
	import { onMount, onDestroy } from "svelte";
	import Icon from "./Icons.svelte";
	import SearchSnippet from "./SearchSnippet.svelte";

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
	const mod =
		typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "")
			? "⌘"
			: "Ctrl";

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
	const DOCUMENT_SEARCH_DEBOUNCE_MS = 150;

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
							<p class="palette-preview-snippet"><SearchSnippet text={activeEntry.snippet} /></p>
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
			<span><kbd>{mod}</kbd> <kbd>P</kbd> preview</span>
			<span>{DOCUMENT_TEXT_QUERY_MIN}+ characters searches document text</span>
		</div>
	</div>
</div>

{/if}

<style>
/* Offline command palette: bounded in-memory commands plus native text hits. */

.palette-backdrop {
  position: fixed;
  inset: 0;
  z-index: 1000;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: clamp(64px, 14vh, 150px) 16px 16px;
  background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
}

.palette-dialog {
  display: flex;
  flex-direction: column;
  width: min(640px, 100%);
  max-height: min(560px, 78vh);
  overflow: hidden;
  border: 1px solid var(--line-strong);
  border-radius: 14px;
  background: var(--bg-elevated);
  box-shadow: var(--shadow-float);
  animation: palette-in 120ms ease-out;
}

.palette-dialog.has-preview {
  width: min(1040px, 100%);
}

.palette-input-row {
  display: flex;
  flex-shrink: 0;
  align-items: center;
  gap: 10px;
  min-height: 52px;
  padding: 0 16px;
  border-bottom: 1px solid var(--line);
  color: var(--ink-faint);
}

.palette-input-row input {
  flex: 1;
  min-width: 0;
  border: 0;
  background: none;
  color: var(--ink);
  font: inherit;
  font-size: 14px;
  outline: none;
}

.palette-input-row input::placeholder {
  color: var(--ink-faint);
}

.palette-input-row kbd {
  flex-shrink: 0;
  height: 20px;
  min-width: 30px;
  font-size: 9.5px;
}

.palette-preview-toggle {
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 7px;
  background: none;
  color: var(--ink-faint);
  cursor: pointer;
}

.palette-preview-toggle:hover,
.palette-preview-toggle.is-active {
  border-color: var(--line);
  background: var(--accent-soft);
  color: var(--ink);
}

.palette-search-status {
  flex-shrink: 0;
  padding: 7px 15px;
  border-bottom: 1px solid var(--line);
  color: var(--ink-faint);
  font-size: 10.5px;
}

.palette-body {
  display: flex;
  flex: 1;
  min-height: 0;
}

.palette-results {
  flex: 1 1 50%;
  min-width: 0;
  min-height: 0;
  margin: 0;
  padding: 6px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.palette-preview {
  display: flex;
  flex: 1 1 50%;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  padding: 14px 16px;
  overflow-y: auto;
  border-left: 1px solid var(--line);
  background: color-mix(in srgb, var(--ink) 2%, transparent);
}

.palette-preview-heading {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--ink-faint);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.09em;
  text-transform: uppercase;
}

.palette-preview-title {
  color: var(--ink);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}

.palette-preview-meta {
  color: var(--ink-faint);
  font-size: 10.5px;
  line-height: 1.45;
}

.palette-preview-snippet {
  margin: 0;
  padding: 10px 11px;
  overflow-wrap: anywhere;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg-elevated);
  color: var(--ink-soft);
  font-size: 11.5px;
  line-height: 1.55;
}

:global(.palette-preview-snippet mark) {
  border-radius: 3px;
  background: var(--accent-soft);
  color: var(--ink);
  font-weight: 700;
}

.palette-preview-empty-copy {
  margin: 0;
  color: var(--ink-faint);
  font-size: 11px;
  line-height: 1.55;
}

.palette-preview-action {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: auto;
  padding-top: 10px;
  color: var(--ink-faint);
  font-size: 10px;
}

.palette-preview-action kbd {
  min-width: 34px;
  height: 18px;
  padding: 0 4px;
  font-size: 8.5px;
}

.palette-result-group {
  min-width: 0;
}

.palette-group {
  padding: 9px 9px 5px;
  color: var(--ink-faint);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.09em;
  text-transform: uppercase;
}

.palette-entry {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  padding: 8px 9px;
  border: 0;
  border-radius: 8px;
  background: none;
  color: var(--ink);
  text-align: left;
  cursor: pointer;
}

.palette-entry.is-active {
  background: var(--accent-soft);
}

.palette-entry-copy {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.palette-label {
  overflow: hidden;
  color: var(--ink);
  font-size: 12.5px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.palette-hint {
  overflow: hidden;
  color: var(--ink-faint);
  font-size: 10.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.palette-entry-arrow {
  flex-shrink: 0;
  color: var(--ink-faint);
  opacity: 0;
}

.palette-entry.is-active .palette-entry-arrow,
.palette-entry:hover .palette-entry-arrow {
  opacity: 1;
}

.palette-empty {
  margin: 12px;
  padding: 14px 8px;
  color: var(--ink-soft);
  font-size: 11.5px;
  line-height: 1.55;
  text-align: center;
}

.palette-footer {
  display: flex;
  flex-shrink: 0;
  flex-wrap: wrap;
  align-items: center;
  gap: 14px;
  padding: 8px 14px;
  border-top: 1px solid var(--line);
  background: color-mix(in srgb, var(--ink) 3%, transparent);
  color: var(--ink-faint);
  font-size: 10px;
}

.palette-footer span {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.palette-footer kbd {
  min-width: 18px;
  height: 18px;
  padding: 0 4px;
  font-size: 8.5px;
}

@keyframes palette-in {
  from {
    transform: translateY(-6px);
    opacity: 0;
  }
  to {
    transform: translateY(0);
    opacity: 1;
  }
}

@media (prefers-reduced-motion: reduce) {
  .palette-dialog {
    animation: none;
  }
}

@media (max-width: 720px) {
  .palette-preview,
  .palette-preview-toggle {
    display: none;
  }
}

@media (max-width: 560px) {
  .palette-backdrop {
    padding-top: 48px;
  }

  .palette-footer span:nth-child(3),
  .palette-footer span:last-child {
    display: none;
  }
}

.palette-filter-row {
  display: flex;
  flex-shrink: 0;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  padding: 7px 15px;
  border-bottom: 1px solid var(--line);
  background: color-mix(in srgb, var(--accent) 4%, transparent);
}

.palette-filter-label {
  margin-right: 2px;
  color: var(--ink-faint);
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.palette-filter-token {
  padding: 2px 6px;
  border: 1px solid color-mix(in srgb, var(--accent) 24%, var(--line));
  border-radius: 5px;
  background: var(--accent-soft);
  color: var(--ink);
  font-size: 10px;
  line-height: 1.4;
}

.palette-filter-token.is-or {
  border-color: var(--line-strong);
  background: transparent;
  color: var(--ink-faint);
  font-weight: 700;
}
</style>