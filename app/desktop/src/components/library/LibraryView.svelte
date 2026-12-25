<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import DocThumbnail from "./DocThumbnail.svelte";
	import SearchSnippet from "../shared/SearchSnippet.svelte";
	import MenuSelect from "../shared/MenuSelect.svelte";
	import ConfirmDialog from "../dialogs/ConfirmDialog.svelte";
	import RenameDialog from "../dialogs/RenameDialog.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import type {
		IndexJob,
		LibraryDocument,
		LibrarySearchHit,
		NoteSummary,
		SearchFacets,
	} from "../../lib/api";
	import { formatBytes, formatRelativeDate, libraryDisplayName } from "../../lib/format";

	import "../../styles/library.css";

	type LibraryScope = "library" | "trash";
	type SortId = "recent" | "title" | "pages" | "size";
	type LabelKind = "collection" | "tag";

	interface LabelRef {
		id: string;
		name: string;
	}

	interface LibraryViewProps {
		documents: LibraryDocument[];
		view: LibraryScope;
		collections: LabelRef[];
		tags: LabelRef[];
		busy: boolean;
		onOpenDocument: (document: LibraryDocument) => void;
		onOpenDocumentAtPage: (document: LibraryDocument, page: number) => void;
		onOpenDocumentSplit?: (document: LibraryDocument) => void;
		onOpenDocumentNewTab?: (document: LibraryDocument) => void;
		onImportFile: () => void;
		onHippobundle: () => void;
		onTrashDocument: (id: string) => void;
		trashedNotes?: NoteSummary[];
		onRestoreNote?: (id: string) => void;
		onDeleteNoteForever?: (id: string) => void;
		onRestoreDocument: (id: string) => void;
		onDeleteForever: (id: string) => void;
		onEmptyTrash: () => void;
		onBulkTrash: (ids: string[]) => void;
		onBulkAddLabel?: (ids: string[], kind: "collection" | "tag", labelId: string) => Promise<void>;
		onBulkRestore: (ids: string[]) => void;
		onBulkDeleteForever: (ids: string[]) => void;
		onCreateCollection: (name: string) => void;
		onRenameCollection: (id: string, name: string) => void;
		onDeleteCollection: (id: string) => void;
		onCreateTag: (name: string) => void;
		onRenameTag: (id: string, name: string) => void;
		onDeleteTag: (id: string) => void;
		onRenameDocument: (id: string, title: string) => void;
		onExportDocument: (document: LibraryDocument) => void;
		onListJobs: (documentId: string) => Promise<IndexJob[]>;
		onToggleDocumentCollection: (documentId: string, collectionId: string, add: boolean) => void;
		onToggleDocumentTag: (documentId: string, tagId: string, add: boolean) => void;
		onSearchText: (query: string) => Promise<LibrarySearchHit[]>;
		onSearchFacets?: (query: string) => Promise<SearchFacets>;
		onOpenNote: (noteId: string) => void;
		/** Toolbar scope group: Library shows all documents; Notes is a
		 *  filter over this list (documents with a linked note), not a
		 *  section jump. onGoLibrary only leaves the Trash scope.
		 *  (Trash itself is reached from the sidebar.) */
		onGoLibrary?: () => void;
		/** Heading "New note" action (library scope only). */
		onNewNote?: () => void;
	}

	let {
		documents,
		view,
		collections,
		tags,
		busy,
		onOpenDocument,
		onOpenDocumentAtPage,
		onOpenDocumentSplit,
		onOpenDocumentNewTab,
		onImportFile,
		onHippobundle,
		onTrashDocument,
		trashedNotes = [],
		onRestoreNote,
		onDeleteNoteForever,
		onRestoreDocument,
		onDeleteForever,
		onEmptyTrash,
		onBulkTrash,
		onBulkAddLabel,
		onBulkRestore,
		onBulkDeleteForever,
		onCreateCollection,
		onRenameCollection,
		onDeleteCollection,
		onCreateTag,
		onRenameTag,
		onDeleteTag,
		onRenameDocument,
		onExportDocument,
		onListJobs,
		onToggleDocumentCollection,
		onToggleDocumentTag,
		onSearchText,
		onSearchFacets,
		onOpenNote,
		onGoLibrary,
		onNewNote,
	}: LibraryViewProps = $props();

	const SORT_OPTIONS = [
		{ value: "recent", label: "Recently opened" },
		{ value: "title", label: "Title" },
		{ value: "pages", label: "Most pages" },
		{ value: "size", label: "Largest" },
	] as const;

	let query = $state("");
	let sort = $state<SortId>("recent");
	let layout = $state<"list" | "grid">("list");
	let collectionFilter = $state<string | null>(null);
	let tagFilter = $state<string | null>(null);
	let kindFilter = $state<string | null>(null);
	let facets = $state<SearchFacets | null>(null);
	// Toolbar Notes scope: filter this list to documents that carry a
	// linked editable note (Markdown documents), in place.
	let notesOnly = $state(false);
	let selectedId = $state<string | null>(null);
	let checkedIds = $state<Set<string>>(new Set());
	let textHits = $state<LibrarySearchHit[]>([]);
	let textSearching = $state(false);

	let newCollectionName = $state("");
	let newTagName = $state("");
	let renamingKey = $state<string | null>(null);
	let renameDraft = $state("");
	let renameInputEl: HTMLInputElement | null = $state(null);
	// Confirmation dialog (previous-build parity): trashing and
	// permanent deletion always confirm modally first.
	type ConfirmState =
		| { kind: "trash"; ids: string[] }
		| { kind: "delete"; ids: string[] }
		| { kind: "emptyTrash"; count: number }
		| { kind: "deleteNoteForever"; id: string; title: string };
	let confirmDialog = $state<ConfirmState | null>(null);

	function requestTrash(ids: string[]) {
		if (ids.length > 0) confirmDialog = { kind: "trash", ids };
	}
	function requestDeleteForever(ids: string[]) {
		if (ids.length > 0) confirmDialog = { kind: "delete", ids };
	}
	function runConfirmed() {
		const pending = confirmDialog;
		confirmDialog = null;
		if (!pending) return;
		if (pending.kind === "trash") {
			if (pending.ids.length === 1) onTrashDocument(pending.ids[0]);
			else onBulkTrash(pending.ids);
			checkedIds = new Set([...checkedIds].filter((id) => !pending.ids.includes(id)));
			if (pending.ids.includes(selectedId ?? "")) selectedId = null;
		} else if (pending.kind === "deleteNoteForever") {
			onDeleteNoteForever?.(pending.id);
		} else if (pending.kind === "delete") {
			if (pending.ids.length === 1) onDeleteForever(pending.ids[0]);
			else onBulkDeleteForever(pending.ids);
			checkedIds = new Set([...checkedIds].filter((id) => !pending.ids.includes(id)));
			if (pending.ids.includes(selectedId ?? "")) selectedId = null;
		} else {
			selectedId = null;
			onEmptyTrash();
		}
	}
	const confirmCopy = $derived.by(() => {
		const c = confirmDialog;
		if (!c) return null;
		if (c.kind === "trash") {
			const one = c.ids.length === 1;
			const doc = one ? documents.find((d) => d.id === c.ids[0]) : null;
			return {
				eyebrow: "Move to trash",
				title: one
					? `Move “${doc ? docTitle(doc) : "document"}” to trash?`
					: `Move ${c.ids.length} documents to trash?`,
				body: "Removed records stay in Trash for 30 days and can be restored from there. Nothing is deleted permanently yet.",
				confirmLabel: "Move to trash",
				danger: true,
			};
		}
		if (c.kind === "delete") {
			const one = c.ids.length === 1;
			const doc = one ? documents.find((d) => d.id === c.ids[0]) : null;
			return {
				eyebrow: "Delete permanently",
				title: one
					? `Delete “${doc ? docTitle(doc) : "document"}” permanently?`
					: `Delete ${c.ids.length} documents permanently?`,
				body: one
					? "This cannot be undone. The document and any stored copy no longer used by this workspace will be removed."
					: "This cannot be undone. The records and any stored copies no longer used by this workspace will be removed.",
				confirmLabel: "Delete permanently",
				danger: true,
			};
		}
		if (c.kind === "deleteNoteForever") {
			return {
				eyebrow: "Delete permanently",
				title: `Delete “${c.title || "note"}” permanently?`,
				body: "This cannot be undone. The note, its version history, and attachments no longer used by any note will be removed.",
				confirmLabel: "Delete permanently",
				danger: true,
			};
		}
		return {
			eyebrow: "Delete permanently",
			title: `Empty trash?`,
			body: `This cannot be undone. ${c.count} trashed item${c.count === 1 ? "" : "s"} and any stored copies no longer used by this workspace will be removed.`,
			confirmLabel: "Delete permanently",
			danger: true,
		};
	});
	let confirmLabelKey = $state<string | null>(null);
	// Document targeted by the rename dialog (row ⋯ menu or F2).
	let renameTarget = $state<LibraryDocument | null>(null);
	let rowMenuId = $state<string | null>(null);
	let rowMenuPos = $state<{ x: number; y: number } | null>(null);

	function toggleRowMenu(id: string, event: MouseEvent) {
		if (rowMenuId === id) {
			rowMenuId = null;
			rowMenuPos = null;
			return;
		}
		const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
		const menuW = 210;
		const menuH = 232;
		rowMenuPos = {
			x: Math.max(8, Math.min(rect.right - menuW, window.innerWidth - menuW - 8)),
			y:
				rect.bottom + menuH > window.innerHeight
					? Math.max(8, rect.top - menuH)
					: rect.bottom + 4,
		};
		rowMenuId = id;
	}

	$effect(() => {
		if (!rowMenuId) return;
		const close = () => {
			rowMenuId = null;
			rowMenuPos = null;
		};
		const onPointerDown = (event: PointerEvent) => {
			if (!((event.target as Element).closest(".library-row-menu-wrap"))) close();
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") close();
		};
		const onScroll = () => close();
		window.addEventListener("pointerdown", onPointerDown, true);
		window.addEventListener("keydown", onKeyDown, true);
		window.addEventListener("scroll", onScroll, true);
		return () => {
			window.removeEventListener("pointerdown", onPointerDown, true);
			window.removeEventListener("keydown", onKeyDown, true);
			window.removeEventListener("scroll", onScroll, true);
		};
	});

	// Renaming applies to library *files*. Note-backed entries are
	// excluded: standalone notes (`note:<uuid>` entries) and Markdown
	// twins take their name from the linked note's content/title, so
	// a document rename would fight the note. (A PDF's companion note
	// does not block renaming the PDF itself.)
	function canRenameDocument(doc: LibraryDocument): boolean {
		return !doc.id.startsWith("note:") && !(doc.kind === "markdown" && doc.has_linked_note);
	}

	function requestRename(doc: LibraryDocument) {
		if (busy || !canRenameDocument(doc)) return;
		renameTarget = doc;
	}

	function confirmRename(value: string) {
		const target = renameTarget;
		renameTarget = null;
		if (!target) return;
		const next = value.trim();
		if (next && next !== docTitle(target)) onRenameDocument(target.id, next);
	}

	// F2 renames and Delete trashes the selected document (or the one
	// whose row menu is open). Never hijack these keys while typing
	// in a field (search boxes, label rename inputs), while a dialog
	// is open, or while the rename dialog itself is open.
	function handleWindowDocShortcuts(event: KeyboardEvent) {
		if (renameTarget || busy || view !== "library" || confirmDialog) return;
		if (event.key !== "F2" && event.key !== "Delete") return;
		const target = event.target as HTMLElement | null;
		if (target?.closest("input, textarea, select, [contenteditable]")) return;
		const menuDoc = rowMenuId ? documents.find((d) => d.id === rowMenuId) : undefined;
		const doc = menuDoc ?? selectedDoc;
		if (!doc) return;
		if (event.key === "Delete") {
			event.preventDefault();
			rowMenuId = null;
			rowMenuPos = null;
			requestTrash([doc.id]);
			return;
		}
		if (!canRenameDocument(doc)) return;
		event.preventDefault();
		rowMenuId = null;
		rowMenuPos = null;
		requestRename(doc);
	}

	const scoped = $derived(
		view === "trash"
			? documents.filter((doc) => doc.deleted_at_unix !== null)
			: documents.filter((doc) => doc.deleted_at_unix === null),
	);
	const libraryStats = $derived.by(() => {
		let pages = 0;
		let bytes = 0;
		const kinds = new Map<string, number>();
		for (const d of scoped) {
			pages += d.page_count;
			bytes += d.file_size ?? 0;
			kinds.set(d.kind, (kinds.get(d.kind) ?? 0) + 1);
		}
		return {
			pages,
			bytes,
			kinds: [...kinds.entries()]
				.sort((a, b) => b[1] - a[1])
				.map(([kind, count]) => ({ kind, count })),
		};
	});
	const activeCount = $derived(
		documents.filter((doc) => doc.deleted_at_unix === null).length,
	);
	const trashCount = $derived(documents.length - activeCount);
	const notesDocCount = $derived(
		scoped.filter((doc) => doc.has_linked_note === true).length,
	);

	const filtered = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		let result = scoped.filter((doc) => {
			if (notesOnly && doc.has_linked_note !== true) return false;
			if (kindFilter && doc.kind !== kindFilter) return false;
			if (collectionFilter && !doc.collections.includes(collectionFilter)) return false;
			if (tagFilter && !doc.tags.includes(tagFilter)) return false;
			if (!needle) return true;
			const haystack =
				`${doc.title ?? ""}\n${doc.content_title ?? ""}\n${doc.author ?? ""}\n${doc.original_name}`.toLowerCase();
			return haystack.includes(needle);
		});
		result = [...result];
		switch (sort) {
			case "title":
				result.sort((a, b) => docTitle(a).localeCompare(docTitle(b)));
				break;
			case "pages":
				result.sort((a, b) => b.page_count - a.page_count);
				break;
			case "size":
				result.sort((a, b) => (b.file_size ?? 0) - (a.file_size ?? 0));
				break;
			default:
				result.sort((a, b) => b.last_opened_at - a.last_opened_at);
		}
		return result;
	});

	const selectedDoc = $derived(
		scoped.find((doc) => doc.id === selectedId) ?? null,
	);
	const checkedCount = $derived(checkedIds.size);
	const allFilteredSelected = $derived(
		filtered.length > 0 && filtered.every((d) => checkedIds.has(d.id)),
	);
	const someFilteredSelected = $derived(
		!allFilteredSelected && filtered.some((d) => checkedIds.has(d.id)),
	);
	let selectAllEl: HTMLInputElement | null = $state(null);
	$effect(() => {
		if (selectAllEl) selectAllEl.indeterminate = someFilteredSelected;
	});

	function toggleSelectAll(checked: boolean) {
		const next = new Set(checkedIds);
		for (const d of filtered) {
			if (checked) next.add(d.id);
			else next.delete(d.id);
		}
		checkedIds = next;
	}

	async function bulkAdd(kind: "collection" | "tag", labelId: string) {
		if (!onBulkAddLabel || !labelId) return;
		// Clear synchronously before awaiting (like the other bulk
		// paths): the selection — and its checkboxes — must not
		// linger across the action's refresh re-render.
		const ids = [...checkedIds];
		checkedIds = new Set();
		await onBulkAddLabel(ids, kind, labelId);
	}

	const collectionCounts = $derived.by(() => {
		const counts = new Map<string, number>();
		for (const doc of scoped) {
			for (const name of doc.collections) counts.set(name, (counts.get(name) ?? 0) + 1);
		}
		return counts;
	});
	const tagCounts = $derived.by(() => {
		const counts = new Map<string, number>();
		for (const doc of scoped) {
			for (const name of doc.tags) counts.set(name, (counts.get(name) ?? 0) + 1);
		}
		return counts;
	});

	// Toolbar filter selects (previous-build parity): same filter
	// state as the overview-pane label lists, by name.
	const collectionFilterOptions = $derived([
		{ value: "", label: "All collections" },
		...collections.map((c) => ({
			value: c.name,
			label: c.name,
			description: `${collectionCounts.get(c.name) ?? 0} documents`,
		})),
	]);
	const tagFilterOptions = $derived([
		{ value: "", label: "All tags" },
		...tags.map((t) => ({
			value: t.name,
			label: `#${t.name}`,
			description: `${tagCounts.get(t.name) ?? 0} documents`,
		})),
	]);

	// Debounced full-text search over page texts (plus title/author hits).
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const value = query.trim();
		clearTimeout(searchTimer);
		if (!value) {
			textHits = [];
			facets = null;
			textSearching = false;
			return;
		}
		textSearching = true;
		searchTimer = setTimeout(() => {
			void onSearchText(value)
				.then((hits) => {
					if (query.trim() === value) {
						textHits = hits;
						textSearching = false;
					}
				})
				.catch(() => {
					textSearching = false;
				});
			if (onSearchFacets) {
				void onSearchFacets(value)
					.then((result) => {
						if (query.trim() === value) facets = result;
					})
					.catch(() => {});
			}
		}, 150);
		return () => clearTimeout(searchTimer);
	});

	$effect(() => {
		if (renamingKey) {
			renameInputEl?.focus();
			renameInputEl?.select();
		}
	});

	// Entering a scope (library/trash) starts with its first document
	// selected *and focused*, so the detail pane is always populated and
	// ↑/↓ (list) or arrow keys (grid) navigate from there immediately.
	// Selections/confirms also reset per scope. Runs once per scope —
	// later filter changes never steal selection or focus.
	let focusInitView: LibraryScope | null = null;
	$effect(() => {
		if (focusInitView === view) return;
		const first = filtered[0];
		if (!first) return; // docs still loading; rerun when they arrive
		focusInitView = view;
		selectedId = first.id;
		checkedIds = new Set();
		confirmDialog = null;
		confirmLabelKey = null;
		const id = first.id;
		requestAnimationFrame(() => focusDocRow(id));
	});

	function focusDocRow(id: string) {
		document
			.querySelector<HTMLElement>(`[data-doc-id="${CSS.escape(id)}"]`)
			?.focus({ preventScroll: false });
	}

	function gridColumns(): number {
		if (layout !== "grid") return 1;
		const cards = [...document.querySelectorAll<HTMLElement>(".library-card-main")];
		if (cards.length < 2) return 1;
		// Viewport rects, not offsetTop: offsetParent is each card's own
		// article, so offsetTop reads ~0 for every card and the count
		// degenerates to "all cards" (ArrowDown jumped to the last doc).
		const top0 = cards[0].getBoundingClientRect().top;
		let n = 0;
		for (const card of cards) {
			if (Math.abs(card.getBoundingClientRect().top - top0) > 2) break;
			n += 1;
		}
		return Math.max(1, n);
	}

	/** ↑/↓ move through the list; ←/→ step sideways (grid columns for
	 *  ↑/↓ there). Selection follows focus, so details stay in sync. */
	function handleListKeydown(event: KeyboardEvent) {
		if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(event.key)) return;
		const target = event.target as HTMLElement | null;
		if (target?.closest(".library-row-menu-wrap")) return;
		const list = filtered;
		if (list.length === 0) return;
		const currentId = target?.closest<HTMLElement>("[data-doc-id]")?.dataset.docId ?? selectedId;
		let idx = list.findIndex((d) => d.id === currentId);
		event.preventDefault();
		if (idx < 0) idx = 0;
		else {
			const cols = layout === "grid" ? gridColumns() : 1;
			const delta =
				event.key === "ArrowDown"
					? cols
					: event.key === "ArrowUp"
						? -cols
						: event.key === "ArrowRight"
							? 1
							: -1;
			idx = Math.min(list.length - 1, Math.max(0, idx + delta));
		}
		const next = list[idx];
		selectDoc(next.id);
		focusDocRow(next.id);
	}

	function docTitle(doc: LibraryDocument): string {
		return libraryDisplayName(doc);
	}

	const KIND_LABELS: Record<string, string> = {
		pdf: "PDF",
		markdown: "Markdown",
		text: "Text",
		code: "Code",
		image: "Image",
		word: "Word",
		csv: "CSV",
		xlsx: "Excel",
		pptx: "PowerPoint",
		epub: "EPUB",
		html: "HTML",
	};

	function docMeta(doc: LibraryDocument): string {
		const parts = [KIND_LABELS[doc.kind] ?? "Document"];
		if (doc.kind === "pdf") {
			parts.push(`${doc.page_count} ${doc.page_count === 1 ? "page" : "pages"}`);
		}
		if (doc.file_size !== null) parts.push(formatBytes(doc.file_size));
		return parts.join(" · ");
	}

	function relTime(secs: number): string {
		return formatRelativeDate(secs * 1000);
	}

	function extractionLabel(quality: number): string {
		const stars = quality >= 0.8 ? 5 : quality >= 0.6 ? 4 : quality >= 0.4 ? 3 : quality >= 0.2 ? 2 : 1;
		return `${"★".repeat(stars)}${"☆".repeat(5 - stars)} ${Math.round(quality * 100)}%`;
	}

	// Latest indexing job for the selected document, polled while visible.
	let jobs = $state<IndexJob[]>([]);
	$effect(() => {
		const docId = selectedDoc?.id ?? null;
		jobs = [];
		if (!docId) return;
		let cancelled = false;
		let timer: ReturnType<typeof setInterval> | undefined;
		const load = async () => {
			try {
				const list = await onListJobs(docId);
				if (cancelled) return;
				jobs = list;
				if (list[0] && list[0].status !== "running" && timer) {
					clearInterval(timer);
					timer = undefined;
				}
			} catch {
				/* keep last known state */
			}
		};
		void load();
		timer = setInterval(() => void load(), 1500);
		return () => {
			cancelled = true;
			clearInterval(timer);
		};
	});
	const latestJob = $derived(jobs[0] ?? null);

	function selectDoc(id: string) {
		selectedId = id;
	}

	function toggleChecked(id: string, checked: boolean) {
		const next = new Set(checkedIds);
		if (checked) next.add(id);
		else next.delete(id);
		checkedIds = next;
	}

	function submitNewLabel(kind: LabelKind) {
		const name = (kind === "collection" ? newCollectionName : newTagName).trim();
		if (!name) return;
		if (kind === "collection") {
			onCreateCollection(name);
			newCollectionName = "";
		} else {
			onCreateTag(name);
			newTagName = "";
		}
	}

	function startRename(kind: LabelKind, label: LabelRef) {
		renamingKey = `${kind}:${label.id}`;
		renameDraft = label.name;
	}

	function commitRename(kind: LabelKind, id: string) {
		const name = renameDraft.trim();
		renamingKey = null;
		if (!name) return;
		if (kind === "collection") onRenameCollection(id, name);
		else onRenameTag(id, name);
	}

	function openHit(hit: LibrarySearchHit) {
		if (hit.kind === "note") {
			onOpenNote(hit.document_id);
			return;
		}
		const doc = documents.find((item) => item.id === hit.document_id);
		if (!doc) return;
		if (hit.page !== null) onOpenDocumentAtPage(doc, hit.page);
		else onOpenDocument(doc);
	}

	function hitDocTitle(hit: LibrarySearchHit): string {
		if (hit.kind === "note") return hit.title ?? "Note";
		const doc = documents.find((item) => item.id === hit.document_id);
		return doc ? docTitle(doc) : hit.document_id;
	}
