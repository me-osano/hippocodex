<script lang="ts">
	import { onMount, onDestroy, untrack } from "svelte";
	import { EditorState, Plugin, PluginKey, type Transaction } from "prosemirror-state";
	import { EditorView } from "prosemirror-view";
	import { history, undo, redo } from "prosemirror-history";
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
	} from "prosemirror-tables";
	import { TableView } from "prosemirror-tables";
	import {
		editorSchema,
		parseMarkdown,
		serializeMarkdown,
		taskCheckboxPlugin,
	} from "../lib/editor";
	import FocusModeButton from "./FocusModeButton.svelte";
	import Icon from "./Icons.svelte";
	import {
		createNote,
		deleteNote,
		exportDocumentDialog,
		exportNote,
		getNote,
		importAttachmentFile,
		listNotes,
		pickImageFileDialog,
		saveAttachment,
		saveNote,
		type NoteSummary,
	} from "../lib/api";

	import "../styles/notes.css";

	interface NotesViewProps {
		onToast: (message: string, tone?: "info" | "error") => void;
		notesSettings: import("../lib/theme").NotesSettings;
		/** Search-hit deep link: select this note when it appears. */
		focusNote?: { id: string; nonce: number } | null;
		focusMode?: boolean;
		onToggleFocusMode?: () => void;
	}

	let {
		onToast,
		notesSettings,
		focusNote = null,
		focusMode = false,
		onToggleFocusMode,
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
	let saving = $state(false);
	let confirmDelete = $state(false);
	// svelte-ignore state_referenced_locally -- the setting is the initial visibility only; the toggle owns it afterwards
	const initialListVisible = notesSettings.showNoteListByDefault;
	let listVisible = $state(initialListVisible);
	let saveTimer: ReturnType<typeof setTimeout> | null = null;
	let editorHost = $state<HTMLDivElement | null>(null);
	let editorView: EditorView | null = null;
	let editorTick = $state(0);
	let bubblePos = $state<{ x: number; y: number } | null>(null);
	interface SlashMenuState {
		query: string;
		from: number;
		to: number;
		active: number;
		x: number;
		y: number;
	}
	let slashMenu = $state<SlashMenuState | null>(null);

	function handleWindowKeys(event: KeyboardEvent) {
		// The editor's own Escape handling dismisses the slash menu first;
		// only an unadorned Escape leaves focus mode.
		if (event.key === "Escape" && focusMode && !slashMenu) onToggleFocusMode?.();
	}
	let suppressEditorSync = false;
	let lastSyncedDraft: string | null = null;

	const FONT_FAMILIES: Record<string, string> = {
		system: "var(--font-ui)",
		serif: "var(--font-serif)",
		sans: "var(--font-ui)",
		mono: "var(--font-mono)",
	};
	const editorStyle = $derived(
		`font-family: ${FONT_FAMILIES[notesSettings.fontFamily]}; font-size: ${notesSettings.fontSize}px; line-height: ${notesSettings.lineHeight}`,
	);

	const dirty = $derived(selectedId !== null && draft !== savedBody);
	const visibleNotes = $derived.by(() => {
		const q = search.trim().toLowerCase();
		if (!q) return notes;
		return notes.filter((n) => n.title.toLowerCase().includes(q));
	});
	const selectedTitle = $derived(notes.find((n) => n.id === selectedId)?.title ?? "Note");
	function toastError(cause: unknown) {
		onToast(cause instanceof Error ? cause.message : String(cause), "error");
	}

	async function refreshList() {
		notes = await listNotes();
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
		const note = await getNote(id);
		if (!note) {
			selectedId = null;
			draft = "";
			savedBody = "";
			revision = 0;
			return;
		}
		selectedId = note.id;
		draft = note.body;
		savedBody = note.body;
		revision = note.revision;
		confirmDelete = false;
		editing = notesSettings.defaultMode !== "reading";
		syncEditorFromDraft();
	}

	async function selectNote(id: string) {
		if (id === selectedId) return;
		if (saveTimer) clearTimeout(saveTimer);
		if (dirty) await persist();
		try {
			await loadSelected(id);
		} catch (cause) {
			toastError(cause);
		}
	}

	async function createNew() {
		if (saveTimer) clearTimeout(saveTimer);
		if (dirty) await persist();
		const id = typeof crypto !== "undefined" && "randomUUID" in crypto
			? crypto.randomUUID()
			: `note-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
		try {
			const note = await createNote(id, "# Untitled\n\n");
			await refreshList();
			await loadSelected(note.id);
			editing = notesSettings.defaultMode !== "reading";
		} catch (cause) {
			toastError(cause);
		}
	}

	async function removeSelected() {
		if (!selectedId) return;
		try {
			await deleteNote(selectedId);
			const gone = selectedId;
			selectedId = null;
			draft = "";
			savedBody = "";
			revision = 0;
			confirmDelete = false;
			await refreshList();
			if (notes[0]) await loadSelected(notes[0].id);
			onToast(`Note deleted.`);
			void gone;
		} catch (cause) {
			toastError(cause);
		}
	}

	async function exportSelected() {
		if (!selectedId) return;
		if (dirty) await persist();
		try {
			const dest = await exportDocumentDialog(`${selectedTitle || "note"}.md`);
			if (!dest) return;
			await exportNote(selectedId, dest);
			onToast("Note exported.");
		} catch (cause) {
			toastError(cause);
		}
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
		apply: (view: EditorView) => void;
	}

	const SLASH_ITEMS: SlashItem[] = [
		{ id: "h1", label: "Heading 1", hint: "#", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 1 })(v.state, v.dispatch.bind(v)) },
		{ id: "h2", label: "Heading 2", hint: "##", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 2 })(v.state, v.dispatch.bind(v)) },
		{ id: "h3", label: "Heading 3", hint: "###", apply: (v) => setBlockType(editorSchema.nodes.heading, { level: 3 })(v.state, v.dispatch.bind(v)) },
		{ id: "bullet", label: "Bullet list", hint: "•", apply: () => toggleList("bullet") },
		{ id: "task", label: "Task list", hint: "☑", apply: () => toggleTaskList() },
		{ id: "ordered", label: "Numbered list", hint: "1.", apply: () => toggleList("ordered") },
		{ id: "quote", label: "Quote", hint: "❝", apply: () => toggleBlockquote() },
		{ id: "code", label: "Code block", hint: "</>", apply: (v) => setBlockType(editorSchema.nodes.code_block)(v.state, v.dispatch.bind(v)) },
		{
			id: "divider",
			label: "Divider",
			hint: "—",
			apply: (v) => v.dispatch(v.state.tr.replaceSelectionWith(editorSchema.nodes.horizontal_rule.create())),
		},
		{ id: "table", label: "Table", hint: "3×3", apply: () => insertTable() },
		{ id: "image", label: "Image", hint: "img", apply: () => void insertImageFromPicker() },
	];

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
					if (event.key === "Enter" && items.length) {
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
							x: coords.left,
							y: coords.bottom,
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

	function createEditorState(): EditorState {
		const schema = editorSchema;
		const rules = [
			textblockTypeInputRule(/^#{1,6}\s$/, schema.nodes.heading, (m) => ({
				level: Math.min(6, m[0].trim().length),
			})),
			textblockTypeInputRule(/^```\s$/, schema.nodes.code_block),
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
				keymap({
					Enter: chainCommands(splitListItem(schema.nodes.list_item), splitBlock),
					Tab: sinkListItem(schema.nodes.list_item),
					"Shift-Tab": liftListItem(schema.nodes.list_item),
				}),
				keymap(baseKeymap),
				taskCheckboxPlugin(),
				slashMenuPlugin(),
				gapCursor(),
				columnResizing({}),
				tableEditing(),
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

	$effect(() => {
		if (!selectedId || !editorHost) {
			if (editorView) {
				editorView.destroy();
				editorView = null;
			}
			return;
		}
		const host = editorHost;
		if (editorView && editorView.dom.parentElement === host) {
			syncEditorFromDraft();
			return;
		}
		editorView?.destroy();
		editorView = new EditorView(host, {
			state: createEditorState(),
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
			nodeViews: { table: TableView as unknown as import("prosemirror-view").NodeViewConstructor },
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
			},
		});
		lastSyncedDraft = untrack(() => draft);
		editorTick++;
		return () => {
			editorView?.destroy();
			editorView = null;
		};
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

	function insertTable() {
		const view = editorView;
		if (!view) return;
		const answer = window.prompt("Table size (columns x rows):", "3x3");
		if (!answer) return;
		const m = answer.trim().match(/^(\d+)\s*x\s*(\d+)$/i);
		const cols = Math.min(10, Math.max(1, Number.parseInt(m?.[1] ?? "3", 10) || 3));
		const rows = Math.min(20, Math.max(1, Number.parseInt(m?.[2] ?? "3", 10) || 3));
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

	$effect(() => {
		void editorTick;
		if (!editing || !editorView || !selectedId || slashMenu) {
			bubblePos = null;
			return;
		}
		const view = editorView;
		const sel = view.state.selection;
		if (sel.empty || sel.$from.parent.type.name === "code_block") {
			bubblePos = null;
			return;
		}
		const start = view.coordsAtPos(sel.from);
		const end = view.coordsAtPos(sel.to);
		bubblePos = { x: (start.left + end.right) / 2, y: end.top };
	});

	onMount(() => {
		void (async () => {
			try {
				await refreshList();
				if (notes[0]) await loadSelected(notes[0].id);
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
		editorView?.destroy();
		editorView = null;
	});
</script>

<svelte:window onkeydown={handleWindowKeys} />

<div class="notes-workspace {listVisible ? '' : 'is-list-hidden'}">
	<aside class="notes-list-pane" aria-label="Notes">
		<div class="notes-list-head">
			<input
				class="notes-search"
				type="search"
				placeholder="Search notes…"
				aria-label="Search notes"
				bind:value={search}
			/>
			<button type="button" class="notes-new-button" onclick={() => void createNew()}>
				<Icon name="plus" size={14} /> New
			</button>
		</div>
		<div class="notes-list">
			{#if visibleNotes.length === 0}
				<p class="notes-empty">
					{notes.length === 0 ? "No notes yet. Create one to start writing." : "No notes match your search."}
				</p>
			{:else}
				{#each visibleNotes as note (note.id)}
					<button
						type="button"
						class={`notes-row ${note.id === selectedId ? "is-active" : ""}`}
						onclick={() => void selectNote(note.id)}
					>
						<span class="notes-row-copy">
							<span class="notes-row-title">{note.title}</span>
							<span class="notes-row-meta">
								{formatWhen(note.updated_at)} · rev {note.revision}
							</span>
						</span>
					</button>
				{/each}
			{/if}
		</div>
	</aside>

	<section class="notes-editor-pane" aria-label="Note editor">
		{#if selectedId}
			<header class="notes-editor-head">
				<button
					type="button"
					class="notes-action-button"
					aria-pressed={listVisible}
					onclick={() => (listVisible = !listVisible)}
				>
					Notes list
				</button>
				<span class="notes-editor-title" title={selectedTitle}>{selectedTitle}</span>
				{#if dirty}
					<button type="button" class="notes-action-button" disabled={saving} onclick={() => void persist()}>
						Save
					</button>
				{/if}
				<span class="notes-save-state" role="status">
					{#if saving}
						Saving…
					{:else if dirty}
						Unsaved changes
					{:else}
						Saved · rev {revision}
					{/if}
				</span>
				<div class="notes-mode-toggle" role="group" aria-label="Editor mode">
					<button
						type="button"
						class={editing ? "is-active" : ""}
						aria-pressed={editing}
						onclick={() => (editing = true)}
					>
						Editing
					</button>
					<button
						type="button"
						class={!editing ? "is-active" : ""}
						aria-pressed={!editing}
						onclick={() => (editing = false)}
					>
						Reading
					</button>
				</div>
				<FocusModeButton
					class="notes-action-button"
					active={focusMode}
					onToggle={() => onToggleFocusMode?.()}
				/>
				<button type="button" class="notes-action-button" onclick={() => void exportSelected()}>
					Export…
				</button>
				{#if confirmDelete}
					<button type="button" class="notes-action-button is-danger" onclick={() => void removeSelected()}>
						Confirm delete
					</button>
					<button type="button" class="notes-action-button" onclick={() => (confirmDelete = false)}>
						Cancel
					</button>
				{:else}
					<button type="button" class="notes-action-button" onclick={() => (confirmDelete = true)}>
						Delete
					</button>
				{/if}
			</header>

			<div class="notes-rich-wrap">
				{#if editing}
					<div class="notes-toolbar" role="toolbar" aria-label="Formatting">
						<button type="button" class={`notes-tool-button ${markActive("strong") ? "is-active" : ""}`} title="Bold" aria-pressed={markActive("strong")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strong)(st, di))}><strong>B</strong></button>
						<button type="button" class={`notes-tool-button ${markActive("em") ? "is-active" : ""}`} title="Italic" aria-pressed={markActive("em")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.em)(st, di))}><em>I</em></button>
						<button type="button" class={`notes-tool-button ${markActive("strike") ? "is-active" : ""}`} title="Strikethrough" aria-pressed={markActive("strike")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strike)(st, di))}><s>S</s></button>
						<button type="button" class={`notes-tool-button ${markActive("code") ? "is-active" : ""}`} title="Inline code" aria-pressed={markActive("code")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.code)(st, di))}>&lt;/&gt;</button>
						<span class="notes-tool-sep" aria-hidden="true"></span>
						<button type="button" class={`notes-tool-button ${blockActive("heading", { level: 1 }) ? "is-active" : ""}`} title="Heading 1" aria-pressed={blockActive("heading", { level: 1 })} onclick={() => runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 1 })(st, di))}>H1</button>
						<button type="button" class={`notes-tool-button ${blockActive("heading", { level: 2 }) ? "is-active" : ""}`} title="Heading 2" aria-pressed={blockActive("heading", { level: 2 })} onclick={() => runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 2 })(st, di))}>H2</button>
						<button type="button" class={`notes-tool-button ${blockActive("heading", { level: 3 }) ? "is-active" : ""}`} title="Heading 3" aria-pressed={blockActive("heading", { level: 3 })} onclick={() => runCommand((st, di) => setBlockType(editorSchema.nodes.heading, { level: 3 })(st, di))}>H3</button>
						<button type="button" class={`notes-tool-button ${blockActive("paragraph") ? "is-active" : ""}`} title="Paragraph" aria-pressed={blockActive("paragraph")} onclick={() => runCommand((st, di) => setBlockType(editorSchema.nodes.paragraph)(st, di))}>P</button>
						<span class="notes-tool-sep" aria-hidden="true"></span>
						<button type="button" class="notes-tool-button" title="Bullet list" onclick={() => toggleList("bullet")}>•</button>
						<button type="button" class="notes-tool-button" title="Numbered list" onclick={() => toggleList("ordered")}>1.</button>
						<button type="button" class="notes-tool-button" title="Task list" onclick={toggleTaskList}>☑</button>
						<button type="button" class={`notes-tool-button ${blockActive("blockquote") ? "is-active" : ""}`} title="Quote" aria-pressed={blockActive("blockquote")} onclick={toggleBlockquote}>❝</button>
						<button type="button" class={`notes-tool-button ${blockActive("code_block") ? "is-active" : ""}`} title="Code block" aria-pressed={blockActive("code_block")} onclick={() => runCommand((st, di) => blockActive("code_block") ? setBlockType(editorSchema.nodes.paragraph)(st, di) : setBlockType(editorSchema.nodes.code_block)(st, di))}>&lt;&gt;</button>
						<button type="button" class="notes-tool-button" title="Divider" onclick={() => runCommand((st, di) => { di(st.tr.replaceSelectionWith(editorSchema.nodes.horizontal_rule.create())); return true; })}>—</button>
						<button type="button" class={`notes-tool-button ${markActive("link") ? "is-active" : ""}`} title="Link" aria-pressed={markActive("link")} onclick={toggleLink}>Link</button>
						<button type="button" class="notes-tool-button" title="Insert image" onclick={() => void insertImageFromPicker()}>Image</button>
						<span class="notes-tool-sep" aria-hidden="true"></span>
						<button type="button" class="notes-tool-button" title="Undo" onclick={() => runCommand((st, di) => undo(st, di))}>↩</button>
						<button type="button" class="notes-tool-button" title="Redo" onclick={() => runCommand((st, di) => redo(st, di))}>↪</button>
						<span class="notes-tool-sep" aria-hidden="true"></span>
						<button type="button" class="notes-tool-button" title="Insert table" onclick={insertTable}>Table</button>
						<button type="button" class="notes-tool-button" title="Add column after" onclick={() => runCommand((st, di) => addColumnAfter(st, di))}>+Col</button>
						<button type="button" class="notes-tool-button" title="Add row after" onclick={() => runCommand((st, di) => addRowAfter(st, di))}>+Row</button>
						<button type="button" class="notes-tool-button" title="Delete column" onclick={() => runCommand((st, di) => deleteColumn(st, di))}>−Col</button>
						<button type="button" class="notes-tool-button" title="Delete row" onclick={() => runCommand((st, di) => deleteRow(st, di))}>−Row</button>
						<button type="button" class="notes-tool-button" title="Delete table" onclick={() => runCommand((st, di) => deleteTable(st, di))}>Del table</button>
					</div>
				{/if}
				<div class="notes-rich" style={editorStyle}>
					<div bind:this={editorHost} class="notes-rich-host"></div>
				</div>
			</div>
		{/if}

		{#if editing && bubblePos && !slashMenu}
			<div
				class="bubble-menu"
				style="left: {bubblePos.x}px; top: {bubblePos.y}px"
				role="toolbar"
				tabindex="-1"
				aria-label="Selection formatting"
				onmousedown={(e) => e.preventDefault()}
			>
				<button type="button" class={`notes-tool-button ${markActive("strong") ? "is-active" : ""}`} title="Bold" aria-pressed={markActive("strong")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strong)(st, di))}><strong>B</strong></button>
				<button type="button" class={`notes-tool-button ${markActive("em") ? "is-active" : ""}`} title="Italic" aria-pressed={markActive("em")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.em)(st, di))}><em>I</em></button>
				<button type="button" class={`notes-tool-button ${markActive("strike") ? "is-active" : ""}`} title="Strikethrough" aria-pressed={markActive("strike")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.strike)(st, di))}><s>S</s></button>
				<button type="button" class={`notes-tool-button ${markActive("code") ? "is-active" : ""}`} title="Inline code" aria-pressed={markActive("code")} onclick={() => runCommand((st, di) => toggleMark(editorSchema.marks.code)(st, di))}>&lt;/&gt;</button>
				<button type="button" class={`notes-tool-button ${markActive("link") ? "is-active" : ""}`} title="Link" aria-pressed={markActive("link")} onclick={toggleLink}>Link</button>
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
					<button
						type="button"
						role="option"
						aria-selected={i === slashMenu.active}
						class={`slash-item ${i === slashMenu.active ? "is-active" : ""}`}
						onmouseenter={() => slashMenu && (slashMenu.active = i)}
						onclick={() => applySlashItem(item)}
					>
						<span class="slash-item-label">{item.label}</span>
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
