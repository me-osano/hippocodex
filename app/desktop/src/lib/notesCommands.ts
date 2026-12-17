/**
 * Editor command helpers for the notes rich-text editor: command
 * runner, mark/block queries and toggles, style application, and
 * image insertion. All take the EditorView explicitly (null-safe);
 * extracted from NotesView.svelte.
 */
import type { EditorState } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { toggleMark, setBlockType, wrapIn, lift } from "prosemirror-commands";
import { liftListItem, wrapInList } from "prosemirror-schema-list";
import { editorSchema } from "./editor";
import { importAttachmentFile, pickImageFileDialog, saveAttachment } from "./api";

export function runCommand(
	view: EditorView | null,
	cmd: (
		state: EditorState,
		dispatch: EditorView["dispatch"],
		view: EditorView,
	) => boolean,
) {
	if (!view) return;
	cmd(view.state, view.dispatch.bind(view), view);
	view.focus();
}

export function markColorAtCaret(view: EditorView | null, markName: string): string | null {
	const state = view?.state;
	if (!state) return null;
	const mark = state.selection.$from
		.marks()
		.find((m) => m.type.name === markName);
	const value = mark?.attrs.color;
	return typeof value === "string" ? value : null;
}


export function applyTextColor(view: EditorView | null, choice: string) {
	if (choice === "default") {
		if (markColorAtCaret(view, "textColor")) {
			runCommand(view, (st, di) => toggleMark(editorSchema.marks.textColor)(st, di));
		}
		return;
	}
	runCommand(view, (st, di) =>
		toggleMark(editorSchema.marks.textColor, { color: choice })(st, di),
	);
}

export function applyHighlight(view: EditorView | null, choice: string) {
	runCommand(view, (st, di) =>
		toggleMark(editorSchema.marks.highlight, { color: choice })(st, di),
	);
}

export function markActive(view: EditorView | null, name: string): boolean {
	const state = view?.state;
	if (!state) return false;
	const { from, to, $from: fromNode } = state.selection;
	if (from === to) return fromNode.marks().some((m) => m.type.name === name);
	let active = false;
	state.doc.nodesBetween(from, to, (node) => {
		if (node.isText && node.marks.some((m) => m.type.name === name)) active = true;
	});
	return active;
}

export function blockActive(view: EditorView | null, typeName: string, attrs?: Record<string, unknown>): boolean {
	const state = view?.state;
	if (!state) return false;
	const parent = state.selection.$from.parent;
	if (parent.type.name !== typeName) return false;
	if (!attrs) return true;
	return Object.entries(attrs).every(([k, v]) => parent.attrs[k] === v);
}

export function inList(view: EditorView | null): boolean {
	const state = view?.state;
	if (!state) return false;
	let depth = state.selection.$from.depth;
	while (depth > 0) {
		const name = state.selection.$from.node(depth).type.name;
		if (name === "bullet_list" || name === "ordered_list") return true;
		depth -= 1;
	}
	return false;
}

export function inTableNow(view: EditorView | null): boolean {
	const state = view?.state;
	if (!state) return false;
	let depth = state.selection.$from.depth;
	while (depth > 0) {
		if (state.selection.$from.node(depth).type.name === "table") return true;
		depth -= 1;
	}
	return false;
}

export function listKindActive(view: EditorView | null, kind: "bullet" | "ordered" | "task"): boolean {
	const state = view?.state;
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

export function currentStyle(view: EditorView | null): string {
	if (blockActive(view, "heading", { level: 1 })) return "heading1";
	if (blockActive(view, "heading", { level: 2 })) return "heading2";
	if (blockActive(view, "heading", { level: 3 })) return "heading3";
	if (blockActive(view, "blockquote")) return "quote";
	if (blockActive(view, "code_block")) return "code";
	return "normal";
}

export function applyStyle(view: EditorView | null, choice: string) {
	switch (choice) {
		case "heading1":
			runCommand(view, (st, di) => setBlockType(editorSchema.nodes.heading, { level: 1 })(st, di));
			break;
		case "heading2":
			runCommand(view, (st, di) => setBlockType(editorSchema.nodes.heading, { level: 2 })(st, di));
			break;
		case "heading3":
			runCommand(view, (st, di) => setBlockType(editorSchema.nodes.heading, { level: 3 })(st, di));
			break;
		case "quote":
			toggleBlockquote(view);
			break;
		case "code":
			runCommand(view, (st, di) => setBlockType(editorSchema.nodes.code_block)(st, di));
			break;
		default:
			runCommand(view, (st, di) => setBlockType(editorSchema.nodes.paragraph)(st, di));
	}
}

export function toggleList(view: EditorView | null, kind: "bullet" | "ordered") {
	const schema = editorSchema;
	if (inList(view)) {
		runCommand(view, (state, dispatch) => liftListItem(schema.nodes.list_item)(state, dispatch));
	} else {
		const node =
			kind === "bullet" ? schema.nodes.bullet_list : schema.nodes.ordered_list;
		runCommand(view, (state, dispatch) => wrapInList(node)(state, dispatch));
	}
}

export function toggleBlockquote(view: EditorView | null) {
	const schema = editorSchema;
	runCommand(view, (state, dispatch) => {
		if (blockActive(view, "blockquote")) return lift(state, dispatch);
		return wrapIn(schema.nodes.blockquote)(state, dispatch);
	});
}

export function toggleLink(view: EditorView | null) {
	const schema = editorSchema;
	if (markActive(view, "link")) {
		runCommand(view, (state, dispatch) => toggleMark(schema.marks.link)(state, dispatch));
		return;
	}
	const href = window.prompt("Link URL:");
	if (!href) return;
	runCommand(view, (state, dispatch) =>
		toggleMark(schema.marks.link, { href })(state, dispatch),
	);
}

export function toggleTaskList(view: EditorView | null) {
	runCommand(view, (state, dispatch) => {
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

export function insertImageNode(view: EditorView, filename: string, alt: string, pos: number): number {
	const node = editorSchema.nodes.image.create({
		src: `hippo-attach://localhost/${filename}`,
		alt,
	});
	view.dispatch(view.state.tr.insert(pos, node));
	return pos + node.nodeSize;
}

export function arrayBufferToBase64(buf: ArrayBuffer): string {
	const bytes = new Uint8Array(buf);
	let bin = "";
	const CHUNK = 0x8000;
	for (let i = 0; i < bytes.length; i += CHUNK) {
		bin += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
	}
	return btoa(bin);
}

export async function insertImageFiles(view: EditorView | null, files: File[], atPos: number | undefined, onError: (cause: unknown) => void) {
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
			onError(cause);
		}
	}
	view.focus();
}

export async function insertImageFromPicker(view: EditorView | null, onError: (cause: unknown) => void) {
	if (!view) return;
	try {
		const path = await pickImageFileDialog();
		if (!path) return;
		const filename = await importAttachmentFile(crypto.randomUUID(), path);
		const alt = path.split("/").pop()?.replace(/\.[^.]*$/, "") ?? "image";
		insertImageNode(view, filename, alt, view.state.selection.from);
		view.focus();
	} catch (cause) {
		onError(cause);
	}
}
