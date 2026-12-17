<script lang="ts">
	import { onMount, onDestroy, untrack } from "svelte";
	import {
		EditorState,
		Plugin,
		PluginKey,
		Selection,
	NodeSelection,
	TextSelection,
		type Command,
		type Transaction,
	} from "prosemirror-state";
	import type { Node as ProseMirrorNode } from "prosemirror-model";
	import { EditorView } from "prosemirror-view";
	import { history, undo, redo, undoDepth, redoDepth } from "prosemirror-history";
	import { keymap } from "prosemirror-keymap";
	import {
		baseKeymap,
		chainCommands,
		toggleMark,
		setBlockType,
		wrapIn,
		lift,
		splitBlock,
	} from "prosemirror-commands";
		import {
		liftListItem,
		sinkListItem,
		splitListItem,
		wrapInList,
	} from "prosemirror-schema-list";
	import { gapCursor } from "prosemirror-gapcursor";
	import {
		InputRule,
		inputRules,
		textblockTypeInputRule,
		wrappingInputRule,
	} from "prosemirror-inputrules";
	import {
		columnResizing,
		tableEditing,
		addColumnAfter,
		addColumnBefore,
		addRowAfter,
		addRowBefore,
		deleteColumn,
		deleteRow,
		deleteTable,
		goToNextCell,
		isInTable,
		TableMap,
		TableView,
	} from "prosemirror-tables";
	import {
		NOTE_HIGHLIGHT_VALUES,
		editorSchema,
		codeBlockKeymap,
		codeHighlightPlugin,
		emptyLinePlaceholderPlugin,
		parseMarkdown,
		serializeMarkdown,
		taskCheckboxPlugin,
	} from "../lib/editor";
	import { renderMath } from "../lib/math";
	import FocusModeButton from "./FocusModeButton.svelte";
	import NotePropertiesDialog, {
		type LinkedDocumentMeta,
	} from "./NotePropertiesDialog.svelte";
	import NoteVersionsDialog from "./NoteVersionsDialog.svelte";
	import UnsavedChangesDialog from "./UnsavedChangesDialog.svelte";
	import MenuSelect, { type MenuSelectOption } from "./MenuSelect.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import Icon, { type IconName } from "./Icons.svelte";
	import SearchSnippet from "./SearchSnippet.svelte";
	import {
		createNote,
		deleteNote,
		trashNote,
		exportDocumentDialog,
		exportNote,
		getNote,
		getNoteVersion,
		importAttachmentFile,
		listNotes,
		pickImageFileDialog,
		saveAttachment,
		saveNote,
		searchLibrary,
		setNoteTags,
		type NoteSummary,
	} from "../lib/api";
	import { READING_WIDTHS, type NotesSettings } from "../lib/theme";

	import "../styles/notes.css";

	interface NotesViewProps {
		onToast: (message: string, tone?: "info" | "error") => void;
		notesSettings: NotesSettings;
		/** Search-hit deep link: select this note when it appears. */
		focusNote?: { id: string; nonce: number } | null;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
		onNotesSettingsChange?: (next: NotesSettings) => void;
		/** Library document id → collection names (for the list filter). */
		documentCollections?: Record<string, string[]>;
		/** Library document id → display metadata (Properties dialog). */
		documentMeta?: Record<string, LinkedDocumentMeta>;
		/** Open a linked library document in the split pane. */
		onOpenDocumentSplit?: (documentId: string) => void;
		/** Open this note in its own titlebar tab. */
		onOpenNoteInNewTab?: (noteId: string, label: string) => void;
		/** Shell-owned navigation guard: when the current note is dirty,
		 *  switching notes defers to the shell so the unsaved-changes
		 *  dialog can appear; the shell resumes by re-focusing the note
		 *  (via focusNote) once clean. Not used by embedded instances. */
		onNavigateNote?: (id: string) => void;
		/** Bumped by the shell whenever notes change anywhere (Library
		 *  trash/restore/delete, peer Notes instances); this instance
		 *  refreshes its list and drops a selection that vanished. */
		notesSyncVersion?: number;
		/** Report structural note changes made here (create/trash/
		 *  delete/tags) so the shell can re-sync Library + peers. */
		onNotesChanged?: () => void;
		/** Report unsaved-changes state so the shell can guard navigation
		 *  away from the Notes workspace (previous-build parity). */
		onDirtyChange?: (dirty: boolean, label?: string) => void;
		/** Register save/discard handlers for the shell's unsaved-close
		 *  dialog; unregistered (null) on destroy. */
		registerSaver?: (
			saver: { save: () => Promise<boolean>; discard: () => void } | null,
		) => void;
		/** Split-pane mode: show only this note (no list). The shell
		 *  guards dirty state itself, so onDirtyChange/registerSaver
		 *  are not passed for embedded instances. */
		embeddedNoteId?: string | null;
		/** Current note's title changed (tab label sync). */
		onNoteTitleChange?: (noteId: string, title: string) => void;
	}

	let {
		onToast,
		notesSettings,
		focusNote = null,
		focusMode = false,
		onToggleFocusMode,
		onNotesSettingsChange,
		documentCollections = {},
		documentMeta = {},
		onOpenDocumentSplit,
		onOpenNoteInNewTab,
		onNavigateNote,
		notesSyncVersion = 0,
		onNotesChanged,
		onDirtyChange,
		registerSaver,
		embeddedNoteId = null,
		onNoteTitleChange,
	}: NotesViewProps = $props();

	// Rich-text (ProseMirror) editing with Markdown as canonical storage:
	// the editor serializes to Markdown on change and the same debounced,
	// revision-checked autosave path persists it. There is deliberately
	// no Source/Preview mode for notes — rich text is the only surface
	// (Reading merely locks editing).
	const AUTOSAVE_MS = 700;

	let notes = $state<NoteSummary[]>([]);
	let selectedId = $state<string | null>(null);
	let draft = $state("");
	let savedBody = $state("");
	let revision = $state(0);
	let editing = $state(true);
	let search = $state("");

	// Content search: the notes bar also matches bodies via the library
	// FTS index (notes ride it with origin='note'), debounced like the
	// library search. Maps note id → first snippet for body-only hits.
	let noteBodyHits = $state<Record<string, string>>({});
	$effect(() => {
		const q = search.trim();
		if (!q) {
			if (Object.keys(noteBodyHits).length > 0) noteBodyHits = {};
			return;
		}
		let cancelled = false;
		const timer = setTimeout(() => {
			searchLibrary(q)
				.then((hits) => {
					if (cancelled) return;
					const map: Record<string, string> = {};
					for (const hit of hits) {
						if (hit.kind === "note" && hit.snippet && !(hit.document_id in map)) {
							map[hit.document_id] = hit.snippet;
						}
					}
					noteBodyHits = map;
				})
				.catch(() => {
					if (!cancelled) noteBodyHits = {};
				});
		}, 200);
		return () => {
			cancelled = true;
			clearTimeout(timer);
		};
	});
	let sort = $state<"newest" | "oldest" | "title">("newest");
	const ALL_COLLECTIONS = "__all__";
	let selectedCollection = $state(ALL_COLLECTIONS);
	let collectionMenuOpen = $state(false);
	let selectedCreatedAt = $state<number | null>(null);
	let selectedTags = $state<string[]>([]);
	let newTag = $state("");
	let savingTags = $state(false);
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
	let rowConfirmDeleteId = $state<string | null>(null);
	let propertiesNote = $state<import("../lib/api").Note | null>(null);
	let versionsDialogOpen = $state(false);

	let saving = $state(false);
	let confirmDelete = $state(false);
	// svelte-ignore state_referenced_locally -- the setting is the initial visibility only; the toggle owns it afterwards
	const initialListVisible = notesSettings.showNoteListByDefault;
	let listVisible = $state(initialListVisible);

	// Resizable note list (previous-build defaults: 340px, 220–520px,
	// editor minimum 320px), persisted like the sidebar width.
	const NOTES_LIST_MIN_WIDTH = 220;
	const NOTES_LIST_MAX_WIDTH = 520;
	const NOTES_EDITOR_MIN_WIDTH = 320;
	const NOTES_LIST_WIDTH_KEY = "hippocodex.notesListWidth.v1";
	const NOTES_LIST_DEFAULT_WIDTH = 340;
	let workspaceEl = $state<HTMLDivElement | null>(null);

	function clampNotesListWidth(w: number): number {
		const total = workspaceEl?.clientWidth ?? w + NOTES_EDITOR_MIN_WIDTH;
		const max = Math.max(
			NOTES_LIST_MIN_WIDTH,
			Math.min(NOTES_LIST_MAX_WIDTH, total - NOTES_EDITOR_MIN_WIDTH),
		);
		return Math.min(max, Math.max(NOTES_LIST_MIN_WIDTH, w));
	}
	function storedListWidth(): number {
		try {
			const n = Number(window.localStorage.getItem(NOTES_LIST_WIDTH_KEY));
			return Number.isFinite(n) && n > 0
				? clampNotesListWidth(n)
				: NOTES_LIST_DEFAULT_WIDTH;
		} catch {
			return NOTES_LIST_DEFAULT_WIDTH;
		}
	}
	let listWidth = $state(storedListWidth());
	let listResizing = $state(false);
	let listDrag: { startX: number; startWidth: number } | null = null;
	const maxListWidth = $derived.by(() => {
		void listWidth;
		const total =
			workspaceEl?.clientWidth ?? listWidth + NOTES_EDITOR_MIN_WIDTH;
		return Math.max(
			NOTES_LIST_MIN_WIDTH,
			Math.min(NOTES_LIST_MAX_WIDTH, total - NOTES_EDITOR_MIN_WIDTH),
		);
	});
	$effect(() => {
		try {
			window.localStorage.setItem(NOTES_LIST_WIDTH_KEY, String(listWidth));
		} catch {
			/* storage may be unavailable */
		}
	});

	function beginListResize(event: PointerEvent) {
		if (!listVisible) return;
		event.preventDefault();
		listResizing = true;
		listDrag = { startX: event.clientX, startWidth: listWidth };
		window.addEventListener("pointermove", handleListResizeMove);
		window.addEventListener("pointerup", handleListResizeEnd);
		window.addEventListener("pointercancel", handleListResizeEnd);
	}
	function handleListResizeMove(event: PointerEvent) {
		if (!listDrag) return;
		listWidth = clampNotesListWidth(
			listDrag.startWidth + event.clientX - listDrag.startX,
		);
	}
	function handleListResizeEnd() {
		if (!listDrag) return;
		listDrag = null;
		listResizing = false;
		window.removeEventListener("pointermove", handleListResizeMove);
		window.removeEventListener("pointerup", handleListResizeEnd);
		window.removeEventListener("pointercancel", handleListResizeEnd);
	}
	function resizeListKeyboard(event: KeyboardEvent) {
		if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
		event.preventDefault();
		listWidth = clampNotesListWidth(
			listWidth + (event.key === "ArrowLeft" ? -16 : 16),
		);
	}
	let saveTimer: ReturnType<typeof setTimeout> | null = null;
	let editorHost = $state<HTMLDivElement | null>(null);
	let editorView: EditorView | null = null;
	let editorTick = $state(0);
	let bubblePos = $state<{ x: number; y: number; below: boolean } | null>(null);
	// The bubble formatter must not appear mid-drag: it is suppressed
	// while the pointer is down inside the editor and only shown once
	// the selection has settled (pointer released + a short quiet
	// period with no further selection changes).
	let bubblePointerDown = $state(false);
	let bubbleSettleTimer: ReturnType<typeof setTimeout> | null = null;
	interface SlashMenuState {
		query: string;
		from: number;
		to: number;
		active: number;
		x: number;
		y: number;
	}
	let slashMenu = $state<SlashMenuState | null>(null);

	// /math + Insert-menu popup: write LaTeX in a small floating editor
	// first; confirming inserts inline math or a math block (by kind)
	// at the captured caret position.
	let mathPopup = $state<{
		pos: number;
		x: number;
		y: number;
		kind: "inline" | "block";
	} | null>(null);

	function openMathPopup(kind: "inline" | "block") {
		const view = editorView;
		if (!view) return;
		const pos = view.state.selection.from;
		const coords = view.coordsAtPos(pos);
		mathDraft = "";
		mathPopup = { pos, x: coords.left, y: coords.bottom, kind };
	}
	let mathDraft = $state("");
	let mathInputEl = $state<HTMLTextAreaElement | null>(null);
	$effect(() => {
		if (mathPopup) mathInputEl?.focus();
	});

	// Toolbar menus (replicated from the previous build's notes toolbar):
	// Insert menu with a Table flyout + grid picker, and a More-formatting
	// menu. One open at a time; outside pointerdown or Escape closes.
	let toolbarMenu = $state<"insert" | "formatting" | "more" | null>(null);

	let tableSubmenuOpen = $state(false);
	let tablePickerOpen = $state(false);
	let tablePickerSelection = $state({ rows: 3, columns: 3 });
	const undoAvailable = $derived.by(() => {
		void editorTick;
		return !!editorView && undoDepth(editorView.state) > 0;
	});
	const redoAvailable = $derived.by(() => {
		void editorTick;
		return !!editorView && redoDepth(editorView.state) > 0;
	});

	const SORT_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "newest", label: "Newest first" },
		{ value: "oldest", label: "Oldest first" },
		{ value: "title", label: "Name A–Z" },
	];

	const READING_WIDTH_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "comfortable", label: "Comfortable", description: "Centred readable column ≈ 896px" },
		{ value: "wide", label: "Wide", description: "Expanded centred width ≈ 1152px" },
		{ value: "full", label: "Full width", description: "Uses the whole editor pane" },
	];

	const FONT_SIZE_OPTIONS: MenuSelectOption<string>[] = [11, 12, 13, 14, 15, 16, 18, 20].map(
		(n) => ({ value: String(n), label: `${n} px` }),
	);

	const COLOR_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "default", label: "Default color", swatch: "var(--ink)" },
		{ value: "ink", label: "Ink", swatch: "#20212a" },
		{ value: "accent", label: "Accent", swatch: "#5b6ee1" },
		{ value: "warm", label: "Warm", swatch: "#c2693b" },
		{ value: "muted", label: "Muted", swatch: "#8a8b96" },
		{ value: "red", label: "Red", swatch: "#c94f5b" },
		{ value: "green", label: "Green", swatch: "#2f8f6b" },
		{ value: "blue", label: "Blue", swatch: "#2f6fb5" },
		{ value: "purple", label: "Purple", swatch: "#8a5fb0" },
		{ value: "orange", label: "Orange", swatch: "#c47a24" },
	];

	const HIGHLIGHT_OPTIONS: MenuSelectOption<string>[] = NOTE_HIGHLIGHT_VALUES.map((v) => ({
		value: v,
		label: `${v[0].toUpperCase()}${v.slice(1)}`,
		swatch: `var(--note-highlight-${v})`,
	}));

	const STYLE_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "normal", label: "Normal" },
		{ value: "heading1", label: "Heading 1" },
		{ value: "heading2", label: "Heading 2" },
		{ value: "heading3", label: "Heading 3" },
		{ value: "quote", label: "Quote" },
		{ value: "code", label: "Code block" },
	];

	function closeToolbarMenus() {
		toolbarMenu = null;
		tableSubmenuOpen = false;
		tablePickerOpen = false;
	}

	function toggleToolbarMenu(menu: "insert" | "formatting" | "more") {
		tableSubmenuOpen = false;
		tablePickerOpen = false;
		toolbarMenu = toolbarMenu === menu ? null : menu;
	}

	$effect(() => {
		if (!rowMenuId) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!((event.target as Element).closest(".notes-row-menu-wrap"))) {
				rowMenuId = null;
				rowConfirmDeleteId = null;
			}
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				rowMenuId = null;
				rowMenuPos = null;
				rowConfirmDeleteId = null;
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

	$effect(() => {
		if (!toolbarMenu) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!(event.target as Element).closest(".notes-menu-wrap")) closeToolbarMenus();
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		return () => window.removeEventListener("pointerdown", onPointerDown, true);
	});

	function toggleTypewriterMode() {
		onNotesSettingsChange?.({
			...notesSettings,
			typewriterMode: !notesSettings.typewriterMode,
		});
		// When turning it on, immediately settle the caret line to
		// mid-screen (the padding alone only helps once scrolled).
		if (!notesSettings.typewriterMode) requestAnimationFrame(() => centerCaretLine());
	}

	function handleWindowKeys(event: KeyboardEvent) {
		// Manual save from anywhere in the Notes workspace (the editor
		// keymap covers editor focus; this covers title/tag inputs).
		if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
			event.preventDefault();
			void persist();
			return;
		}
		// Typewriter mode toggle (Ctrl+T), anywhere in Notes.
		if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "t") {
			event.preventDefault();
			toggleTypewriterMode();
			return;
		}
		// The editor's own Escape handling dismisses the slash menu first;
		// toolbar menus close next; only an unadorned Escape leaves focus mode.
		if (event.key === "Escape" && toolbarMenu) {
			closeToolbarMenus();
			return;
		}
		if (event.key === "Escape" && focusMode && !slashMenu) onToggleFocusMode?.();
	}
	let suppressEditorSync = false;
	let lastSyncedDraft: string | null = null;

	const FONT_FAMILIES: Record<string, string> = {
		system: "var(--font-ui)",
		serif: "var(--font-serif)",
		sans: "var(--font-ui)",
		mono: "var(--font-mono)",
		handwriting: "var(--font-handwriting)",
		inter: '"Inter", ui-sans-serif, system-ui, sans-serif',
		"google-sans": '"Google Sans", ui-sans-serif, system-ui, sans-serif',
	};
	const editorStyle = $derived(
		`font-family: ${FONT_FAMILIES[notesSettings.fontFamily]}; font-size: ${notesSettings.fontSize}px; line-height: ${notesSettings.lineHeight}; --notes-reading-width: ${READING_WIDTHS[notesSettings.readingWidth]}`,
	);

	const dirty = $derived(selectedId !== null && draft !== savedBody);
	// Unsaved-changes confirmation (previous-build parity): closing the
	// current note (switching or creating) while dirty asks first.
	let pendingNoteNav = $state<(() => Promise<void>) | null>(null);
	const unsavedSources = $derived([
		notes.find((n) => n.id === selectedId)?.title || "Untitled note",
	]);

	async function closeCurrentNote(action: () => Promise<void>): Promise<void> {
		if (!dirty) {
			await action();
			return;
		}
		pendingNoteNav = action;
	}

	async function saveAndContinueNote() {
		const action = pendingNoteNav;
		if (!action) return;
		if (await persist()) {
			pendingNoteNav = null;
			await action();
		}
	}

	function discardAndContinueNote() {
		const action = pendingNoteNav;
		pendingNoteNav = null;
		discardChanges();
		void action?.();
	}

	// Report dirty state + save handlers to the shell for navigation guards.
	$effect(() => {
		onDirtyChange?.(dirty, unsavedSources[0]);
	});

	onMount(() => {
		registerSaver?.({ save: persist, discard: discardChanges });
	});
	const wordCount = $derived(draft.trim() ? draft.trim().split(/\s+/).length : 0);
	const collectionNames = $derived.by(() => {
		const names = new Set<string>();
		for (const cols of Object.values(documentCollections)) {
			for (const c of cols) names.add(c);
		}
		return [...names].sort((a, b) => a.localeCompare(b));
	});
	const displayCollection = (name: string) =>
		name === ALL_COLLECTIONS ? "All notes" : name;
	const collectionNoteCount = $derived.by(() => {
		if (selectedCollection === ALL_COLLECTIONS) return notes.length;
		return notes.filter((n) =>
			n.document_id
				? (documentCollections[n.document_id] ?? []).includes(selectedCollection)
				: false,
		).length;
	});
	const visibleNotes = $derived.by(() => {
		let list = notes;
		if (selectedCollection !== ALL_COLLECTIONS) {
			list = list.filter((n) =>
				n.document_id
					? (documentCollections[n.document_id] ?? []).includes(selectedCollection)
					: false,
			);
		}
		const q = search.trim().toLowerCase();
		if (q) {
			list = list.filter(
				(n) =>
					n.title.toLowerCase().includes(q) ||
					n.tags.some((t) => t.toLowerCase().includes(q)) ||
					noteBodyHits[n.id] !== undefined,
			);
		}
		const sorted = [...list];
		if (sort === "title") {
			sorted.sort((a, b) => a.title.localeCompare(b.title));
		} else if (sort === "oldest") {
			sorted.sort((a, b) => a.updated_at - b.updated_at || a.id.localeCompare(b.id));
		} else {
			sorted.sort((a, b) => b.updated_at - a.updated_at || a.id.localeCompare(b.id));
		}
		return sorted;
	});
	const selectedSummary = $derived(notes.find((n) => n.id === selectedId) ?? null);
	const selectedTitle = $derived(notes.find((n) => n.id === selectedId)?.title ?? "Note");

	// Keep the shell's note tab label in sync with renames (title is
	// derived from the first heading on save).
	$effect(() => {
		if (selectedId && selectedSummary?.title) {
			onNoteTitleChange?.(selectedId, selectedSummary.title);
		}
	});
	function toastError(cause: unknown) {
		onToast(cause instanceof Error ? cause.message : String(cause), "error");
	}

	async function refreshList() {
		notes = await listNotes();
	}

	/** Re-sync after a notes change elsewhere (Library or a peer pane):
	 *  refresh summaries, and if the selected note was trashed/deleted
	 *  there, drop the draft instead of editing a zombie. Embedded
	 *  instances show the empty state; the main list moves on. */
	async function syncFromExternal() {
		try {
			await refreshList();
		} catch {
			return;
		}
		if (!selectedId || notes.some((n) => n.id === selectedId)) return;
		selectedId = null;
		draft = "";
		savedBody = "";
		revision = 0;
		selectedCreatedAt = null;
		selectedTags = [];
		confirmDelete = false;
		syncEditorFromDraft();
		if (!embeddedNoteId && notes[0]) await loadSelected(notes[0].id);
	}

	let seenSyncVersion = untrack(() => notesSyncVersion);
	$effect(() => {
		if (notesSyncVersion === seenSyncVersion) return;
		seenSyncVersion = notesSyncVersion;
		void syncFromExternal();
	});

	async function restoreVersion(version: number) {
		if (!selectedId) return;
		try {
			const body = await getNoteVersion(selectedId, version);
			if (body === null) return;
			confirmDelete = false;
			draft = body;
			syncEditorFromDraft();
		} catch (cause) {
			toastError(cause);
		}
	}

	async function persistTags(next: string[]) {
		if (!selectedId) return;
		savingTags = true;
		try {
			const saved = await setNoteTags(selectedId, next);
			selectedTags = saved;
			notes = notes.map((n) => (n.id === selectedId ? { ...n, tags: saved } : n));
			onNotesChanged?.();
		} catch (cause) {
			toastError(cause);
			await loadSelected(selectedId);
		} finally {
			savingTags = false;
		}
	}

	function commitTag() {
		const cleaned = newTag.trim().replace(/^#/, "").trim();
		newTag = "";
		if (!cleaned || !selectedId) return;
		if (selectedTags.some((t) => t.toLowerCase() === cleaned.toLowerCase())) return;
		const next = [...selectedTags, cleaned];
		selectedTags = next;
		void persistTags(next);
	}

	function removeTag(tag: string) {
		if (!selectedId) return;
		const next = selectedTags.filter((t) => t !== tag);
		selectedTags = next;
		void persistTags(next);
	}

	async function openPropertiesFor(id: string) {
		try {
			propertiesNote = await getNote(id);
		} catch (cause) {
			toastError(cause);
		}
	}

	async function openVersionsFor(id: string) {
		if (id !== selectedId) await selectNote(id);
		versionsDialogOpen = true;
	}

	function discardChanges() {
		if (saveTimer) {
			clearTimeout(saveTimer);
			saveTimer = null;
		}
		confirmDelete = false;
		draft = savedBody;
	}

	async function persist(): Promise<boolean> {
		if (!selectedId || draft === savedBody) return true;
		if (saving) return false;
		saving = true;
		try {
			const saved = await saveNote(selectedId, draft, revision, notesSettings.maxVersions);
			revision = saved.revision;
			savedBody = saved.body;
			notes = notes.map((n) =>
				n.id === saved.id ? { ...n, title: saved.title, revision: saved.revision, updated_at: saved.updated_at } : n,
			);
			notes.sort((a, b) => b.updated_at - a.updated_at);
			return true;
		} catch (cause) {
			// Stale revision or oversized body: reload the stored text
			// instead of clobbering newer content.
			toastError(cause);
			await loadSelected(selectedId);
			return false;
		} finally {
			saving = false;
		}
	}

	function scheduleAutosave() {
		if (!notesSettings.autosave) return;
		if (saveTimer) clearTimeout(saveTimer);
		saveTimer = setTimeout(() => void persist(), AUTOSAVE_MS);
	}

	async function loadSelected(id: string) {
		// Start each note at the top: the scroll container outlives the
		// per-note EditorView, so a retained scrollTop from the previous
		// note otherwise leaves an ever-growing blank gap at the top.
		workspaceEl?.querySelector(".notes-rich")?.scrollTo(0, 0);
		const note = await getNote(id);
		if (!note) {
			selectedId = null;
			draft = "";
			savedBody = "";
			revision = 0;
			selectedCreatedAt = null;
			selectedTags = [];
			return;
		}
		selectedId = note.id;
		draft = note.body;
		savedBody = note.body;
		revision = note.revision;
		selectedCreatedAt = note.created_at;
		selectedTags = note.tags ?? [];
		confirmDelete = false;
		editing = notesSettings.defaultMode !== "reading";
		syncEditorFromDraft();
	}

	async function selectNote(id: string) {
		if (id === selectedId) return;
		if (onNavigateNote && dirty) {
			onNavigateNote(id);
			return;
		}
		await closeCurrentNote(async () => {
			if (saveTimer) clearTimeout(saveTimer);
			saveTimer = null;
			try {
				await loadSelected(id);
			} catch (cause) {
				toastError(cause);
			}
		});
	}

	async function createNew() {
		await closeCurrentNote(async () => {
			if (saveTimer) clearTimeout(saveTimer);
			saveTimer = null;
			const id = typeof crypto !== "undefined" && "randomUUID" in crypto
				? crypto.randomUUID()
				: `note-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
			try {
				const note = await createNote(id, "# Untitled\n\n");
				await refreshList();
				await loadSelected(note.id);
				onNotesChanged?.();
				editing = notesSettings.defaultMode !== "reading";
			} catch (cause) {
				toastError(cause);
			}
		});
	}

	async function deleteNoteById(id: string) {
		const wasSelected = id === selectedId;
		try {
			await deleteNote(id);
			rowConfirmDeleteId = null;
			rowMenuId = null;
			if (wasSelected) {
				selectedId = null;
				draft = "";
				savedBody = "";
				revision = 0;
				selectedCreatedAt = null;
				selectedTags = [];
				confirmDelete = false;
			}
			await refreshList();
			if (wasSelected && notes[0]) await loadSelected(notes[0].id);
			onNotesChanged?.();
			onToast(`Note deleted.`);
		} catch (cause) {
			toastError(cause);
		}
	}

	async function trashNoteById(id: string) {
		const wasSelected = id === selectedId;
		try {
			await trashNote(id);
			rowConfirmDeleteId = null;
			rowMenuId = null;
			if (wasSelected) {
				selectedId = null;
				draft = "";
				savedBody = "";
				revision = 0;
				selectedCreatedAt = null;
				selectedTags = [];
				confirmDelete = false;
			}
			await refreshList();
			if (wasSelected && notes[0]) await loadSelected(notes[0].id);
			onNotesChanged?.();
			onToast(`Note moved to trash.`);
		} catch (cause) {
			toastError(cause);
		}
	}

	async function removeSelected() {
		if (selectedId) await deleteNoteById(selectedId);
	}

	async function exportNoteById(id: string) {
		if (id === selectedId && dirty) await persist();
		try {
			const title = notes.find((n) => n.id === id)?.title || "note";
			const dest = await exportDocumentDialog(`${title}.md`);
			if (!dest) return;
			await exportNote(id, dest);
			onToast("Note exported.");
		} catch (cause) {
			toastError(cause);
		}
	}

	async function exportSelected() {
		if (selectedId) await exportNoteById(selectedId);
	}

	function formatDateOnly(unixSecs: number): string {
		return new Date(unixSecs * 1000).toLocaleDateString(undefined, {
			month: "short",
			day: "numeric",
			year: "numeric",
		});
	}

	function formatWhen(unixSecs: number): string {
		return new Date(unixSecs * 1000).toLocaleDateString(undefined, {
			month: "short",
			day: "numeric",
			hour: "2-digit",
			minute: "2-digit",
		});
	}

	function markRule(
		regexp: RegExp,
		mark: import("prosemirror-model").MarkType,
	): InputRule {
		return new InputRule(regexp, (state, match, start, end) => {
			const text = match.slice(1).find((g) => g !== undefined);
			if (!text) return null;
			const marker = match[0];
			const textStart = start + marker.indexOf(text);
			const textEnd = textStart + text.length;
			const tr = state.tr.addMark(textStart, textEnd, mark.create());
			tr.delete(textEnd, end);
			tr.delete(start, textStart);
			return tr;
		});
	}

	interface SlashItem {
		id: string;
		label: string;
		hint: string;
		icon: IconName;
		/** Render a separator before this item (group boundary). */
		divider?: boolean;
		apply: (view: EditorView) => void;
	}

	const SLASH_ITEMS: SlashItem[] = [
		{ id: "h1", label: "Heading 1", hint: "#", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 1 })(v.state, v.dispatch.bind(v)) },
		{ id: "h2", label: "Heading 2", hint: "##", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 2 })(v.state, v.dispatch.bind(v)) },
		{ id: "h3", label: "Heading 3", hint: "###", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 3 })(v.state, v.dispatch.bind(v)) },
		{ id: "bullet", label: "Bullet list", hint: "•", icon: "list", divider: true, apply: () => toggleList("bullet") },
		{ id: "ordered", label: "Numbered list", hint: "1.", icon: "list-ordered", apply: () => toggleList("ordered") },
		{ id: "task", label: "Task list", hint: "☑", icon: "list-check", apply: () => toggleTaskList() },
		{ id: "table", label: "Table", hint: "3×2", icon: "table", divider: true, apply: () => insertTableSized(3, 2) },
		{ id: "table-row-below", label: "Table row below", hint: "", icon: "chevron-down", apply: (v) => runCommand((st, di) => addRowAfter(st, di)) },
		{ id: "table-col-right", label: "Table column right", hint: "", icon: "arrow-right", apply: (v) => runCommand((st, di) => addColumnAfter(st, di)) },
		{ id: "table-delete-row", label: "Delete table row", hint: "", icon: "trash", apply: (v) => runCommand((st, di) => deleteRow(st, di)) },
		{ id: "table-delete-col", label: "Delete table column", hint: "", icon: "trash", apply: (v) => runCommand((st, di) => deleteColumn(st, di)) },
		{ id: "table-delete", label: "Delete table", hint: "", icon: "trash", apply: (v) => runCommand((st, di) => deleteTable(st, di)) },
		{ id: "quote", label: "Quote", hint: "❝", icon: "align-left", divider: true, apply: () => toggleBlockquote() },
		{ id: "code", label: "Code block", hint: "</>", icon: "code", apply: (v) => setBlockType(editorSchema.nodes.code_block)(v.state, v.dispatch.bind(v)) },
		{
			id: "math",
			label: "Math",
			hint: "∑",
			icon: "sigma",
			apply: () => openMathPopup("inline"),
		},
		{
			id: "divider",
			label: "Divider",
			hint: "—",
			icon: "more-horizontal",
			apply: (v) => v.dispatch(v.state.tr.replaceSelectionWith(editorSchema.nodes.horizontal_rule.create())),
		},
		{ id: "link", label: "Link", hint: "⌘K", icon: "link", divider: true, apply: () => toggleLink() },
		{ id: "image", label: "Image", hint: "img", icon: "image", apply: () => void insertImageFromPicker() },
	];

	function slashHighlight(label: string, query: string): [string, string, string] | null {
		const q = query.trim().toLowerCase();
		if (!q) return null;
		const idx = label.toLowerCase().indexOf(q);
		if (idx < 0) return null;
		return [label.slice(0, idx), label.slice(idx, idx + q.length), label.slice(idx + q.length)];
	}

	let slashOptionRefs = $state<(HTMLButtonElement | null)[]>([]);
	$effect(() => {
		if (slashMenu) slashOptionRefs[slashMenu.active]?.scrollIntoView({ block: "nearest" });
	});

	function filteredSlashItems(query: string): SlashItem[] {
		const q = query.toLowerCase();
		if (!q) return SLASH_ITEMS;
		return SLASH_ITEMS.filter((item) => item.label.toLowerCase().includes(q));
	}

	function applySlashItem(item: SlashItem) {
		const view = editorView;
		const menu = slashMenu;
		if (!view || !menu) return;
		slashMenu = null;
		view.dispatch(view.state.tr.delete(menu.from, menu.to));
		item.apply(view);
		view.focus();
	}

	function confirmMathPopup() {
		const view = editorView;
		const pop = mathPopup;
		if (!view || !pop) return;
		const latex = mathDraft.trim();
		mathPopup = null;
		mathDraft = "";
		if (latex) {
			// Inline math lives in the text flow ($…$); a math block is
			// a displayed equation on its own line. Both insert at the
			// captured caret position.
			const node =
				pop.kind === "block"
					? editorSchema.nodes.math_block.create({ latex })
					: editorSchema.nodes.math_inline.create({ latex });
			const at = Math.min(pop.pos, view.state.doc.content.size);
			const tr = view.state.tr.setSelection(TextSelection.create(view.state.doc, at));
			tr.replaceSelectionWith(node);
			view.dispatch(tr);
		}
		view.focus();
	}

	function cancelMathPopup() {
		const view = editorView;
		const pop = mathPopup;
		if (!view || !pop) return;
		mathPopup = null;
		mathDraft = "";
		// Restore the typed slash text so cancelling is lossless.
		const at = Math.min(pop.pos, view.state.doc.content.size);
		view.dispatch(view.state.tr.insertText("/math", at));
		view.focus();
	}

	function onMathPopupKeydown(e: KeyboardEvent) {
		if (e.key === "Enter" && !e.shiftKey) {
			e.preventDefault();
			confirmMathPopup();
		} else if (e.key === "Escape") {
			e.preventDefault();
			cancelMathPopup();
		}
	}

	const slashKey = new PluginKey("hippo-slash");
	type SlashField = { query: string; from: number; to: number; dismissed: boolean } | null;

	function computeSlash(state: EditorState): SlashField {
		if (!editing) return null;
		const sel = state.selection;
		if (!sel.empty) return null;
		const parent = sel.$from.parent;
		if (parent.type.name !== "paragraph") return null;
		const before = parent.textBetween(0, sel.$from.parentOffset);
		const m = /(?:^|\s)\/([A-Za-z]*)$/.exec(before);
		if (!m) return null;
		return { query: m[1], from: sel.from - (m[1].length + 1), to: sel.from, dismissed: false };
	}

	function slashMenuPlugin(): Plugin<SlashField> {
		return new Plugin<SlashField>({
			key: slashKey,
			state: {
				init: () => null,
				apply(tr, value, _oldState, newState) {
					const current = computeSlash(newState);
					if (tr.getMeta(slashKey) === "dismiss" && current) {
						return { ...current, dismissed: true };
					}
					if (
						value?.dismissed &&
						current &&
						current.from === value.from &&
						current.query === value.query
					) {
						return value;
					}
					return current;
				},
			},
			props: {
				handleKeyDown(view, event) {
					const menu = slashMenu;
					if (!menu) return false;
					// Leave modified keys to the keymaps below (word jumps,
					// Shift+Enter hard breaks, …).
					if (event.ctrlKey || event.metaKey || event.altKey) return false;
					const items = filteredSlashItems(menu.query);
					if (event.key === "ArrowDown" && items.length) {
						event.preventDefault();
						slashMenu = { ...menu, active: (menu.active + 1) % items.length };
						return true;
					}
					if (event.key === "ArrowUp" && items.length) {
						event.preventDefault();
						slashMenu = {
							...menu,
							active: (menu.active - 1 + items.length) % items.length,
						};
						return true;
					}
					if (event.key === "Enter" && !event.shiftKey && items.length) {
						event.preventDefault();
						applySlashItem(items[Math.min(menu.active, items.length - 1)]);
						return true;
					}
					if (event.key === "Escape") {
						event.preventDefault();
						view.dispatch(view.state.tr.setMeta(slashKey, "dismiss"));
						return true;
					}
					return false;
				},
			},
			view(editorView) {
				return {
					update(view) {
						const field = slashKey.getState(view.state);
						if (!field || field.dismissed) {
							if (slashMenu) slashMenu = null;
							return;
						}
						const items = filteredSlashItems(field.query);
						if (items.length === 0) {
							if (slashMenu) slashMenu = null;
							return;
						}
						const coords = view.coordsAtPos(field.from);
						const next: SlashMenuState = {
							query: field.query,
							from: field.from,
							to: field.to,
							active: slashMenu && slashMenu.from === field.from && slashMenu.query === field.query
								? Math.min(slashMenu.active, items.length - 1)
								: 0,
							// Keep the menu inside the viewport (previous-build clamping).
							x: Math.max(8, Math.min(coords.left, window.innerWidth - 248)),
							y: Math.max(8, Math.min(coords.bottom, window.innerHeight - 340)),
						};
						if (
							!slashMenu ||
							slashMenu.query !== next.query ||
							slashMenu.from !== next.from ||
							slashMenu.x !== next.x ||
							slashMenu.y !== next.y ||
							slashMenu.active !== next.active
						) {
							slashMenu = next;
						}
					},
				};
			},
		});
	}

	// Previous-build table node view: TableView plus floating append
	// controls (+ Row / + Column at the table end) and a ⋯ options menu
	// (insert/delete row/column/table). Registered via
	// columnResizing({ View }) — its factory uses `new`, unlike a direct
	// nodeViews entry (which PM calls as a plain function). Controls
	// only appear while the caret is inside the table (is-active class,
	// maintained by tableActivePlugin below).
	const liveTableViews = new Set<NotesTableView>();

	class NotesTableView extends TableView {
		private viewRef: EditorView | null;
		private menu: HTMLDivElement;
		private menuButton: HTMLButtonElement;
		private controlsEl: HTMLDivElement;
		private onDocPointerDown: ((event: PointerEvent) => void) | null = null;

		constructor(node: ProseMirrorNode, defaultCellMinWidth: number, view?: EditorView) {
			super(node, defaultCellMinWidth);
			liveTableViews.add(this);
			this.viewRef = view ?? null;
			const controls = document.createElement("div");
			controls.className = "md-table-controls";
			this.controlsEl = controls;
			controls.append(
				this.controlButton("+ Row", "Add row at the end of the table", () =>
					this.appendRow(),
				),
				this.controlButton("+ Column", "Add column at the end of the table", () =>
					this.appendColumn(),
				),
			);
			this.menuButton = this.controlButton("⋯", "Table options", () =>
				this.toggleMenu(),
			);
			this.menuButton.setAttribute("aria-label", "Table options");
			this.menuButton.setAttribute("aria-haspopup", "menu");
			this.menuButton.setAttribute("aria-expanded", "false");
			controls.append(this.menuButton);
			this.menu = this.buildMenu();
			this.dom.append(controls, this.menu);
			this.dom.addEventListener("contextmenu", this.onTableContextMenu);
		}

		private controlButton(
			label: string,
			title: string,
			run: () => void,
		): HTMLButtonElement {
			const b = document.createElement("button");
			b.type = "button";
			b.className = "md-table-control-button";
			b.textContent = label;
			b.title = title;
			b.setAttribute("aria-label", title);
			b.addEventListener("mousedown", (e) => e.preventDefault());
			b.addEventListener("click", (e) => {
				e.preventDefault();
				run();
			});
			return b;
		}

		private buildMenu(): HTMLDivElement {
			const menu = document.createElement("div");
			menu.className = "md-table-options-menu";
			menu.setAttribute("role", "menu");
			menu.setAttribute("aria-label", "Table options");
			menu.hidden = true;
			const groups: Array<Array<[string, Command, boolean, string]>> = [
				[
					["Insert row above", addRowBefore, false, "plus"],
					["Insert row below", addRowAfter, false, "plus"],
					["Delete row", deleteRow, true, "minus"],
				],
				[
					["Insert column left", addColumnBefore, false, "plus"],
					["Insert column right", addColumnAfter, false, "plus"],
					["Delete column", deleteColumn, true, "minus"],
				],
				[["Delete table", deleteTable, true, "trash"]],
			];
			groups.forEach((group, gi) => {
				if (gi > 0) {
					const sep = document.createElement("div");
					sep.className = "md-table-options-separator";
					menu.append(sep);
				}
				for (const [label, command, danger, icon] of group) {
					const b = document.createElement("button");
					b.type = "button";
					b.setAttribute("role", "menuitem");
					b.appendChild(this.iconSpan(icon));
					b.appendChild(document.createTextNode(label));
					if (danger) b.className = "is-danger";
					b.addEventListener("mousedown", (e) => e.preventDefault());
					b.addEventListener("click", (e) => {
						e.preventDefault();
						this.run(command);
					});
					menu.append(b);
				}
			});
			return menu;
		}

		/** Build a small inline SVG icon span for a table menu item. */
		private iconSpan(name: string): HTMLSpanElement {
			const span = document.createElement("span");
			span.className = "md-table-menu-icon";
			const paths: Record<string, string> = {
				plus: "M12 5v14M5 12h14",
				minus: "M5 12h14",
				trash: "M3 7v2a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V7l-1-1H5l-1 1Z",
			};
			const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
			svg.setAttribute("width", "14");
			svg.setAttribute("height", "14");
			svg.setAttribute("viewBox", "0 0 24 24");
			svg.setAttribute("fill", "none");
			svg.setAttribute("stroke", "currentColor");
			svg.setAttribute("stroke-width", "1.7");
			svg.setAttribute("stroke-linecap", "round");
			svg.setAttribute("stroke-linejoin", "round");
			svg.setAttribute("aria-hidden", "true");
			const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
			path.setAttribute("d", paths[name] ?? paths.minus);
			svg.appendChild(path);
			span.appendChild(svg);
			return span;
		}

		// Our controls/menu live inside the editor DOM; PM's mutation
		// observer must not treat their attribute changes as structural
		// damage (that would destroy + recreate this view, losing the
		// open menu). TableView.ignoreMutation only covers the table.
		override ignoreMutation(
			mutation: Parameters<TableView["ignoreMutation"]>[0],
		): boolean {
			const target = mutation.target as Node;
			if (this.controlsEl.contains(target) || this.menu.contains(target)) {
				return true;
			}
			// Our own is-active/is-menu-open class toggles on the wrapper.
			if (
				target === this.dom &&
				(mutation as MutationRecord).attributeName === "class"
			) {
				return true;
			}
			return super.ignoreMutation(mutation);
		}

		private toggleMenu() {
			const opening = this.menu.hidden;
			this.resetMenuPosition();
			if (opening) this.openMenu();
			else this.closeMenu();
		}

		/** Open the table options menu at the given viewport coordinates,
		 *  clamped so it stays fully on-screen near the click site. */
		private openMenuAt(x: number, y: number) {
			this.resetMenuPosition();
			const menu = this.menu;
			menu.style.position = "fixed";
			menu.style.zIndex = "1000";
			// Temporarily reveal off-screen to measure the real box size.
			menu.hidden = false;
			menu.style.left = "-9999px";
			menu.style.top = "-9999px";
			const { width: mw, height: mh } = menu.getBoundingClientRect();
			const vw = window.innerWidth;
			const vh = window.innerHeight;
			let left = Math.max(8, Math.min(x, vw - mw - 8));
			let top = Math.max(8, Math.min(y, vh - mh - 8));
			menu.style.left = `${left}px`;
			menu.style.top = `${top}px`;
			this.openMenu();
		}

		private openMenu() {
			this.menu.hidden = false;
			this.dom.classList.add("is-menu-open");
			this.menuButton.setAttribute("aria-expanded", "true");
			this.installCloseListener();
		}

		private closeMenu() {
			this.resetMenuPosition();
			this.menu.hidden = true;
			this.dom.classList.remove("is-menu-open");
			this.menuButton.setAttribute("aria-expanded", "false");
			this.removeCloseListener();
		}

		private resetMenuPosition() {
			const menu = this.menu;
			menu.style.position = "";
			menu.style.left = "";
			menu.style.top = "";
			menu.style.zIndex = "";
		}

		private installCloseListener() {
			if (this.onDocPointerDown) return;
			this.onDocPointerDown = (event: PointerEvent) => {
				if (!this.dom.contains(event.target as Node)) this.closeMenu();
			};
			document.addEventListener("pointerdown", this.onDocPointerDown, true);
		}

		private removeCloseListener() {
			if (!this.onDocPointerDown) return;
			document.removeEventListener("pointerdown", this.onDocPointerDown, true);
			this.onDocPointerDown = null;
		}

		private onTableContextMenu = (event: MouseEvent) => {
			event.preventDefault();
			this.openMenuAt(event.clientX, event.clientY);
		};

		destroy() {
			this.closeMenu();
			liveTableViews.delete(this);
		}

		isSelectionInside(view: EditorView): boolean {
			const pos = this.tablePos();
			if (pos === null) return false;
			const { from, to } = view.state.selection;
			return from >= pos && to <= pos + this.node.nodeSize;
		}

		private tablePos(): number | null {
			const view = this.viewRef;
			if (!view) return null;
			let found: number | null = null;
			view.state.doc.descendants((n, pos) => {
				if (n === this.node) {
					found = pos;
					return false;
				}
				return true;
			});
			return found;
		}

		private ensureSelectionInTable() {
			const view = this.viewRef;
			const pos = this.tablePos();
			if (!view || pos === null) return;
			const fromPos = view.state.selection.$from;
			for (let d = fromPos.depth; d > 0; d--) {
				if (fromPos.node(d) === this.node) return;
			}
			const cellPos = view.state.doc.resolve(pos + 1);
			view.dispatch(view.state.tr.setSelection(TextSelection.near(cellPos)));
		}

		private run(command: Command) {
			const view = this.viewRef;
			if (!view || !view.editable) return;
			this.closeMenu();
			this.ensureSelectionInTable();
			if (command(view.state, (tr) => view.dispatch(tr), view)) {
				view.focus();
			}
		}

		private runAtLastCell(command: Command, advance: boolean) {
			const view = this.viewRef;
			const pos = this.tablePos();
			if (!view || pos === null || !view.editable) return;
			const last = TableMap.get(this.node).map.at(-1);
			if (last === undefined) return;
			const cellPos = view.state.doc.resolve(pos + 1 + last);
			view.dispatch(
				view.state.tr.setSelection(TextSelection.near(cellPos)).scrollIntoView(),
			);
			if (!command(view.state, (tr) => view.dispatch(tr), view)) return;
			if (advance) {
				goToNextCell(1)(view.state, (tr) => view.dispatch(tr), view);
			}
			view.focus();
		}

		private appendRow() {
			this.runAtLastCell(addRowAfter, true);
		}

		private appendColumn() {
			this.runAtLastCell(addColumnAfter, true);
		}
	}

	function tabThroughTable(
		state: EditorState,
		dispatch?: (tr: Transaction) => void,
		view?: EditorView,
	): boolean {
		if (!isInTable(state)) return false;
		const nextCell = goToNextCell(1);
		if (nextCell(state)) return nextCell(state, dispatch);
		if (!addRowAfter(state, dispatch)) return false;
		if (!dispatch) return true;
		if (view) nextCell(view.state, dispatch);
		return true;
	}

	const tableActiveKey = new PluginKey("hippo-table-active");

	// Toggles .is-active on each table wrapper while the selection is
	// inside it — CSS shows the append controls only then (old parity).
	function tableActivePlugin(): Plugin {
		return new Plugin({
			key: tableActiveKey,
			view(editorView) {
				const apply = () => {
					for (const tv of liveTableViews) {
						tv.dom.classList.toggle("is-active", tv.isSelectionInside(editorView));
					}
				};
				apply();
				return {
					update: apply,
				};
			},
		});
	}

	function createEditorState(): EditorState {
		const schema = editorSchema;
		const rules = [
			textblockTypeInputRule(/^#{1,6}\s$/, schema.nodes.heading, (m) => ({
				level: Math.min(6, m[0].trim().length),
			})),
			textblockTypeInputRule(/^```([^\s`]*)\s$/, schema.nodes.code_block, (m) => ({
				language: m[1] || null,
			})),
			wrappingInputRule(/^\s*>\s$/, schema.nodes.blockquote),
			wrappingInputRule(/^\s*[-*+]\s$/, schema.nodes.bullet_list),
			wrappingInputRule(/^\s*\d+[.)]\s$/, schema.nodes.ordered_list, (m) => ({
				order: Number.parseInt(m[0], 10) || 1,
			})),
			new InputRule(/^(?:---|___|\*\*\*)\s$/, (state, _match, start, end) => {
				const { tr } = state;
				tr.replaceRangeWith(start, end, schema.nodes.horizontal_rule.create());
				tr.scrollIntoView();
				return tr;
			}),
			markRule(/\*\*([^*]+)\*\*$/, schema.marks.strong),
			markRule(/\*([^*]+)\*$|_([^_]+)_$/, schema.marks.em),
			markRule(/~~([^~]+)~~$/, schema.marks.strike),
			markRule(/`([^`]+)`$/, schema.marks.code),
			// $$…$$ as the whole paragraph → math block.
			new InputRule(/\$\$([^$]+)\$\$$/, (state, match) => {
				const latex = match[1].trim();
				if (!latex) return null;
				const fromPos = state.selection.$from;
				const before = fromPos.parent.textContent.slice(0, fromPos.parentOffset);
				if (before.replace(match[0], "").trim() !== "") return null;
				const paraStart = fromPos.before(fromPos.depth);
				const paraEnd = fromPos.after(fromPos.depth);
				const tr = state.tr.replaceRangeWith(
					paraStart,
					paraEnd,
					schema.nodes.math_block.create({ latex }),
				);
				tr.scrollIntoView();
				return tr;
			}),
			// $…$ typed inline → inline math atom.
			new InputRule(/\$([^$\n]+)\$$/, (state, match, start, end) => {
				const latex = match[1].trim();
				if (!latex) return null;
				if (start > 0 && state.doc.textBetween(start - 1, start) === "\\") return null;
				return state.tr.replaceWith(
					start,
					end,
					schema.nodes.math_inline.create({ latex }),
				);
			}),
		];
		return EditorState.create({
			doc: parseMarkdown(untrack(() => draft)),
			plugins: [
				inputRules({ rules }),
				history(),
				keymap({
					"Mod-z": undo,
					"Mod-y": redo,
					"Mod-Shift-z": redo,
					// Manual save (Ctrl/Cmd+S): persist now instead of
					// waiting for autosave; also handled at window level
					// when focus is outside the editor.
					"Mod-s": () => {
						void persist();
						return true;
					},
					"Shift-Enter": (state, dispatch) => {
						if (dispatch) {
							dispatch(
								state.tr.replaceSelectionWith(
									schema.nodes.hard_break.create(),
								),
							);
						}
						return true;
					},
				}),
				// Slash menu before the Enter keymaps: ProseMirror tries
				// handleKeyDown props in plugin order, so the keymaps
				// below would otherwise consume Enter (newline) first.
				slashMenuPlugin(),
				codeBlockKeymap(),
				keymap({
					Enter: chainCommands(splitListItem(schema.nodes.list_item), splitBlock),
					Tab: chainCommands(tabThroughTable, sinkListItem(schema.nodes.list_item)),
					"Shift-Tab": liftListItem(schema.nodes.list_item),
				}),
				keymap(baseKeymap),
				taskCheckboxPlugin(),
				codeHighlightPlugin(),
				emptyLinePlaceholderPlugin(),
				gapCursor(),
				columnResizing({ View: NotesTableView }),
				tableEditing(),
				tableActivePlugin(),
			],
		});
	}

	function syncEditorFromDraft() {
		if (!editorView) return;
		const current = untrack(() => draft);
		if (current === lastSyncedDraft) return;
		suppressEditorSync = true;
		try {
			const doc = parseMarkdown(current);
			editorView.dispatch(
				editorView.state.tr.replaceWith(0, editorView.state.doc.content.size, doc.content),
			);
		} finally {
			suppressEditorSync = false;
		}
		lastSyncedDraft = current;
	}

	// Editor lifecycle: depends ONLY on selectedId/editorHost. Everything
	// else (draft sync, PM construction, editorTick increments) runs
	// untracked — otherwise the tick++ after creation re-triggers this
	// effect, whose cleanup destroys the view, looping forever.
	$effect(() => {
		const host = editorHost;
		const id = selectedId;
		if (!id || !host) {
			untrack(() => {
				if (editorView) {
					editorView.destroy();
					editorView = null;
				}
			});
			return;
		}
		return untrack(() => {
			if (editorView && editorView.dom.parentElement === host) {
				syncEditorFromDraft();
				return;
			}
		editorView?.destroy();
		editorView = new EditorView(host, {
			state: createEditorState(),
			nodeViews: {
				// Live checkbox for task items (the schema toDOM spec
				// cannot contain it next to the content hole). Clicks
				// are handled by taskCheckboxPlugin (mousedown).
				task_item(node, _view, _getPos) {
					const li = document.createElement("li");
					li.className = "task-item";
					li.dataset.checked = String(node.attrs.checked);
					const box = document.createElement("input");
					box.type = "checkbox";
					box.className = "task-checkbox";
					box.checked = !!node.attrs.checked;
					const content = document.createElement("div");
					content.className = "task-item-content";
					li.append(box, content);
					let current = node;
					return {
						dom: li,
						contentDOM: content,
						update(updated) {
							if (updated.type !== current.type) return false;
							current = updated;
							box.checked = !!updated.attrs.checked;
							li.dataset.checked = String(updated.attrs.checked);
							return true;
						},
						ignoreMutation(mutation) {
							const t = mutation.target as Node;
							return (
								t === box ||
								(t === li &&
									mutation.type === "attributes" &&
									mutation.attributeName === "data-checked")
							);
						},
					};
				},
				// Image wrapper with format toggles (alignment + width
				// presets) overlaid top-right on hover/selection. The
				// wrapper caps the image at the reading column width.
				image(node, view, getPos) {
					const wrap = document.createElement("div");
					wrap.className = "note-img-wrap";
					const img = document.createElement("img");
					img.draggable = false;
					const tools = document.createElement("div");
					tools.className = "note-img-tools";
					tools.setAttribute("role", "toolbar");
					tools.setAttribute("aria-label", "Image formatting");
					tools.addEventListener("mousedown", (e) => e.preventDefault());
					let current = node;
					const applyAttrs = (patch: Record<string, unknown>) => {
						const pos = getPos();
						if (pos == null) return;
						view.dispatch(
							view.state.tr.setNodeMarkup(pos, undefined, {
								...current.attrs,
								...patch,
							}),
						);
					};
					const svgBtn = (
						path: string,
						title: string,
						onClick: () => void,
					): HTMLButtonElement => {
						const b = document.createElement("button");
						b.type = "button";
						b.title = title;
						b.setAttribute("aria-label", title);
						const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
						svg.setAttribute("viewBox", "0 0 24 24");
						svg.setAttribute("width", "14");
						svg.setAttribute("height", "14");
						svg.setAttribute("fill", "none");
						svg.setAttribute("stroke", "currentColor");
						svg.setAttribute("stroke-width", "2");
						svg.setAttribute("stroke-linecap", "round");
						svg.setAttribute("aria-hidden", "true");
						const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
						p.setAttribute("d", path);
						svg.appendChild(p);
						b.appendChild(svg);
						b.addEventListener("click", onClick);
						return b;
					};
					const textBtn = (text: string, onClick: () => void) => {
						const b = document.createElement("button");
						b.type = "button";
						b.textContent = text;
						b.setAttribute("aria-label", `Image width ${text}`);
						b.title = `Width ${text}`;
						b.addEventListener("click", onClick);
						return b;
					};
					tools.append(
						svgBtn("M4 6h16M4 10h10M4 14h16M4 18h10", "Align left", () =>
							applyAttrs({ align: "left" }),
						),
						svgBtn("M4 6h16M7 10h10M4 14h16M7 18h10", "Align center", () =>
							applyAttrs({ align: "center" }),
						),
						svgBtn("M4 6h16M14 10h6M4 14h16M14 18h6", "Align right", () =>
							applyAttrs({ align: "right" }),
						),
						textBtn("25%", () => applyAttrs({ widthPct: 25 })),
						textBtn("50%", () => applyAttrs({ widthPct: 50 })),
						textBtn("75%", () => applyAttrs({ widthPct: 75 })),
						textBtn("100%", () => applyAttrs({ widthPct: null })),
						svgBtn(
							"M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",
							"Delete image",
							() => {
								const pos = getPos();
								if (pos != null) {
									view.dispatch(view.state.tr.delete(pos, pos + current.nodeSize));
								}
							},
						),
					);
					const sync = () => {
						img.src = String(current.attrs.src ?? "");
						img.alt = String(current.attrs.alt ?? "");
						const align = String(current.attrs.align ?? "center");
						wrap.dataset.align = align;
						const w = current.attrs.widthPct;
						wrap.style.width =
							typeof w === "number" && w !== 100 ? `${w}%` : "";
					};
					sync();
					wrap.append(img, tools);
					return {
						dom: wrap,
						update(updated) {
							if (updated.type !== current.type) return false;
							current = updated;
							sync();
							return true;
						},
						ignoreMutation: () => true,
						selectNode() {
							wrap.classList.add("is-selected");
						},
						deselectNode() {
							wrap.classList.remove("is-selected");
						},
					};
				},
				// Math block: rendered preview, double-click to edit LaTeX.
				math_block(node, view, getPos) {
					const dom = document.createElement("div");
					dom.className = "math-block";
					const renderEl = document.createElement("div");
					renderEl.className = "math-render";
					renderEl.innerHTML = renderMath(String(node.attrs.latex ?? ""));
					const ta = document.createElement("textarea");
					ta.className = "math-edit";
					ta.value = String(node.attrs.latex ?? "");
					ta.rows = 1;
					ta.spellcheck = false;
					ta.placeholder = "LaTeX, e.g. \\frac{a}{b} + x^2";
					ta.style.display = "none";
					dom.append(renderEl, ta);
					let current = node;
					const save = () => {
						if (ta.style.display === "none") return;
						clickStage = 0;
						const v = ta.value;
						ta.style.display = "none";
						renderEl.innerHTML = renderMath(v);
						const pos = getPos();
						if (pos != null && v !== current.attrs.latex) {
							view.dispatch(
								view.state.tr.setNodeMarkup(pos, undefined, { latex: v }),
							);
						}
						view.focus();
					};
					const exitBlock = (dir: 1 | -1) => {
						clickStage = 0;
						const pos = getPos();
						const v = ta.value;
						ta.style.display = "none";
						renderEl.innerHTML = renderMath(v);
						if (pos != null && v !== current.attrs.latex) {
							view.dispatch(
								view.state.tr.setNodeMarkup(pos, undefined, { latex: v }),
							);
						}
						const doc = view.state.doc;
						const target =
							dir < 0 ? (pos ?? 0) : (pos ?? 0) + current.nodeSize;
						const clamped = Math.max(0, Math.min(target, doc.content.size));
						const sel = Selection.findFrom(doc.resolve(clamped), dir);
						if (sel) view.dispatch(view.state.tr.setSelection(sel));
						view.focus();
					};
					ta.addEventListener("keydown", (e) => {
						e.stopPropagation();
						if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
							e.preventDefault();
							exitBlock(1);
						} else if (e.key === "ArrowUp") {
							e.preventDefault();
							exitBlock(-1);
						} else if (e.key === "ArrowDown") {
							e.preventDefault();
							exitBlock(1);
						} else if (e.key === "Escape") {
							clickStage = 0;
							ta.value = String(current.attrs.latex ?? "");
							ta.style.display = "none";
						}
						// Plain Enter falls through: newline in the LaTeX source.
					});
					ta.addEventListener("blur", save);
					// Click flow: 1st click selects the math node, 2nd click
					// opens the editor with the cursor at the end (no
					// toggling); a double-click opens with all selected.
					// Tracked explicitly because ProseMirror preselects the
					// atom on mousedown, so is-selected can't tell 1st from
					// 2nd click.
					let clickStage = 0;
					const openEditor = (selectAll: boolean) => {
						if (ta.style.display === "none") {
							ta.value = String(current.attrs.latex ?? "");
						}
						ta.style.display = "block";
						ta.focus();
						if (selectAll) ta.select();
						else ta.setSelectionRange(ta.value.length, ta.value.length);
					};
					renderEl.addEventListener("click", () => {
						if (ta.style.display !== "none") {
							ta.focus();
							ta.setSelectionRange(ta.value.length, ta.value.length);
							return;
						}
						if (clickStage === 0) {
							clickStage = 1;
							const pos = getPos();
							if (pos != null) {
								view.dispatch(
									view.state.tr.setSelection(
										NodeSelection.create(view.state.doc, pos),
									),
								);
							}
						} else {
							clickStage = 2;
							openEditor(false);
						}
					});
					renderEl.addEventListener("dblclick", (e) => {
						e.stopPropagation();
						clickStage = 2;
						openEditor(true);
					});
					if (!node.attrs.latex) {
						requestAnimationFrame(() => {
							ta.style.display = "block";
							ta.focus();
						});
					}
					return {
						dom,
						stopEvent(event) {
							return ta.contains(event.target as Node);
						},
						update(updated) {
							if (updated.type !== current.type) return false;
							current = updated;
							if (ta.style.display === "none") {
								renderEl.innerHTML = renderMath(String(updated.attrs.latex ?? ""));
								ta.value = String(updated.attrs.latex ?? "");
							}
							return true;
						},
						ignoreMutation: () => true,
						selectNode() {
							dom.classList.add("is-selected");
						},
						deselectNode() {
							dom.classList.remove("is-selected");
							clickStage = 0;
						},
					};
				},
				// Inline math: rendered span, double-click to edit.
				math_inline(node, view, getPos) {
					const dom = document.createElement("span");
					dom.className = "math-inline-wrap";
					const renderEl = document.createElement("span");
					renderEl.className = "math-render";
					renderEl.innerHTML = renderMath(String(node.attrs.latex ?? ""));
					const input = document.createElement("input");
					input.type = "text";
					input.className = "math-inline-edit";
					input.value = String(node.attrs.latex ?? "");
					input.spellcheck = false;
					input.placeholder = "LaTeX";
					input.style.display = "none";
					dom.append(renderEl, input);
					let current = node;
					const save = () => {
						if (input.style.display === "none") return;
						const v = input.value;
						input.style.display = "none";
						renderEl.innerHTML = renderMath(v);
						const pos = getPos();
						if (pos != null && v !== current.attrs.latex) {
							view.dispatch(
								view.state.tr.setNodeMarkup(pos, undefined, { latex: v }),
							);
						}
						view.focus();
					};
					input.addEventListener("keydown", (e) => {
						e.stopPropagation();
						if (e.key === "Enter") {
							e.preventDefault();
							save();
						} else if (e.key === "Escape") {
							input.value = String(current.attrs.latex ?? "");
							input.style.display = "none";
						}
					});
					input.addEventListener("blur", save);
					renderEl.addEventListener("dblclick", (e) => {
						e.stopPropagation();
						input.value = String(current.attrs.latex ?? "");
						input.style.display = "inline-block";
						input.focus();
						input.setSelectionRange(input.value.length, input.value.length);
					});
					return {
						dom,
						stopEvent(event) {
							return input.contains(event.target as Node);
						},
						update(updated) {
							if (updated.type !== current.type) return false;
							current = updated;
							if (input.style.display === "none") {
								renderEl.innerHTML = renderMath(String(updated.attrs.latex ?? ""));
								input.value = String(updated.attrs.latex ?? "");
							}
							return true;
						},
						ignoreMutation: () => true,
						selectNode() {
							dom.classList.add("is-selected");
						},
						deselectNode() {
							dom.classList.remove("is-selected");
						},
					};
				},
			},
			editable: () => editing,
			handlePaste(view, event) {
				const files = [...(event.clipboardData?.files ?? [])].filter((f) =>
					f.type.startsWith("image/"),
				);
				if (!files.length) return false;
				event.preventDefault();
				void insertImageFiles(files);
				return true;
			},
			handleDrop(view, event) {
				const files = [...(event.dataTransfer?.files ?? [])].filter((f) =>
					f.type.startsWith("image/"),
				);
				if (!files.length) return false;
				event.preventDefault();
				const pos = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
				void insertImageFiles(files, pos);
				return true;
			},
			// No direct table nodeView: prosemirror-view invokes node
			// views as factories, so passing the TableView *class* would
			// throw ("cannot call a class constructor without 'new'").
			// columnResizing() below registers `new TableView(...)` itself.
			dispatchTransaction(tr: Transaction) {
				if (!editorView) return;
				const newState = editorView.state.apply(tr);
				editorView.updateState(newState);
				editorTick++;
				if (!suppressEditorSync && tr.docChanged) {
					draft = serializeMarkdown(newState.doc);
					lastSyncedDraft = draft;
					scheduleAutosave();
				}
				// Typewriter mode centring is driven by the editorTick
				// effect below (post-typing), timestamped here so bare
				// caret moves don't yank the scroll position.
				if (tr.docChanged) lastDocChangeAt = performance.now();
			},
		});
		lastSyncedDraft = untrack(() => draft);
		editorTick++;
		return () => {
			editorView?.destroy();
			editorView = null;
		};
		});
	});

	let lastDocChangeAt = 0;

	/** Scroll so the caret line sits at the vertical centre of the
	 *  editor pane (typewriter mode). No-op without a collapsed caret. */
	function centerCaretLine() {
		const view = editorView;
		if (!view || !editorHost) return;
		const container = editorHost.closest<HTMLElement>(".notes-rich");
		if (!container) return;
		const sel = view.state.selection;
		if (!sel.empty) return;
		const coords = view.coordsAtPos(sel.from);
		const cr = container.getBoundingClientRect();
		const delta = (coords.top + coords.bottom) / 2 - (cr.top + cr.height / 2);
		if (Math.abs(delta) > 1) container.scrollTop += delta;
	}

	// Typewriter centring after typing settles: runs on the tick the
	// typing transaction produced (double-rAF so PM's own
	// caret-into-view scrolling lands first and ours wins).
	$effect(() => {
		void editorTick;
		if (!notesSettings.typewriterMode || !editing) return;
		if (performance.now() - lastDocChangeAt > 400) return;
		requestAnimationFrame(() =>
			requestAnimationFrame(() => {
				if (notesSettings.typewriterMode) centerCaretLine();
			}),
		);
	});

	function runCommand(
		cmd: (
			state: EditorState,
			dispatch: EditorView["dispatch"],
			view: EditorView,
		) => boolean,
	) {
		if (!editorView) return;
		cmd(editorView.state, editorView.dispatch.bind(editorView), editorView);
		editorView.focus();
	}

	let textColorChoice = $state("default");
	let highlightChoice = $state("yellow");

	function markColorAtCaret(markName: string): string | null {
		void editorTick;
		const state = editorView?.state;
		if (!state) return null;
		const mark = state.selection.$from
			.marks()
			.find((m) => m.type.name === markName);
		const value = mark?.attrs.color;
		return typeof value === "string" ? value : null;
	}

	// Keep the pending split-button choices synced with the caret.
	$effect(() => {
		const color = markColorAtCaret("textColor");
		if (color) textColorChoice = color;
		const hl = markColorAtCaret("highlight");
		if (hl) highlightChoice = hl;
	});

	function applyTextColor(choice: string) {
		textColorChoice = choice;
		if (choice === "default") {
			if (markColorAtCaret("textColor")) {
				runCommand((st, di) => toggleMark(editorSchema.marks.textColor)(st, di));
			}
			return;
		}
		runCommand((st, di) =>
			toggleMark(editorSchema.marks.textColor, { color: choice })(st, di),
		);
	}

	function applyHighlight(choice: string) {
		highlightChoice = choice;
		runCommand((st, di) =>
			toggleMark(editorSchema.marks.highlight, { color: choice })(st, di),
		);
	}

	function markActive(name: string): boolean {
		void editorTick;
		const state = editorView?.state;
		if (!state) return false;
		const { from, to, $from: fromNode } = state.selection;
		if (from === to) return fromNode.marks().some((m) => m.type.name === name);
		let active = false;
		state.doc.nodesBetween(from, to, (node) => {
			if (node.isText && node.marks.some((m) => m.type.name === name)) active = true;
		});
		return active;
	}

	function blockActive(typeName: string, attrs?: Record<string, unknown>): boolean {
		void editorTick;
		const state = editorView?.state;
		if (!state) return false;
		const parent = state.selection.$from.parent;
		if (parent.type.name !== typeName) return false;
		if (!attrs) return true;
		return Object.entries(attrs).every(([k, v]) => parent.attrs[k] === v);
	}

	function inList(): boolean {
		const state = editorView?.state;
		if (!state) return false;
		let depth = state.selection.$from.depth;
		while (depth > 0) {
			const name = state.selection.$from.node(depth).type.name;
			if (name === "bullet_list" || name === "ordered_list") return true;
			depth -= 1;
		}
		return false;
	}

	function inTableNow(): boolean {
		void editorTick;
		const state = editorView?.state;
		if (!state) return false;
		let depth = state.selection.$from.depth;
		while (depth > 0) {
			if (state.selection.$from.node(depth).type.name === "table") return true;
			depth -= 1;
		}
		return false;
	}

	function listKindActive(kind: "bullet" | "ordered" | "task"): boolean {
		void editorTick;
		const state = editorView?.state;
		if (!state) return false;
		const wanted =
			kind === "bullet" ? "bullet_list" : kind === "ordered" ? "ordered_list" : "task_list";
		let depth = state.selection.$from.depth;
		while (depth > 0) {
			if (state.selection.$from.node(depth).type.name === wanted) return true;
			depth -= 1;
		}
		return false;
	}

	function currentStyle(): string {
		if (blockActive("heading", { level: 1 })) return "heading1";
		if (blockActive("heading", { level: 2 })) return "heading2";
		if (blockActive("heading", { level: 3 })) return "heading3";
		if (blockActive("blockquote")) return "quote";
		if (blockActive("code_block")) return "code";
		return "normal";
	}

	function applyStyle(choice: string) {
		switch (choice) {
			case "heading1":
				runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 1 })(st, di));
				break;
			case "heading2":
				runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 2 })(st, di));
				break;
			case "heading3":
				runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 3 })(st, di));
				break;
			case "quote":
				toggleBlockquote();
				break;
			case "code":
				runCommand((st, di) => setBlockType(editorSchema.nodes.code_block)(st, di));
				break;
			default:
				runCommand((st, di) => setBlockType(editorSchema.nodes.paragraph)(st, di));
		}
	}

	function toggleList(kind: "bullet" | "ordered") {
		const view = editorView;
		if (!view) return;
		const schema = editorSchema;
		if (inList()) {
			runCommand((state, dispatch) => liftListItem(schema.nodes.list_item)(state, dispatch));
		} else {
			const node =
				kind === "bullet" ? schema.nodes.bullet_list : schema.nodes.ordered_list;
			runCommand((state, dispatch) => wrapInList(node)(state, dispatch));
		}
	}

	function toggleBlockquote() {
		const view = editorView;
		if (!view) return;
		const schema = editorSchema;
		runCommand((state, dispatch) => {
			if (blockActive("blockquote")) return lift(state, dispatch);
			return wrapIn(schema.nodes.blockquote)(state, dispatch);
		});
	}

	function toggleLink() {
		const view = editorView;
		if (!view) return;
		const schema = editorSchema;
		if (markActive("link")) {
			runCommand((state, dispatch) => toggleMark(schema.marks.link)(state, dispatch));
			return;
		}
		const href = window.prompt("Link URL:");
		if (!href) return;
		runCommand((state, dispatch) =>
			toggleMark(schema.marks.link, { href })(state, dispatch),
		);
	}

	function toggleTaskList() {
		const view = editorView;
		if (!view) return;
		runCommand((state, dispatch) => {
			const schema = editorSchema;
			const fromPos = state.selection.$from;
			for (let depth = fromPos.depth; depth > 0; depth--) {
				const node = fromPos.node(depth);
				const name = node.type.name;
				if (name === "task_list" || name === "bullet_list") {
					const toTask = name === "bullet_list";
					const items: import("prosemirror-model").Node[] = [];
					node.forEach((child) => {
						items.push(
							toTask
								? schema.nodes.task_item.create({ checked: false }, child.content)
								: schema.nodes.list_item.create(null, child.content),
						);
					});
					dispatch(
						state.tr.replaceWith(
							fromPos.before(depth),
							fromPos.after(depth),
							(toTask ? schema.nodes.task_list : schema.nodes.bullet_list).create(
								null,
								items,
							),
						),
					);
					return true;
				}
			}
			return wrapInList(schema.nodes.task_list)(state, dispatch);
		});
	}

	function insertImageNode(view: EditorView, filename: string, alt: string, pos: number): number {
		const node = editorSchema.nodes.image.create({
			src: `hippo-attach://localhost/${filename}`,
			alt,
		});
		view.dispatch(view.state.tr.insert(pos, node));
		return pos + node.nodeSize;
	}

	function arrayBufferToBase64(buf: ArrayBuffer): string {
		const bytes = new Uint8Array(buf);
		let bin = "";
		const CHUNK = 0x8000;
		for (let i = 0; i < bytes.length; i += CHUNK) {
			bin += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
		}
		return btoa(bin);
	}

	async function insertImageFiles(files: File[], atPos?: number) {
		const view = editorView;
		if (!view) return;
		let pos = atPos ?? view.state.selection.from;
		for (const file of files) {
			try {
				const filename = await saveAttachment(
					crypto.randomUUID(),
					arrayBufferToBase64(await file.arrayBuffer()),
				);
				pos = insertImageNode(view, filename, file.name.replace(/\.[^.]*$/, ""), pos);
			} catch (cause) {
				toastError(cause);
			}
		}
		view.focus();
	}

	async function insertImageFromPicker() {
		const view = editorView;
		if (!view) return;
		try {
			const path = await pickImageFileDialog();
			if (!path) return;
			const filename = await importAttachmentFile(crypto.randomUUID(), path);
			const alt = path.split("/").pop()?.replace(/\.[^.]*$/, "") ?? "image";
			insertImageNode(view, filename, alt, view.state.selection.from);
			view.focus();
		} catch (cause) {
			toastError(cause);
		}
	}

	// Slash-command tables insert a fixed 3×2 (no size prompt); the
	// toolbar Insert menu's grid picker calls insertTableSized directly.
	function insertTableSized(rows: number, cols: number) {
		const view = editorView;
		if (!view) return;
		const schema = editorSchema;
		const cell = (header: boolean) =>
			(header ? schema.nodes.table_header : schema.nodes.table_cell).create(
				null,
				schema.nodes.paragraph.create(),
			);
		const table = schema.nodes.table.create(
			null,
			Array.from({ length: rows }, (_, r) =>
				schema.nodes.table_row.create(
					null,
					Array.from({ length: cols }, () => cell(r === 0)),
				),
			),
		);
		runCommand((state, dispatch) => {
			dispatch(state.tr.replaceSelectionWith(table));
			return true;
		});
	}

	onMount(() => {
		const inEditor = (event: PointerEvent) => {
			const t = event.target as Node | null;
			return !!editorHost && !!t && editorHost.contains(t);
		};
		const down = (event: PointerEvent) => {
			if (inEditor(event)) bubblePointerDown = true;
		};
		const up = () => {
			bubblePointerDown = false;
		};
		window.addEventListener("pointerdown", down, true);
		window.addEventListener("pointerup", up, true);
		window.addEventListener("pointercancel", up, true);
		window.addEventListener("blur", up);
		return () => {
			window.removeEventListener("pointerdown", down, true);
			window.removeEventListener("pointerup", up, true);
			window.removeEventListener("pointercancel", up, true);
			window.removeEventListener("blur", up);
			if (bubbleSettleTimer) clearTimeout(bubbleSettleTimer);
		};
	});

	$effect(() => {
		void editorTick;
		if (!editing || !editorView || !selectedId || slashMenu || bubblePointerDown) {
			bubblePos = null;
			return;
		}
		const view = editorView;
		const sel = view.state.selection;
		if (sel.empty || sel.$from.parent.type.name === "code_block") {
			bubblePos = null;
			return;
		}
		// Show only once the selection settles: any further editor
		// transaction (drag extension, typing, scroll-free caret move)
		// cancels and re-arms this timer via the effect cleanup.
		const show = () => {
			const current = view.state.selection;
			if (current.empty || current.$from.parent.type.name === "code_block") {
				bubblePos = null;
				return;
			}
			// Position from the rendered selection rect (correct for
			// multi-line selections, unlike endpoint coords), clamped
			// to the viewport horizontally and flipped below the
			// selection when there is no room above.
			let rect: { left: number; right: number; top: number; bottom: number } | null = null;
			const domSel = window.getSelection();
			if (domSel && domSel.rangeCount > 0) {
				const r = domSel.getRangeAt(0).getBoundingClientRect();
				if (r.width > 0 || r.height > 0) rect = r;
			}
			if (!rect) {
				const start = view.coordsAtPos(current.from);
				const end = view.coordsAtPos(current.to);
				rect = { left: start.left, right: end.right, top: end.top, bottom: end.bottom };
			}
			const menuHalfW = 190;
			const menuH = 44;
			const x = Math.min(
				Math.max(rect.left + (rect.right - rect.left) / 2, menuHalfW + 8),
				window.innerWidth - menuHalfW - 8,
			);
			const below = rect.top < menuH + 16;
			bubblePos = { x, y: below ? rect.bottom : rect.top, below };
		};
		bubbleSettleTimer = setTimeout(show, 140);
		return () => {
			if (bubbleSettleTimer) clearTimeout(bubbleSettleTimer);
			bubbleSettleTimer = null;
		};
	});

	onMount(() => {
		void (async () => {
			try {
				await refreshList();
				if (embeddedNoteId) await loadSelected(embeddedNoteId);
				else if (notes[0]) await loadSelected(notes[0].id);
			} catch (cause) {
				toastError(cause);
			}
		})();
	});

	$effect(() => {
		const focus = focusNote;
		if (!focus) return;
		void focus.nonce;
		if (notes.some((n) => n.id === focus.id) && selectedId !== focus.id) {
			void selectNote(focus.id);
		}
	});

	onDestroy(() => {
		if (saveTimer) clearTimeout(saveTimer);
		registerSaver?.(null);
		onDirtyChange?.(false);
		editorView?.destroy();
		editorView = null;
	});
