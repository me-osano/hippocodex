/**
 * ProseMirror node views for the notes editor: task-item checkboxes,
 * image wrapper with alignment/width overlays, and math (inline +
 * block) click-to-edit LaTeX previews. Factories are pure
 * (node, view, getPos) functions; extracted from NotesView.svelte.
 */
import type { NodeViewConstructor } from "prosemirror-view";
import { NodeSelection, Selection } from "prosemirror-state";
import { renderMath } from "./math";

export const notesNodeViews: Record<string, NodeViewConstructor> = {
	// Live checkbox for task items (the schema toDOM spec
	// cannot contain it next to the content hole). Clicks
	// are handled by taskCheckboxPlugin (mousedown).
	task_item(node, view) {
		const li = document.createElement("li");
		li.className = "task-item";
		li.dataset.checked = String(node.attrs.checked);
		const box = document.createElement("input");
		box.type = "checkbox";
		box.className = "task-checkbox";
		box.checked = !!node.attrs.checked;
		// The mousedown plugin flips the document and update() syncs
		// this input from it — but the native click activation would
		// then toggle the DOM checkbox back, desyncing tick (DOM) from
		// strikethrough (data-checked) into a 3-state cycle. Cancel
		// the activation and re-sync from the document instead.
		// Keyboard-activated clicks (detail === 0) never go through
		// mousedown, so they need the document flip here or Space
		// would appear to do nothing.
		box.addEventListener("click", (event) => {
			if (event.detail === 0) {
				const pos = view.posAtDOM(box, 0);
				const $pos = view.state.doc.resolve(pos);
				for (let depth = $pos.depth; depth > 0; depth--) {
					const node = $pos.node(depth);
					if (node.type.name === "task_item") {
						view.dispatch(
							view.state.tr.setNodeMarkup($pos.before(depth), undefined, {
								...node.attrs,
								checked: !node.attrs.checked,
							}),
						);
						return;
					}
				}
				return;
			}
			event.preventDefault();
			box.checked = !!current.attrs.checked;
		});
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
};
