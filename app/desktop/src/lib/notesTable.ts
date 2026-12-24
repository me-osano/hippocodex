/**
 * Table support for the notes editor: the floating append-controls /
 * options-menu node view (previous-build parity), caret navigation
 * commands (Tab through cells, ArrowDown out of the last row), the
 * active-table highlighter plugin, and sized table insertion.
 * Extracted from NotesView.svelte; behavior unchanged.
 */
import type { MarkType, Node as PMNode } from "prosemirror-model";
import {
	Plugin,
	PluginKey,
	TextSelection,
	type Command,
	type EditorState,
	type Transaction,
} from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import {
	CellSelection,
	TableMap,
	TableView,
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
	selectionCell,
} from "prosemirror-tables";
import { editorSchema } from "./editor";

// Previous-build table node view: TableView plus floating append
// controls (+ Row / + Column at the table end) and a ⋯ options menu
// (insert/delete row/column/table). Registered via
// columnResizing({ View }) — its factory uses `new`, unlike a direct
// nodeViews entry (which PM calls as a plain function). Controls
// only appear while the caret is inside the table (is-active class,
// maintained by tableActivePlugin below).
const liveTableViews = new Set<NotesTableView>();

export class NotesTableView extends TableView {
	private viewRef: EditorView | null;
	private menu: HTMLDivElement;
	private menuButton: HTMLButtonElement;
	private controlsEl: HTMLDivElement;
	private onDocPointerDown: ((event: PointerEvent) => void) | null = null;
	private onDocKeyDown: ((event: KeyboardEvent) => void) | null = null;
	// True when this menu was auto-opened for a multi-cell
	// (CellSelection) selection; such menus close again when the
	// selection stops being a cell selection. Manually opened
	// menus (⋯ button / context menu) are unaffected.
	private menuOpenedForSelection = false;
	// Alignment icon-toggle buttons (vertical + horizontal groups),
	// refreshed against the selected cells whenever the menu opens
	// or a toggle is clicked.
	private alignToggles: Array<{
		attr: "verticalAlign" | "horizontalAlign";
		value: string;
		button: HTMLButtonElement;
	}> = [];
	// Cell text-formatting toggles (bold/italic/…), applied to the
	// text of every selected cell.
	private markToggles: Array<{ name: string; button: HTMLButtonElement }> = [];

	constructor(node: PMNode, defaultCellMinWidth: number, view?: EditorView) {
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
		// No title attribute: native tooltips render unstyled and clash
		// with the app's tooltip design. aria-label carries the name.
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
		// Alignment groups are built separately (they set attrs, not
		// run commands) and appended below the structural groups.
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
		// Cell text formatting toggles (the options-menu stand-in
		// for the floating bubble bar on multi-cell selections):
		// applied to all text in the selected cells.
		const markSep = document.createElement("div");
		markSep.className = "md-table-options-separator";
		menu.append(markSep);
		const markRow = document.createElement("div");
		markRow.className = "md-table-align-group";
		markRow.setAttribute("role", "group");
		markRow.setAttribute("aria-label", "Cell text formatting");
		const markSpecs: Array<[name: string, label: string, glyph: string]> = [
			["strong", "Bold", "B"],
			["em", "Italic", "I"],
			["strike", "Strikethrough", "S"],
			["underline", "Underline", "U"],
			["code", "Inline code", "</>"],
		];
		for (const [name, label, glyph] of markSpecs) {
			const b = document.createElement("button");
			b.type = "button";
			b.className = "md-table-align-toggle md-table-mark-toggle";
			b.dataset.mark = name;
			b.setAttribute("aria-label", label);
			b.setAttribute("aria-pressed", "false");
			b.textContent = glyph;
			b.addEventListener("mousedown", (e) => e.preventDefault());
			b.addEventListener("click", (e) => {
				e.preventDefault();
				this.toggleMarkOnSelectedCells(name);
				this.refreshTableMenuState();
			});
			markRow.append(b);
			this.markToggles.push({ name, button: b });
		}
		menu.append(markRow);
		// Alignment section: icon toggles for vertical
		// (top/middle/bottom) and horizontal (start/center/end),
		// applied to the selected cells. Toggles stay highlighted
		// for the cells' current alignment (refreshed on open and
		// after each click) and the menu stays open so both axes
		// can be adjusted without reopening it.
		const alignSep = document.createElement("div");
		alignSep.className = "md-table-options-separator";
		menu.append(alignSep);
		const alignGroups: Array<{
			attr: "verticalAlign" | "horizontalAlign";
			groupLabel: string;
			options: Array<[label: string, value: string, icon: string]>;
		}> = [
			{
				attr: "verticalAlign",
				groupLabel: "Vertical alignment",
				options: [
					["Align top", "top", "align-top"],
					["Align middle", "middle", "align-middle"],
					["Align bottom", "bottom", "align-bottom"],
				],
			},
			{
				attr: "horizontalAlign",
				groupLabel: "Horizontal alignment",
				options: [
					["Align left", "start", "align-left"],
					["Align center", "center", "align-center"],
					["Align right", "end", "align-right"],
				],
			},
		];
		for (const group of alignGroups) {
			const row = document.createElement("div");
			row.className = "md-table-align-group";
			row.setAttribute("role", "group");
			row.setAttribute("aria-label", group.groupLabel);
			for (const [label, value, icon] of group.options) {
				const b = document.createElement("button");
				b.type = "button";
				b.className = "md-table-align-toggle";
				b.setAttribute("aria-label", label);
				b.setAttribute("aria-pressed", "false");
				b.appendChild(this.iconSpan(icon));
				b.addEventListener("mousedown", (e) => e.preventDefault());
				b.addEventListener("click", (e) => {
					e.preventDefault();
					this.alignCells(group.attr, value);
					this.refreshTableMenuState();
				});
				row.append(b);
				this.alignToggles.push({ attr: group.attr, value, button: b });
			}
			menu.append(row);
		}
		return menu;
	}

