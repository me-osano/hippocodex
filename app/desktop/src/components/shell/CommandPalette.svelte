<script lang="ts">
	import { onMount, onDestroy } from "svelte";
	import Icon from "../shared/Icons.svelte";
	import SearchSnippet from "../shared/SearchSnippet.svelte";

	export interface PaletteEntry {
		id: string;
		label: string;
		hint: string;
		group: string;
		run: () => void;
		snippet?: string;
		/** Empty-query recency entry (bucketed by group: Today/Yesterday/…). */
		recent?: boolean;
		scopeKind?: "note" | "document";
		/** Number of matching hits grouped into this entry (badge). */
		hits?: number;
		/** Match source for the badge: "Body" | "Title". */
		hitSource?: string;
		/** Full-content preview source (plain text; see loadPreviewText). */
		previewKind?: "note" | "document";
		previewId?: string;
		previewPage?: number | null;
	}

	interface CommandPaletteProps {
		open: boolean;
		entries: PaletteEntry[];
		onClose: () => void;
		searchDocumentText?: (query: string) => Promise<PaletteEntry[]>;
		/** Fetch plain-text content for the active result's preview. */
		loadPreviewText?: (entry: PaletteEntry) => Promise<string | null>;
	}

	let { open, entries, onClose, searchDocumentText, loadPreviewText }: CommandPaletteProps = $props();
	const mod =
		typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "")
			? "⌘"
			: "Ctrl";

	let query = $state("");
	const RECENT_SEARCHES_KEY = "hippocodex.palette-recent-searches.v1";
	let recentSearches = $state<string[]>(
		(() => {
			try {
				const raw = window.localStorage.getItem(RECENT_SEARCHES_KEY);
				const parsed: unknown = raw ? JSON.parse(raw) : [];
				return Array.isArray(parsed)
					? parsed.filter((x): x is string => typeof x === "string").slice(0, 6)
					: [];
			} catch {
				return [];
			}
		})(),
	);
	function recordRecentSearch() {
		const term = query.trim();
		if (!term) return;
		recentSearches = [term, ...recentSearches.filter((t) => t !== term)].slice(0, 6);
		try {
			window.localStorage.setItem(RECENT_SEARCHES_KEY, JSON.stringify(recentSearches));
		} catch {
			/* storage may be unavailable */
		}
	}
	function removeRecentSearch(term: string) {
		recentSearches = recentSearches.filter((t) => t !== term);
		try {
			window.localStorage.setItem(RECENT_SEARCHES_KEY, JSON.stringify(recentSearches));
		} catch {
			/* storage may be unavailable */
		}
	}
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

	type PaletteScope = "all" | "notes" | "documents" | "commands";
	const SCOPES: { id: PaletteScope; label: string }[] = [
		{ id: "all", label: "All" },
		{ id: "notes", label: "Notes" },
		{ id: "documents", label: "Documents" },
		{ id: "commands", label: "Commands" },
	];
	let scope = $state<PaletteScope>("all");
	function inScope(entry: PaletteEntry, sc: PaletteScope): boolean {
		if (sc === "all") return true;
		if (entry.scopeKind) {
			if (sc === "notes") return entry.scopeKind === "note";
			if (sc === "documents") return entry.scopeKind === "document";
			return false;
		}
		if (sc === "notes") return entry.group === "Notes";
		if (sc === "documents") return entry.group === "Documents";
		return entry.group === "Actions" || entry.group === "Navigate";
	}
	const actionResults = $derived.by(() => filterPaletteEntries(entries, query));
	const filterTokens = $derived.by(() => paletteFilterTokens(query));
	const unscopedResults = $derived.by(() => {
		const pool = [...actionResults, ...documentResults];
		// Empty query: recency entries first (Today/Yesterday/… groups),
		// then commands — matching the launcher's landing state.
		if (query.trim()) return pool;
		return [...pool.filter((e) => e.recent), ...pool.filter((e) => !e.recent)];
	});
	const scopeCounts = $derived.by(() =>
		Object.fromEntries(SCOPES.map((sc) => [sc.id, unscopedResults.filter((e) => inScope(e, sc.id)).length])),
	);
	const results = $derived.by(() => unscopedResults.filter((e) => inScope(e, scope)));
	const activeEntry = $derived.by(() => results[activeIndex] ?? null);

	// --- Full-content preview (plain text, highlighted matches) ---
	type PreviewSegment = { text: string; match: boolean; matchIdx?: number };
	let previewText = $state<string | null>(null);
	let previewLoading = $state(false);
	let previewMatchIndex = $state(0);
	let previewBodyRef: HTMLDivElement | null = $state(null);
	let previewSequence = 0;

	// Strip Markdown decoration to plain lines: no rich rendering
	// (tables/checklists/code stay text) — highlights carry the preview.
	function toPlainLines(text: string): string[] {
		return text.split("\n").map((line) => {
			let t = line.trim();
			t = t
				.replace(/^[-*+]\s+\[([ xX])\]\s+/, "")
				.replace(/^#{1,6}\s+/, "")
				.replace(/^>\s?/, "")
				.replace(/^[-*+]\s+/, "")
				.replace(/^\d+[.)]\s+/, "")
				.replace(/^\[([ xX])\]\s+/, "");
			if (t.includes("|")) t = t.replaceAll("|", " ").replace(/\s{2,}/g, " ").trim();
			if (/^[- ]+$/.test(t)) t = "";
			return t.replaceAll("**", "").replaceAll("~~", "").replaceAll("`", "");
		});
	}

	function segmentLine(line: string, terms: string[], startIdx: number) {
		if (!line) return { segments: [] as PreviewSegment[], nextIdx: startIdx };
		if (terms.length === 0) return { segments: [{ text: line, match: false }], nextIdx: startIdx };
		const lower = line.toLowerCase();
		const ranges: { s: number; e: number }[] = [];
		for (const term of terms) {
			let i = 0;
			while ((i = lower.indexOf(term, i)) !== -1) {
				ranges.push({ s: i, e: i + term.length });
				i += term.length;
			}
		}
		if (ranges.length === 0) return { segments: [{ text: line, match: false }], nextIdx: startIdx };
		ranges.sort((a, b) => a.s - b.s);
		const merged: { s: number; e: number }[] = [];
		for (const r of ranges) {
			const last = merged[merged.length - 1];
			if (last && r.s <= last.e) last.e = Math.max(last.e, r.e);
			else merged.push({ ...r });
		}
		const segments: PreviewSegment[] = [];
		let cursor = 0;
		let idx = startIdx;
		for (const r of merged) {
			if (r.s > cursor) segments.push({ text: line.slice(cursor, r.s), match: false });
			segments.push({ text: line.slice(r.s, r.e), match: true, matchIdx: idx++ });
			cursor = r.e;
		}
		if (cursor < line.length) segments.push({ text: line.slice(cursor), match: false });
		return { segments, nextIdx: idx };
	}

	const previewData = $derived.by(() => {
		if (!previewText) return null;
		const terms = [
			...new Set(
				query
					.replace(/(tag|collection|has):\S+/gi, " ")
					.toLowerCase()
					.split(/\s+/)
					.filter((t) => t.length >= 2),
			),
		];
		let idx = 0;
		const matchLineByIdx: number[] = [];
		const lines = toPlainLines(previewText).map((line, lineIdx) => {
			const r = segmentLine(line, terms, idx);
			for (let i = idx; i < r.nextIdx; i++) matchLineByIdx.push(lineIdx);
			idx = r.nextIdx;
			return r.segments;
		});
		return { lines, matchCount: idx, matchLineByIdx };
	});

	// Only ±20 lines around the active match are shown (with ellipsis
	// markers where content is clipped) — never the whole document.
	const PREVIEW_CONTEXT_LINES = 20;
	const previewWindow = $derived.by(() => {
		if (!previewData) return null;
		const center = previewData.matchLineByIdx[previewMatchIndex] ?? 0;
		const start = Math.max(0, center - PREVIEW_CONTEXT_LINES);
		const end = Math.min(previewData.lines.length, center + PREVIEW_CONTEXT_LINES + 1);
		return {
			lines: previewData.lines.slice(start, end),
			topEllipsis: start > 0,
			bottomEllipsis: end < previewData.lines.length,
		};
	});

	function cyclePreviewMatch(dir: 1 | -1) {
		const count = previewData?.matchCount ?? 0;
		if (count === 0) return;
		previewMatchIndex = (previewMatchIndex + dir + count) % count;
		requestAnimationFrame(() => {
			previewBodyRef
				?.querySelector(`mark[data-match-idx="${previewMatchIndex}"]`)
				?.scrollIntoView({ block: "center" });
		});
	}

	// Load plain-text content for the active result (sequence-guarded).
	$effect(() => {
		const entry = activeEntry;
		if (!open || !entry?.previewId || !loadPreviewText) {
			previewText = null;
			previewLoading = false;
			return;
		}
		const sequence = ++previewSequence;
		const entryId = entry.id;
		previewLoading = true;
		previewMatchIndex = 0;
		void loadPreviewText(entry).then((text) => {
			if (sequence !== previewSequence) return;
			previewText = text;
			previewLoading = false;
			requestAnimationFrame(() => {
				if (sequence !== previewSequence) return;
				previewBodyRef
					?.querySelector('mark[data-match-idx="0"]')
					?.scrollIntoView({ block: "center" });
				void entryId;
			});
		});
	});

	function handleKeyDown(event: KeyboardEvent) {
		if (event.key === "ArrowDown" && results.length > 0) {
			event.preventDefault();
			activeIndex = (activeIndex + 1) % results.length;
		} else if (event.key === "ArrowUp" && results.length > 0) {
			event.preventDefault();
			activeIndex = (activeIndex - 1 + results.length) % results.length;
		} else if (event.key === "Tab") {
			event.preventDefault();
			const idx = SCOPES.findIndex((sc) => sc.id === scope);
			scope = SCOPES[(idx + 1) % SCOPES.length].id;
			activeIndex = 0;
		} else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "p") {
			event.preventDefault();
			previewOpen = !previewOpen;
		} else if (event.key === "Enter") {
			const selected = results[activeIndex];
			if (selected) {
				event.preventDefault();
				recordRecentSearch();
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
		scope = "all";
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

		<div class="palette-scopes" role="tablist" aria-label="Result scope">
			{#each SCOPES as sc (sc.id)}
				<button
					type="button"
					role="tab"
					aria-selected={scope === sc.id}
					class={`palette-scope-tab ${scope === sc.id ? "is-active" : ""}`}
					onmousedown={(event) => event.preventDefault()}
					onclick={() => {
						scope = sc.id;
						activeIndex = 0;
					}}
				>
					{sc.label}
					<span class="palette-scope-count">{scopeCounts[sc.id] ?? 0}</span>
				</button>
			{/each}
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
				{#if !query.trim() && recentSearches.length > 0}
					<div class="palette-recent-head">
						<span class="palette-group" role="presentation">Recent searches</span>
						<button
							type="button"
							class="palette-recent-clear"
							onclick={() => {
								recentSearches = [];
								try {
									window.localStorage.removeItem(RECENT_SEARCHES_KEY);
								} catch {
									/* storage may be unavailable */
								}
							}}
						>
							Clear
						</button>
					</div>
					{#each recentSearches as term (term)}
						<div class="palette-entry palette-recent-row">
							<button
								type="button"
								class="palette-recent-apply"
								onclick={() => {
									query = term;
									activeIndex = 0;
									inputRef?.focus();
								}}
							>
								<Icon name="clock" size={14} />
								<span class="palette-label">{term}</span>
							</button>
							<button
								type="button"
								class="palette-recent-remove"
								aria-label={`Remove search ${term}`}
								onclick={() => removeRecentSearch(term)}
							>
								<Icon name="close" size={12} />
							</button>
						</div>
					{/each}
				{/if}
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
									recordRecentSearch();
									entry.run();
									onClose();
								}}
							>
								<span class="palette-entry-copy">
									<span class="palette-label">{entry.label}</span>
									<span class="palette-hint">{entry.hint}</span>
								</span>
								{#if entry.hits}
									<span class="palette-entry-badge">
										{entry.hitSource ?? "Body"}{entry.hits > 1 ? ` · ${entry.hits} hits` : ""}
									</span>
								{/if}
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
						{#if previewData && previewData.matchCount > 0}
							<span class="palette-match-nav">
								<span>{previewMatchIndex + 1} of {previewData.matchCount} matches</span>
								<button
									type="button"
									class="palette-match-btn"
									aria-label="Previous match"
									onclick={() => cyclePreviewMatch(-1)}
								>
									<Icon name="chevron-up" size={13} />
								</button>
								<button
									type="button"
									class="palette-match-btn"
									aria-label="Next match"
									onclick={() => cyclePreviewMatch(1)}
								>
									<Icon name="chevron-down" size={13} />
								</button>
							</span>
						{/if}
					</div>
					{#if activeEntry}
						<div class="palette-preview-title">{activeEntry.label}</div>
						<div class="palette-preview-meta">{activeEntry.group} · {activeEntry.hint}</div>
						{#if previewData && previewWindow}
							<div class="palette-preview-body" bind:this={previewBodyRef}>
								{#if previewWindow.topEllipsis}
									<p class="palette-preview-ellipsis">…</p>
								{/if}
								{#each previewWindow.lines as line, li (li)}
									<p>
										{#if line.length === 0}
											<br />
										{:else}
											{#each line as seg, si (si)}
												{#if seg.match}
													<mark
														data-match-idx={seg.matchIdx}
														class:is-active-match={seg.matchIdx === previewMatchIndex}
													>{seg.text}</mark>
												{:else}{seg.text}{/if}
											{/each}
										{/if}
									</p>
								{/each}
								{#if previewWindow.bottomEllipsis}
									<p class="palette-preview-ellipsis">…</p>
								{/if}
							</div>
						{:else if previewLoading}
							<p class="palette-preview-empty-copy">Loading preview…</p>
						{:else if activeEntry.snippet}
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
						<div class="palette-preview-empty">
							<span class="palette-preview-empty-icon"><Icon name="doc" size={17} /></span>
							<span class="palette-preview-empty-title">Preview</span>
							<span>Select a result to read it here without leaving the launcher.</span>
						</div>
					{/if}
				</aside>
			{/if}
		</div>

		<div class="palette-footer">
			<span><kbd>↑</kbd> <kbd>↓</kbd> move</span>
			<span><kbd>Enter</kbd> run</span>
			<span><kbd>Tab</kbd> scope</span>
			<span><kbd>{mod}</kbd> <kbd>P</kbd> preview</span>
			<span><kbd>Esc</kbd> close</span>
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

.palette-scopes {
  display: flex;
  gap: 4px;
  flex-shrink: 0;
  padding: 9px 12px 2px;
}

.palette-scope-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: var(--ink-faint);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
}

.palette-scope-tab:hover {
  color: var(--ink);
  background: color-mix(in srgb, var(--ink) 6%, transparent);
}

.palette-scope-tab.is-active {
  background: var(--accent-soft);
  color: var(--ink);
  font-weight: 650;
}

.palette-scope-count {
  font-size: 10px;
  font-weight: 600;
  color: var(--ink-faint);
  font-variant-numeric: tabular-nums;
}

.palette-scope-tab.is-active .palette-scope-count {
  color: var(--accent-strong);
}

.palette-entry-badge {
  flex: 0 0 auto;
  margin-left: auto;
  color: var(--ink-faint);
  font-size: 10.5px;
  font-weight: 600;
  white-space: nowrap;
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
  overflow: hidden;
  border-left: 1px solid var(--line);
  background: color-mix(in srgb, var(--ink) 2%, transparent);
}

.palette-preview-heading,
.palette-preview-title,
.palette-preview-meta {
  flex-shrink: 0;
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
  flex: 1;
  min-height: 0;
  overflow-y: auto;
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

.palette-match-nav {
	display: flex;
	align-items: center;
	gap: 2px;
	margin-left: auto;
	letter-spacing: 0;
	text-transform: none;
	font-size: 10.5px;
	font-weight: 500;
}

.palette-match-btn {
	display: inline-grid;
	place-items: center;
	width: 22px;
	height: 22px;
	padding: 0;
	border: 0;
	border-radius: 6px;
	background: transparent;
	color: var(--ink-faint);
	cursor: pointer;
}

.palette-match-btn:hover {
	background: var(--accent-soft);
	color: var(--ink);
}

.palette-preview-body {
	flex: 1;
	min-height: 0;
	overflow-y: auto;
	padding: 10px 11px;
	border: 1px solid var(--line);
	border-radius: 8px;
	background: var(--bg-elevated);
	color: var(--ink-soft);
	font-size: 11.5px;
	line-height: 1.55;
}

.palette-preview-body p {
	margin: 0 0 8px;
	overflow-wrap: anywhere;
}

.palette-preview-ellipsis {
	color: var(--ink-faint);
	text-align: center;
	letter-spacing: 0.2em;
}

.palette-preview-body p:last-child {
	margin-bottom: 0;
}

:global(.palette-preview-body mark) {
	border-radius: 3px;
	background: var(--accent-soft);
	color: var(--ink);
	font-weight: 700;
}

:global(.palette-preview-body mark.is-active-match) {
	background: var(--accent);
	color: var(--on-accent);
}

.palette-recent-head {
	display: flex;
	align-items: center;
	justify-content: space-between;
	padding-right: 4px;
}

.palette-recent-clear {
	border: 0;
	background: transparent;
	color: var(--ink-faint);
	font-size: 11px;
	cursor: pointer;
}

.palette-recent-clear:hover {
	color: var(--ink);
}

.palette-recent-row {
	display: flex;
	align-items: center;
	padding: 2px 4px;
}

.palette-recent-apply {
	display: flex;
	flex: 1;
	align-items: center;
	gap: 10px;
	min-width: 0;
	padding: 7px 8px;
	border: 0;
	border-radius: 8px;
	background: transparent;
	color: var(--ink);
	font: inherit;
	text-align: left;
	cursor: pointer;
}

.palette-recent-apply:hover {
	background: color-mix(in srgb, var(--ink) 5%, transparent);
}

.palette-recent-remove {
	display: grid;
	place-items: center;
	width: 24px;
	height: 24px;
	padding: 0;
	border: 0;
	border-radius: 6px;
	background: transparent;
	color: var(--ink-faint);
	cursor: pointer;
}

.palette-recent-remove:hover {
	background: color-mix(in srgb, var(--ink) 8%, transparent);
	color: var(--ink);
}

.palette-preview-empty {
	display: flex;
	flex: 1;
	flex-direction: column;
	align-items: center;
	justify-content: center;
	gap: 6px;
	min-height: 120px;
	margin: auto 0;
	color: var(--ink-faint);
	font-size: 11.5px;
	line-height: 1.5;
	text-align: center;
}

.palette-preview-empty-icon {
	display: grid;
	place-items: center;
	width: 38px;
	height: 38px;
	margin-bottom: 4px;
	border-radius: 11px;
	background: var(--accent-soft);
	color: var(--ink-faint);
}

.palette-preview-empty-title {
	color: var(--ink);
	font-size: 13px;
	font-weight: 650;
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