</script>

<svelte:window onkeydown={handleWindowDocShortcuts} />

<div class="library-view">
	<div class="library-titleblock">
		<div>
			<span class="library-title-eyebrow">
				<Icon name={view === "trash" ? "trash" : "book"} size={14} />
				{view === "trash" ? "Trash" : "Local library"} · {scoped.length}
				{scoped.length === 1 ? "document" : "documents"}
			</span>
			<h1>{view === "trash" ? "Trash" : "Your library, organised."}</h1>
			<p>
				{view === "trash"
					? "Everything here stays in Trash for 30 days and can be restored. Permanent deletion removes the record and any stored copy no longer used by this workspace."
					: "Imported originals are stored once by content hash on this device. Nothing is uploaded."}
			</p>
		</div>
		<div class="library-heading-actions">
			{#if view === "trash"}
				<button
					type="button"
					class="btn-danger"
					disabled={busy || (scoped.length === 0 && trashedNotes.length === 0)}
					onclick={() => (confirmDialog = { kind: "emptyTrash", count: scoped.length + trashedNotes.length })}
				>
					<Icon name="trash" size={15} /> Empty trash
				</button>
			{:else}
				{#if onNewNote}
					<button type="button" class="btn-primary" disabled={busy} onclick={onNewNote}>
						<Icon name="pencil" size={15} /> New note
					</button>
				{/if}
				<button type="button" class="btn-secondary" disabled={busy} onclick={onImportFile}>
					<Icon name="folder" size={15} /> Import
				</button>
				<button type="button" class="btn-secondary" disabled={busy} onclick={onHippobundle}>
					<Icon name="database" size={15} /> Hippobundle
				</button>
			{/if}
		</div>
	</div>

	<div class="library-body">
		<div class="library-columns">
			<aside class="library-section" aria-label="Library overview and filters">
		<p class="library-eyebrow">{view === "trash" ? "Trash" : "Library"}</p>

		<h3 class="library-filter-heading">At a glance</h3>
		<dl class="library-stats">
			<div>
				<dt>Documents</dt>
				<dd>{scoped.length}</dd>
			</div>
			<div>
				<dt>Pages</dt>
				<dd>{libraryStats.pages.toLocaleString()}</dd>
			</div>
			<div>
				<dt>Stored originals</dt>
				<dd>{formatBytes(libraryStats.bytes)}</dd>
			</div>
		</dl>
		{#if libraryStats.kinds.length > 0}
			<ul class="library-kind-list">
				{#each libraryStats.kinds as entry (entry.kind)}
					<li>
						<span>{KIND_LABELS[entry.kind] ?? entry.kind}</span>
						<span>{entry.count}</span>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="library-overview-empty">No records in this section yet.</p>
		{/if}

		{#if view === "trash" && trashedNotes.length > 0}
			<h3 class="library-filter-heading">Trashed notes</h3>
			<ul class="library-label-list">
				{#each trashedNotes as note (note.id)}
					<li class="library-label-row">
						<span class="library-note-trash-title">{note.title || "Untitled note"}</span>
						<TooltipButton
							class="library-label-icon-button"
							aria-label={`Restore note ${note.title || ""}`}
							label="Restore note"
							onclick={() => onRestoreNote?.(note.id)}
						>
							<Icon name="restore" size={13} />
						</TooltipButton>
						<TooltipButton
							class="library-label-icon-button is-danger"
							aria-label={`Delete note ${note.title || ""} permanently`}
							label="Delete permanently"
							onclick={() =>
								(confirmDialog = {
									kind: "deleteNoteForever",
									id: note.id,
									title: note.title,
								})}
						>
							<Icon name="trash" size={13} />
						</TooltipButton>
					</li>
				{/each}
			</ul>
		{/if}

		<button
			type="button"
			class={`library-scope-button ${collectionFilter === null && tagFilter === null ? "is-active" : ""}`}
			onclick={() => {
				collectionFilter = null;
				tagFilter = null;
			}}
			aria-pressed={collectionFilter === null && tagFilter === null}
		>
			<Icon name="book" size={15} />
			<span>{view === "trash" ? "All trashed" : "All documents"}</span>
			<span class="library-scope-count">{scoped.length}</span>
		</button>

		<h3 class="library-filter-heading">Collections</h3>
		{#if collections.length === 0}
			<p class="library-label-empty">No collections yet. Create one below to group papers.</p>
		{:else}
			<ul class="library-label-list">
				{#each collections as label (label.id)}
					<li class="library-label-row">
						{#if renamingKey === `collection:${label.id}`}
							<span class="library-label-rename">
								<input
									bind:this={renameInputEl}
									bind:value={renameDraft}
									aria-label="Collection name"
									maxlength={60}
									onkeydown={(event) => {
										if (event.key === "Enter") commitRename("collection", label.id);
										if (event.key === "Escape") renamingKey = null;
									}}
								/>
								<button
									type="button"
									class="library-label-icon-button is-confirm"
									style="opacity:1"
									aria-label="Save collection name"
									onclick={() => commitRename("collection", label.id)}
								>
									<Icon name="check" size={13} />
								</button>
							</span>
						{:else}
							<button
								type="button"
								class={`library-label-main ${collectionFilter === label.name ? "is-active" : ""}`}
								aria-pressed={collectionFilter === label.name}
								onclick={() =>
									(collectionFilter = collectionFilter === label.name ? null : label.name)}
							>
								<span class="library-label-name">{label.name}</span>
								<span class="library-scope-count">{collectionCounts.get(label.name) ?? 0}</span>
							</button>
							<TooltipButton
								class="library-label-icon-button"
								aria-label={`Rename ${label.name}`}
								label="Rename"
								onclick={() => startRename("collection", label)}
							>
								<Icon name="pencil" size={13} />
							</TooltipButton>
							{#if confirmLabelKey === `collection:${label.id}`}
								<button
									type="button"
									class="library-label-icon-button is-confirm"
									aria-label={`Confirm delete collection ${label.name}`}
									onclick={() => {
										confirmLabelKey = null;
										if (collectionFilter === label.name) collectionFilter = null;
										onDeleteCollection(label.id);
									}}
								>
									Sure?
								</button>
							{:else}
								<TooltipButton
									class="library-label-icon-button"
									aria-label={`Delete collection ${label.name}`}
									label="Delete collection"
									onclick={() => (confirmLabelKey = `collection:${label.id}`)}
								>
									<Icon name="trash" size={13} />
								</TooltipButton>
							{/if}
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		<form
			class="library-label-form"
			onsubmit={(event) => {
				event.preventDefault();
				submitNewLabel("collection");
			}}
		>
			<input
				bind:value={newCollectionName}
				aria-label="New collection name"
				placeholder="New collection"
				maxlength={60}
			/>
			<button type="submit" class="library-action" disabled={!newCollectionName.trim() || busy}>
				Add
			</button>
		</form>

		<h3 class="library-filter-heading">Tags</h3>
		{#if tags.length === 0}
			<p class="library-label-empty">No tags yet. Tags mark topics across collections.</p>
		{:else}
			<ul class="library-label-list">
				{#each tags as label (label.id)}
					<li class="library-label-row">
						{#if renamingKey === `tag:${label.id}`}
							<span class="library-label-rename">
								<input
									bind:this={renameInputEl}
									bind:value={renameDraft}
									aria-label="Tag name"
									maxlength={60}
									onkeydown={(event) => {
										if (event.key === "Enter") commitRename("tag", label.id);
										if (event.key === "Escape") renamingKey = null;
									}}
								/>
								<button
									type="button"
									class="library-label-icon-button is-confirm"
									style="opacity:1"
									aria-label="Save tag name"
									onclick={() => commitRename("tag", label.id)}
								>
									<Icon name="check" size={13} />
								</button>
							</span>
						{:else}
							<button
								type="button"
								class={`library-label-main ${tagFilter === label.name ? "is-active" : ""}`}
								aria-pressed={tagFilter === label.name}
								onclick={() => (tagFilter = tagFilter === label.name ? null : label.name)}
							>
								<span class="library-label-name">{label.name}</span>
								<span class="library-scope-count">{tagCounts.get(label.name) ?? 0}</span>
							</button>
							<TooltipButton
								class="library-label-icon-button"
								aria-label={`Rename ${label.name}`}
								label="Rename"
								onclick={() => startRename("tag", label)}
							>
								<Icon name="pencil" size={13} />
							</TooltipButton>
							{#if confirmLabelKey === `tag:${label.id}`}
								<button
									type="button"
									class="library-label-icon-button is-confirm"
									aria-label={`Confirm delete tag ${label.name}`}
									onclick={() => {
										confirmLabelKey = null;
										if (tagFilter === label.name) tagFilter = null;
										onDeleteTag(label.id);
									}}
								>
									Sure?
								</button>
							{:else}
								<TooltipButton
									class="library-label-icon-button"
									aria-label={`Delete tag ${label.name}`}
									label="Delete tag"
									onclick={() => (confirmLabelKey = `tag:${label.id}`)}
								>
									<Icon name="trash" size={13} />
								</TooltipButton>
							{/if}
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		<form
			class="library-label-form"
			onsubmit={(event) => {
				event.preventDefault();
				submitNewLabel("tag");
			}}
		>
			<input bind:value={newTagName} aria-label="New tag name" placeholder="New tag" maxlength={60} />
			<button type="submit" class="library-action" disabled={!newTagName.trim() || busy}>Add</button>
		</form>

		<div class="library-section-foot">
			<p class="library-label-empty">
				{view === "trash"
					? `${trashCount} in trash · kept for 30 days, then permanently deleted.`
					: `${activeCount} documents on this device.`}
			</p>
		</div>
	</aside>

	<div class="library-main">
		<header class="library-toolbar">

			<label class="library-search-field">
				<Icon name="search" size={15} />
				<input
					bind:value={query}
					type="search"
					placeholder="Search titles, authors, and full text"
					aria-label="Search library"
				/>
				{#if query}
					<TooltipButton
						class="library-search-clear"
						aria-label="Clear search"
						label="Clear search"
						onclick={() => (query = "")}
					>
						<Icon name="close" size={12} />
					</TooltipButton>
				{/if}
			</label>

			<MenuSelect
				value={collectionFilter ?? ""}
				options={collectionFilterOptions}
				onChange={(value) => (collectionFilter = value || null)}
				label="Collection filter"
			/>

			<MenuSelect
				value={tagFilter ?? ""}
				options={tagFilterOptions}
				onChange={(value) => (tagFilter = value || null)}
				label="Tag filter"
			/>

			<MenuSelect
				value={sort}
				options={SORT_OPTIONS}
				onChange={(value) => (sort = value as SortId)}
				label="Sort library documents"
			/>

			<div class="library-scope-group" role="group" aria-label="Library section">
				<button
					type="button"
					class={notesOnly ? "is-active" : ""}
					aria-label="Notes documents only"
					aria-pressed={notesOnly}
					onclick={() => (notesOnly = !notesOnly)}
				>
					<Icon name="pencil" size={13} /> Notes<span class="library-scope-count"
						>{notesDocCount}</span
					>
				</button>
				<button
					type="button"
					class={view === "library" && !notesOnly ? "is-active" : ""}
					aria-label="All library documents"
					aria-pressed={view === "library" && !notesOnly}
					onclick={() => {
						notesOnly = false;
						onGoLibrary?.();
					}}
				>
					<Icon name="book" size={13} /> Library<span class="library-scope-count"
						>{activeCount}</span
					>
				</button>
			</div>

			<div class="library-layout" role="group" aria-label="Layout">
				<button
					type="button"
					class={layout === "list" ? "is-active" : ""}
					aria-label="List layout"
					aria-pressed={layout === "list"}
					onclick={() => (layout = "list")}
				>
					<Icon name="list" size={15} />
				</button>
				<button
					type="button"
					class={layout === "grid" ? "is-active" : ""}
					aria-label="Grid layout"
					aria-pressed={layout === "grid"}
					onclick={() => (layout = "grid")}
				>
					<Icon name="grid" size={15} />
				</button>
			</div>

		</header>

		{#if checkedCount > 0}
			<div class="bulk-bar" role="region" aria-label="Bulk actions">
				<div class="bulk-selection-leading">
					<label class="bulk-select-all">
						<input
							bind:this={selectAllEl}
							type="checkbox"
							checked={allFilteredSelected}
							aria-label="Select all"
							onchange={(event) => toggleSelectAll(event.currentTarget.checked)}
						/>
						<span>Select all</span>
					</label>
					<span class="bulk-selection-sep" aria-hidden="true">|</span>
					<span class="bulk-selection-count" role="status">{checkedCount} selected</span>
				</div>
				<div class="bulk-selection-controls">
					{#if onBulkAddLabel && collections.length > 0}
						<MenuSelect
							value=""
							placeholder="Add to collection…"
							options={collections.map((c) => ({ value: c.id, label: c.name }))}
							label="Add selected to collection"
							disabled={busy}
							onChange={(labelId) => void bulkAdd("collection", labelId)}
						/>
					{/if}
					{#if onBulkAddLabel && tags.length > 0}
						<MenuSelect
							value=""
							placeholder="Add tag…"
							options={tags.map((t) => ({ value: t.id, label: `#${t.name}` }))}
							label="Add tag to selected"
							disabled={busy}
							onChange={(labelId) => void bulkAdd("tag", labelId)}
						/>
					{/if}
					{#if view === "library"}
						<button
							type="button"
							class="btn-danger"
							disabled={busy}
							onclick={() => requestTrash([...checkedIds])}
						>
							<Icon name="trash" size={14} /> Move to trash
						</button>
					{:else}
						<button
							type="button"
							class="btn-secondary"
							disabled={busy}
							onclick={() => {
								onBulkRestore([...checkedIds]);
								checkedIds = new Set();
							}}
						>
							<Icon name="restore" size={14} /> Restore
						</button>
						<button
							type="button"
							class="btn-danger"
							disabled={busy}
							onclick={() => requestDeleteForever([...checkedIds])}
						>
							<Icon name="trash" size={14} /> Delete permanently
						</button>
					{/if}
					<button
						type="button"
						class="btn-secondary"
						disabled={busy}
						onclick={() => (checkedIds = new Set())}
					>
						Clear selection
					</button>
				</div>
			</div>
		{/if}

		<div class="library-list-container">
			{#if query.trim() && (textSearching || textHits.length > 0)}
				<section class="library-search-results" aria-label="Text matches">
					<h2 class="library-result-heading">
						Text matches{textSearching ? "…" : ` (${textHits.length})`}
					</h2>
					{#if facets && (facets.kinds.length > 0 || facets.collections.length > 0 || facets.tags.length > 0 || facets.notes > 0)}
						<div class="library-facets" role="group" aria-label="Filter text matches">
							{#each facets.kinds as facet (facet.name)}
								<button
									type="button"
									class={`library-facet-chip ${kindFilter === facet.name ? "is-active" : ""}`}
									aria-pressed={kindFilter === facet.name}
									onclick={() => (kindFilter = kindFilter === facet.name ? null : facet.name)}
								>
									{facet.name} · {facet.count}
								</button>
							{/each}
							{#each facets.collections as facet (facet.name)}
								<button
									type="button"
									class={`library-facet-chip ${collectionFilter === facet.name ? "is-active" : ""}`}
									aria-pressed={collectionFilter === facet.name}
									onclick={() =>
										(collectionFilter =
											collectionFilter === facet.name ? null : facet.name)}
								>
									{facet.name} · {facet.count}
								</button>
							{/each}
							{#each facets.tags as facet (facet.name)}
								<button
									type="button"
									class={`library-facet-chip ${tagFilter === facet.name ? "is-active" : ""}`}
									aria-pressed={tagFilter === facet.name}
									onclick={() => (tagFilter = tagFilter === facet.name ? null : facet.name)}
								>
									#{facet.name} · {facet.count}
								</button>
							{/each}
							{#if facets.notes > 0}
								<span class="library-facet-note">{facets.notes} note{facets.notes === 1 ? "" : "s"}</span>
							{/if}
							{#if kindFilter}
								<button
									type="button"
									class="library-facet-chip"
									onclick={() => (kindFilter = null)}
								>
									All kinds ✕
								</button>
							{/if}
						</div>
					{/if}
					{#each textHits as hit, index (`${hit.document_id}-${hit.page}-${index}`)}
						<button type="button" class="library-hit" onclick={() => openHit(hit)}>
							<span class="library-hit-top">
								<span class="library-hit-title">{hitDocTitle(hit)}</span>
								{#if hit.kind === "note"}
									<span class="library-hit-page">Note</span>
								{:else if hit.page !== null}
									<span class="library-hit-page">Page {hit.page + 1}</span>
								{:else}
									<span class="library-hit-page">Title match</span>
								{/if}
							</span>
							{#if hit.snippet}
								<span class="library-hit-snippet"><SearchSnippet text={hit.snippet} /></span>
							{/if}
						</button>
					{/each}
				</section>
			{/if}

			{#if filtered.length === 0}
				<div class="library-empty">
					<span class="library-empty-icon">
						<Icon name="book" size={26} />
					</span>
					{#if view === "trash"}
						<h2>Trash is empty</h2>
						<p>Nothing here. Documents you trash stay recoverable for 30 days.</p>
					{:else if documents.length === 0}
						<h2>No documents yet</h2>
						<p>
							Open a PDF and it joins your library here — with a content-addressed copy on this
							device. Your originals are never modified.
						</p>
						<button type="button" class="library-action" disabled={busy} onclick={onImportFile}>
							<Icon name="folder" size={14} /> Import a PDF
						</button>
					{:else}
						<h2>Nothing matches</h2>
						<p>No documents match the current search and filters.</p>
					{/if}
				</div>
			{:else if layout === "list"}
				<ul class={`library-list ${checkedCount > 0 ? "is-selection-active" : ""}`}>
					{#each filtered as doc (doc.id)}
						<li class={`library-row ${selectedId === doc.id ? "is-selected" : ""}`}>
							<input
								type="checkbox"
								class="library-row-select"
								aria-label={`Select ${docTitle(doc)}`}
								checked={checkedIds.has(doc.id)}
								onchange={(event) => toggleChecked(doc.id, event.currentTarget.checked)}
							/>
							<button
								type="button"
								class="library-row-main"
								data-doc-id={doc.id}
								tabindex={selectedId === doc.id ? 0 : -1}
								onclick={() => selectDoc(doc.id)}
								onfocus={() => {
									if (selectedId !== doc.id) selectDoc(doc.id);
								}}
								onkeydown={handleListKeydown}
								ondblclick={() => onOpenDocument(doc)}
								aria-label={`Select ${docTitle(doc)}`}
							>
								<span class="library-doc-icon">
									<DocThumbnail documentId={doc.id} kind={doc.kind} variant="tile" />
								</span>
								<span class="library-doc-copy">
									<span class="library-doc-title">{docTitle(doc)}</span>
									<span class="library-doc-meta">
										{docMeta(doc)} · opened {relTime(doc.last_opened_at)}
									</span>
								</span>
								<span class="library-doc-chips">
									{#if doc.needs_password}
										<span class="library-doc-badge"><Icon name="lock" size={11} /> Locked</span>
									{/if}
								</span>
							</button>
							{#if view === "library"}
								<div class="library-row-menu-wrap">
									<TooltipButton
										class="library-row-action library-row-menu-button"
										aria-label={`Actions for ${docTitle(doc)}`}
										label="Document actions"
										aria-expanded={rowMenuId === doc.id}
										aria-haspopup="menu"
										disabled={busy}
										onclick={(event) => toggleRowMenu(doc.id, event)}
									>
										<Icon name="more-horizontal" size={16} />
									</TooltipButton>
									{#if rowMenuId === doc.id && rowMenuPos}
										<div
											class="library-row-menu"
											role="menu"
											aria-label="Document actions"
											style={`left: ${rowMenuPos.x}px; top: ${rowMenuPos.y}px`}
										>
											<button
												type="button"
												role="menuitem"
												onclick={() => {
													rowMenuId = null;
													onOpenDocument(doc);
												}}
											>
												<Icon name="open" size={13} /> Open
											</button>
											{#if onOpenDocumentNewTab}
												<button
													type="button"
													role="menuitem"
													onclick={() => {
														rowMenuId = null;
														onOpenDocumentNewTab?.(doc);
													}}
												>
													<Icon name="plus" size={13} /> Open in new tab
												</button>
											{/if}
											{#if onOpenDocumentSplit}
												<button
													type="button"
													role="menuitem"
													onclick={() => {
														rowMenuId = null;
														onOpenDocumentSplit?.(doc);
													}}
												>
													<Icon name="grid" size={13} /> Open in split view
												</button>
											{/if}
											{#if canRenameDocument(doc)}
												<button
													type="button"
													role="menuitem"
													disabled={busy}
													onclick={() => {
														rowMenuId = null;
														requestRename(doc);
													}}
												>
													<Icon name="pencil" size={13} /> Rename
													<span class="library-menu-shortcut" aria-hidden="true">F2</span>
												</button>
											{/if}
											<div class="library-row-menu-divider"></div>
											<button
												type="button"
												role="menuitem"
												class="is-danger"
												disabled={busy}
												onclick={() => {
													rowMenuId = null;
													requestTrash([doc.id]);
												}}
											>
												<Icon name="trash" size={13} /> Move to trash
											</button>
										</div>
									{/if}
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{:else}
				<div class={`library-grid ${checkedCount > 0 ? "is-selection-active" : ""}`}>
					{#each filtered as doc (doc.id)}
						<article class={`library-card ${selectedId === doc.id ? "is-selected" : ""}`}>
							<input
								type="checkbox"
								class="library-card-select"
								aria-label={`Select ${docTitle(doc)}`}
								checked={checkedIds.has(doc.id)}
								onchange={(event) => toggleChecked(doc.id, event.currentTarget.checked)}
							/>
							<button
								type="button"
								class="library-card-main"
								data-doc-id={doc.id}
								tabindex={selectedId === doc.id ? 0 : -1}
								onclick={() => selectDoc(doc.id)}
								onfocus={() => {
									if (selectedId !== doc.id) selectDoc(doc.id);
								}}
								onkeydown={handleListKeydown}
								aria-label={`Select ${docTitle(doc)}`}
							>
								<DocThumbnail documentId={doc.id} kind={doc.kind} variant="cover" />
								<span class="library-card-title">{docTitle(doc)}</span>
								<span class="library-card-meta">
									{docMeta(doc)}<br />opened {relTime(doc.last_opened_at)}
								</span>
							</button>
						</article>
					{/each}
				</div>
			{/if}
		</div>
	</div>

	{#if selectedDoc}
		{@const doc = selectedDoc}
		<aside class="library-detail" aria-label="Document details">
			<div class="library-detail-head">
				<h2>{docTitle(doc)}</h2>
			</div>

			<dl class="library-detail-rows">
				{#if doc.kind === "pdf"}
					<div class="library-detail-row">
						<dt>Pages</dt>
						<dd>{doc.page_count}</dd>
					</div>
				{/if}
				{#if doc.file_size !== null}
					<div class="library-detail-row">
						<dt>Size</dt>
						<dd>{formatBytes(doc.file_size)}</dd>
					</div>
				{/if}
				{#if doc.author}
					<div class="library-detail-row">
						<dt>Author</dt>
						<dd>{doc.author}</dd>
					</div>
				{/if}
				{#if doc.extraction_quality !== null}
					<div class="library-detail-row">
						<dt>Extraction</dt>
						<dd title="Mean per-page text-extraction quality">
							{extractionLabel(doc.extraction_quality)}
						</dd>
					</div>
				{/if}
				{#if latestJob}
					<div class="library-detail-row">
						<dt>Indexing</dt>
						<dd class={latestJob.status === "done" ? "is-success" : ""}>
							{#if latestJob.status === "running"}
								{latestJob.pages_done}/{latestJob.pages_total} pages…
							{:else if latestJob.status === "done"}
								Indexed {latestJob.pages_total} pages · {relTime(latestJob.updated_at)}
							{:else}
								Failed{latestJob.error ? `: ${latestJob.error}` : ""}
							{/if}
						</dd>
					</div>
				{/if}
				{#if doc.origin === "created" || doc.has_linked_note}
					<div class="library-detail-row">
						<dt>Origin</dt>
						<dd>{doc.origin === "created" ? "Created in Hippocodex Notes" : "Imported"}</dd>
					</div>
				{:else}
					<div class="library-detail-row">
						<dt>Original name</dt>
						<dd title={doc.original_name}>{doc.original_name}</dd>
					</div>
				{/if}
				<div class="library-detail-row">
					<dt>Added</dt>
					<dd>{relTime(doc.created_at)}</dd>
				</div>
				<div class="library-detail-row">
					<dt>Last opened</dt>
					<dd>{relTime(doc.last_opened_at)}</dd>
				</div>
			</dl>

			<h3>Collections</h3>
			{#if doc.collections.length === 0}
				<p class="library-label-empty" style="margin-left:0">None for this document.</p>
			{:else}
				<div class="library-label-toggles">
					{#each collections.filter((label) => doc.collections.includes(label.name)) as label (label.id)}
						<button
							type="button"
							class="library-label-toggle is-on"
							aria-pressed={true}
							disabled={busy}
							onclick={() => onToggleDocumentCollection(doc.id, label.id, false)}
						>
							{label.name}
						</button>
					{/each}
				</div>
			{/if}

			<h3>Tags</h3>
			{#if doc.tags.length === 0}
				<p class="library-label-empty" style="margin-left:0">None for this document.</p>
			{:else}
				<div class="library-label-toggles">
					{#each tags.filter((label) => doc.tags.includes(label.name)) as label (label.id)}
						<button
							type="button"
							class="library-label-toggle is-on"
							aria-pressed={true}
							disabled={busy}
							onclick={() => onToggleDocumentTag(doc.id, label.id, false)}
						>
							{label.name}
						</button>
					{/each}
				</div>
			{/if}

			<div class="library-detail-actions">
				<button
					type="button"
					class="library-action library-action-primary"
					disabled={busy}
					onclick={() => onOpenDocument(doc)}
				>
					<Icon name="book" size={15} /> Open document
				</button>
				<button
					type="button"
					class="library-action"
					disabled={busy}
					onclick={() => onExportDocument(doc)}
				>
					<Icon name="save" size={14} /> Export a copy…
				</button>
				{#if view === "library"}
					<button
						type="button"
						class="library-action"
						disabled={busy}
						onclick={() => requestTrash([doc.id])}
					>
						<Icon name="trash" size={14} /> Move to trash
					</button>
				{:else}
					<button
						type="button"
						class="library-action"
						disabled={busy}
						onclick={() => onRestoreDocument(doc.id)}
					>
						<Icon name="restore" size={14} /> Restore
					</button>
					<button
						type="button"
						class="library-action is-danger"
						disabled={busy}
						onclick={() => requestDeleteForever([doc.id])}
					>
						<Icon name="trash" size={14} /> Delete permanently
					</button>
				{/if}
			</div>
		</aside>
	{/if}
		</div>
	</div>

	{#if confirmCopy}
		<ConfirmDialog
			open={confirmDialog !== null}
			eyebrow={confirmCopy.eyebrow}
			title={confirmCopy.title}
			body={confirmCopy.body}
			confirmLabel={confirmCopy.confirmLabel}
			danger={confirmCopy.danger}
			busy={busy}
			onConfirm={runConfirmed}
			onCancel={() => (confirmDialog = null)}
		/>
	{/if}

	{#if renameTarget}
		<RenameDialog
			open={renameTarget !== null}
			eyebrow="Library"
			title="Rename document"
			label="Title"
			description="This sets the library display name for the document. The stored file name does not change."
			initialValue={docTitle(renameTarget)}
			busy={busy}
			onConfirm={confirmRename}
			onCancel={() => (renameTarget = null)}
		/>
	{/if}
</div>