	/** Apply a cell-alignment attr to every cell overlapped by the
	 *  selection rect (or the caret's cell for a collapsed caret). */
	private alignCells(attr: "verticalAlign" | "horizontalAlign", value: string) {
		const view = this.viewRef;
		if (!view || !view.editable) return;
		this.ensureSelectionInTable();
		const state = view.state;
		const tablePos = this.tablePos();
		if (tablePos === null) return;
		const table = state.doc.nodeAt(tablePos);
		if (!table) return;
		const map = TableMap.get(table);
		const rect = selectedRect(state);
		const tr = state.tr;
		const seen = new Set<number>();
		for (const relPos of map.cellsInRect(rect)) {
			if (seen.has(relPos)) continue;
			seen.add(relPos);
			const cell = table.nodeAt(relPos);
			if (!cell) continue;
			tr.setNodeMarkup(tablePos + 1 + relPos, undefined, {
				...cell.attrs,
				[attr]: value,
			});
		}
		if (tr.steps.length) view.dispatch(tr);
		view.focus();
	}

	/** Current alignment values shared by every cell in the selected
	 *  rect (or caret cell). An axis is omitted when the selection
	 *  carries mixed values there, so no toggle reads as active. */
	private selectionAlignValues(): Partial<
		Record<"verticalAlign" | "horizontalAlign", string>
	> {
		const view = this.viewRef;
		if (!view) return {};
		const fromPos = view.state.selection.$from;
		let inTable = false;
		for (let d = fromPos.depth; d > 0; d--) {
			if (fromPos.node(d) === this.node) {
				inTable = true;
				break;
			}
		}
		if (!inTable) return {};
		const tablePos = this.tablePos();
		if (tablePos === null) return {};
		const table = view.state.doc.nodeAt(tablePos);
		if (!table) return {};
		const map = TableMap.get(table);
		const rect = selectedRect(view.state);
		const seen = new Set<number>();
		const vertical = new Set<string>();
		const horizontal = new Set<string>();
		for (const relPos of map.cellsInRect(rect)) {
			if (seen.has(relPos)) continue;
			seen.add(relPos);
			const cell = table.nodeAt(relPos);
			if (!cell) continue;
			vertical.add(String(cell.attrs.verticalAlign ?? "middle"));
			horizontal.add(String(cell.attrs.horizontalAlign ?? "start"));
		}
		const current: Partial<Record<"verticalAlign" | "horizontalAlign", string>> = {};
		if (vertical.size === 1) current.verticalAlign = [...vertical][0];
		if (horizontal.size === 1) current.horizontalAlign = [...horizontal][0];
		return current;
	}

	/** Highlight the alignment toggle matching the selected cells'
	 *  current value on each axis (none when mixed). */
	private refreshAlignToggles() {
		if (!this.alignToggles.length) return;
		const current = this.selectionAlignValues();
		for (const { attr, value, button } of this.alignToggles) {
			const active = current[attr] === value;
			button.classList.toggle("is-active", active);
			button.setAttribute("aria-pressed", String(active));
		}
	}

