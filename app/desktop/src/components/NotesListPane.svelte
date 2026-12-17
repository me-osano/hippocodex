<script lang="ts">
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import MenuSelect, { type MenuSelectOption } from "./MenuSelect.svelte";
	import SearchSnippet from "./SearchSnippet.svelte";
	import { formatWhen } from "../lib/format";
	import type { NoteSummary } from "../lib/api";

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
		onProperties,
		onVersions,
		onExport,
		onTrash,
	}: NotesListPaneProps = $props();

let rowMenuId = $state<string | null>(null);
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
				buttonClass="notes-icon-button"
				hideChevron
				align="right"
				renderValue={sortIcon}
			/>
			<TooltipButton
				class="notes-icon-button notes-flush-icon"
				onclick={() => onHideList()}
				aria-label="Hide note list"
				label="Hide note list"
			>
				<Icon name="chevron-left" size={16} />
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
		{#if notes.length === 0}
			<p class="notes-empty">
				{totalCount === 0
					? "No notes yet. Use + to create one."
					: search.trim()
						? "No notes match your search."
						: `No notes in "${displayCollection(selectedCollection)}".`}
			</p>
		{:else}
			{#each notes as note (note.id)}
				<div class={`notes-row-wrap ${note.id === selectedId ? "is-active" : ""}`}>
					<button
						type="button"
						class={`notes-row ${note.id === selectedId ? "is-active" : ""}`}
						onclick={() => onSelect(note.id)}
					>
						<span class="notes-row-copy">
							<span class="notes-row-title">{note.title}</span>
							<span class="notes-row-meta">
								{#if bodyHits[note.id] && !note.title.toLowerCase().includes(search.trim().toLowerCase())}
									<SearchSnippet text={bodyHits[note.id]} />
								{:else}
									{formatWhen(note.updated_at)}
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
