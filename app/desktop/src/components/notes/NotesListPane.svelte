<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import MenuSelect, { type MenuSelectOption } from "../shared/MenuSelect.svelte";
	import SearchSnippet from "../shared/SearchSnippet.svelte";
	import { formatEditedWhen, formatWhen } from "../../lib/format";
	import type { NoteSummary } from "../../lib/api";

	/** Sort order for the notes list (mirrors the NotesView state). */
	export type NotesSort = "newest" | "oldest" | "title";

	interface NotesListPaneProps {
		/** Filtered + sorted notes to display. */
		notes: NoteSummary[];
		/** Total note count (before filtering) for the empty state. */
		totalCount: number;
		selectedId: string | null;
		search: string;
		sort: NotesSort;
		selectedCollection: string;
		collectionNames: string[];
		collectionCount: number;
		allCollections: string;
		displayCollection: (name: string) => string;
		bodyHits: Record<string, string>;
		onSelect: (id: string) => void;
		onCreate: () => void;
		onHideList: () => void;
		onOpenNewTab: (note: NoteSummary) => void;
		onOpenDocumentSplit?: (documentId: string) => void;
		/** Open this note beside the current surface (split view). */
		onOpenNoteSplit?: (note: NoteSummary) => void;
		onProperties: (id: string) => void;
		onVersions: (id: string) => void;
		onExport: (id: string) => void;
		onTrash: (note: NoteSummary) => void;
	}

	let {
		notes,
		totalCount,
		selectedId,
		search = $bindable(""),
		sort = $bindable<NotesSort>("newest"),
		allCollections,
		selectedCollection = $bindable(allCollections),
		collectionNames,
		collectionCount,
		displayCollection,
		bodyHits,
		onSelect,
		onCreate,
		onHideList,
		onOpenNewTab,
		onOpenDocumentSplit,
		onOpenNoteSplit,
		onProperties,
		onVersions,
		onExport,
		onTrash,
	}: NotesListPaneProps = $props();

let rowMenuId = $state<string | null>(null);

// Floating advanced filters (pane-local popover anchored to the header
// filter button): tag chips (all selected must match) + updated-date
// range, applied on top of the collection+search filtering from
// NotesView. Closes on outside click / Escape.
let filterPanelOpen = $state(false);
let filterWrapEl: HTMLDivElement | undefined = $state();
let filterPanelPos = $state<{ x: number; y: number; width: number } | null>(null);
$effect(() => {
	if (!filterPanelOpen) return;
	const onPointerDown = (e: PointerEvent) => {
		const target = e.target as Element;
		if (
			filterWrapEl &&
			!filterWrapEl.contains(e.target as Node) &&
			!target.closest(".notes-filter-panel")
		)
			filterPanelOpen = false;
	};
	const onKeyDown = (e: KeyboardEvent) => {
		if (e.key === "Escape") filterPanelOpen = false;
	};
	window.addEventListener("pointerdown", onPointerDown, true);
	window.addEventListener("keydown", onKeyDown, true);
	return () => {
		window.removeEventListener("pointerdown", onPointerDown, true);
		window.removeEventListener("keydown", onKeyDown, true);
	};
});
function toggleFilterPanel(event: MouseEvent) {
	filterPanelOpen = !filterPanelOpen;
	if (!filterPanelOpen) {
		filterPanelPos = null;
		return;
	}
	const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
	const paneEl = filterWrapEl?.closest<HTMLElement>(".notes-list-pane");
	const paneRect = paneEl?.getBoundingClientRect();
	const edgeGap = 10;
	const minWidth = Math.min(280, window.innerWidth - edgeGap * 2);
	const panelW = paneRect
		? Math.max(minWidth, Math.min(paneRect.width - edgeGap * 2, window.innerWidth - edgeGap * 2))
		: Math.min(320, window.innerWidth - edgeGap * 2);
	const paneLeft = paneRect?.left ?? rect.left;
	// The portalled panel is sized by CSS; estimate height for flip clamping.
	const panelH = 320;
	filterPanelPos = {
		x: Math.max(
			edgeGap,
			Math.min(paneLeft + edgeGap, window.innerWidth - panelW - edgeGap),
		),
		width: panelW,
		y:
			rect.bottom + 8 + panelH > window.innerHeight
				? Math.max(12, rect.top - panelH - 8)
				: rect.bottom + 8,
	};
}
let filterFrom = $state("");
let filterTo = $state("");
let filterTags = $state<Set<string>>(new Set());
const availableTags = $derived([...new Set(notes.flatMap((n) => n.tags))].sort());
const filtersActive = $derived(filterTags.size > 0 || !!filterFrom || !!filterTo);
const paneNotes = $derived(
	notes.filter((n) => {
		if (filterTags.size > 0 && ![...filterTags].every((t) => n.tags.includes(t))) return false;
		if (filterFrom && n.updated_at < new Date(`${filterFrom}T00:00:00`).getTime() / 1000) return false;
		if (filterTo && n.updated_at > new Date(`${filterTo}T23:59:59`).getTime() / 1000) return false;
		return true;
	}),
);
function toggleFilterTag(tag: string) {
	const next = new Set(filterTags);
	if (next.has(tag)) next.delete(tag);
	else next.add(tag);
	filterTags = next;
}
function clearFilters() {
	filterTags = new Set();
	filterFrom = "";
	filterTo = "";
	selectedCollection = allCollections;
}
let rowMenuPos = $state<{ x: number; y: number } | null>(null);