	/** Absolute inner-content ranges of every cell in the selected
	 *  rect. Empty when the selection is not inside this table. */
	private selectedCellList(): Array<{ cell: PMNode; from: number; to: number }> {
		const view = this.viewRef;
		if (!view) return [];
		const fromPos = view.state.selection.$from;
		let inTable = false;
		for (let d = fromPos.depth; d > 0; d--) {
			if (fromPos.node(d) === this.node) {
				inTable = true;
				break;
			}
		}
		if (!inTable) return [];
		const tablePos = this.tablePos();
		if (tablePos === null) return [];
		const table = view.state.doc.nodeAt(tablePos);
		if (!table) return [];
		const map = TableMap.get(table);
		const rect = selectedRect(view.state);
		const seen = new Set<number>();
		const cells: Array<{ cell: PMNode; from: number; to: number }> = [];
		for (const relPos of map.cellsInRect(rect)) {
			if (seen.has(relPos)) continue;
			seen.add(relPos);
			const cell = table.nodeAt(relPos);
			if (!cell) continue;
			const abs = tablePos + 1 + relPos;
			cells.push({ cell, from: abs + 1, to: abs + cell.nodeSize - 1 });
		}
		return cells;
	}

	/** True when every text node across the selected cells carries
	 *  the named mark (and at least one text node exists). */
	private markActiveOnSelectedCells(markName: string): boolean {
		let hasText = false;
		for (const { cell } of this.selectedCellList()) {
			let allMarked = true;
			cell.descendants((node) => {
				if (!node.isText) return true;
				hasText = true;
				if (!node.marks.some((m) => m.type.name === markName)) allMarked = false;
				return true;
			});
			if (!allMarked) return false;
		}
		return hasText;
	}

	/** Toggle a text mark across all text in the selected cells:
	 *  removes it when every cell already carries it, otherwise
	 *  applies it everywhere (the multi-cell stand-in for the
	 *  bubble bar's mark toggles). */
	private toggleMarkOnSelectedCells(markName: string) {
		const view = this.viewRef;
		if (!view || !view.editable) return;
		this.ensureSelectionInTable();
		const markType: MarkType | undefined = view.state.schema.marks[markName];
		if (!markType) return;
		const cells = this.selectedCellList();
		if (!cells.length) return;
		const active = this.markActiveOnSelectedCells(markName);
		const tr = view.state.tr;
		if (active) {
			for (const { from, to } of cells) tr.removeMark(from, to, markType);
		} else {
			const mark = markType.create();
			for (const { from, to } of cells) tr.addMark(from, to, mark);
		}
		if (tr.steps.length) view.dispatch(tr);
		view.focus();
	}

	/** Refresh both toggle groups (alignment + text marks) against
	 *  the selected cells. */
	private refreshTableMenuState() {
		this.refreshAlignToggles();
		if (!this.markToggles.length) return;
		for (const { name, button } of this.markToggles) {
			const active = this.markActiveOnSelectedCells(name);
			button.classList.toggle("is-active", active);
			button.setAttribute("aria-pressed", String(active));
		}
	}

	/** Open the options menu at viewport coordinates (used for
	 *  multi-cell selections). A no-op refresh when already open. */
	openOptionsAt(x: number, y: number) {
		if (!this.menu.hidden) {
			this.refreshTableMenuState();
			return;
		}
		this.menuOpenedForSelection = true;
		this.openMenuAt(x, y);
	}

	/** Close the menu when it was auto-opened for a cell selection
	 *  (external callers invoke this once the selection is no
	 *  longer a CellSelection). */
	closeIfSelectionOpenedMenu() {
		if (this.menuOpenedForSelection) this.closeMenu();
	}

