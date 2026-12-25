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
		selectedRect,
		CellSelection,
		TableMap,
		TableView,
	} from "prosemirror-tables";
	import {
		NOTE_HIGHLIGHT_VALUES,
		editorSchema,
		codeBlockKeymap,
		codeHighlightPlugin,
		emptyLinePlaceholderPlugin,
		exitEmptyStyledLine,
		mathOpenPlugin,
		parseMarkdown,
		serializeMarkdown,
		splitTaskItem,
		taskCheckboxPlugin,
	} from "../../lib/editor";
	import {
		MATH_SNIPPETS,
		insertMathSnippet,
		normalizeMathLatex,
		renderMath,
		unknownCommands,
		type MathSnippet,
	} from "../../lib/math";
	import FocusModeButton from "../shared/FocusModeButton.svelte";
	import NotePropertiesDialog, {
		type LinkedDocumentMeta,
	} from "./NotePropertiesDialog.svelte";
	import NoteVersionsDialog from "./NoteVersionsDialog.svelte";
	import UnsavedChangesDialog from "../dialogs/UnsavedChangesDialog.svelte";
	import ConfirmDialog from "../dialogs/ConfirmDialog.svelte";
	import MenuSelect, { type MenuSelectOption } from "../shared/MenuSelect.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import Icon, { type IconName } from "../shared/Icons.svelte";
	import SearchSnippet from "../shared/SearchSnippet.svelte";
	import {
		createNote,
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
	} from "../../lib/api";
	import { READING_WIDTHS, compactLineHeight, type NotesSettings } from "../../lib/theme";
	import { notesNodeViews } from "../../lib/notesNodeViews";
	import NotesListPane from "./NotesListPane.svelte";
	import { formatDateOnly, formatWhen } from "../../lib/format";
	import * as notesCommands from "../../lib/notesCommands";
	import {
		filteredSlashItems,
		slashHighlight,
		slashMenuPlugin,
		type SlashItem,
		type SlashMenuState,
	} from "../../lib/notesSlash";
	import {
		NotesTableView,
		arrowDownOutOfTable,
		closeSelectionTableOptions,
		insertTableSized,
		openTableOptionsForSelection,
		tableActivePlugin,
		tabThroughTable,
	} from "../../lib/notesTable";

	import "../../styles/notes.css";

	interface NotesViewProps {
		onToast: (message: string, tone?: "info" | "error") => void;
		notesSettings: NotesSettings;
		/** Search-hit deep link: select this note when it appears. A
		 *  one-shot command keyed by `nonce`, not a standing selection:
		 *  this instance consumes each nonce once (see the focus effect
		 *  below) and reports it via `onFocusNoteHandled` so the shell
		 *  can drop it instead of re-issuing it on every remount. */
		focusNote?: { id: string; nonce: number } | null;
		/** The focus command with this nonce was consumed here. */
		onFocusNoteHandled?: (nonce: number) => void;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
		onNotesSettingsChange?: (next: NotesSettings) => void;
		/** Library document id → collection names (for the list filter). */
		documentCollections?: Record<string, string[]>;
		/** Library document id → display metadata (Properties dialog). */
		documentMeta?: Record<string, LinkedDocumentMeta>;
		/** Open a linked library document in the split pane. */
		onOpenDocumentSplit?: (documentId: string) => void;
		/** Open this note beside the current surface (split view). */
		onOpenNoteSplit?: (note: NoteSummary) => void;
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
		onFocusNoteHandled,
		focusMode = false,
		onToggleFocusMode,
		onNotesSettingsChange,
		documentCollections = {},
		documentMeta = {},
		onOpenDocumentSplit,
		onOpenNoteSplit,
		onOpenNoteInNewTab,
		onNavigateNote,
		notesSyncVersion = 0,
		onNotesChanged,
		onDirtyChange,
		registerSaver,
		embeddedNoteId = null,
		onNoteTitleChange,
	}: NotesViewProps = $props();

	// The focus command present at mount (the Library deep-link case:
	// the shell sets it before switching to this view, so it is the
	// initial prop). Snapshot the object reference now — the shell
	// replaces it with a fresh object per command and nulls it once
	// handled, so identity distinguishes "the command this mount
	// started with" from later commands. Ownership is split by it:
	// `onMount` (below) solely handles this mount-time command during
	// initial load, and the focus effect ignores it and handles only
	// commands that arrive while mounted. Two concurrent loaders for
	// the initial selection (onMount's first-note fallback vs the
	// effect's deep-link) otherwise race: whichever `getNote`
	// resolves last wins, which surfaced as "opens the last opened
	// note instead of the selected one".
	// svelte-ignore state_referenced_locally -- intentional mount-time snapshot; see above
	const mountFocus = focusNote;

	// Rich-text (ProseMirror) editing with Markdown as canonical storage:
	// the editor serializes to Markdown on change and the same debounced,
	// revision-checked autosave path persists it. There is deliberately
	// no Source/Preview mode for notes — rich text is the only surface
	// (Reading merely locks editing). The autosave debounce delay comes
	// from notesSettings.autosaveDelayMs (Settings → Notes).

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
	let selectedCreatedAt = $state<number | null>(null);
	let selectedTags = $state<string[]>([]);
	let newTag = $state("");
	let savingTags = $state(false);
	let propertiesNote = $state<import("../../lib/api").Note | null>(null);
	let versionsDialogOpen = $state(false);

	let saving = $state(false);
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
	let slashMenu = $state<SlashMenuState | null>(null);

	// /math + Insert-menu popup: write LaTeX in a small floating editor
	// (live preview + snippet palette) first; confirming inserts the
	// single inline math node at the captured caret position. Esc
	// from the slash menu restores the typed "/math" text; cancelling
	// an Insert-menu popup restores nothing.
	let mathPopup = $state<{
		pos: number;
		x: number;
		y: number;
		fromSlash: boolean;
	} | null>(null);

	function openMathPopup(fromSlash = false) {
		const view = editorView;
		if (!view) return;
		const pos = view.state.selection.from;
		const coords = view.coordsAtPos(pos);
		mathDraft = "";
		mathPopup = { pos, x: coords.left, y: coords.bottom, fromSlash };
	}
	let mathDraft = $state("");
	let mathInputEl = $state<HTMLTextAreaElement | null>(null);
	let mathPopupEl = $state<HTMLDivElement | null>(null);
	$effect(() => {
		if (mathPopup) mathInputEl?.focus();
	});
	// Keep the popup inside the viewport: after it renders at its
	// measured size, nudge it up/left when it would overflow.
	$effect(() => {
		if (!mathPopup || !mathPopupEl) return;
		const rect = mathPopupEl.getBoundingClientRect();
		const dy = rect.bottom - (window.innerHeight - 8);
		const dx = rect.right - (window.innerWidth - 8);
		if (dy > 0 || dx > 0) {
			mathPopup = {
				...mathPopup,
				x: Math.max(8, mathPopup.x - Math.max(0, dx)),
				y: Math.max(8, mathPopup.y - Math.max(0, dy)),
			};
		}
	});
	// Clicking away commits typed LaTeX (never lose it) or discards an
	// empty popup, without stealing the click's caret placement.
	$effect(() => {
		if (!mathPopup) return;
		const onPointerDown = (event: PointerEvent) => {
			if (mathPopupEl?.contains(event.target as Node)) return;
			if (mathDraft.trim()) confirmMathPopup(false);
			else {
				mathPopup = null;
				mathDraft = "";
			}
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		return () => window.removeEventListener("pointerdown", onPointerDown, true);
	});

	function insertMathPopupSnippet(snippet: MathSnippet) {
		const ta = mathInputEl;
		if (!ta) return;
		const start = ta.selectionStart ?? ta.value.length;
		const end = ta.selectionEnd ?? start;
		const res = insertMathSnippet(mathDraft, start, end, snippet);
		mathDraft = res.value;
		requestAnimationFrame(() => {
			ta.focus();
			ta.setSelectionRange(res.selStart, res.selEnd);
		});
	}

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


	const READING_WIDTH_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "comfortable", label: "Comfortable", description: "Centred readable column ≈ 896px" },
		{ value: "wide", label: "Wide", description: "Expanded centred width ≈ 1152px" },
		{ value: "full", label: "Full width", description: "Uses the whole editor pane" },
	];

	const FONT_SIZE_OPTIONS: MenuSelectOption<string>[] = [11, 12, 13, 14, 15, 16, 18, 20].map(
		(n) => ({ value: String(n), label: `${n} px` }),
	);

	// Mirrors Settings → Editor note font families (same values as
	// NotesSettings.fontFamily); kept beside FONT_SIZE_OPTIONS since
	// the toolbar toggle between style and size drives the same setting.
	const FONT_FAMILY_OPTIONS: MenuSelectOption<string>[] = [
		{ value: "system", label: "System UI" },
		{ value: "sans", label: "Sans" },
		{ value: "inter", label: "Inter" },
		{ value: "geist", label: "Geist" },
		{ value: "manrope", label: "Manrope" },
		{ value: "google-sans", label: "Google Sans" },
		{ value: "serif", label: "Serif" },
		{ value: "handwriting", label: "Handwriting" },
		{ value: "mono", label: "Mono" },
	];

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
		if (!toolbarMenu) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!(event.target as Element).closest(".notes-menu-wrap")) closeToolbarMenus();
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		return () => window.removeEventListener("pointerdown", onPointerDown, true);
	});

	function toggleTypewriterMode() {
		// Standardized behavior: toggling only flips the setting
		// (padding + caret centering on subsequent edits). The caret
		// and scroll position are left exactly where they are,
		// just like leaving normal mode — no jump on toggle.
		onNotesSettingsChange?.({
			...notesSettings,
			typewriterMode: !notesSettings.typewriterMode,
		});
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
		// Show/hide the note list (Ctrl+Shift+L), anywhere in Notes.
		// Embedded (split-pane) instances have no list to toggle.
		if (
			(event.ctrlKey || event.metaKey) &&
			event.shiftKey &&
			event.key.toLowerCase() === "l" &&
			!embeddedNoteId
		) {
			event.preventDefault();
			listVisible = !listVisible;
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
		geist: '"Geist", ui-sans-serif, system-ui, sans-serif',
		manrope: '"Manrope", ui-sans-serif, system-ui, sans-serif',
		"google-sans": '"Google Sans", ui-sans-serif, system-ui, sans-serif',
	};
	const editorStyle = $derived(
		`font-family: ${FONT_FAMILIES[notesSettings.fontFamily]}; font-size: ${notesSettings.fontSize}px; line-height: ${notesSettings.lineHeight}; padding-bottom: ${notesSettings.bottomPadding}px; --notes-bottom-padding: ${notesSettings.bottomPadding}px; --notes-reading-width: ${READING_WIDTHS[notesSettings.readingWidth]}; --note-table-line-height: ${compactLineHeight(notesSettings.lineHeight)}; --note-list-line-height: ${compactLineHeight(notesSettings.lineHeight)}; --note-table-radius: ${notesSettings.tableCornerRadius}px; --note-title-divider-color: ${notesSettings.showTitleDivider ? "var(--line)" : "transparent"}`,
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
		name === ALL_COLLECTIONS ? "Notes" : name;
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
			// The saved body carries a new derived title (rename): tell
			// the shell so Library rows refresh from the updated note
			// titles instead of going stale until the next refresh.
			onNotesChanged?.();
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
		saveTimer = setTimeout(() => void persist(), notesSettings.autosaveDelayMs);
	}

	// Clicking the empty pane below the last occupied line continues
	// the note at the end: append a fresh paragraph after the last
	// block (table, list, code, …) and put the caret in it — or, when
	// the note already ends in an empty paragraph, move the caret
	// there. Clicks at/above the last block keep native behavior.
	function handleBelowContentMouseDown(event: MouseEvent) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
		if (!editing || !editorView?.editable) return;
		// Identical in normal and typewriter modes (standardized):
		// the 50vh typewriter padding is exactly the empty space
		// this handler targets. The capture-phase pointerdown that
		// precedes mousedown stamps lastPointerDownAt, so the
		// typewriter centering effect stays out of this click.
		const lastEl = editorView.dom.lastElementChild;
		if (!lastEl) return;
		if (event.clientY <= lastEl.getBoundingClientRect().bottom) return;
		event.preventDefault();
		const { doc, schema } = editorView.state;
		const lastNode = doc.lastChild;
		if (lastNode?.type.name === "paragraph" && lastNode.content.size === 0) {
			const pos = doc.content.size - lastNode.nodeSize + 1;
			editorView.dispatch(
				editorView.state.tr.setSelection(TextSelection.create(doc, pos)).scrollIntoView(),
			);
		} else {
			const end = doc.content.size;
			const tr = editorView.state.tr.insert(end, schema.nodes.paragraph.create());
			tr.setSelection(TextSelection.create(tr.doc, end + 1)).scrollIntoView();
			editorView.dispatch(tr);
		}
		editorView.focus();
	}

	// Monotonic load token: rapid selections (or an initial load
	// racing a deep-link) can overlap `getNote` calls; only the most
	// recent load may commit. Without this, whichever response
	// resolves last wins, regardless of click order.
	let loadSeq = 0;

	async function loadSelected(id: string) {
		const seq = ++loadSeq;
		// Start each note at the top: the scroll container outlives the
		// per-note EditorView, so a retained scrollTop from the previous
		// note otherwise leaves an ever-growing blank gap at the top.
		workspaceEl?.querySelector(".notes-rich")?.scrollTo(0, 0);
		const note = await getNote(id);
		if (seq !== loadSeq) return; // superseded by a newer selection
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

	let trashConfirmNote = $state<NoteSummary | null>(null);

	async function trashNoteById(id: string) {
		const wasSelected = id === selectedId;
		try {
			await trashNote(id);
			if (wasSelected) {
				selectedId = null;
				draft = "";
				savedBody = "";
				revision = 0;
				selectedCreatedAt = null;
				selectedTags = [];
					}
			await refreshList();
			if (wasSelected && notes[0]) await loadSelected(notes[0].id);
			onNotesChanged?.();
			onToast(`Note moved to trash.`);
		} catch (cause) {
			toastError(cause);
		}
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

	const SLASH_ITEMS: SlashItem[] = [
		{ id: "h1", label: "Heading 1", hint: "#", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 1 })(v.state, v.dispatch.bind(v)) },
		{ id: "h2", label: "Heading 2", hint: "##", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 2 })(v.state, v.dispatch.bind(v)) },
		{ id: "h3", label: "Heading 3", hint: "###", icon: "hash", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 3 })(v.state, v.dispatch.bind(v)) },
		{ id: "bullet", label: "Bullet list", hint: "•", icon: "list", divider: true, apply: () => toggleList("bullet") },
		{ id: "ordered", label: "Numbered list", hint: "1.", icon: "list-ordered", apply: () => toggleList("ordered") },
		{ id: "task", label: "Checklist", hint: "☑", icon: "list-check", apply: () => toggleTaskList() },
		{ id: "table", label: "Table", hint: "3×2", icon: "table", divider: true, apply: () => insertTableSized(3, 2, editorView) },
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
			apply: () => openMathPopup(true),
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

	let slashOptionRefs = $state<(HTMLButtonElement | null)[]>([]);
	$effect(() => {
		if (slashMenu) slashOptionRefs[slashMenu.active]?.scrollIntoView({ block: "nearest" });
	});

	function applySlashItem(item: SlashItem) {
		const view = editorView;
		const menu = slashMenu;
		if (!view || !menu) return;
		slashMenu = null;
		view.dispatch(view.state.tr.delete(menu.from, menu.to));
		item.apply(view);
		view.focus();
	}

	function confirmMathPopup(focusView = true) {
		const view = editorView;
		const pop = mathPopup;
		if (!view || !pop) return;
		const latex = normalizeMathLatex(mathDraft);
		mathPopup = null;
		mathDraft = "";
		if (latex) {
			// The one math node, inserted in the text flow at the
			// captured caret position.
			const node = editorSchema.nodes.math_inline.create({ latex });
			const at = Math.min(pop.pos, view.state.doc.content.size);
			const tr = view.state.tr.setSelection(TextSelection.create(view.state.doc, at));
			tr.replaceSelectionWith(node);
			view.dispatch(tr);
		}
		if (focusView) view.focus();
	}

	function cancelMathPopup() {
		const view = editorView;
		const pop = mathPopup;
		if (!view || !pop) return;
		mathPopup = null;
		mathDraft = "";
		// Restore the typed slash text so cancelling is lossless —
		// but only when the popup came from the slash menu; an
		// Insert-menu popup never typed anything to restore.
		if (pop.fromSlash) {
			const at = Math.min(pop.pos, view.state.doc.content.size);
			view.dispatch(view.state.tr.insertText("/math", at));
		}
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
			// $…$ typed inline → inline math atom; $$…$$ (the legacy
			// display form) converts to the same atom in place, so
			// typing a displayed equation lands inline instead of
			// breaking. Content may not start/end with whitespace
			// (keeps "costs $5 and $10" literal), and a lone "$x$"
			// right after a "$" is left alone — the user is probably
			// still typing the closing "$$".
			new InputRule(
				/\$\$([^$\n]+?)\$\$$|\$([^$\n]+?)\$$/,
				(state, match, start, end) => {
					const raw = match[1] ?? match[2] ?? "";
					const latex = raw.trim();
					if (!latex || /^\s/.test(raw) || /\s$/.test(raw)) return null;
					if (start > 0 && state.doc.textBetween(start - 1, start) === "\\") return null;
					if (match[1] === undefined && start > 0 && state.doc.textBetween(start - 1, start) === "$") return null;
					return state.tr.replaceWith(
						start,
						end,
						schema.nodes.math_inline.create({ latex }),
					);
				},
			),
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
				slashMenuPlugin({
					items: SLASH_ITEMS,
					getMenu: () => slashMenu,
					setMenu: (m) => (slashMenu = m),
					onPick: (_view, item) => applySlashItem(item),
					isActive: () => editing,
				}),
				mathOpenPlugin(),
				codeBlockKeymap(),
				keymap({
					Enter: chainCommands(
						exitEmptyStyledLine,
						splitTaskItem,
						splitListItem(schema.nodes.list_item),
						splitBlock,
					),
					ArrowDown: arrowDownOutOfTable,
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
			nodeViews: notesNodeViews,
			editable: () => editing,
			// Single scroll owner in BOTH modes: this handler claims
			// every scrollIntoView request. Typewriter mode centers
			// the caret line; normal mode performs PM's stock
			// minimal caret-into-view scroll (same rect math as
			// PM's scrollRectIntoView, 5px margin). One owner means
			// the two modes differ only in *where* the (identical)
			// caret lands, never in who moves the viewport.
			handleScrollToSelection: (view) => {
				if (!editing) return false;
				if (notesSettings.typewriterMode) {
					// Typewriter centering ("jumping") only while the
					// caret is on the last line; anywhere else, fall
					// through to PM's stock minimal caret-into-view
					// scroll below/after this handler instead of
					// yanking the viewport to centre.
					if (caretOnLastLine()) {
						centerCaretLine(true);
						return true;
					}
					return false;
				}
				const sel = view?.state.selection;
				if (sel?.empty) {
					const container = editorHost?.closest<HTMLElement>(".notes-rich");
					if (container) {
						const rect = view.coordsAtPos(sel.from);
						const cr = container.getBoundingClientRect();
						let delta = 0;
						if (rect.top < cr.top) delta = rect.top - cr.top - 5;
						else if (rect.bottom > cr.bottom) delta = rect.bottom - cr.bottom + 5;
						if (delta) container.scrollTop += delta;
						return true;
					}
				}
				return false;
			},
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
				// Typewriter centering is driven by the editorTick
				// effect below, timestamped here so bare caret moves
				// don't yank the scroll position.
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
	// Last editor pointerdown: caret moves from clicks must not be
	// recentered (the user is deliberately repositioning; centering
	// right after a click yanks the page unexpectedly).
	let lastPointerDownAt = 0;

	/** True when the collapsed caret sits on the final rendered line
	 *  of the document (its line bottom aligns with the last block's
	 *  bottom, within a fraction of a line — wrapped-line neighbours
	 *  are a full line-height away, so this distinguishes them).
	 *  Typewriter centering is gated on this so editing anywhere
	 *  above the last line never makes the viewport jump. */
	function caretOnLastLine(): boolean {
		const view = editorView;
		if (!view) return false;
		const sel = view.state.selection;
		if (!sel.empty) return false;
		const lastEl = view.dom.lastElementChild as HTMLElement | null;
		if (!lastEl) return false;
		const caret = view.coordsAtPos(sel.from);
		const lineHeight = Math.max(1, caret.bottom - caret.top);
		const lastBottom = lastEl.getBoundingClientRect().bottom;
		return caret.bottom >= lastBottom - Math.max(2, lineHeight * 0.75);
	}

	/** Scroll so the caret line sits at the vertical centre of the
	 *  editor pane (typewriter mode). Automatic calls only centre
	 *  while the caret is on the last line; explicit navigation
	 *  (TOC jumps) passes `force`. No-op without a collapsed caret. */
	function centerCaretLine(force = false) {
		const view = editorView;
		if (!view || !editorHost) return;
		if (!force && !caretOnLastLine()) return;
		const container = editorHost.closest<HTMLElement>(".notes-rich");
		if (!container) return;
		const sel = view.state.selection;
		if (!sel.empty) return;
		const coords = view.coordsAtPos(sel.from);
		const cr = container.getBoundingClientRect();
		const delta = (coords.top + coords.bottom) / 2 - (cr.top + cr.height / 2);
		if (Math.abs(delta) > 1) {
			const max = Math.max(0, container.scrollHeight - container.clientHeight);
			container.scrollTop = Math.min(max, Math.max(0, container.scrollTop + delta));
		}
	}

	// Settle pass for doc-changing transactions that did NOT request
	// a scroll (handleScrollToSelection already centered flagged
	// ones synchronously): double-rAF lets layout settle first.
	$effect(() => {
		void editorTick;
		if (!notesSettings.typewriterMode || !editing) return;
		if (performance.now() - lastDocChangeAt > 400) return;
		if (performance.now() - lastPointerDownAt <= 400) return;
		requestAnimationFrame(() =>
			requestAnimationFrame(() => {
				if (notesSettings.typewriterMode) centerCaretLine();
			}),
		);
	});

	// Floating table of contents: headings collected from the live
	// doc (recomputed per editor tick), active = last heading at or
	// above the reading line near the top of the scroll pane.
	interface TocHeading {
		pos: number;
		level: number;
		text: string;
	}
	let tocOpen = $state(false);
	let activeTocPos = $state<number | null>(null);
	const tocHeadings = $derived.by((): TocHeading[] => {
		void editorTick;
		if (!editorView || !selectedId) return [];
		const out: TocHeading[] = [];
		editorView.state.doc.descendants((node, pos) => {
			if (node.type.name === "heading") {
				const text = node.textContent.trim();
				if (text) out.push({ pos, level: Number(node.attrs.level ?? 1), text });
			}
		});
		return out;
	});
	const showTocButton = $derived(
		notesSettings.showTableOfContents && !embeddedNoteId && tocHeadings.length >= 2,
	);

	function updateActiveToc() {
		const view = editorView;
		if (!view || tocHeadings.length === 0) {
			activeTocPos = null;
			return;
		}
		const container = editorHost?.closest<HTMLElement>(".notes-rich");
		if (!container) return;
		const threshold = container.getBoundingClientRect().top + 90;
		let active: number | null = tocHeadings[0].pos;
		for (const h of tocHeadings) {
			const dom = view.nodeDOM(h.pos) as HTMLElement | null;
			if (dom && dom.getBoundingClientRect().top <= threshold) active = h.pos;
			else if (dom) break;
		}
		activeTocPos = active;
	}

	$effect(() => {
		void editorTick;
		requestAnimationFrame(updateActiveToc);
	});

	// Close the TOC on outside presses / Escape (capture phase, like
	// the table options menu).
	$effect(() => {
		if (!tocOpen) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!(event.target as Element).closest(".notes-toc-panel, .notes-toc-button")) {
				tocOpen = false;
			}
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				event.preventDefault();
				event.stopPropagation();
				tocOpen = false;
			}
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		window.addEventListener("keydown", onKeyDown, true);
		return () => {
			window.removeEventListener("pointerdown", onPointerDown, true);
			window.removeEventListener("keydown", onKeyDown, true);
		};
	});

	function jumpToTocHeading(heading: TocHeading) {
		const view = editorView;
		if (!view) return;
		tocOpen = false;
		// Pointer-initiated: suppresses typewriter recentering below.
		lastPointerDownAt = performance.now();
		view.dispatch(
			view.state.tr.setSelection(TextSelection.create(view.state.doc, heading.pos + 1)),
		);
		// Focus first, then correct the scroll next frame: focusing
		// the editor makes PM/the browser scroll the caret into view,
		// which used to fight the manual adjustment (first click
		// landed wrong, second click — already near target — was
		// accurate). Measuring after focus settles lands it in one.
		view.focus();
		requestAnimationFrame(() => {
			if (notesSettings.typewriterMode) {
				// Typewriter landing: explicit navigation to the
				// heading, so centre it (forced — automatic
				// centring while editing is last-line-only).
				centerCaretLine(true);
			} else {
				const container = editorHost?.closest<HTMLElement>(".notes-rich");
				const dom = view.nodeDOM(heading.pos) as HTMLElement | null;
				if (container && dom) {
					const cr = container.getBoundingClientRect();
					container.scrollTop += dom.getBoundingClientRect().top - cr.top - 84;
				}
			}
			updateActiveToc();
		});
	}

	const runCommand = (
		cmd: Parameters<typeof notesCommands.runCommand>[1],
	) => notesCommands.runCommand(editorView, cmd);

	let textColorChoice = $state("default");
	let highlightChoice = $state("yellow");

	const markColorAtCaret = (markName: string) => {
		void editorTick;
		return notesCommands.markColorAtCaret(editorView, markName);
	};

	// Keep the pending split-button choices synced with the caret.
	$effect(() => {
		const color = markColorAtCaret("textColor");
		if (color) textColorChoice = color;
		const hl = markColorAtCaret("highlight");
		if (hl) highlightChoice = hl;
	});

	const applyTextColor = (choice: string) => {
		textColorChoice = choice;
		notesCommands.applyTextColor(editorView, choice);
	};
	const applyHighlight = (choice: string) => {
		highlightChoice = choice;
		notesCommands.applyHighlight(editorView, choice);
	};
	const markActive = (name: string) => {
		void editorTick;
		return notesCommands.markActive(editorView, name);
	};
	const blockActive = (typeName: string, attrs?: Record<string, unknown>) => {
		void editorTick;
		return notesCommands.blockActive(editorView, typeName, attrs);
	};
	const inList = () => notesCommands.inList(editorView);
	const inTableNow = () => {
		void editorTick;
		return notesCommands.inTableNow(editorView);
	};
	const listKindActive = (kind: "bullet" | "ordered" | "task") => {
		void editorTick;
		return notesCommands.listKindActive(editorView, kind);
	};
	const currentStyle = () => {
		void editorTick;
		return notesCommands.currentStyle(editorView);
	};
	const applyStyle = (choice: string) => notesCommands.applyStyle(editorView, choice);
	const toggleList = (kind: "bullet" | "ordered") =>
		notesCommands.toggleList(editorView, kind);
	const toggleBlockquote = () => notesCommands.toggleBlockquote(editorView);
	const toggleLink = () => notesCommands.toggleLink(editorView);
	const toggleTaskList = () => notesCommands.toggleTaskList(editorView);
	const insertImageFiles = (files: File[], atPos?: number) =>
		notesCommands.insertImageFiles(editorView, files, atPos, toastError);
	const insertImageFromPicker = () =>
		notesCommands.insertImageFromPicker(editorView, toastError);

	// Slash-command tables insert a fixed 3×2 (no size prompt); the
	// toolbar Insert menu's grid picker calls insertTableSized directly.

	onMount(() => {
		const inEditor = (event: PointerEvent) => {
			const t = event.target as Node | null;
			return !!editorHost && !!t && editorHost.contains(t);
		};
		const down = (event: PointerEvent) => {
			if (inEditor(event)) {
				bubblePointerDown = true;
				lastPointerDownAt = performance.now();
			}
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
		// Menus auto-opened for a cell selection close once the
		// selection stops being one (manual menus are unaffected).
		closeSelectionTableOptions(view);
		if (sel.empty || sel.$from.parent.type.name === "code_block") {
			bubblePos = null;
			return;
		}
		// Multi-cell table selection: no floating bubble bar. The
		// table options menu (alignment + cell text formatting for
		// the whole selection) opens in its place once the
		// selection settles, mirroring the bubble's timing.
		if (sel instanceof CellSelection) {
			bubblePos = null;
			const timer = setTimeout(() => {
				if (view.state.selection instanceof CellSelection) {
					openTableOptionsForSelection(view);
				}
			}, 140);
			return () => clearTimeout(timer);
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
			if (current instanceof CellSelection) {
				bubblePos = null;
				openTableOptionsForSelection(view);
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

	// Focus commands are one-shot (keyed by nonce): each nonce is
	// consumed at most once by this instance, however often the effect
	// re-runs. Without this guard the effect below re-fires whenever
	// `selectedId`/`notes` change while a stale focus prop survives in
	// the shell — opening a note from the Library armed it, and every
	// later list click snapped straight back to the deep-linked note,
	// so notes could no longer be changed from the list. Consuming
	// also reports up so the shell clears its copy; a remounted
	// instance must not resurrect an already-handled command.
	let consumedFocusNonce: number | null = null;

	function consumeFocus(focus: { id: string; nonce: number }): boolean {
		if (focus.nonce === consumedFocusNonce) return false;
		if (!notes.some((n) => n.id === focus.id)) return false;
		consumedFocusNonce = focus.nonce;
		onFocusNoteHandled?.(focus.nonce);
		return true;
	}

	onMount(() => {
		void (async () => {
			try {
				await refreshList();
				if (embeddedNoteId) await loadSelected(embeddedNoteId);
				// The mount-time focus command (e.g. a note opened from
				// the Library) wins over the default first-note
				// selection. It is handled here and only here: the
				// focus effect ignores this exact object (see
				// mountFocus), so no second loader races this one.
				// The live-prop identity check also bows out if a
				// newer command arrived (and was consumed by the
				// effect) while the list was loading.
				else if (
					mountFocus &&
					focusNote === mountFocus &&
					notes.some((n) => n.id === mountFocus.id)
				) {
					consumeFocus(mountFocus);
					await loadSelected(mountFocus.id);
				}
				// Fall back to the most recently updated note only when
				// no post-mount focus command is already loading one.
				else if (consumedFocusNonce === null && notes[0]) await loadSelected(notes[0].id);
			} catch (cause) {
				toastError(cause);
			}
		})();
	});

	$effect(() => {
		const focus = focusNote;
		// The mount-time command is owned by onMount above; this
		// effect handles only commands issued while mounted (tab
		// activation, palette/search deep-links, unsaved-dialog
		// resume — each a fresh object from the shell).
		if (!focus || focus === mountFocus) return;
		void focus.nonce;
		// `selectedId` is deliberately read untracked here: this
		// effect must react to a *new* focus command (or the list
		// arriving), never to the selection changing underneath a
		// consumed one. (consumeFocus's nonce guard makes any
		// incidental re-run a no-op regardless.)
		if (!consumeFocus(focus)) return;
		if (untrack(() => selectedId) !== focus.id) {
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
	<NotesListPane
		notes={visibleNotes}
		totalCount={notes.length}
		selectedId={selectedId}
		bind:search
		bind:sort
		bind:selectedCollection
		{collectionNames}
		collectionCount={collectionNoteCount}
		allCollections={ALL_COLLECTIONS}
		{displayCollection}
		bodyHits={noteBodyHits}
		onSelect={(id) => void selectNote(id)}
		onCreate={() => void createNew()}
		onHideList={() => (listVisible = false)}
		onOpenNewTab={(note) =>
			onOpenNoteInNewTab
				? onOpenNoteInNewTab(note.id, note.title || "Untitled note")
				: void selectNote(note.id).then(() => editorView?.focus())}
		{onOpenDocumentSplit}
		{onOpenNoteSplit}
		onProperties={(id) => void openPropertiesFor(id)}
		onVersions={(id) => void openVersionsFor(id)}
		onExport={(id) => void exportNoteById(id)}
		onTrash={(note) => (trashConfirmNote = note)}
	/>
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
							{#if !listVisible && !embeddedNoteId}
								<TooltipButton
									class="tool-button"
									onclick={() => (listVisible = true)}
									aria-label="Show note list"
									label="Show note list"
									shortcut="Ctrl+Shift+L"
									tooltipAlign="start"
								>
									<Icon name="panel-show" size={16} />
								</TooltipButton>
								<span class="notes-toolbar-divider" aria-hidden="true"></span>
							{/if}
							<div class="notes-menu-wrap">
								<TooltipButton
									class="tool-text-button"
									onclick={() => toggleToolbarMenu("insert")}
									aria-expanded={toolbarMenu === "insert"}
									aria-haspopup="menu"
									label="Insert Markdown block"
									hideTooltip
								>
									<Icon name="plus" size={14} /> <span class="notes-toolbar-insert-label">Insert</span>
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
										<button type="button" role="menuitem" onclick={() => { closeToolbarMenus(); openMathPopup(); }}>
											<span class="notes-menu-action-icon"><Icon name="sigma" size={14} /></span>
											<span class="notes-menu-action-copy"><span>Math</span></span>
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
																		onclick={() => { closeToolbarMenus(); insertTableSized(rows, columns, editorView); }}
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
													<div class="notes-menu-divider"></div>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align left"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				horizontalAlign: "start",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-left" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align left</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align center"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				horizontalAlign: "center",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-center" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align center</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align right"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				horizontalAlign: "end",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-right" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align right</span></span>
													</button>
													<span class="notes-menu-divider notes-table-align-separator">|</span>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align top"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				verticalAlign: "top",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-top" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align top</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align middle"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				verticalAlign: "middle",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-middle" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align middle</span></span>
													</button>
													<button type="button" role="menuitem" disabled={!inTableNow()} class="notes-table-align-toggle" aria-label="Align bottom"
														onclick={() => { closeToolbarMenus(); runCommand((st, di) => {
															const { selection } = st;
															if (selection instanceof CellSelection) {
																const fromPos = st.selection.$from;
																let tableDepth = -1;
																for (let d = fromPos.depth; d > 0; d--) {
																	if (fromPos.node(d).type.spec.tableRole === "table") {
																		tableDepth = d;
																		break;
																	}
																}
																if (tableDepth < 0) return true;
																const tablePos = fromPos.start(tableDepth) - 1;
																const table = fromPos.node(tableDepth);
																if (table) {
																	const map = TableMap.get(table);
																	const rect = selectedRect(st);
																	const tr = st.tr;
																	const seen = new Set();
																	for (const relPos of map.cellsInRect(rect)) {
																		if (seen.has(relPos)) continue;
																		seen.add(relPos);
																		const cell = table.nodeAt(relPos);
																		if (cell) {
																			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
																				...cell.attrs,
																				verticalAlign: "bottom",
																			});
																		}
																	}
																	if (tr.steps.length) di(tr);
																}
															}
															return true;
														}); }}>
														<span class="notes-menu-action-icon"><Icon name="align-bottom" size={13} /></span>
														<span class="notes-menu-action-copy"><span>Align bottom</span></span>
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

							<div class="toolbar-group notes-history-group" role="group" aria-label="History">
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
									class="tool-button notes-redo-button"
									onclick={() => runCommand((st, di) => redo(st, di))}
									disabled={!redoAvailable}
									aria-label="Redo"
									label="Redo"
								>
									<Icon name="redo" size={16} />
								</TooltipButton>
							</div>

							<span class="notes-toolbar-divider notes-tb-divider-after-history" aria-hidden="true"></span>

							<MenuSelect
								class="notes-toolbar-menu notes-style-menu-select notes-hide-embedded"
								value={currentStyle()}
								options={STYLE_OPTIONS}
								label="Text style"
								hideTooltip
								onChange={applyStyle}
							/>

							<MenuSelect
								class="notes-toolbar-menu notes-fontfamily-menu notes-hide-embedded"
								value={notesSettings.fontFamily}
								options={FONT_FAMILY_OPTIONS}
								label="Font family"
								hideTooltip
								onChange={(v) =>
									onNotesSettingsChange?.({
										...notesSettings,
										fontFamily: v as NotesSettings["fontFamily"],
									})}
							/>

							<MenuSelect
								class="notes-toolbar-menu notes-hide-embedded notes-fontsize-menu"
								value={String(notesSettings.fontSize)}
								options={FONT_SIZE_OPTIONS}
								label="Font size"
								hideTooltip
								onChange={(v) =>
									onNotesSettingsChange?.({
										...notesSettings,
										fontSize: Number(v),
									})}
							/>

							<span class="notes-toolbar-divider notes-tb-divider-after-fontsize" aria-hidden="true"></span>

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

							<span class="notes-toolbar-divider notes-tb-divider-before-lists" aria-hidden="true"></span>

							<div class="toolbar-group notes-hide-embedded notes-lists-group" role="group" aria-label="Lists">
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
							class="notes-toolbar-menu notes-readingwidth-menu"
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
									{#if onOpenNoteSplit}
										<button
											type="button"
											role="menuitem"
											class="notes-hide-embedded"
											disabled={!selectedSummary}
											onclick={() => {
												closeToolbarMenus();
												if (selectedSummary) onOpenNoteSplit(selectedSummary);
											}}
										>
											<span class="notes-menu-action-icon"><Icon name="grid" size={13} /></span>
											<span class="notes-menu-action-copy"><span>Open in split view</span></span>
										</button>
									{/if}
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
									<button
										type="button"
										role="menuitem"
										class="is-danger"
										onclick={() => {
											closeToolbarMenus();
											if (selectedSummary) trashConfirmNote = selectedSummary;
										}}
									>
										<span class="notes-menu-action-icon"><Icon name="trash" size={13} /></span>
										<span class="notes-menu-action-copy"><span>Move to trash</span></span>
									</button>
								</div>
							{/if}
						</div>
					</div>
				</div>
				{#if showTocButton}
					<TooltipButton
						class="notes-toc-button"
						onclick={() => (tocOpen = !tocOpen)}
						aria-label="Table of contents"
						aria-expanded={tocOpen}
						label="Table of contents"
						tooltipAlign="end"
					>
						<Icon name="list" size={16} />
					</TooltipButton>
					{#if tocOpen}
						<div class="notes-toc-panel" role="dialog" aria-label="Table of contents">
							<div class="notes-toc-head">
								<span>Table of contents</span>
								<button
									type="button"
									class="notes-toc-close"
									aria-label="Close table of contents"
									onclick={() => (tocOpen = false)}
								>
									<Icon name="close" size={13} />
								</button>
							</div>
							<div class="notes-toc-list">
								{#each tocHeadings as heading (heading.pos)}
									<button
										type="button"
										class={`notes-toc-item lvl-${heading.level} ${activeTocPos === heading.pos ? "is-active" : ""}`}
										title={heading.text}
										onclick={() => jumpToTocHeading(heading)}
									>
										{heading.text}
									</button>
								{/each}
							</div>
						</div>
					{/if}
				{/if}
				<!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
				<div
					class="notes-rich"
					style={editorStyle}
					onmousedown={handleBelowContentMouseDown}
					onscroll={updateActiveToc}
				>
					<div bind:this={editorHost} class="notes-rich-host"></div>
				</div>
			</div>

			<footer class="notes-statusbar">
				<div class="notes-status-tags" aria-label="Tags">
					<Icon name="tag" size={13} class="notes-status-tag-icon" />
					<div class="notes-status-tag-list">
						{#each selectedTags as tag (tag)}
							<span class="notes-status-tag">
								<span class="notes-status-tag-name">{tag}</span>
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
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("strong") ? "is-active" : ""}`} label="Bold" aria-label="Bold" aria-pressed={markActive("strong")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strong)(st, di))}><strong>B</strong></TooltipButton>
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("em") ? "is-active" : ""}`} label="Italic" aria-label="Italic" aria-pressed={markActive("em")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.em)(st, di))}><em>I</em></TooltipButton>
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("strike") ? "is-active" : ""}`} label="Strikethrough" aria-label="Strikethrough" aria-pressed={markActive("strike")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strike)(st, di))}><s>S</s></TooltipButton>
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("underline") ? "is-active" : ""}`} label="Underline" aria-label="Underline" aria-pressed={markActive("underline")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.underline)(st, di))}><span class="notes-underline-glyph">U</span></TooltipButton>
				<MenuSelect
					class="notes-toolbar-menu notes-highlight-menu"
					value={markColorAtCaret("highlight") ?? highlightChoice}
					options={HIGHLIGHT_OPTIONS}
					label="Highlight" hideTooltip
					dropdownLabel="Choose highlight color"
					buttonClass="notes-highlight-button"
					hideValueSwatch
					split
					renderValue={highlightGlyph}
					onMainClick={() => applyHighlight(highlightChoice)}
					onChange={applyHighlight}
				/>
				<span class="notes-tool-sep" aria-hidden="true"></span>
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("link") ? "is-active" : ""}`} label="Link" aria-label="Link" aria-pressed={markActive("link")} onclick={toggleLink}>Link</TooltipButton>
				<TooltipButton hideTooltip class={`notes-tool-button ${markActive("code") ? "is-active" : ""}`} label="Inline code" aria-label="Inline code" aria-pressed={markActive("code")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.code)(st, di))}>&lt;/&gt;</TooltipButton>
			</div>
		{/if}

		{#if mathPopup}
			<div
				bind:this={mathPopupEl}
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
					rows={2}
					spellcheck="false"
					placeholder={"LaTeX, e.g. \\frac{a}{b} + x^2"}
					aria-label="LaTeX source"
				></textarea>
				{#if mathDraft.trim()}
					<div class="math-popup-preview" aria-hidden="true">
						{@html renderMath(mathDraft)}
					</div>
				{/if}
				{#if unknownCommands(mathDraft).length}
					<div class="math-editor-warn" role="status">
						Unsupported: {unknownCommands(mathDraft).map((n) => `\\${n}`).join(", ")}
					</div>
				{/if}
				<div class="math-editor-snippets" role="group" aria-label="Insert math symbol">
					{#each MATH_SNIPPETS as snippet (snippet.insert)}
						<TooltipButton
							label={snippet.title}
							class="math-editor-snippet"
							aria-label={`Insert ${snippet.title.toLowerCase()}`}
							onclick={() => insertMathPopupSnippet(snippet)}>{snippet.label}</TooltipButton>
					{/each}
				</div>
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
				{#each filteredSlashItems(SLASH_ITEMS, slashMenu.query) as item, i (item.id)}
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

<ConfirmDialog
	open={trashConfirmNote !== null}
	eyebrow="Move to trash"
	title={`Move \u201c${trashConfirmNote?.title || "Untitled note"}\u201d to trash?`}
	body={trashConfirmNote && trashConfirmNote.id === selectedId && dirty
		? "This note has unsaved changes, which will be discarded. It stays in Trash for 30 days and can be restored from there."
		: "The note stays in Trash for 30 days and can be restored from there. Nothing is deleted permanently yet."}
	confirmLabel="Move to trash"
	danger
	onConfirm={() => {
		const note = trashConfirmNote;
		trashConfirmNote = null;
		if (note) void trashNoteById(note.id);
	}}
	onCancel={() => (trashConfirmNote = null)}
/>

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