</script>

{#snippet sortIcon()}
	<Icon name="sort" size={16} />
{/snippet}

{#snippet colorGlyph(option: MenuSelectOption<string>)}
	<span class="notes-letter-glyph" style="color: {option.swatch}">A</span>
{/snippet}

{#snippet highlightGlyph(option: MenuSelectOption<string>)}
	<span class="notes-highlight-icon" aria-hidden="true">
		<Icon name="highlight" size={16} />
		<span class="notes-highlight-swatch" style="background: {option.swatch}"></span>
	</span>
{/snippet}

{#snippet readingWidthIcon()}
	<Icon name="reading-width" size={16} />
{/snippet}

<svelte:window onkeydown={handleWindowKeys} />

<div
	bind:this={workspaceEl}
	class="notes-workspace {listVisible && !embeddedNoteId ? '' : 'is-list-hidden'} {editing
		? ''
		: 'is-reading'} {embeddedNoteId ? 'is-embedded' : ''} {notesSettings.typewriterMode
		? 'is-typewriter'
		: ''}"
	style={`--notes-list-width: ${listWidth}px`}
>
	{#if !embeddedNoteId}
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
						<span class="notes-collection-count">({collectionNoteCount})</span>
					</span>
					<Icon name="chevron-down" size={12} />
				</button>
				{#if collectionMenuOpen}
					<div class="notes-menu notes-collection-menu" role="menu" aria-label="Collections">
						{#each [ALL_COLLECTIONS, ...collectionNames] as name (name)}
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
					onclick={() => void createNew()}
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
					onclick={() => (listVisible = false)}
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
			{#if visibleNotes.length === 0}
				<p class="notes-empty">
					{notes.length === 0
						? "No notes yet. Use + to create one."
						: search.trim()
							? "No notes match your search."
							: `No notes in "${displayCollection(selectedCollection)}".`}
				</p>
			{:else}
				{#each visibleNotes as note (note.id)}
					<div class={`notes-row-wrap ${note.id === selectedId ? "is-active" : ""}`}>
						<button
							type="button"
							class={`notes-row ${note.id === selectedId ? "is-active" : ""}`}
							onclick={() => void selectNote(note.id)}
						>
							<span class="notes-row-copy">
								<span class="notes-row-title">{note.title}</span>
								<span class="notes-row-meta">
									{#if noteBodyHits[note.id] && !note.title.toLowerCase().includes(search.trim().toLowerCase())}
										<SearchSnippet text={noteBodyHits[note.id]} />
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
											void selectNote(note.id);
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
											if (onOpenNoteInNewTab) {
												onOpenNoteInNewTab(note.id, note.title || "Untitled note");
											} else {
												void selectNote(note.id).then(() => editorView?.focus());
											}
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
											void openPropertiesFor(note.id);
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
											void openVersionsFor(note.id);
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
											void exportNoteById(note.id);
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="open" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Export…</span></span>
									</button>
									<div class="notes-menu-divider"></div>
									{#if rowConfirmDeleteId === note.id}
										<button
											type="button"
											role="menuitem"
											class="is-danger"
											onclick={() => void trashNoteById(note.id)}
										>
											<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Confirm move to trash</span></span>
										</button>
										<button
											type="button"
											role="menuitem"
											onclick={() => {
												rowConfirmDeleteId = null;
												rowMenuId = null;
											}}
										>
											<span class="notes-menu-action-icon"><Icon name="close" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Cancel</span></span>
										</button>
									{:else}
										<button
											type="button"
											role="menuitem"
											class="is-danger"
											onclick={() => (rowConfirmDeleteId = note.id)}
										>
											<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Move to trash</span></span>
										</button>
									{/if}
								</div>
							{/if}
						</div>
					</div>
				{/each}
			{/if}
		</div>
	</aside>
	{/if}

	{#if listVisible && !embeddedNoteId}
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<div
			class={`notes-resizer ${listResizing ? "is-active" : ""}`}
			role="separator"
			aria-label="Resize note list"
			aria-orientation="vertical"
			aria-valuemin={NOTES_LIST_MIN_WIDTH}
			aria-valuemax={maxListWidth}
			aria-valuenow={listWidth}
			tabindex={0}
			onpointerdown={beginListResize}
			onkeydown={resizeListKeyboard}
		></div>
	{/if}

	<section class="notes-editor-pane" aria-label="Note editor">
		{#if selectedId}
			<div class="notes-rich-wrap">
				<div
					class="notes-toolbar"
					role="toolbar"
					aria-label="Note actions and formatting"
					tabindex={-1}
					onmousedown={(event) => event.preventDefault()}
				>
					{#if editing}
						<div class="notes-toolbar-left">
							<div class="notes-menu-wrap">
								<TooltipButton
									class="tool-text-button"
									onclick={() => toggleToolbarMenu("insert")}
									aria-expanded={toolbarMenu === "insert"}
									aria-haspopup="menu"
									label="Insert Markdown block"
								>
									<Icon name="plus" size={14} /> Insert
								</TooltipButton>
								{#if toolbarMenu === "insert"}
									<div class="notes-menu notes-menu-has-submenu" role="menu" aria-label="Insert">
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 2 })(st, di)); }}>
											<span class="notes-menu-action-icon"><Icon name="hash" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Heading</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); toggleList("bullet"); }}>
											<span class="notes-menu-action-icon"><Icon name="list" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Bullet list</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); toggleTaskList(); }}>
											<span class="notes-menu-action-icon"><Icon name="list-check" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Checklist</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); runCommand((st, di) => setBlockType(editorSchema.nodes.code_block)(st, di)); }}>
											<span class="notes-menu-action-icon"><Icon name="code" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Code block</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); toggleBlockquote(); }}>
											<span class="notes-menu-action-icon"><Icon name="align-left" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Quote</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); openMathPopup("block"); }}>
											<span class="notes-menu-action-icon"><Icon name="sigma" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Math block</span></span>
										</button>
										<div
											class="notes-menu-submenu"
											role="none"
											onmouseenter={() => (tableSubmenuOpen = true)}
											onmouseleave={() => (tableSubmenuOpen = false)}
											onfocuscapture={() => (tableSubmenuOpen = true)}
										>
											<button
												type="button"
												role="menuitem"
												class="notes-menu-submenu-trigger"
												aria-label="Table options"
												aria-haspopup="menu"
												aria-expanded={tableSubmenuOpen}
												onclick={() => {
													if (tableSubmenuOpen) tablePickerOpen = false;
													tableSubmenuOpen = !tableSubmenuOpen;
												}}
											>
												<span class="notes-menu-action-icon"><Icon name="table" size={14} /></span>
												<span class="notes-menu-action-copy"><span>Table</span></span>
												<Icon name="chevron-right" size={13} class="notes-menu-submenu-arrow" />
											</button>
											{#if tableSubmenuOpen}
												<div class="notes-menu notes-submenu-menu" role="menu" aria-label="Table options">
													<button
														type="button"
														role="menuitem"
														class="notes-menu-action notes-table-picker-trigger"
														aria-label="Insert table"
														aria-haspopup="grid"
														aria-expanded={tablePickerOpen}
														onclick={() => (tablePickerOpen = !tablePickerOpen)}
													>
														<span class="notes-menu-action-icon"><Icon name="table" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Insert table</span></span>
														<Icon name="chevron-right" size={13} class="notes-menu-submenu-arrow" />
													</button>
													{#if tablePickerOpen}
														<div class="notes-table-grid-picker" role="group" aria-label="Choose table size">
															<span class="notes-table-grid-size" aria-live="polite">
																{tablePickerSelection.columns} columns × {tablePickerSelection.rows} rows
															</span>
															<div class="notes-table-grid" role="group" aria-label="Table dimensions">
																{#each Array.from({ length: 64 }, (_, index) => index) as index (index)}
																	{@const rows = Math.floor(index / 8) + 1}
																	{@const columns = (index % 8) + 1}
																	<button
																		type="button"
																		class={rows <= tablePickerSelection.rows && columns <= tablePickerSelection.columns ? "is-selected" : ""}
																		aria-label={`Insert ${columns} columns by ${rows} rows`}
																		aria-pressed={rows === tablePickerSelection.rows && columns === tablePickerSelection.columns}
																		title={`${columns} columns by ${rows} rows`}
																		onmouseenter={() => (tablePickerSelection = { rows, columns })}
																		onfocus={() => (tablePickerSelection = { rows, columns })}
																		onclick={() => { closeToolbarMenus(); insertTableSized(rows, columns); }}
																	>
																		<span aria-hidden="true"></span>
																	</button>
																{/each}
															</div>
														</div>
													{/if}
													<div class="notes-menu-divider"></div>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => addRowBefore(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="plus" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Add row above</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => addRowAfter(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="plus" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Add row below</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => addColumnBefore(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="plus" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Add column left</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => addColumnAfter(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="plus" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Add column right</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => deleteRow(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="trash" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Delete row</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => deleteColumn(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="trash" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Delete column</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} onclick={() => { closeToolbarMenus(); runCommand((st, di) => deleteTable(st, di)); }}>
														<span class="notes-menu-action-icon"><Icon name="trash" size={14} /></span>
														<span class="notes-menu-action-copy"><span>Delete table</span></span>
													</button>
												</div>
											{/if}
										</div>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); toggleLink(); }}>
											<span class="notes-menu-action-icon"><Icon name="link" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Link</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); void insertImageFromPicker(); }}>
											<span class="notes-menu-action-icon"><Icon name="image" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Image</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); runCommand((st, di) => { di(st.tr.replaceSelectionWith(editorSchema.nodes.horizontal_rule.create())); return true; }); }}>
											<span class="notes-menu-action-icon"><Icon name="more" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Divider</span></span>
										</button>
									</div>
								{/if}
							</div>

							<span class="notes-toolbar-divider" aria-hidden="true"></span>

							<div class="toolbar-group" role="group" aria-label="History">
								<TooltipButton
									class="tool-button"
									onclick={() => runCommand((st, di) => undo(st, di))}
									disabled={!undoAvailable}
									aria-label="Undo"
									label="Undo"
								>
									<Icon name="undo" size={16} />
								</TooltipButton>
								<TooltipButton
									class="tool-button"
									onclick={() => runCommand((st, di) => redo(st, di))}
									disabled={!redoAvailable}
									aria-label="Redo"
									label="Redo"
								>
									<Icon name="redo" size={16} />
								</TooltipButton>
							</div>

							<span class="notes-toolbar-divider" aria-hidden="true"></span>

							<MenuSelect
								class="notes-toolbar-menu notes-style-menu-select notes-hide-embedded"
								value={currentStyle()}
								options={STYLE_OPTIONS}
								label="Text style"
								onChange={applyStyle}
							/>

							<MenuSelect
								class="notes-toolbar-menu notes-hide-embedded"
								value={String(notesSettings.fontSize)}
								options={FONT_SIZE_OPTIONS}
								label="Font size"
								onChange={(v) =>
									onNotesSettingsChange?.({
										...notesSettings,
										fontSize: Number(v),
									})}
							/>

							<span class="notes-toolbar-divider" aria-hidden="true"></span>

							<div class="toolbar-group" role="group" aria-label="Text formatting">
								<TooltipButton
									class={`notes-format-button ${markActive("strong") ? "is-active" : ""}`}
									onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strong)(st, di))}
									aria-label="Bold"
									aria-pressed={markActive("strong")}
									label="Bold"
								>
									<strong>B</strong>
								</TooltipButton>
								<TooltipButton
									class={`notes-format-button ${markActive("em") ? "is-active" : ""}`}
									onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.em)(st, di))}
									aria-label="Italic"
									aria-pressed={markActive("em")}
									label="Italic"
								>
									<em>I</em>
								</TooltipButton>
								<TooltipButton
									class={`notes-format-button ${markActive("underline") ? "is-active" : ""}`}
									onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.underline)(st, di))}
									aria-label="Underline"
									aria-pressed={markActive("underline")}
									label="Underline"
								>
									<span class="notes-underline-glyph">U</span>
								</TooltipButton>
							</div>

							<MenuSelect
								class="notes-toolbar-menu notes-color-menu"
								value={markColorAtCaret("textColor") ?? textColorChoice}
								options={COLOR_OPTIONS}
								label="Text color"
								dropdownLabel="Choose text color"
								buttonClass="notes-color-trigger"
								hideValueSwatch
								align="right"
								split
								renderValue={colorGlyph}
								onMainClick={() => applyTextColor(textColorChoice)}
								onChange={applyTextColor}
							/>
							<MenuSelect
								class="notes-toolbar-menu notes-highlight-menu"
								value={markColorAtCaret("highlight") ?? highlightChoice}
								options={HIGHLIGHT_OPTIONS}
								label="Highlight"
								dropdownLabel="Choose highlight color"
								buttonClass="notes-highlight-button"
								hideValueSwatch
								align="right"
								split
								renderValue={highlightGlyph}
								onMainClick={() => applyHighlight(highlightChoice)}
								onChange={applyHighlight}
							/>

							<div class="notes-menu-wrap">
								<TooltipButton
									class="tool-button"
									onclick={() => toggleToolbarMenu("formatting")}
									aria-label="More formatting"
									aria-expanded={toolbarMenu === "formatting"}
									aria-haspopup="menu"
									label="More formatting"
								>
									<Icon name="more" size={16} />
								</TooltipButton>
								{#if toolbarMenu === "formatting"}
									<div class="notes-menu" role="menu" aria-label="More formatting">
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); runCommand((st, di) => toggleMark(editorSchema.marks.strike)(st, di)); }}>
											<span class="notes-menu-action-icon"><Icon name="strikethrough" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Strikethrough</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); runCommand((st, di) => toggleMark(editorSchema.marks.code)(st, di)); }}>
											<span class="notes-menu-action-icon"><Icon name="code" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Inline code</span></span>
										</button>
									</div>
								{/if}
							</div>

							<span class="notes-toolbar-divider" aria-hidden="true"></span>

							<div class="toolbar-group notes-hide-embedded" role="group" aria-label="Lists">
								<TooltipButton
									class={`tool-button ${listKindActive("bullet") ? "is-active" : ""}`}
									onclick={() => toggleList("bullet")}
									aria-label="Bullet list"
									aria-pressed={listKindActive("bullet")}
									label="Bullet list"
								>
									<Icon name="list" size={15} />
								</TooltipButton>
								<TooltipButton
									class={`tool-button ${listKindActive("ordered") ? "is-active" : ""}`}
									onclick={() => toggleList("ordered")}
									aria-label="Numbered list"
									aria-pressed={listKindActive("ordered")}
									label="Numbered list"
								>
									<Icon name="list-ordered" size={15} />
								</TooltipButton>
								<TooltipButton
									class={`tool-button ${listKindActive("task") ? "is-active" : ""}`}
									onclick={toggleTaskList}
									aria-label="Checklist"
									aria-pressed={listKindActive("task")}
									label="Checklist"
								>
									<Icon name="list-check" size={15} />
								</TooltipButton>
							</div>
						</div>
					{/if}

					<div class="toolbar-spacer"></div>

					<div class="notes-toolbar-right">
						{#if !listVisible && !embeddedNoteId}
							<TooltipButton
								class="tool-button"
								onclick={() => (listVisible = true)}
								aria-label="Show note list"
								label="Show note list"
							>
								<Icon name="chevron-right" size={16} />
							</TooltipButton>
						{/if}
						<span class="notes-editor-title" title={selectedTitle}>{selectedTitle}</span>
						<TooltipButton
							class="tool-button"
							onclick={() => void persist()}
							disabled={!dirty || saving}
							aria-label="Save note (Ctrl+S)"
							label="Save (Ctrl+S)"
						>
							<Icon name="save" size={16} />
						</TooltipButton>
						<TooltipButton
							class="tool-button"
							onclick={() => (editing = !editing)}
							aria-label={editing ? "Switch to reading mode" : "Switch to editing mode"}
							aria-pressed={!editing}
							label={`Current mode: ${editing ? "Editing" : "Reading"}`}
						>
							<Icon name={editing ? "pencil" : "book"} size={16} />
						</TooltipButton>
						<MenuSelect
							class="notes-toolbar-menu"
							value={notesSettings.readingWidth}
							options={READING_WIDTH_OPTIONS}
							label="Reading width"
							buttonClass="notes-icon-button"
							hideChevron
							align="right"
							renderValue={readingWidthIcon}
							onChange={(v) =>
								onNotesSettingsChange?.({
									...notesSettings,
									readingWidth: v as NotesSettings["readingWidth"],
								})}
						/>
						<FocusModeButton
							class="tool-button"
							active={focusMode}
							onToggle={() => onToggleFocusMode?.()}
						/>
						<div class="notes-menu-wrap">
							<TooltipButton
								class="tool-button"
								onclick={() => toggleToolbarMenu("more")}
								aria-label="More note actions"
								aria-expanded={toolbarMenu === "more"}
								aria-haspopup="menu"
								label="More note actions"
							>
								<Icon name="more-horizontal" size={17} />
							</TooltipButton>
							{#if toolbarMenu === "more"}
								<div class="notes-menu notes-menu-right" role="menu" aria-label="More note actions">
									<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); void exportSelected(); }}>
										<span class="notes-menu-action-icon"><Icon name="open" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Export…</span></span>
									</button>
									<button type="button" role="menuitem" disabled={!dirty} onclick={() => { closeToolbarMenus(); discardChanges(); }}>
										<span class="notes-menu-action-icon"><Icon name="undo" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Discard changes</span></span>
									</button>
									<button
										type="button"
										role="menuitem"
										onclick={() => {
											closeToolbarMenus();
											versionsDialogOpen = true;
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="restore" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Version history</span></span>
									</button>
									<button
										type="button"
										role="menuitem"
										onclick={() => {
											closeToolbarMenus();
											if (selectedId) void openPropertiesFor(selectedId);
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="eye" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Properties</span></span>
									</button>
									<button
										type="button"
										role="menuitemcheckbox"
										aria-checked={notesSettings.typewriterMode}
										onclick={() => {
											closeToolbarMenus();
											toggleTypewriterMode();
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="align-left" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Typewriter mode</span></span>
										{#if notesSettings.typewriterMode}
											<Icon name="check" size={13} />
										{/if}
									</button>
									<div class="notes-menu-divider"></div>
									{#if confirmDelete}
										<button type="button" role="menuitem" class="is-danger" onclick={() => { closeToolbarMenus(); void removeSelected(); }}>
											<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Confirm delete</span></span>
										</button>
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); confirmDelete = false; }}>
											<span class="notes-menu-action-icon"><Icon name="close" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Cancel delete</span></span>
										</button>
									{:else}
										<button type="button" role="menuitem" class="is-danger" onclick={() => { closeToolbarMenus(); confirmDelete = true; }}>
											<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Delete note</span></span>
										</button>
									{/if}
								</div>
							{/if}
						</div>
					</div>
				</div>
				<div class="notes-rich" style={editorStyle}>
					<div bind:this={editorHost} class="notes-rich-host"></div>
				</div>
			</div>

			<footer class="notes-statusbar">
				<div class="notes-status-tags" aria-label="Tags">
					<Icon name="tag" size={13} class="notes-status-tag-icon" />
					<div class="notes-status-tag-list">
						{#each selectedTags as tag (tag)}
							<span class="notes-status-tag">
								<span class="notes-status-tag-name">#{tag}</span>
								<button
									type="button"
									class="notes-status-tag-remove"
									aria-label={`Remove tag ${tag}`}
									disabled={savingTags}
									onclick={() => removeTag(tag)}
								>
									<Icon name="close" size={10} />
								</button>
							</span>
						{/each}
						<input
							class="notes-status-add-tag"
							bind:value={newTag}
							placeholder="Add tag"
							aria-label="Add tag"
							maxlength={80}
							autocomplete="off"
							spellcheck={false}
							disabled={savingTags}
							onkeydown={(event) => {
								if (event.key === "Enter") {
									event.preventDefault();
									commitTag();
								} else if (event.key === "Escape") {
									newTag = "";
									event.currentTarget.blur();
								}
							}}
						/>
					</div>
				</div>
				<div class="notes-status-meta">
					<span>{wordCount.toLocaleString()} words</span>
					<span class="notes-status-divider" aria-hidden="true">·</span>
					<span>Created {selectedCreatedAt ? formatDateOnly(selectedCreatedAt) : "—"}</span>
					<span class="notes-status-divider" aria-hidden="true">·</span>
					<span>Edited {selectedSummary ? formatWhen(selectedSummary.updated_at) : "—"}</span>
				</div>
			</footer>
		{/if}

		{#if editing && bubblePos && !slashMenu}
			<div
				class={`bubble-menu ${bubblePos.below ? "is-below" : ""}`}
				style="left: {bubblePos.x}px; top: {bubblePos.y}px"
				role="toolbar"
				tabindex="-1"
				aria-label="Selection formatting"
				onmousedown={(e) => e.preventDefault()}
			>
				<TooltipButton class={`notes-tool-button ${markActive("strong") ? "is-active" : ""}`} label="Bold" aria-label="Bold" aria-pressed={markActive("strong")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strong)(st, di))}><strong>B</strong></TooltipButton>
				<TooltipButton class={`notes-tool-button ${markActive("em") ? "is-active" : ""}`} label="Italic" aria-label="Italic" aria-pressed={markActive("em")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.em)(st, di))}><em>I</em></TooltipButton>
				<TooltipButton class={`notes-tool-button ${markActive("strike") ? "is-active" : ""}`} label="Strikethrough" aria-label="Strikethrough" aria-pressed={markActive("strike")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strike)(st, di))}><s>S</s></TooltipButton>
				<TooltipButton class={`notes-tool-button ${markActive("underline") ? "is-active" : ""}`} label="Underline" aria-label="Underline" aria-pressed={markActive("underline")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.underline)(st, di))}><span class="notes-underline-glyph">U</span></TooltipButton>
				<MenuSelect
					class="notes-toolbar-menu notes-highlight-menu"
					value={markColorAtCaret("highlight") ?? highlightChoice}
					options={HIGHLIGHT_OPTIONS}
					label="Highlight"
					dropdownLabel="Choose highlight color"
					buttonClass="notes-highlight-button"
					hideValueSwatch
					split
					renderValue={highlightGlyph}
					onMainClick={() => applyHighlight(highlightChoice)}
					onChange={applyHighlight}
				/>
				<span class="notes-tool-sep" aria-hidden="true"></span>
				<TooltipButton class={`notes-tool-button ${markActive("link") ? "is-active" : ""}`} label="Link" aria-label="Link" aria-pressed={markActive("link")} onclick={toggleLink}>Link</TooltipButton>
				<TooltipButton class={`notes-tool-button ${markActive("code") ? "is-active" : ""}`} label="Inline code" aria-label="Inline code" aria-pressed={markActive("code")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.code)(st, di))}>&lt;/&gt;</TooltipButton>
			</div>
		{/if}

		{#if mathPopup}
			<div
				class="math-popup"
				style="left: {Math.min(Math.max(mathPopup.x, 8), window.innerWidth - 348)}px; top: {mathPopup.y + 8}px"
				role="dialog"
				tabindex="-1"
				aria-label="Insert math"
				onkeydown={onMathPopupKeydown}
			>
				<textarea
					bind:this={mathInputEl}
					bind:value={mathDraft}
					class="math-popup-input"
					style={`font-size:${notesSettings.fontSize}px`}
					rows={1}
					spellcheck="false"
					placeholder={"LaTeX, e.g. \\frac{a}{b} + x^2"}
					aria-label="LaTeX"
				></textarea>
				{#if mathDraft.trim()}
					<div class="math-popup-preview">{@html renderMath(mathDraft)}</div>
				{/if}
			</div>
		{/if}

		{#if slashMenu}
			<div
				class="slash-menu"
				style="left: {slashMenu.x}px; top: {slashMenu.y + 6}px"
				role="listbox"
				tabindex="-1"
				aria-label="Insert block"
				onmousedown={(e) => e.preventDefault()}
			>
				{#each filteredSlashItems(slashMenu.query) as item, i (item.id)}
					{#if item.divider && i > 0}
						<div class="slash-divider" aria-hidden="true"></div>
					{/if}
					<button
						type="button"
						role="option"
						bind:this={slashOptionRefs[i]}
						aria-selected={i === slashMenu.active}
						class={`slash-item ${i === slashMenu.active ? "is-active" : ""}`}
						onmouseenter={() => slashMenu && (slashMenu.active = i)}
						onclick={() => applySlashItem(item)}
					>
						<span class="slash-item-icon"><Icon name={item.icon} size={14} /></span>
						<span class="slash-item-label">
							{#if slashHighlight(item.label, slashMenu.query)}
								{slashHighlight(item.label, slashMenu.query)?.[0]}<strong
									>{slashHighlight(item.label, slashMenu.query)?.[1]}</strong
								>{slashHighlight(item.label, slashMenu.query)?.[2]}
							{:else}
								{item.label}
							{/if}
						</span>
						<span class="slash-item-hint">{item.hint}</span>
					</button>
				{/each}
			</div>
		{/if}

		{#if !selectedId}
			<div class="notes-welcome">
				{#if !listVisible}
					<button type="button" class="notes-action-button" onclick={() => (listVisible = true)}>
						Show notes list
					</button>
				{/if}
				<p>No note selected.</p>
				<button type="button" class="notes-new-button" onclick={() => void createNew()}>
					<Icon name="plus" size={14} /> Create a note
				</button>
			</div>
		{/if}
	</section>
</div>

<UnsavedChangesDialog
	open={pendingNoteNav !== null}
	sources={unsavedSources}
	busy={saving}
	onSave={() => void saveAndContinueNote()}
	onDiscard={discardAndContinueNote}
	onCancel={() => (pendingNoteNav = null)}
/>

<NotePropertiesDialog
	open={!!propertiesNote}
	note={propertiesNote}
	documentMeta={propertiesNote?.document_id
		? (documentMeta[propertiesNote.document_id] ?? null)
		: null}
	onClose={() => (propertiesNote = null)}
/>

<NoteVersionsDialog
	open={versionsDialogOpen}
	noteId={selectedId}
	noteTitle={selectedTitle}
	currentRevision={revision}
	onClose={() => (versionsDialogOpen = false)}
	onRestore={(version) => void restoreVersion(version)}
/>
