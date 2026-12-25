/**
 * ProseMirror node views for the notes editor: task-item checkboxes,
 * image wrapper with alignment/width overlays, and the single inline
 * math node with its click-to-edit LaTeX editor (live preview +
 * snippet palette). Factories are pure (node, view, getPos)
 * functions; extracted from NotesView.svelte.
 */
import type { NodeViewConstructor } from "prosemirror-view";
import { NodeSelection } from "prosemirror-state";
import {
	MATH_SNIPPETS,
	insertMathSnippet,
	normalizeMathLatex,
	renderMath,
	unknownCommands,
} from "./math";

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
	// Math (inline only): rendered span in the text flow; editing
	// opens an in-place editor — LaTeX source with a live preview,
	// a snippet palette, and an unsupported-command hint — instead
	// of swapping in a bare input. One click selects the atom,
	// a second click (or double-click, or Enter while selected via
	// mathOpenPlugin) opens the editor. Enter commits,
	// Shift+Enter starts a new source line, Escape cancels, and
	// clicking away commits so edits are never lost.
	math_inline(node, view, getPos) {
		const dom = document.createElement("span");
		dom.className = "math-inline-wrap";
		const renderEl = document.createElement("span");
		renderEl.className = "math-render";
		renderEl.setAttribute("role", "img");

		const editor = document.createElement("span");
		editor.className = "math-editor";

		const textarea = document.createElement("textarea");
		textarea.className = "math-editor-input";
		textarea.rows = 2;
		textarea.spellcheck = false;
		textarea.placeholder = "LaTeX, e.g. \\frac{a}{b} + x^2";
		textarea.setAttribute("aria-label", "LaTeX source");

		const preview = document.createElement("span");
		preview.className = "math-editor-preview";
		preview.setAttribute("aria-hidden", "true");
		// Shown only while the source has input (no empty placeholder).
		preview.hidden = true;

		const warn = document.createElement("span");
		warn.className = "math-editor-warn";
		warn.hidden = true;

		const snippets = document.createElement("span");
		snippets.className = "math-editor-snippets";
		snippets.setAttribute("role", "group");
		snippets.setAttribute("aria-label", "Insert math symbol");

		// Snippet tooltips mirror the app-wide Tooltip component
		// (shared/Tooltip.svelte): same box, arrow, flip and clamp,
		// reimplemented for plain DOM since a node view can't mount
		// Svelte. Native `title` is avoided — its style/timing differ.
		const tooltip = document.createElement("span");
		tooltip.className = "math-snippet-tooltip";
		tooltip.id = `math-tooltip-${Math.random().toString(36).slice(2)}`;
		tooltip.setAttribute("role", "tooltip");
		let tooltipTrigger: HTMLButtonElement | null = null;
		const hideTooltip = () => {
			tooltip.classList.remove("is-visible", "is-bottom", "is-top");
			if (tooltipTrigger) {
				tooltipTrigger.removeAttribute("aria-describedby");
				tooltipTrigger = null;
			}
			window.removeEventListener("scroll", hideTooltip, true);
		};
		const showTooltip = (trigger: HTMLButtonElement, label: string) => {
			if (tooltipTrigger) tooltipTrigger.removeAttribute("aria-describedby");
			tooltipTrigger = trigger;
			trigger.setAttribute("aria-describedby", tooltip.id);
			tooltip.textContent = label;
			tooltip.classList.remove("is-bottom", "is-top");
			tooltip.style.visibility = "hidden";
			tooltip.classList.add("is-visible");
			const size = tooltip.getBoundingClientRect();
			const width = size.width || 88;
			const height = size.height || 28;
			const rect = trigger.getBoundingClientRect();
			const clamp = (v: number, min: number, max: number) =>
				Math.min(Math.max(v, min), Math.max(min, max));
			const GAP = 8;
			const EDGE = 8;
			const left = clamp(
				rect.left + rect.width / 2 - width / 2,
				EDGE,
				Math.max(EDGE, window.innerWidth - width - EDGE),
			);
			const spaceBelow = window.innerHeight - rect.bottom - GAP;
			const below = spaceBelow >= height || spaceBelow >= rect.top - GAP;
			const top = clamp(
				below ? rect.bottom + GAP : rect.top - GAP - height,
				EDGE,
				Math.max(EDGE, window.innerHeight - height - EDGE),
			);
			tooltip.classList.add(below ? "is-bottom" : "is-top");
			tooltip.style.setProperty(
				"--tooltip-arrow-x",
				`${clamp(rect.left + rect.width / 2 - left, 12, Math.max(12, width - 12))}px`,
			);
			tooltip.style.left = `${left}px`;
			tooltip.style.top = `${top}px`;
			tooltip.style.visibility = "visible";
			window.addEventListener("scroll", hideTooltip, true);
		};

		const footer = document.createElement("span");
		footer.className = "math-editor-footer";
		const hint = document.createElement("span");
		hint.className = "math-editor-hint";
		hint.textContent = "Enter ↵ done · Shift+Enter newline · Esc cancel";
		const actions = document.createElement("span");
		actions.className = "math-editor-actions";
		const cancelBtn = document.createElement("button");
		cancelBtn.type = "button";
		cancelBtn.className = "math-editor-btn";
		cancelBtn.textContent = "Cancel";
		const doneBtn = document.createElement("button");
		doneBtn.type = "button";
		doneBtn.className = "math-editor-btn math-editor-btn-primary";
		doneBtn.textContent = "Done";
		actions.append(cancelBtn, doneBtn);
		footer.append(hint, actions);

		for (const snippet of MATH_SNIPPETS) {
			const b = document.createElement("button");
			b.type = "button";
			b.className = "math-editor-snippet";
			b.textContent = snippet.label;
			b.setAttribute("aria-label", `Insert ${snippet.title.toLowerCase()}`);
			b.addEventListener("mouseenter", () => showTooltip(b, snippet.title));
			b.addEventListener("mouseleave", hideTooltip);
			b.addEventListener("focus", () => showTooltip(b, snippet.title));
			b.addEventListener("blur", hideTooltip);
			b.addEventListener("click", () => {
				const start = textarea.selectionStart ?? textarea.value.length;
				const end = textarea.selectionEnd ?? start;
				const res = insertMathSnippet(textarea.value, start, end, snippet);
				textarea.value = res.value;
				updatePreview();
				textarea.focus();
				textarea.setSelectionRange(res.selStart, res.selEnd);
			});
			snippets.appendChild(b);
		}

		editor.append(textarea, preview, warn, snippets, footer);
		dom.append(renderEl, editor, tooltip);

		let current = node;
		let editorOpen = false;
		// 1st click selects the atom, 2nd click opens the editor.
		// Tracked explicitly because ProseMirror preselects the atom
		// on mousedown, so is-selected can't tell 1st from 2nd click.
		let clickStage = 0;

		const syncRender = () => {
			const latex = String(current.attrs.latex ?? "");
			renderEl.innerHTML = renderMath(latex);
			renderEl.setAttribute("aria-label", latex ? `Math: ${latex}` : "Math equation");
			if (!editorOpen) textarea.value = latex;
		};

		const updatePreview = () => {
			const draft = textarea.value;
			const hasInput = draft.trim() !== "";
			preview.hidden = !hasInput;
			preview.innerHTML = hasInput ? renderMath(draft) : "";
			const unknown = unknownCommands(draft);
			warn.hidden = unknown.length === 0;
			if (unknown.length) {
				warn.textContent = `Unsupported: ${unknown.map((n) => `\\${n}`).join(", ")}`;
			}
			doneBtn.disabled = !draft.trim();
		};

		const selectSelf = () => {
			const pos = getPos();
			if (pos == null) return;
			view.dispatch(
				view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)),
			);
		};

		const openEditor = (selectAll = false) => {
			if (!view.editable) return;
			if (editorOpen) {
				textarea.focus();
				if (selectAll) textarea.select();
				return;
			}
			clickStage = 2;
			textarea.value = String(current.attrs.latex ?? "");
			editorOpen = true;
			dom.classList.add("is-editing");
			updatePreview();
			textarea.focus();
			if (selectAll) textarea.select();
			else textarea.setSelectionRange(textarea.value.length, textarea.value.length);
		};

		const closeEditor = () => {
			editorOpen = false;
			clickStage = 0;
			hideTooltip();
			dom.classList.remove("is-editing");
		};

		const commit = (focusView: boolean) => {
			if (!editorOpen) return;
			const v = normalizeMathLatex(textarea.value);
			closeEditor();
			const pos = getPos();
			if (v && pos != null && v !== current.attrs.latex) {
				// update() re-renders from the new attrs once hidden.
				view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { latex: v }));
			} else {
				// Unchanged, or emptied: keep the previous equation.
				syncRender();
			}
			if (focusView) {
				selectSelf();
				view.focus();
			}
		};

		const cancel = () => {
			if (!editorOpen) return;
			closeEditor();
			syncRender();
			selectSelf();
			view.focus();
		};

		textarea.addEventListener("input", updatePreview);
		textarea.addEventListener("keydown", (e) => {
			e.stopPropagation();
			if (e.key === "Enter" && !e.shiftKey) {
				e.preventDefault();
				commit(true);
			} else if (e.key === "Escape") {
				e.preventDefault();
				cancel();
			}
		});
		// Clicks inside the editor (preview/snippets/buttons) must not
		// blur the textarea with the selection half-moved; the buttons
		// handle their own clicks, and real blur still commits below.
		editor.addEventListener("mousedown", (e) => {
			if (e.target !== textarea) e.preventDefault();
		});
		editor.addEventListener("focusout", (e) => {
			const next = (e as FocusEvent).relatedTarget as Node | null;
			if (next && editor.contains(next)) return;
			commit(false);
		});
		doneBtn.addEventListener("click", () => commit(true));
		cancelBtn.addEventListener("click", cancel);

		renderEl.addEventListener("click", () => {
			if (editorOpen) {
				textarea.focus();
				return;
			}
			if (!view.editable) return;
			if (clickStage === 0) {
				clickStage = 1;
				selectSelf();
			} else {
				openEditor(false);
			}
		});
		renderEl.addEventListener("dblclick", (e) => {
			e.stopPropagation();
			openEditor(true);
		});
		const openFromKey = () => openEditor(true);
		dom.addEventListener("math:open", openFromKey);

		syncRender();
		if (!node.attrs.latex && view.editable) {
			requestAnimationFrame(() => openEditor(true));
		}

		return {
			dom,
			destroy() {
				dom.removeEventListener("math:open", openFromKey);
				hideTooltip();
			},
			stopEvent(event) {
				return editor.contains(event.target as Node);
			},
			update(updated) {
				if (updated.type !== current.type) return false;
				current = updated;
				if (!editorOpen) syncRender();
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
};
