<script lang="ts">
	import { onMount, onDestroy } from "svelte";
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

	// Thin Phase 4 slice: source editor + sanitised preview, debounced
	// autosave by ID with optimistic revision checks (native bounds in
	// storage). Rich-text editing arrives in a later slice.
	const AUTOSAVE_MS = 700;

	let notes = $state<NoteSummary[]>([]);
	let selectedId = $state<string | null>(null);
	let draft = $state("");
	let savedBody = $state("");
	let revision = $state(0);
	let mode = $state<"source" | "preview">("source");
	let search = $state("");
	let saving = $state(false);
	let confirmDelete = $state(false);
	// svelte-ignore state_referenced_locally -- the setting is the initial visibility only; the toggle owns it afterwards
	const initialListVisible = notesSettings.showNoteListByDefault;
	let listVisible = $state(initialListVisible);
	let saveTimer: ReturnType<typeof setTimeout> | null = null;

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
		mode = notesSettings.defaultMode === "reading" ? "preview" : "source";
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
			mode = "source";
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

			{#if mode === "source"}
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