// Row menus portal to <body>: fixed positioning alone still loses
// to any transformed/clipping ancestor (the list's own scrollport
// clipped the menu's lower half).
function portal(node: HTMLElement) {
	document.body.appendChild(node);
	return {
		destroy() {
			node.remove();
		},
	};
}

function toggleRowMenu(id: string, event: MouseEvent) {
	if (rowMenuId === id) {
		rowMenuId = null;
		rowMenuPos = null;
		return;
	}
	const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
	const menuW = 210;
	const menuH = 240;
	rowMenuPos = {
		x: Math.max(8, Math.min(rect.right - menuW, window.innerWidth - menuW - 8)),
		y:
			rect.bottom + menuH > window.innerHeight
				? Math.max(8, rect.top - menuH)
				: rect.bottom + 2,
	};
	rowMenuId = id;
}

	let collectionMenuOpen = $state(false);

const SORT_OPTIONS: MenuSelectOption<string>[] = [
	{ value: "newest", label: "Newest first" },
	{ value: "oldest", label: "Oldest first" },
	{ value: "title", label: "Name A–Z" },
];

$effect(() => {
	if (!rowMenuId) return;
	const onPointerDown = (event: PointerEvent) => {
		// The menu itself portals to <body>, outside the wrap: clicks on
		// it must not count as outside presses (they would unmount the
		// menu before its click handlers run).
		if (!((event.target as Element).closest(".notes-row-menu-wrap, .notes-row-menu"))) {
			rowMenuId = null;
		}
	};
	const onKeyDown = (event: KeyboardEvent) => {
		if (event.key === "Escape") {
			rowMenuId = null;
			rowMenuPos = null;
		}
	};
	const onScroll = () => {
		rowMenuId = null;
		rowMenuPos = null;
	};
	window.addEventListener("pointerdown", onPointerDown, true);
	window.addEventListener("keydown", onKeyDown, true);
	window.addEventListener("scroll", onScroll, true);
	return () => {
		window.removeEventListener("pointerdown", onPointerDown, true);
		window.removeEventListener("keydown", onKeyDown, true);
		window.removeEventListener("scroll", onScroll, true);
	};
});

$effect(() => {
	if (!collectionMenuOpen) return;
	const onPointerDown = (event: PointerEvent) => {
		if (!((event.target as Element).closest(".notes-collection-wrap"))) {
			collectionMenuOpen = false;
		}
	};
	window.addEventListener("pointerdown", onPointerDown, true);
	return () => window.removeEventListener("pointerdown", onPointerDown, true);
});
</script>

