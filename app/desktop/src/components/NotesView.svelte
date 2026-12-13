<script lang="ts">
	import { onMount, onDestroy, untrack } from "svelte";
	import { EditorState, type Transaction } from "prosemirror-state";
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
	import { editorSchema, parseMarkdown, serializeMarkdown } from "../lib/editor";
	import { marked } from "marked";
	import DOMPurify from "dompurify";
	import Icon from "./Icons.svelte";
	import {
		createNote,
		deleteNote,
		exportDocumentDialog,
		exportNote,
		getNote,
		listNotes,
		saveNote,
		type NoteSummary,
	} from "../lib/api";

	import "../styles/notes.css";

	DOMPurify.addHook("afterSanitizeAttributes", (node) => {
		if (node.tagName === "A") {
			node.setAttribute("target", "_blank");
			node.setAttribute("rel", "noopener noreferrer");
		}
	});

	interface NotesViewProps {
		onToast: (message: string, tone?: "info" | "error") => void;
		notesSettings: import("../lib/theme").NotesSettings;
		/** Search-hit deep link: select this note when it appears. */
		focusNote?: { id: string; nonce: number } | null;
	}

	let { onToast, notesSettings, focusNote = null }: NotesViewProps = $props();

	// Rich-text (ProseMirror) editing with Markdown as canonical storage:
	// the editor serializes to Markdown on change and the same debounced,
	// revision-checked autosave path persists it. Source mode remains
	// the escape hatch; Preview is the sanitised marked render.
	const AUTOSAVE_MS = 700;

	let notes = $state<NoteSummary[]>([]);
	let selectedId = $state<string | null>(null);
	let draft = $state("");
	let savedBody = $state("");
	let revision = $state(0);
	let mode = $state<"rich" | "source" | "preview">("rich");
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
	const previewStyle = $derived(
		`font-size: ${notesSettings.fontSize + 1}px; line-height: ${notesSettings.lineHeight}`,
	);

	function handleTabKey(event: KeyboardEvent) {
		if (event.key !== "Tab") return;
		event.preventDefault();
		const target = event.currentTarget as HTMLTextAreaElement;
		const spaces = " ".repeat(notesSettings.tabSize);
		const start = target.selectionStart;
		const end = target.selectionEnd;
		draft = draft.slice(0, start) + spaces + draft.slice(end);
		requestAnimationFrame(() => {
			target.selectionStart = target.selectionEnd = start + spaces.length;
		});
		scheduleAutosave();
	}

	const dirty = $derived(selectedId !== null && draft !== savedBody);
	const visibleNotes = $derived.by(() => {
		const q = search.trim().toLowerCase();
		if (!q) return notes;
		return notes.filter((n) => n.title.toLowerCase().includes(q));
	});
	const selectedTitle = $derived(notes.find((n) => n.id === selectedId)?.title ?? "Note");
	const previewHtml = $derived.by(() => {
		if (mode !== "preview") return "";
		return DOMPurify.sanitize(marked.parse(draft, { async: false }) as string);
	});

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
		mode = notesSettings.defaultMode === "reading" ? "preview" : "rich";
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
			mode = notesSettings.defaultMode === "reading" ? "preview" : "rich";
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
		if (mode !== "rich" || !selectedId || !editorHost) {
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
						class={mode === "rich" ? "is-active" : ""}
						aria-pressed={mode === "rich"}
						onclick={() => (mode = "rich")}
					>
						Rich
					</button>
					<button
						type="button"
						class={mode === "source" ? "is-active" : ""}
						aria-pressed={mode === "source"}
						onclick={() => (mode = "source")}
					>
						Source
					</button>
					<button
						type="button"
						class={mode === "preview" ? "is-active" : ""}
						aria-pressed={mode === "preview"}
						onclick={() => (mode = "preview")}
					>
						Preview
					</button>
				</div>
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

			{#if mode === "rich"}
				<div class="notes-rich-wrap">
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
						<button type="button" class={`notes-tool-button ${blockActive("blockquote") ? "is-active" : ""}`} title="Quote" aria-pressed={blockActive("blockquote")} onclick={toggleBlockquote}>❝</button>
						<button type="button" class={`notes-tool-button ${blockActive("code_block") ? "is-active" : ""}`} title="Code block" aria-pressed={blockActive("code_block")} onclick={() => runCommand((st, di) => blockActive("code_block") ? setBlockType(editorSchema.nodes.paragraph)(st, di) : setBlockType(editorSchema.nodes.code_block)(st, di))}>&lt;&gt;</button>
						<button type="button" class="notes-tool-button" title="Divider" onclick={() => runCommand((st, di) => { di(st.tr.replaceSelectionWith(editorSchema.nodes.horizontal_rule.create())); return true; })}>—</button>
						<button type="button" class={`notes-tool-button ${markActive("link") ? "is-active" : ""}`} title="Link" aria-pressed={markActive("link")} onclick={toggleLink}>Link</button>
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
					<div class="notes-rich" style={editorStyle}>
						<div bind:this={editorHost} class="notes-rich-host"></div>
					</div>
				</div>
			{:else if mode === "source"}
				<textarea
					class="notes-source"
					style={editorStyle}
					aria-label="Note source (Markdown)"
					bind:value={draft}
					oninput={scheduleAutosave}
					onkeydown={handleTabKey}
					spellcheck="true"
				></textarea>
			{:else}
				<div class="notes-preview doc-markdown" style={previewStyle}>{@html previewHtml}</div>
			{/if}
		{:else}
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
