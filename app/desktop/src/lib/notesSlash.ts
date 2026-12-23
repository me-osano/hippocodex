/**
 * Slash-menu mechanics for the notes editor: state computation from
 * the caret, filtering/highlighting, and the ProseMirror plugin that
 * mirrors menu state to the component. The item catalog and the pick
 * action stay with the component (they close over editor commands);
 * this module receives them via SlashMenuCallbacks. Extracted from
 * NotesView.svelte; behavior unchanged.
 */
import { Plugin, PluginKey, type EditorState } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import type { IconName } from "../components/shared/Icons.svelte";

export interface SlashItem {
	id: string;
	label: string;
	hint: string;
	icon: IconName;
	/** Render a separator before this item (group boundary). */
	divider?: boolean;
	apply: (view: EditorView) => void;
}

export interface SlashMenuState {
	query: string;
	from: number;
	to: number;
	active: number;
	x: number;
	y: number;
}

export interface SlashMenuCallbacks {
	items: readonly SlashItem[];
	getMenu: () => SlashMenuState | null;
	setMenu: (menu: SlashMenuState | null) => void;
	onPick: (view: EditorView, item: SlashItem) => void;
	isActive: () => boolean;
}

export function slashHighlight(label: string, query: string): [string, string, string] | null {
	const q = query.trim().toLowerCase();
	if (!q) return null;
	const idx = label.toLowerCase().indexOf(q);
	if (idx < 0) return null;
	return [label.slice(0, idx), label.slice(idx, idx + q.length), label.slice(idx + q.length)];
}


export function filteredSlashItems(items: readonly SlashItem[], query: string): SlashItem[] {
	const q = query.toLowerCase();
	if (!q) return [...items];
	return items.filter((item) => item.label.toLowerCase().includes(q));
}


const slashKey = new PluginKey("hippo-slash");
type SlashField = { query: string; from: number; to: number; dismissed: boolean } | null;

function computeSlash(state: EditorState, active: boolean): SlashField {
	if (!active) return null;
	const sel = state.selection;
	if (!sel.empty) return null;
	const parent = sel.$from.parent;
	if (parent.type.name !== "paragraph") return null;
	const before = parent.textBetween(0, sel.$from.parentOffset);
	const m = /(?:^|\s)\/([A-Za-z]*)$/.exec(before);
	if (!m) return null;
	return { query: m[1], from: sel.from - (m[1].length + 1), to: sel.from, dismissed: false };
}

export function slashMenuPlugin(cb: SlashMenuCallbacks): Plugin<SlashField> {
	return new Plugin<SlashField>({
		key: slashKey,
		state: {
			init: () => null,
			apply(tr, value, _oldState, newState) {
				const current = computeSlash(newState, cb.isActive());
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
				const menu = cb.getMenu();
				if (!menu) return false;
				// Leave modified keys to the keymaps below (word jumps,
				// Shift+Enter hard breaks, …).
				if (event.ctrlKey || event.metaKey || event.altKey) return false;
				const items = filteredSlashItems(cb.items, menu.query);
				if (event.key === "ArrowDown" && items.length) {
					event.preventDefault();
					cb.setMenu({ ...menu, active: (menu.active + 1) % items.length });
					return true;
				}
				if (event.key === "ArrowUp" && items.length) {
					event.preventDefault();
					cb.setMenu({
						...menu,
						active: (menu.active - 1 + items.length) % items.length,
					});
					return true;
				}
				if (event.key === "Enter" && !event.shiftKey && items.length) {
					event.preventDefault();
					cb.onPick(view, items[Math.min(menu.active, items.length - 1)]);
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
						if (cb.getMenu()) cb.setMenu(null);
						return;
					}
					const items = filteredSlashItems(cb.items, field.query);
					if (items.length === 0) {
						if (cb.getMenu()) cb.setMenu(null);
						return;
					}
					const coords = view.coordsAtPos(field.from);
					const current = cb.getMenu();
					const next: SlashMenuState = {
						query: field.query,
						from: field.from,
						to: field.to,
						active: current && current.from === field.from && current.query === field.query
							? Math.min(current.active, items.length - 1)
							: 0,
						// Keep the menu inside the viewport (previous-build clamping).
						x: Math.max(8, Math.min(coords.left, window.innerWidth - 248)),
						y: Math.max(8, Math.min(coords.bottom, window.innerHeight - 340)),
					};
					if (
						!current ||
						current.query !== next.query ||
						current.from !== next.from ||
						current.x !== next.x ||
						current.y !== next.y ||
						current.active !== next.active
					) {
						cb.setMenu(next);
					}
				},
			};
		},
	});
}