{#snippet sortIcon()}
<Icon name="sort" size={16} />
{/snippet}



<aside class="notes-list-pane" aria-label="Notes">
	<div class="notes-list-header">
		<div class="notes-menu-wrap notes-collection-wrap">
			<button
				type="button"
				class="notes-collection-toggle"
				onclick={() => (collectionMenuOpen = !collectionMenuOpen)}
				aria-label={`Collection: ${displayCollection(selectedCollection)}`}
				aria-expanded={collectionMenuOpen}
				aria-haspopup="menu"
			>
				<span class="notes-collection-name">
					{displayCollection(selectedCollection)}
					<span class="notes-collection-count">({collectionCount})</span>
				</span>
				<Icon name="chevron-down" size={12} />
			</button>
			{#if collectionMenuOpen}
				<div class="notes-menu notes-collection-menu" role="menu" aria-label="Collections">
					{#each [allCollections, ...collectionNames] as name (name)}
						<button
							type="button"
							role="menuitemradio"
							aria-checked={selectedCollection === name}
							onclick={() => {
								selectedCollection = name;
								collectionMenuOpen = false;
							}}
						>
							<span class="notes-menu-check" aria-hidden="true">
								{#if selectedCollection === name}
									<Icon name="check" size={12} />
								{/if}
							</span>
							{displayCollection(name)}
						</button>
					{/each}
				</div>
			{/if}
		</div>
		<div class="notes-header-actions">
			<TooltipButton
				class="notes-icon-button notes-new-note-button"
				onclick={() => onCreate()}
				aria-label="Create a new note"
				label="New note"
			>
				<Icon name="plus" size={17} />
			</TooltipButton>
			<MenuSelect
				value={sort}
				options={SORT_OPTIONS}
				onChange={(v) => (sort = v as typeof sort)}
				label="Sort notes"
				buttonClass="notes-header-ghost-button"
				hideChevron
				align="right"
				renderValue={sortIcon}
			/>
			<div class="notes-filter-wrap" bind:this={filterWrapEl}>
				<TooltipButton
					class={`notes-header-ghost-button ${filterPanelOpen || filtersActive ? "is-active" : ""}`}
					onclick={(event) => toggleFilterPanel(event)}
					aria-label="Filter notes"
					aria-expanded={filterPanelOpen}
					label="Filter notes"
				>
					<Icon name="filter" size={16} />
				</TooltipButton>
				{#if filterPanelOpen && filterPanelPos}
					<div
						use:portal
						class="notes-filter-panel"
						style={`left: ${filterPanelPos.x}px; top: ${filterPanelPos.y}px; width: ${filterPanelPos.width}px`}
					>
						<div class="notes-filter-head">
							<span>Advanced filters</span>
							<button
								type="button"
								class="notes-filter-clear"
								disabled={!filtersActive && selectedCollection === allCollections}
								onclick={clearFilters}
							>
								Clear all
							</button>
						</div>
						<span class="notes-filter-label">Collection</span>
						<MenuSelect
							value={selectedCollection}
							options={[
								{ value: allCollections, label: displayCollection(allCollections) },
								...collectionNames.map((name) => ({ value: name, label: name })),
							]}
							onChange={(v) => (selectedCollection = v)}
							label="Collection (notes)"
						/>
						<div class="notes-filter-dates">
							<label>
								From
								<input type="date" bind:value={filterFrom} aria-label="Updated from date" />
							</label>
							<label>
								To
								<input type="date" bind:value={filterTo} aria-label="Updated to date" />
							</label>
						</div>
						<span class="notes-filter-label">Tags</span>
						<div class="notes-filter-tags">
							{#if availableTags.length === 0}
								<span class="notes-filter-empty">No tags in these notes yet.</span>
							{:else}
								{#each availableTags as tag (tag)}
									<button
										type="button"
										class={`notes-filter-chip ${filterTags.has(tag) ? "is-on" : ""}`}
										aria-pressed={filterTags.has(tag)}
										onclick={() => toggleFilterTag(tag)}
									>
										{tag}
									</button>
								{/each}
							{/if}
						</div>
					</div>
				{/if}
			</div>
			<TooltipButton
				class="notes-icon-button notes-flush-icon"
				onclick={() => onHideList()}
				aria-label="Hide note list"
				label="Hide note list"
				shortcut="Ctrl+Shift+L"
				tooltipAlign="end"
			>
				<Icon name="panel-hide" size={16} />
			</TooltipButton>
		</div>
	</div>
	<label class="notes-search">
		<Icon name="search" size={14} />
		<input
			type="search"
			placeholder="Search notes"
			aria-label="Search notes"
			bind:value={search}
		/>
	</label>
	<div class="notes-list">
		{#if paneNotes.length === 0}
			<p class="notes-empty">
				{totalCount === 0
					? "No notes yet. Use + to create one."
					: search.trim()
						? "No notes match your search."
						: filtersActive
							? "No notes match your filters."
							: `No notes in "${displayCollection(selectedCollection)}".`}
			</p>
		{:else}
			{#each paneNotes as note (note.id)}
				<div class={`notes-row-wrap ${note.id === selectedId ? "is-active" : ""}`}>
					<button
						type="button"
						class={`notes-row ${note.id === selectedId ? "is-active" : ""}`}
						onclick={() => onSelect(note.id)}
					>
						<span class="notes-row-copy">
							<span class="notes-row-title">{note.title}</span>
							{#if bodyHits[note.id] && !note.title.toLowerCase().includes(search.trim().toLowerCase())}
								<span class="notes-row-preview"><SearchSnippet text={bodyHits[note.id]} /></span>
							{:else if note.preview}
								<span class="notes-row-preview">{note.preview}</span>
							{/if}
							<span class="notes-row-meta" title={formatWhen(note.updated_at)}>
								<span class="notes-row-time">{formatEditedWhen(note.updated_at)}</span>
								{#if note.tags.length > 0}
									<span class="notes-row-tags">
										{#each note.tags.slice(0, 2) as tag (tag)}
											<span class="notes-row-tag">{tag}</span>
										{/each}
										{#if note.tags.length > 2}
											<span class="notes-row-tag">+{note.tags.length - 2}</span>
										{/if}
									</span>
								{/if}
							</span>
						</span>
					</button>
					<div class="notes-row-menu-wrap">
						<TooltipButton
							class="notes-row-menu-button"
							onclick={(event) => toggleRowMenu(note.id, event)}
							aria-label={`Actions for ${note.title}`}
							aria-expanded={rowMenuId === note.id}
							aria-haspopup="menu"
							label="Note actions"
						>
							<Icon name="more-horizontal" size={16} />
						</TooltipButton>
						{#if rowMenuId === note.id && rowMenuPos}
							<div
								use:portal
								class="notes-menu notes-row-menu notes-row-menu-fixed"
								role="menu"
								aria-label="Note actions"
								style={`left: ${rowMenuPos.x}px; top: ${rowMenuPos.y}px`}
							>
								<button
									type="button"
									role="menuitem"
									onclick={() => {
										rowMenuId = null;
										onSelect(note.id);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="open" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Open note</span></span>
								</button>
								<button
									type="button"
									role="menuitem"
									onclick={() => {
										rowMenuId = null;
										onOpenNewTab(note);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="plus" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Open in new tab</span></span>
								</button>
								{#if onOpenNoteSplit}
									<button
										type="button"
										role="menuitem"
										onclick={() => {
											rowMenuId = null;
											onOpenNoteSplit?.(note);
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="grid" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Open in split view</span></span>
									</button>
								{/if}
								{#if note.document_id && onOpenDocumentSplit}
									<button
										type="button"
										role="menuitem"
										onclick={() => {
											rowMenuId = null;
											onOpenDocumentSplit?.(note.document_id as string);
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="grid" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Open in split view</span></span>
									</button>
								{/if}
								<button
									type="button"
									role="menuitem"
									onclick={() => {
										rowMenuId = null;
										void onProperties(note.id);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="eye" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Properties</span></span>
								</button>
								<button
									type="button"
									role="menuitem"
									onclick={() => {
										rowMenuId = null;
										void onVersions(note.id);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="restore" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Version history</span></span>
								</button>
								<button
									type="button"
									role="menuitem"
									onclick={() => {
										rowMenuId = null;
										void onExport(note.id);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="open" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Export…</span></span>
								</button>
								<div class="notes-menu-divider"></div>
								<button
									type="button"
									role="menuitem"
									class="is-danger"
									onclick={() => {
										rowMenuId = null;
										onTrash(note);
									}}
								>
									<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
									<span class="notes-menu-action-copy"><span>Move to trash</span></span>
								</button>
							</div>
						{/if}
					</div>
				</div>
			{/each}
		{/if}
	</div>
</aside>