	/** Build a small inline SVG icon span for a table menu item. */
	private iconSpan(name: string): HTMLSpanElement {
		const span = document.createElement("span");
		span.className = "md-table-menu-icon";
		const paths: Record<string, string> = {
			plus: "M12 5v14M5 12h14",
			minus: "M5 12h14",
			trash: "M3 7v2a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V7l-1-1H5l-1 1Z",
			"align-top": "M4 5h16M6 11h12M6 17h8",
			"align-middle": "M6 6h12M4 12h16M6 18h12",
			"align-bottom": "M6 7h8M6 13h12M4 19h16",
			"align-left": "M3 6h18M3 12h12M3 18h15",
			"align-center": "M3 6h18M6 12h12M4.5 18h15",
			"align-right": "M3 6h18M9 12h12M6 18h15",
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
		if (!this.menu.hidden) {
			this.closeMenu();
			return;
		}
		// Anchor to the ⋯ button (bottom-right of the table): open
		// above it, right-aligned, clamped on-screen — near the
		// cursor instead of reflowing in below the table. Flips
		// below the button when there is no room above.
		const anchor = this.menuButton.getBoundingClientRect();
		this.resetMenuPosition();
		const menu = this.menu;
		menu.style.position = "fixed";
		menu.style.zIndex = "1000";
		menu.hidden = false;
		menu.style.left = "-9999px";
		menu.style.top = "-9999px";
		const { width: mw, height: mh } = menu.getBoundingClientRect();
		const vw = window.innerWidth;
		const vh = window.innerHeight;
		let top = anchor.top - mh - 6;
		if (top < 8) top = anchor.bottom + 6;
		top = Math.max(8, Math.min(top, vh - mh - 8));
		const left = Math.max(8, Math.min(anchor.right - mw, vw - mw - 8));
		menu.style.left = `${left}px`;
		menu.style.top = `${top}px`;
		this.openMenu();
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
		this.refreshTableMenuState();
		this.menu.hidden = false;
		this.dom.classList.add("is-menu-open");
		this.menuButton.setAttribute("aria-expanded", "true");
		this.installCloseListener();
	}

	private closeMenu() {
		this.menuOpenedForSelection = false;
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
			const target = event.target as Node;
			// Any press outside the menu closes it — including presses
			// elsewhere in the table. The ⋯ button is exempt: capture
			// pointerdown runs before its click toggle.
			if (!this.menu.contains(target) && !this.menuButton.contains(target)) {
				this.closeMenu();
			}
		};
		this.onDocKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				event.preventDefault();
				event.stopPropagation();
				this.closeMenu();
			}
		};
		// Window capture (not document) so outside presses close the
		// menu even when the editor surface consumes the event first.
		window.addEventListener("pointerdown", this.onDocPointerDown, true);
		window.addEventListener("keydown", this.onDocKeyDown, true);
	}

	private removeCloseListener() {
		if (this.onDocPointerDown) {
			window.removeEventListener("pointerdown", this.onDocPointerDown, true);
			this.onDocPointerDown = null;
		}
		if (this.onDocKeyDown) {
			window.removeEventListener("keydown", this.onDocKeyDown, true);
			this.onDocKeyDown = null;
		}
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

/** Open the table options menu for a multi-cell (CellSelection)
 *  selection, centred under the selection — the table-options
 *  stand-in for the floating bubble formatting bar, which is
 *  suppressed for cell selections. Returns false when the
 *  selection is not a cell selection in a live table view. */
export function openTableOptionsForSelection(view: EditorView): boolean {
	const sel = view.state.selection;
	if (!(sel instanceof CellSelection)) return false;
	for (const tableView of liveTableViews) {
		if (!tableView.isSelectionInside(view)) continue;
		const a = view.coordsAtPos(sel.from);
		const b = view.coordsAtPos(sel.to);
		const left = Math.min(a.left, b.left);
		const right = Math.max(a.right, b.right);
		const bottom = Math.max(a.bottom, b.bottom);
		// Centre the ~240px menu on the selection, just below it
		// (openOptionsAt clamps it on-screen).
		tableView.openOptionsAt((left + right) / 2 - 120, bottom + 6);
		return true;
	}
	return false;
}

/** Close any selection-auto-opened table options menu once the
 *  selection is no longer a cell selection. */
export function closeSelectionTableOptions(view: EditorView) {
	if (view.state.selection instanceof CellSelection) return;
	for (const tableView of liveTableViews) tableView.closeIfSelectionOpenedMenu();
}

/** Copy column widths from the row above into a just-appended last
 *  row (the library's addRow creates fresh cells with no colwidth),
 *  so the new row matches the table's column sizes in the model as
 *  well as on screen (colgroup derives from the first row). */
function copyWidthsToNewLastRow(view: EditorView) {
	const state = view.state;
	const fromPos = state.selection.$from;
	let tDepth = -1;
	for (let d = fromPos.depth; d > 0; d--) {
		if (fromPos.node(d).type.spec.tableRole === "table") {
			tDepth = d;
			break;
		}
	}
	if (tDepth < 0) return;
	const table = fromPos.node(tDepth);
	const map = TableMap.get(table);
	if (map.height < 2) return;
	const tableStart = fromPos.start(tDepth);
	const tr = state.tr;
	const seen = new Set<number>();
	for (let col = 0; col < map.width; col++) {
		const posNew = map.map[(map.height - 1) * map.width + col];
		if (seen.has(posNew)) continue;
		seen.add(posNew);
		const cell = table.nodeAt(posNew);
		if (!cell || cell.attrs.colwidth) continue;
		const above = table.nodeAt(map.map[(map.height - 2) * map.width + col]);
		if (above?.attrs.colwidth) {
			tr.setNodeMarkup(tableStart + posNew, null, {
				...cell.attrs,
				colwidth: above.attrs.colwidth,
			});
		}
	}
	if (tr.steps.length) view.dispatch(tr);
}

/** ArrowDown on the last row's last line exits the table: move to
 *  the first text position of the following block, creating a
 *  paragraph after the table when there is none. */
export function arrowDownOutOfTable(
	state: EditorState,
	dispatch?: (tr: Transaction) => void,
	view?: EditorView,
): boolean {
	if (!isInTable(state)) return false;
	const cellPos = selectionCell(state);
	const table = cellPos.node(-1);
	const map = TableMap.get(table);
	// rect.bottom is exclusive (last row index + 1).
	if (selectedRect(state).bottom !== map.height) return false;
	const headPos = state.selection.head;
	// Last-line test, primarily text-logical: the caret is at (or
	// past) the end of the cell's last text block. Wrapped lines
	// above it keep the default in-cell movement; the geometry
	// check covers a caret on the last visual line mid-text.
	const cellNode = cellPos.nodeAfter;
	let textEnd = cellPos.pos + (cellNode?.nodeSize ?? 0);
	let lastNode = cellNode;
	while (lastNode && !lastNode.isTextblock && lastNode.lastChild) {
		textEnd -= 1;
		lastNode = lastNode.lastChild;
	}
	if (lastNode?.isTextblock) textEnd -= 1;
	let onLastLine = lastNode?.isTextblock === true && headPos >= textEnd;
	if (!onLastLine && view) {
		const cellDom = view.nodeDOM(cellPos.pos) as HTMLElement | null;
		if (cellDom) {
			const rect = cellDom.getBoundingClientRect();
			const head = view.coordsAtPos(headPos);
			const lineHeight = Math.max(1, head.bottom - head.top);
			const padBottom = parseFloat(getComputedStyle(cellDom).paddingBottom) || 0;
			onLastLine = head.bottom >= rect.bottom - padBottom - lineHeight * 0.5;
		}
	}
	if (!onLastLine) return false;
	if (!dispatch) return true;
	const tableEnd = cellPos.after(-1);
	const doc = state.doc;
	// First text position at/after the table: descend first-child
	// chains (paragraph, heading, list item, next table's first
	// cell, ...) to the first text block and step inside it.
	const firstTextPos = (from: number): number | null => {
		if (from >= doc.content.size) return null;
		let pos = from;
		let node = doc.nodeAt(pos);
		while (node && !node.isTextblock) {
			if (!node.firstChild) return null;
			pos += 1;
			node = node.firstChild;
		}
		return node ? pos + 1 : null;
	};
	const tr = state.tr;
	const target = firstTextPos(tableEnd);
	if (target !== null) {
		tr.setSelection(TextSelection.create(doc, target));
	} else {
		tr.insert(tableEnd, state.schema.nodes.paragraph.create());
		tr.setSelection(TextSelection.create(tr.doc, tableEnd + 1));
	}
	dispatch(tr.scrollIntoView());
	return true;
}

export function tabThroughTable(
	state: EditorState,
	dispatch?: (tr: Transaction) => void,
	view?: EditorView,
): boolean {
	if (!isInTable(state)) return false;
	const nextCell = goToNextCell(1);
	if (nextCell(state)) return nextCell(state, dispatch);
	if (!addRowAfter(state, dispatch)) return false;
	if (!dispatch) return true;
	if (view) {
		copyWidthsToNewLastRow(view);
		nextCell(view.state, dispatch);
	}
	return true;
}

const tableActiveKey = new PluginKey("hippo-table-active");

// Toggles .is-active on each table wrapper while the selection is
// inside it — CSS shows the append controls only then (old parity).
export function tableActivePlugin(): Plugin {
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


export function insertTableSized(rows: number, cols: number, view: EditorView | null) {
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
	const state = view.state;
	const tr = state.tr.replaceSelectionWith(table);
		// Land the cursor in the first cell, not the last (which is
		// where replaceSelectionWith leaves it). Bound the search to
		// the inserted table's span in the new document.
		const insertFrom = tr.mapping.map(state.selection.from, -1);
		let firstCellPos: number | null = null;
		tr.doc.descendants((node, pos) => {
			if (firstCellPos !== null) return false;
			if (pos < insertFrom || pos >= insertFrom + table.nodeSize) return true;
			if (node.type === schema.nodes.table_header || node.type === schema.nodes.table_cell) {
				firstCellPos = pos;
				return false;
			}
			return true;
		});
		if (firstCellPos !== null) {
			const cellPos = tr.doc.resolve(firstCellPos + 1);
			tr.setSelection(TextSelection.near(cellPos));
		}
	view.dispatch(tr);
	view.focus();
}
