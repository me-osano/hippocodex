import {
	Schema,
	type Attrs,
	type Node as PMNode,
	type NodeSpec,
	type NodeType,
	type ResolvedPos,
} from "prosemirror-model";
import {
	NodeSelection,
	Plugin,
	Selection,
	TextSelection,
	type Command,
	type EditorState,
	type Transaction,
} from "prosemirror-state";
import { keymap } from "prosemirror-keymap";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";
import hljs from "highlight.js/lib/common";
import { schema as basicSchema } from "prosemirror-schema-basic";
import { addListNodes } from "prosemirror-schema-list";
import { tableNodes } from "prosemirror-tables";
import {
	MarkdownParser,
	MarkdownSerializer,
	defaultMarkdownParser,
	defaultMarkdownSerializer,
	type MarkdownSerializerState,
} from "prosemirror-markdown";
import MarkdownIt, { type Token } from "markdown-it";

// Rich-text editor schema + Markdown round-trip (Phase 4, TODO §4.2/4.3).
// Canonical storage stays Markdown text in SQLite; this module is the
// only place that converts between Markdown and the editor document.

const baseNodes = basicSchema.spec.nodes
	.update("code_block", {
		...basicSchema.spec.nodes.get("code_block")!,
		attrs: { language: { default: null } },
	})
	.update("image", {
		...basicSchema.spec.nodes.get("image")!,
		attrs: {
			src: {},
			alt: { default: null },
			title: { default: null },
			// Formatting toggles (overlay in NotesView): alignment and
			// width percent of the reading column. Defaults keep the
			// plain Markdown ![alt](src) serialization.
			align: { default: "center" },
			widthPct: { default: null },
		},
	});

// Math: one inline node only. LaTeX source lives in attrs; rendering
// is a node view (lib/math.ts) in text style. Serialized as $…$.
// Legacy $$…$$ display blocks in existing notes parse into this same
// node (own paragraph) — see convertDisplayMath below.
const mathNodes: Record<string, NodeSpec> = {
	math_inline: {
		inline: true,
		group: "inline",
		content: "",
		atom: true,
		selectable: true,
		draggable: false,
		attrs: { latex: { default: "" } },
		parseDOM: [
			{
				tag: "span[data-math-inline]",
				getAttrs: (dom: HTMLElement) => ({
					latex: dom.getAttribute("data-latex") ?? "",
				}),
			},
		],
		toDOM: (node: PMNode) => [
			"span",
			{ class: "math-inline", "data-math-inline": "", "data-latex": String(node.attrs.latex ?? "") },
		],
	},
};

const taskNodes: Record<string, NodeSpec> = {
	task_list: {
		content: "task_item+",
		group: "block",
		defining: true,
		parseDOM: [{ tag: "ul[data-type='taskList']" }],
		toDOM: () => ["ul", { class: "task-list", "data-type": "taskList" }, 0],
	},
	task_item: {
		content: "block+",
		defining: true,
		attrs: { checked: { default: false } },
		parseDOM: [
			{
				tag: "li[data-checked]",
				getAttrs: (dom: HTMLElement) => ({
					checked: dom.getAttribute("data-checked") === "true",
				}),
			},
		],
		// NOTE: the checkbox <input> cannot live in this spec — a
		// content hole (0) must be the only child in current
		// prosemirror-model (renderSpec throws otherwise, which broke
		// every note containing tasks). The live checkbox is rendered
		// by a node view (see NotesView); this spec carries only the
		// data-checked attr for clipboard/parse round-trips.
		toDOM: (node: PMNode) => [
			"li",
			{ class: "task-item", "data-checked": String(node.attrs.checked) },
			0,
		],
	},
};

const nodes = baseNodes
	.append(addListNodes(baseNodes, "paragraph block*", "block"))
	.append(taskNodes)
	.append(mathNodes)
	.append(
		tableNodes({
			tableGroup: "block",
			cellContent: "block+",
			// Cell alignment (Table options menu): defaults keep the
			// historical rendering (centred vertically, start-aligned
			// horizontally) and serialize to no extra markup.
			cellAttributes: {
				verticalAlign: {
					default: "middle",
					getFromDOM(dom) {
						const v = (dom as HTMLElement).getAttribute("data-vertical-align");
						return v === "top" || v === "bottom" || v === "middle" ? v : null;
					},
					setDOMAttr(value, attrs) {
						if (value && value !== "middle") attrs["data-vertical-align"] = value;
						if (value && value !== "middle") attrs.style = `vertical-align:${value}`;
					},
				},
				horizontalAlign: {
					default: "start",
					getFromDOM(dom) {
						const el = dom as HTMLElement;
						const v = el.getAttribute("data-horizontal-align");
						if (v === "center" || v === "end" || v === "start") return v;
						const style = el.getAttribute("style") ?? "";
						if (/text-align\s*:\s*center/.test(style)) return "center";
						if (/text-align\s*:\s*right/.test(style)) return "end";
						return null;
					},
					setDOMAttr(value, attrs) {
						if (value && value !== "start") {
							attrs["data-horizontal-align"] = value;
							attrs.style = `text-align:${value === "end" ? "right" : value}`;
						}
					},
				},
			},
		}),
	);

// Text color / highlight palettes (previous-build parity): marks store
// palette keys; rendering is via hc-color-*/hc-highlight-* CSS classes
// and Markdown serializes them as raw-HTML spans (parsed back through
// the marks' parseDOM rules).
export const NOTE_COLOR_VALUES = [
	"ink",
	"accent",
	"warm",
	"muted",
	"red",
	"green",
	"blue",
	"purple",
	"orange",
] as const;
export const NOTE_HIGHLIGHT_VALUES = [
	"yellow",
	"green",
	"blue",
	"pink",
	"orange",
	"purple",
	"teal",
	"gray",
] as const;

function classSuffix(dom: HTMLElement, prefix: string, allowed: readonly string[]): string | null {
	for (const className of Array.from(dom.classList)) {
		if (!className.startsWith(prefix)) continue;
		const suffix = className.slice(prefix.length);
		if ((allowed as readonly string[]).includes(suffix)) return suffix;
	}
	return null;
}

function classMark(
	prefix: string,
	attribute: string,
	allowed: readonly string[],
): import("prosemirror-model").MarkSpec {
	return {
		attrs: { [attribute]: { default: null } },
		parseDOM: [
			{
				tag: `span[class*="${prefix}"]`,
				consuming: false,
				getAttrs(dom) {
					const value = classSuffix(dom as HTMLElement, prefix, allowed);
					return value ? { [attribute]: value } : false;
				},
			},
		],
		toDOM(mark) {
			const value = mark.attrs[attribute] as string | null;
			return value ? ["span", { class: `${prefix}${value}` }, 0] : ["span", 0];
		},
	};
}

const marks = basicSchema.spec.marks
	.addToEnd("strike", {
		parseDOM: [{ tag: "s" }, { tag: "del" }, { style: "text-decoration=line-through" }],
		toDOM: () => ["s"],
	})
	.addToEnd("underline", {
		parseDOM: [{ tag: "u" }],
		toDOM: () => ["u", 0],
	})
	.addToEnd("textColor", classMark("hc-color-", "color", NOTE_COLOR_VALUES))
	.addToEnd("highlight", classMark("hc-highlight-", "color", NOTE_HIGHLIGHT_VALUES));

export const editorSchema: Schema = new Schema({ nodes, marks });

function cellAttrs(token: { attrGet: (name: string) => string | null }) {
	const colspan = Number.parseInt(token.attrGet("colspan") ?? "1", 10);
	const rowspan = Number.parseInt(token.attrGet("rowspan") ?? "1", 10);
	return {
		colspan: Number.isFinite(colspan) && colspan > 0 ? colspan : 1,
		rowspan: Number.isFinite(rowspan) && rowspan > 0 ? rowspan : 1,
	};
}

// Specs are keyed by base token type (the parser derives _open/_close).
const tokens: Record<string, unknown> = {
	...defaultMarkdownParser.tokens,
	// GFM tables -> prosemirror-tables nodes (thead/tbody are transparent).
	table: { block: "table" },
	thead: { ignore: true },
	tbody: { ignore: true },
	tr: { block: "table_row" },
	th: { block: "table_header", getAttrs: cellAttrs },
	td: { block: "table_cell", getAttrs: cellAttrs },
	s: { mark: "strike" },
	fence: {
		block: "code_block",
		getAttrs: (tok: { info: string }) => ({ language: tok.info || null }),
		noCloseToken: true,
	},
};

// html:true so our own hc-color-*/hc-highlight-* spans round-trip as
// marks (parsed via the marks' parseDOM rules). Other raw HTML is
// still only ever rendered through schema toDOM specs — ProseMirror
// builds the DOM from the schema, never from markup strings.
const tokenizer = new MarkdownIt("default", { html: true, linkify: true, typographer: false });
tokenizer.enable(["table", "strikethrough"]);

const parser = new MarkdownParser(editorSchema, tokenizer, tokens as never);

// markdown-it emits inline content directly inside th/td (no paragraph
// tokens), but table cells hold blocks: without a wrapper paragraph,
// createAndFill would drop the cell on close. Open/close one explicitly.
type ParseStateLike = {
	openNode: (type: NodeType, attrs: Attrs | null) => void;
	closeNode: () => PMNode | null;
	openMark: (mark: import("prosemirror-model").Mark) => void;
	closeMark: (mark: import("prosemirror-model").Mark) => void;
	addText: (text: string) => void;
};
type TokenHandler = (
	state: ParseStateLike,
	tok: Token,
	toks: Token[],
	i: number,
) => void;
const tokenHandlers = (
	parser as unknown as { tokenHandlers: Record<string, TokenHandler> }
).tokenHandlers;
// Inline HTML: only our hc-color-*/hc-highlight-* spans become marks;
// every other tag is dropped (inner text tokens still parse normally).
type SpanState = ParseStateLike & { spanMarks?: import("prosemirror-model").Mark[] };
tokenHandlers.html_inline = (state, tok) => {
	const content = tok.content.trim();
	const open = /^<span\s+class="([^"]*)"\s*>$/i.exec(content);
	if (open) {
		const classes = open[1].split(/\s+/);
		const colorClass = classes.find((c) => c.startsWith("hc-color-"));
		const hlClass = classes.find((c) => c.startsWith("hc-highlight-"));
		const push = (mark: import("prosemirror-model").Mark) => {
			(state as SpanState).spanMarks = [
				...((state as SpanState).spanMarks ?? []),
				mark,
			];
			state.openMark(mark);
		};
		if (colorClass) {
			const value = colorClass.slice("hc-color-".length);
			if ((NOTE_COLOR_VALUES as readonly string[]).includes(value)) {
				push(editorSchema.marks.textColor.create({ color: value }));
			}
		}
		if (hlClass) {
			const value = hlClass.slice("hc-highlight-".length);
			if ((NOTE_HIGHLIGHT_VALUES as readonly string[]).includes(value)) {
				push(editorSchema.marks.highlight.create({ color: value }));
			}
		}
		return;
	}
	if (/^<\/span\s*>$/i.test(content)) {
		const mark = (state as SpanState).spanMarks?.pop();
		if (mark) state.closeMark(mark);
		return;
	}
	// <u>…</u> round-trips as the underline mark (Markdown has no
	// underline syntax; serializer emits raw HTML like archive2).
	if (/^<u\s*>$/i.test(content)) {
		const mark = editorSchema.marks.underline.create();
		(state as SpanState).spanMarks = [
			...((state as SpanState).spanMarks ?? []),
			mark,
		];
		state.openMark(mark);
		return;
	}
	if (/^<\/u\s*>$/i.test(content)) {
		state.closeMark(editorSchema.marks.underline.create());
		const stack = (state as SpanState).spanMarks;
		if (stack?.length) stack.pop();
	}
};
// A standalone <img> line tokenizes as an HTML block: keep our aligned
// images by wrapping them in a paragraph (other HTML blocks dropped).
tokenHandlers.html_block = (state, tok) => {
	const m = /^\s*<img\b([^>]*)\/?>\s*$/.exec(tok.content);
	if (!m) return;
	const attrs = m[1];
	const get = (k: string) => {
		const mm = new RegExp(`${k}\\s*=\\s*"([^"]*)"`).exec(attrs);
		return mm ? mm[1] : null;
	};
	const src = get("src");
	if (!src) return;
	const style = get("style") ?? "";
	const widthM = /width\s*:\s*(\d+(?:\.\d+)?)%/.exec(style);
	const align = /float\s*:\s*left/.test(style)
		? "left"
		: /float\s*:\s*right/.test(style)
			? "right"
			: "center";
	state.openNode(editorSchema.nodes.paragraph, null);
	(state as unknown as {
		addNode: (type: NodeType, attrs: Attrs) => void;
	}).addNode(editorSchema.nodes.image, {
		src,
		alt: get("alt") ?? "",
		title: get("title"),
		align,
		widthPct: widthM ? Number(widthM[1]) : null,
	});
	state.closeNode();
};

// Inline images written as HTML (aligned/sized attachments) parse back
// into image nodes with align/widthPct recovered from the style attr.
const origHtmlInline = tokenHandlers.html_inline;
tokenHandlers.html_inline = (state, tok, toks, i) => {
	const content = tok.content.trim();
	const imgM = /^<img\b([^>]*)\/?>$/.exec(content);
	if (imgM) {
		const attrs = imgM[1];
		const get = (k: string) => {
			const mm = new RegExp(`${k}\\s*=\\s*"([^"]*)"`).exec(attrs);
			return mm ? mm[1] : null;
		};
		const src = get("src");
		if (src) {
			const style = get("style") ?? "";
			const widthM = /width\s*:\s*(\d+(?:\.\d+)?)%/.exec(style);
			const align = /float\s*:\s*left/.test(style)
				? "left"
				: /float\s*:\s*right/.test(style)
					? "right"
					: "center";
			(state as unknown as {
				addNode: (type: NodeType, attrs: Attrs) => void;
			}).addNode(editorSchema.nodes.image, {
				src,
				alt: get("alt") ?? "",
				title: get("title"),
				align,
				widthPct: widthM ? Number(widthM[1]) : null,
			});
			return;
		}
	}
	origHtmlInline?.(state, tok, toks, i);
};

// Inline math: split $…$ (and legacy $$…$$) spans in plain text into
// math_inline atoms. Multiline $$…$$ paragraphs are handled after
// parsing by convertDisplayMath. A span whose content starts or ends
// with whitespace is not math — that keeps currency text such as
// "costs $5 and $10 in total" literal instead of eating "$5 and $".
const origTextHandler = tokenHandlers.text;
tokenHandlers.text = (state, tok, toks, i) => {
	const content = tok.content;
	if (!content.includes("$")) {
		origTextHandler?.(state, tok, toks, i);
		return;
	}
	const re = /\$\$([^$\n]+?)\$\$|\$([^$\n]+?)\$/g;
	let last = 0;
	let m: RegExpExecArray | null;
	let any = false;
	const addText = (s: string) => {
		if (s) state.addText(s.replace(/\\\$/g, "$"));
	};
	const addNode = (
		state as unknown as { addNode: (type: NodeType, attrs: Attrs) => void }
	).addNode.bind(state);
	while ((m = re.exec(content))) {
		if (m.index > 0 && content[m.index - 1] === "\\") continue;
		const raw = m[1] ?? m[2] ?? "";
		const latex = raw.trim();
		if (!latex || /^\s/.test(raw) || /\s$/.test(raw)) continue;
		addText(content.slice(last, m.index));
		addNode(editorSchema.nodes.math_inline, { latex });
		last = m.index + m[0].length;
		any = true;
	}
	if (!any) {
		origTextHandler?.(state, tok, toks, i);
		return;
	}
	addText(content.slice(last));
};

for (const kind of ["th", "td"] as const) {
	const open = tokenHandlers[`${kind}_open`];
	const close = tokenHandlers[`${kind}_close`];
	tokenHandlers[`${kind}_open`] = (state, tok, toks, i) => {
		open(state, tok, toks, i);
		state.openNode(editorSchema.nodes.paragraph, null);
	};
	tokenHandlers[`${kind}_close`] = (state, tok, toks, i) => {
		state.closeNode();
		close(state, tok, toks, i);
	};
}

type JsonNode = {
	type?: string;
	attrs?: Record<string, unknown>;
	content?: JsonNode[];
	text?: string;
	[key: string]: unknown;
};

function firstTextNode(node: JsonNode): JsonNode | null {
	const firstPara = node.content?.[0];
	if (!firstPara || firstPara.type !== "paragraph") return null;
	return firstPara.content?.find((c) => c.type === "text") ?? null;
}

function taskInfoOf(item: JsonNode): { checked: boolean; stripped: JsonNode } | null {
	const firstPara = item.content?.[0];
	if (!firstPara || firstPara.type !== "paragraph") return null;
	const textNode = firstTextNode(item);
	const text = textNode?.text ?? "";
	const m = /^\[( |x|X)\]( |\t|$)/.exec(text) ?? /^\[( |x|X)\]$/.exec(text);
	if (!m || !textNode) return null;
	const checked = m[1].toLowerCase() === "x";
	const strippedText = text.slice(m[0].length);
	const strippedPara: JsonNode = {
		...firstPara,
		content: strippedText
			? [{ ...textNode, text: strippedText }, ...(firstPara.content ?? []).filter((c) => c !== textNode)]
			: (firstPara.content ?? []).filter((c) => c !== textNode),
	};
	return {
		checked,
		stripped: {
			...item,
			content: [strippedPara, ...(item.content ?? []).slice(1)],
		},
	};
}

function convertBulletList(node: JsonNode): JsonNode[] {
	const items = node.content ?? [];
	const out: JsonNode[] = [];
	let taskRun: JsonNode[] = [];
	let plainRun: JsonNode[] = [];
	const flushTasks = () => {
		if (taskRun.length) {
			out.push({ type: "task_list", content: taskRun });
			taskRun = [];
		}
	};
	const flushPlain = () => {
		if (plainRun.length) {
			out.push({ type: "bullet_list", attrs: node.attrs, content: plainRun });
			plainRun = [];
		}
	};
	for (const item of items) {
		const info = taskInfoOf(item);
		if (info) {
			flushPlain();
			taskRun.push({
				type: "task_item",
				attrs: { checked: info.checked },
				content: info.stripped.content ?? [],
			});
		} else {
			flushTasks();
			plainRun.push(item);
		}
	}
	flushTasks();
	flushPlain();
	return out;
}

function convertTasks(node: JsonNode): JsonNode[] {
	if (node.type === "bullet_list") {
		const converted = convertBulletList(node);
		for (const child of converted) {
			if (child.content) {
				child.content = child.content.flatMap((c) => convertTasks(c));
			}
		}
		return converted;
	}
	if (node.content) {
		node.content = node.content.flatMap((c) => convertTasks(c));
	}
	return [node];
}

/// Legacy whole-paragraph $$…$$ (the old display-math block) becomes
/// a paragraph holding a single inline math node, so existing notes
/// keep their equations and re-save as $…$ on their own line. Soft
/// line breaks arrive as hard_break nodes, so reconstruct the source
/// text (text + breaks + inline-math spans) before matching; internal
/// newlines collapse to spaces (the stored $…$ form is one line).
function convertDisplayMath(node: JsonNode): JsonNode[] {
	if (node.type === "paragraph" && node.content && node.content.length > 0) {
		let text = "";
		let convertible = true;
		for (const c of node.content) {
			if (c.type === "text") text += c.text ?? "";
			else if (c.type === "hard_break") text += "\n";
			else if (c.type === "math_inline") text += `$${String(c.attrs?.latex ?? "")}$`;
			else {
				convertible = false;
				break;
			}
		}
		if (convertible) {
			const m = /^\s*\$\$([\s\S]+?)\$\$\s*$/.exec(text);
			if (m) {
				const latex = m[1].replace(/\s*\r?\n\s*/g, " ").trim();
				if (latex) {
					return [
						{
							type: "paragraph",
							content: [{ type: "math_inline", attrs: { latex } }],
						},
					];
				}
			}
		}
		return [node];
	}
	if (node.content) {
		node.content = node.content.flatMap((c) => convertDisplayMath(c));
	}
	return [node];
}

/// Restore per-column widths saved by the serializer as
/// `` comments directly above tables: assigns each comment, in
/// document order, to the next table whose column count matches,
/// setting every cell's `colwidth` attrs column by column.
function restoreTableColWidths(node: JsonNode, queue: number[][]): void {
	if (node.type === "table") {
		const widths = queue.shift();
		if (widths) {
			const rows = node.content ?? [];
			const firstRow = rows[0];
			const cols = (firstRow?.content ?? []).reduce(
				(sum, c) => sum + (Number(c.attrs?.colspan ?? 1) || 1),
				0,
			);
			if (cols === widths.length && cols > 0) {
				for (const row of rows) {
					let col = 0;
					for (const cell of row.content ?? []) {
						const span = Number(cell.attrs?.colspan ?? 1) || 1;
						const cellWidths: number[] = [];
						for (let j = 0; j < span; j++) cellWidths.push(widths[col + j] ?? widths[widths.length - 1]);
						cell.attrs = { ...(cell.attrs ?? {}), colwidth: cellWidths };
						col += span;
					}
				}
			}
		}
		return;
	}
	for (const c of node.content ?? []) restoreTableColWidths(c, queue);
}

function restoreTableCells(node: JsonNode, queue: unknown[][]): void {
	if (node.type === "table") {
		const rows = queue.shift();
		if (rows) {
			const tableRows = node.content ?? [];
			rows.forEach((rowPayload, r) => {
				const row = tableRows[r];
				if (!row || !Array.isArray(rowPayload)) return;
				rowPayload.forEach((entry, c) => {
					const cell = row.content?.[c];
					if (!cell || entry == null || typeof entry !== "object") return;
					const attrs: Record<string, unknown> = { ...(cell.attrs ?? {}) };
					const v = (entry as { v?: unknown }).v;
					const h = (entry as { h?: unknown }).h;
					if (v === "top" || v === "bottom" || v === "middle") attrs.verticalAlign = v;
					if (h === "start" || h === "center" || h === "end") attrs.horizontalAlign = h;
					cell.attrs = attrs;
					const content = (entry as { content?: unknown }).content;
					if (Array.isArray(content)) {
						// Rich blocks (lists/tasks/quotes/headings/…)
						// rebuild through the same JSON conversions the
						// document itself goes through.
						try {
							const rebuilt = content.flatMap((child) =>
								convertDisplayMath(
									convertTasks(child as JsonNode)[0] as JsonNode,
								),
							);
							if (rebuilt.length > 0) cell.content = rebuilt;
						} catch {
							// Keep the plain fallback content already parsed.
						}
					}
				});
			});
		}
		return;
	}
	for (const c of node.content ?? []) restoreTableCells(c, queue);
}

export function parseMarkdown(markdown: string): PMNode {
	const doc = parser.parse(markdown);
	const json = convertDisplayMath(
		convertTasks(doc.toJSON() as JsonNode)[0] as JsonNode,
	)[0] as JsonNode;
	const colWidthQueue = [
		...markdown.matchAll(/^<!--\s*hippocodex:cols=([\d]+(?:,[\d]+)*)\s*-->$/gm),
	].map((m) => m[1].split(",").map(Number));
	if (colWidthQueue.length > 0) restoreTableColWidths(json, colWidthQueue);
	const cellQueue: unknown[][] = [];
	for (const m of markdown.matchAll(/^<!--\s*hippocodex:cells=(.*?)\s*-->$/gm)) {
		try {
			const parsed = JSON.parse(m[1].replaceAll("- -", "--"));
			if (Array.isArray(parsed)) cellQueue.push(parsed as unknown[][]);
		} catch {
			// Corrupt payload: keep the plain GFM fallback cells.
		}
	}
	if (cellQueue.length > 0) restoreTableCells(json, cellQueue);
	return editorSchema.nodeFromJSON(json);
}

/// Empty-line placeholder ("Start writing here…" on new empty
/// paragraphs): a node decoration carrying the hint text, rendered by
/// CSS ::before (hidden in reading mode via .is-reading there). Purely
/// decorative — never enters the document or the serialized Markdown.
/// Shown ONLY on the empty paragraph that contains the cursor (one at
/// a time), so consecutive blank lines don't repeat the hint.
export function emptyLinePlaceholderPlugin(text = "Start writing here..."): Plugin {
	return new Plugin({
		props: {
			decorations(state) {
				const sel = state.selection;
				if (!sel.empty) return null;
				const decos: Decoration[] = [];
				state.doc.descendants((node, pos) => {
					// Never in table cells: "Start writing here..." inside
					// a grid cell is noise, not a writing prompt.
					const inTableCell = (() => {
						if (node.type.name !== "paragraph") return false;
						const resolved = state.doc.resolve(pos);
						for (let d = resolved.depth; d >= 0; d--) {
							const name = resolved.node(d).type.name;
							if (name === "table_cell" || name === "table_header") return true;
						}
						return false;
					})();
					if (
						node.type.name === "paragraph" &&
						!inTableCell &&
						node.content.size === 0 &&
						sel.from >= pos &&
						sel.from < pos + node.nodeSize
					) {
						decos.push(
							Decoration.node(pos, pos + node.nodeSize, {
								class: "notes-empty-line",
								"data-placeholder": text,
							}),
						);
					}
				});
				return decos.length ? DecorationSet.create(state.doc, decos) : null;
			},
		},
	});
}

// --- Code block syntax highlighting ---------------------------------
// Decoration-based: hljs tokenizes the block text; span ranges become
// inline decorations (the editor's own text nodes stay untouched, so
// typing/undo/save are unaffected). Unknown languages stay plain.

type HlRun = { text: string; cls: string | null };
const hlCache = new Map<string, HlRun[] | null>();

function unescapeHtml(s: string): string {
	return s
		.replace(/&lt;/g, "<")
		.replace(/&gt;/g, ">")
		.replace(/&quot;/g, '"')
		.replace(/&#x27;/g, "'")
		.replace(/&amp;/g, "&");
}

/** Resolve a fence info string to an hljs language name, honouring
 *  aliases (`js`, `c++`, `objective-c`, …) before falling back to the
 *  leading alphanumeric token. */
function highlightLanguage(lang: string): string | null {
	const raw = lang.trim().toLowerCase().split(/\s+/)[0] ?? "";
	if (raw && hljs.getLanguage(raw)) return raw;
	const clean = raw.split(/[^a-z0-9-]/)[0];
	if (clean && hljs.getLanguage(clean)) return clean;
	const alias = raw === "objective-c" || clean === "objective-c" ? "objc" : null;
	return alias && hljs.getLanguage(alias) ? alias : null;
}

/** Parse hljs HTML output back into flat text runs, verifying the
 *  runs reconstruct the exact source text (else null = stay plain). */
function parseHljsRuns(html: string, text: string): HlRun[] | null {
	const parsed: HlRun[] = [];
	const stack: string[] = [];
	const re = /<span class="([^"]*)">|<\/span>|([^<]+)/g;
	let m: RegExpExecArray | null;
	while ((m = re.exec(html))) {
		if (m[1] !== undefined) stack.push(m[1]);
		else if (m[0] === "</span>") stack.pop();
		else if (m[2] !== undefined) {
			parsed.push({
				text: unescapeHtml(m[2]),
				cls: stack.length ? stack.join(" ") : null,
			});
		}
	}
	return parsed.map((r) => r.text).join("") === text ? parsed : null;
}

// Blocks created in the editor UI (slash / Insert menu / style select)
// carry no fence language, so without a guess they would never
// highlight while typing. Auto-detect over a curated subset is weak
// on tiny snippets (relevance is noisy), so it only kicks in above a
// relevance floor and a modest size cap, and results are cached per
// exact text. Setting a fence language in Markdown always wins.
const AUTO_LANGUAGES = [
	"javascript", "typescript", "python", "rust", "go", "java", "c", "cpp",
	"csharp", "php", "ruby", "swift", "kotlin", "scala", "sql", "json",
	"bash", "yaml", "xml", "css", "markdown",
];
const autoCache = new Map<string, HlRun[] | null>();

function autoHighlightRuns(text: string): HlRun[] | null {
	if (text.length > 4_000) return null;
	const cached = autoCache.get(text);
	if (cached !== undefined) {
		autoCache.delete(text);
		autoCache.set(text, cached);
		return cached;
	}
	let runs: HlRun[] | null = null;
	try {
		const auto = hljs.highlightAuto(text, AUTO_LANGUAGES);
		if (auto.language && auto.relevance >= 3) {
			runs = parseHljsRuns(auto.value, text);
		}
	} catch {
		runs = null;
	}
	while (autoCache.size > 48) {
		const oldest = autoCache.keys().next().value;
		if (oldest === undefined) break;
		autoCache.delete(oldest);
	}
	autoCache.set(text, runs);
	return runs;
}

function highlightRuns(text: string, lang: string | null): HlRun[] | null {
	// Typing smoothness bound: re-highlighting runs on every keystroke,
	// so very large blocks stay plain instead of lagging the editor.
	if (text.length > 20_000) return null;
	const clean = lang ? highlightLanguage(lang) : null;
	if (!clean) return autoHighlightRuns(text);
	const key = `${clean}\0${text}`;
	const cached = hlCache.get(key);
	if (cached !== undefined) {
		// Refresh recency so actively edited blocks stay cached.
		hlCache.delete(key);
		hlCache.set(key, cached);
		return cached;
	}
	let runs: HlRun[] | null = null;
	try {
		const html = hljs.highlight(text, { language: clean }).value;
		runs = parseHljsRuns(html, text);
	} catch {
		runs = null;
	}
	// Evict oldest entries instead of flushing the whole cache.
	while (hlCache.size > 128) {
		const oldest = hlCache.keys().next().value;
		if (oldest === undefined) break;
		hlCache.delete(oldest);
	}
	hlCache.set(key, runs);
	return runs;
}

export function codeHighlightPlugin(): Plugin {
	// Stable widget factory per language label: ProseMirror compares
	// widget `toDOM` by identity, so reusing one factory per label lets
	// it reuse the rendered label DOM across transactions instead of
	// recreating it on every keystroke (a fresh element per block, so
	// several blocks in the same language never fight over one node).
	const labelWidgets = new Map<string, () => HTMLElement>();
	const labelWidgetFor = (label: string): (() => HTMLElement) => {
		let make = labelWidgets.get(label);
		if (!make) {
			make = () => {
				const s = document.createElement("span");
				s.className = "code-lang-label";
				s.textContent = label;
				return s;
			};
			labelWidgets.set(label, make);
		}
		return make;
	};

	const COPY_SVG =
		'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>';
	const CHECK_SVG =
		'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>';

	async function copyText(text: string): Promise<boolean> {
		try {
			await navigator.clipboard.writeText(text);
			return true;
		} catch {
			const ta = document.createElement("textarea");
			ta.value = text;
			ta.style.position = "fixed";
			ta.style.opacity = "0";
			document.body.append(ta);
			ta.select();
			let ok = false;
			try {
				ok = document.execCommand("copy");
			} catch {
				ok = false;
			}
			ta.remove();
			return ok;
		}
	}

	function makeCopyButton(text: string): HTMLElement {
		const btn = document.createElement("button");
		btn.type = "button";
		btn.className = "code-copy-btn";
		btn.title = "Copy code";
		btn.setAttribute("aria-label", "Copy code");
		btn.innerHTML = COPY_SVG;
		const stop = (e: Event) => {
			e.preventDefault();
			e.stopPropagation();
		};
		btn.addEventListener("pointerdown", stop);
		btn.addEventListener("mousedown", stop);
		btn.addEventListener("click", (e) => {
			e.preventDefault();
			e.stopPropagation();
			void copyText(text).then((ok) => {
				if (!ok) return;
				btn.classList.add("is-copied");
				btn.innerHTML = CHECK_SVG;
				window.setTimeout(() => {
					btn.classList.remove("is-copied");
					btn.innerHTML = COPY_SVG;
				}, 1200);
			});
		});
		return btn;
	}

	const build = (state: EditorState): DecorationSet | null => {
		const decos: Decoration[] = [];
		state.doc.descendants((node, pos) => {
			if (node.type.name !== "code_block") return;
			const text = node.textContent;
			if (!text) return;
			const lang = node.attrs.language ? String(node.attrs.language) : null;
			const runs = highlightRuns(text, lang);
			if (runs) {
				let off = pos + 1;
				for (const run of runs) {
					const to = off + run.text.length;
					if (run.cls) {
						decos.push(Decoration.inline(off, to, { class: run.cls }));
					}
					off = to;
				}
			}
			if (lang) {
				const label = lang.trim().toLowerCase().split(/\s+/)[0];
				if (label) {
					decos.push(Decoration.widget(pos + 1, labelWidgetFor(label), { side: -1 }));
				}
			}
			decos.push(
				Decoration.widget(pos + node.nodeSize - 1, () => makeCopyButton(text), {
					side: 1,
					ignoreSelection: true,
				}),
			);
		});
		return decos.length ? DecorationSet.create(state.doc, decos) : null;
	};

	// Decorations live in plugin state: rebuilt only when the document
	// changes, mapped (not recomputed) for selection-only transactions
	// like caret moves and drag-selection — the common case while typing.
	return new Plugin<DecorationSet | null>({
		state: {
			init: (_config, state) => build(state),
			apply: (tr, old, _oldState, newState) =>
				tr.docChanged ? build(newState) : old ? old.map(tr.mapping, tr.doc) : null,
		},
		props: {
			decorations(state) {
				return this.getState(state);
			},
		},
	});
}

/// Nearest ancestor (by depth) whose node type name is in `types`,
/// or null. Depth 0 is the document itself and is never matched.
function findAncestorDepth($from: ResolvedPos, types: readonly string[]): number | null {
	for (let d = $from.depth; d >= 1; d--) {
		if (types.includes($from.node(d).type.name)) return d;
	}
	return null;
}

/// Enter on an entirely empty styled line unstyles it instead of
/// continuing the style: an empty heading becomes a paragraph in
/// place, an empty paragraph in a blockquote steps out of the quote
/// into a fresh paragraph after it, and an empty top-level list/task
/// item exits the list the same way. In the *middle* of a blockquote
/// or list the fresh paragraph lands at that position — the block
/// splits around it — instead of jumping to after the whole block.
/// (Nested lists keep the stock behaviour — one Enter per nesting
/// level.) Returns false for non-empty blocks so the normal Enter
/// chain handles them.
export const exitEmptyStyledLine: Command = (state, dispatch) => {
	const sel = state.selection;
	if (!sel.empty) return false;
	const $from = sel.$from;
	const parent = $from.parent;
	if (parent.content.size !== 0) return false;
	const schema = state.schema;

	if (parent.type.name === "heading") {
		if (!dispatch) return true;
		const pos = $from.before($from.depth);
		const tr = state.tr.replaceWith(
			pos,
			$from.after($from.depth),
			schema.nodes.paragraph.create(),
		);
		tr.setSelection(TextSelection.create(tr.doc, pos + 1));
		dispatch(tr.scrollIntoView());
		return true;
	}

	const quoteDepth = findAncestorDepth($from, ["blockquote"]);
	if (quoteDepth != null) {
		if (!dispatch) return true;
		const quotePos = $from.before(quoteDepth);
		const quoteAfter = $from.after(quoteDepth);
		const tr = state.tr;
		let selPos: number;
		if ($from.node(quoteDepth).childCount === 1) {
			tr.replaceWith(quotePos, quoteAfter, schema.nodes.paragraph.create());
			selPos = quotePos + 1;
		} else if ($from.index(quoteDepth) < $from.node(quoteDepth).childCount - 1) {
			// Middle of the quote: split it around a fresh paragraph
			// at this position (quote, paragraph, quote).
			// index(quoteDepth) is the paragraph's index within the
			// quote (index(d) = index within node(d) of the child on
			// the path).
			const quoteNode = $from.node(quoteDepth);
			const idx = $from.index(quoteDepth);
			const kids = quoteNode.content.content;
			const beforeQuote = idx > 0
				? quoteNode.type.create(quoteNode.attrs, kids.slice(0, idx))
				: null;
			const afterQuote = quoteNode.type.create(quoteNode.attrs, kids.slice(idx + 1));
			const parts = [
				...(beforeQuote ? [beforeQuote] : []),
				schema.nodes.paragraph.create(),
				afterQuote,
			];
			tr.replaceWith(quotePos, quoteAfter, parts);
			selPos = quotePos + (beforeQuote ? beforeQuote.nodeSize : 0) + 1;
		} else {
			const paraPos = $from.before($from.depth);
			const paraAfter = $from.after($from.depth);
			tr.delete(paraPos, paraAfter);
			selPos = quoteAfter - (paraAfter - paraPos);
			tr.insert(selPos, schema.nodes.paragraph.create());
			selPos += 1;
		}
		tr.setSelection(TextSelection.create(tr.doc, selPos));
		dispatch(tr.scrollIntoView());
		return true;
	}

	const itemDepth = findAncestorDepth($from, ["list_item", "task_item"]);
	if (
		itemDepth != null &&
		$from.depth === itemDepth + 1 &&
		parent.type.name === "paragraph" &&
		$from.node(itemDepth).childCount === 1
	) {
		const listDepth = itemDepth - 1;
		if (listDepth !== 1) return false;
		if (!dispatch) return true;
		const listPos = $from.before(listDepth);
		const listAfter = $from.after(listDepth);
		const itemPos = $from.before(itemDepth);
		const itemAfter = $from.after(itemDepth);
		const tr = state.tr;
		let selPos: number;
		if ($from.node(listDepth).childCount === 1) {
			tr.replaceWith(listPos, listAfter, schema.nodes.paragraph.create());
			selPos = listPos + 1;
		} else if ($from.index(listDepth) < $from.node(listDepth).childCount - 1) {
			// Middle of the list: split it around a fresh paragraph
			// at this position (list, paragraph, list). The item's
			// index in the list is index(listDepth) — index(itemDepth)
			// would be the paragraph's index within the item.
			const listNode = $from.node(listDepth);
			const idx = $from.index(listDepth);
			const kids = listNode.content.content;
			const beforeList = idx > 0
				? listNode.type.create(listNode.attrs, kids.slice(0, idx))
				: null;
			const afterList = listNode.type.create(listNode.attrs, kids.slice(idx + 1));
			const parts = [
				...(beforeList ? [beforeList] : []),
				schema.nodes.paragraph.create(),
				afterList,
			];
			tr.replaceWith(listPos, listAfter, parts);
			selPos = listPos + (beforeList ? beforeList.nodeSize : 0) + 1;
		} else {
			tr.delete(itemPos, itemAfter);
			selPos = listAfter - (itemAfter - itemPos);
			tr.insert(selPos, schema.nodes.paragraph.create());
			selPos += 1;
		}
		tr.setSelection(TextSelection.create(tr.doc, selPos));
		dispatch(tr.scrollIntoView());
		return true;
	}

	return false;
};

/// Enter inside a task item splits it into a new, unchecked task
/// item (prosemirror-schema-list's splitListItem only knows
/// list_item, so stock Enter merely adds a second paragraph inside
/// the same task item). Empty items never reach here — the Enter
/// chain tries exitEmptyStyledLine first.
export const splitTaskItem: Command = (state, dispatch) => {
	const sel = state.selection;
	const $from = sel.$from;
	const itemDepth = findAncestorDepth($from, ["task_item"]);
	if (itemDepth == null || $from.depth !== itemDepth + 1) return false;
	if (!dispatch) return true;
	const tr: Transaction = state.tr;
	if (!sel.empty && sel instanceof TextSelection) tr.deleteSelection();
	tr.split(tr.selection.from, 2);
	const $new = tr.selection.$from;
	const newDepth = findAncestorDepth($new, ["task_item"]);
	if (newDepth != null) {
		const pos = $new.before(newDepth);
		tr.setNodeMarkup(pos, undefined, {
			...$new.node(newDepth).attrs,
			checked: false,
		});
	}
	dispatch(tr.scrollIntoView());
	return true;
};

/// Code-block caret behaviour: Enter inserts a newline inside the
/// block (instead of splitting into a second block), except on an
/// empty trailing line, where it exits to a fresh paragraph after
/// the block; ArrowDown on the block's last line likewise exits
/// into the following line (creating a paragraph after the block
/// when it is the document's last node).
export function codeBlockKeymap(): Plugin {
	return keymap({
		Enter: (state, dispatch) => {
			const sel = state.selection;
			if (!sel.empty || sel.$from.parent.type.name !== "code_block") return false;
			if (!dispatch) return true;
			const parent = sel.$from.parent;
			const before = parent.textContent.slice(0, sel.$from.parentOffset);
			const after = parent.textContent.slice(sel.$from.parentOffset);
			const lineEmpty =
				(sel.$from.parentOffset === 0 || before.endsWith("\n")) &&
				(after === "" || after.startsWith("\n"));
			if (lineEmpty && !after.includes("\n")) {
				const schema = state.schema;
				const blockPos = sel.$from.before(sel.$from.depth);
				const blockAfter = sel.$from.after(sel.$from.depth);
				const tr = state.tr;
				let selPos: number;
				if (parent.content.size === 0) {
					tr.replaceWith(blockPos, blockAfter, schema.nodes.paragraph.create());
					selPos = blockPos + 1;
				} else {
					tr.delete(sel.from - 1, sel.from);
					selPos = blockAfter - 1;
					tr.insert(selPos, schema.nodes.paragraph.create());
					selPos += 1;
				}
				tr.setSelection(TextSelection.create(tr.doc, selPos));
				dispatch(tr.scrollIntoView());
				return true;
			}
			dispatch(state.tr.insertText("\n", sel.from));
			return true;
		},
		ArrowDown: (state, dispatch) => {
			const sel = state.selection;
			if (!sel.empty || sel.$from.parent.type.name !== "code_block") return false;
			const parent = sel.$from.parent;
			const after = parent.textContent.slice(sel.$from.parentOffset);
			if (after.includes("\n")) return false; // still lines below: default motion
			if (!dispatch) return true;
			const afterPos = sel.$from.after(sel.$from.depth);
			if (afterPos < state.doc.content.size) {
				const next = Selection.findFrom(state.doc.resolve(Math.min(afterPos + 1, state.doc.content.size)), 1);
				if (next) dispatch(state.tr.setSelection(next).scrollIntoView());
			} else {
				const para = state.schema.nodes.paragraph.create();
				const tr = state.tr.insert(afterPos, para);
				const selPos = Math.min(afterPos + 1, tr.doc.content.size);
				dispatch(
					tr
						.setSelection(TextSelection.create(tr.doc, selPos))
						.scrollIntoView(),
				);
			}
			return true;
		},
	});
}

/// Clicking a task checkbox toggles its `checked` attr (without
/// moving the selection into the item).
export function taskCheckboxPlugin(): Plugin {
	return new Plugin({
		props: {
			handleDOMEvents: {
				mousedown(view: EditorView, event: MouseEvent) {
					const target = event.target as HTMLElement | null;
					if (!target?.classList?.contains("task-checkbox")) return false;
					event.preventDefault();
					const pos = view.posAtDOM(target, 0);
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
							return true;
						}
					}
					return false;
				},
			},
		},
	});
}

/// Enter on a selected math atom opens its editor (the node view
/// listens for this event on its DOM). Without it, Enter on the
/// selected atom would split the paragraph — the one key that must
/// never surprise. Registered before the Enter keymap chain.
export function mathOpenPlugin(): Plugin {
	return new Plugin({
		props: {
			handleKeyDown(view: EditorView, event: KeyboardEvent) {
				if (event.key !== "Enter" || !view.editable) return false;
				const sel = view.state.selection;
				if (!(sel instanceof NodeSelection)) return false;
				if (sel.node.type.name !== "math_inline") return false;
				const dom = view.nodeDOM(sel.from);
				if (!(dom instanceof HTMLElement)) return false;
				dom.dispatchEvent(new CustomEvent("math:open"));
				return true;
			},
		},
	});
}

function inlineText(node: PMNode): string {
	let out = "";
	node.descendants((child) => {
		if (child.type.name === "math_inline") {
			// Table cells serialize through this helper: keep the math
			// (as $…$) instead of dropping the atom silently.
			out += `$${String(child.attrs.latex ?? "")}$`;
			return false;
		}
		if (child.isText) {
			let t = (child.text ?? "").replace(/\|/g, "\\|");
			const markNames = new Set(child.marks.map((m) => m.type.name));
			if (markNames.has("code")) {
				out += `\`${t}\``;
			} else {
				if (markNames.has("strong")) t = `**${t}**`;
				if (markNames.has("em")) t = `*${t}*`;
				if (markNames.has("strike")) t = `~~${t}~~`;
				const hl = child.marks.find((m) => m.type.name === "highlight");
				if (hl) t = `<span class="hc-highlight-${String(hl.attrs.color)}">${t}</span>`;
				const tc = child.marks.find((m) => m.type.name === "textColor");
				if (tc) t = `<span class="hc-color-${String(tc.attrs.color)}">${t}</span>`;
				const link = child.marks.find((m) => m.type.name === "link");
				if (link) t = `[${t}](${String(link.attrs.href ?? "")})`;
				out += t;
			}
		} else if (child.type.name === "hard_break") {
			out += " ";
		} else if (child.type.name === "image") {
			out += String(child.attrs.alt ?? "");
		}
		return true;
	});
	return out.trim();
}

function cellText(cell: PMNode): string {
	const parts: string[] = [];
	cell.forEach((child) => {
		// Inline content lives in paragraph-ish children; join blocks with spaces.
		const text = inlineText(child);
		if (text) parts.push(text);
	});
	return parts.join(" ");
}

// --- Rich table-cell persistence -------------------------------------
// GFM cells are a single inline line: block structure (lists, tasks,
// quotes, headings, code, rules, multiple paragraphs) cannot round-trip
// through plain `| … |` text. Cells with such content are stored in a
// `hippocodex:cells=` comment (parallel to `hippocodex:cols=`) as
// JSON-encoded ProseMirror JSON per cell; the visible GFM row keeps a
// plain-text fallback so the note stays readable in any Markdown tool.

type CellAlign = { v?: "top" | "middle" | "bottom"; h?: "start" | "center" | "end" };

function verticalAlignOf(cell: PMNode): string {
	const v = String(cell.attrs.verticalAlign ?? "middle");
	return v === "top" || v === "bottom" ? v : "middle";
}

function horizontalAlignOf(cell: PMNode): string {
	const v = String(cell.attrs.horizontalAlign ?? "start");
	return v === "center" || v === "end" ? v : "start";
}

function cellNeedsRichFallback(cell: PMNode): boolean {
	let needs = false;
	cell.forEach((child) => {
		if (child.type.name !== "paragraph") needs = true;
	});
	return needs;
}

function encodeCellPayload(cell: PMNode): unknown {
	return {
		v: verticalAlignOf(cell),
		h: horizontalAlignOf(cell),
		content: cell.content.toJSON(),
	};
}

function encodeCellsPayload(rows: PMNode[]): unknown[] | null {
	const payload: unknown[] = [];
	let any = false;
	for (const row of rows) {
		const rowPayload: unknown[] = [];
		row.forEach((cell) => {
			const align: CellAlign = {};
			const v = verticalAlignOf(cell);
			const h = horizontalAlignOf(cell);
			if (v !== "middle") align.v = v as CellAlign["v"];
			if (h !== "start") align.h = h as CellAlign["h"];
			if (cellNeedsRichFallback(cell)) {
				any = true;
				rowPayload.push(encodeCellPayload(cell));
			} else if (Object.keys(align).length > 0) {
				any = true;
				rowPayload.push({ ...align, content: null });
			} else {
				rowPayload.push(null);
			}
		});
		payload.push(rowPayload);
	}
	return any ? payload : null;
}

function renderTable(state: MarkdownSerializerState, node: PMNode) {
	const rows: PMNode[] = [];
	node.forEach((child) => rows.push(child));
	if (rows.length === 0) return;
	const headerIndex = rows.findIndex((row) =>
		row.content.content.some((cell) => cell.type.name === "table_header"),
	);
	const headerIdx = headerIndex >= 0 ? headerIndex : 0;
	// Column widths live only in cell `colwidth` attrs, which GFM
	// cannot express — a drag-resize would vanish on save/reopen.
	// Persist non-uniform widths in an HTML comment directly above
	// the table (``); parseMarkdown restores them onto the cells.
	const widths: number[] = [];
	rows[headerIdx].forEach((cell) => {
		const span = Number(cell.attrs.colspan ?? 1) || 1;
		for (let j = 0; j < span; j++) {
			const w = cell.attrs.colwidth?.[j];
			widths.push(typeof w === "number" && w > 0 ? Math.round(w) : 0);
		}
	});
	// A drag sets colwidth only on the dragged column; untouched
	// columns stay null (= 0 = auto). Persist any non-uniform set —
	// partial widths included — or the resize would vanish on save.
	// Uniform sets (all auto, or all equal) need no comment.
	const persistWidths =
		widths.length > 1 && widths.some((w) => w > 0) && Math.max(...widths) !== Math.min(...widths)
			? widths
			: null;
	// Rich cells + non-default alignment (see encodeCellsPayload).
	// The payload is written in the table's emitted (header-first)
	// row order so the parser can zip it straight onto parsed rows.
	const ordered = [rows[headerIdx], ...rows.filter((_, i) => i !== headerIdx)];
	const cellsPayload = encodeCellsPayload(ordered);
	const renderRow = (row: PMNode) => {
		const cells: string[] = [];
		row.forEach((cell) => cells.push(cellText(cell)));
		return `| ${cells.join(" | ")} |`;
	};
	state.ensureNewLine();
	if (persistWidths) state.write(`<!-- hippocodex:cols=${persistWidths.join(",")} -->\n`);
	if (cellsPayload) {
		const encoded = JSON.stringify(cellsPayload).replaceAll("--", "- -");
		state.write(`<!-- hippocodex:cells=${encoded} -->\n`);
	}
	ordered.forEach((row, i) => {
		if (i > 0) state.write("\n");
		state.write(renderRow(row));
		if (i === 0) {
			let cols = 0;
			row.forEach(() => {
				cols += 1;
			});
			state.write(`\n| ${Array.from({ length: cols }, () => "---").join(" | ")} |`);
		}
	});
	// Blank line after the table, ALWAYS: GFM tables are greedy — a
	// following paragraph written tight against the last row (the
	// serializer's default) is re-parsed as an extra table row on
	// reopen, swallowing the unstyled line after the table into it.
	state.write("\n\n");
	state.ensureNewLine();
}

function escapeAttribute(value: string): string {
	return value.replace(/"/g, "&quot;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function spanMark(prefix: string, attribute: string) {
	return {
		open(_state: unknown, mark: { attrs: Record<string, unknown> }) {
			const value = mark.attrs[attribute];
			return typeof value === "string"
				? `<span class="${escapeAttribute(`${prefix}${value}`)}">`
				: "";
		},
		close(_state: unknown, mark: { attrs: Record<string, unknown> }) {
			return typeof mark.attrs[attribute] === "string" ? "</span>" : "";
		},
		mixable: true,
		expelEnclosingWhitespace: true,
	};
}

const serializer = new MarkdownSerializer(
	{
		...defaultMarkdownSerializer.nodes,
		code_block: (state, node) => {
			state.write("```" + String(node.attrs.language ?? "") + "\n");
			state.text(node.textContent, false);
			state.ensureNewLine();
			state.write("```");
			state.ensureNewLine();
		},
		table: renderTable,
		task_list: (state, node) => {
			state.renderList(node, "      ", (i) =>
				node.child(i).attrs.checked ? "- [x] " : "- [ ] ",
			);
		},
		task_item: (state, node) => state.renderContent(node),
		table_row: (state, node) => state.renderContent(node),
		table_cell: (state, node) => state.renderContent(node),
		table_header: (state, node) => state.renderContent(node),
		math_inline: (state, node) => {
			const latex = String(node.attrs.latex ?? "")
				.replace(/\s*\r?\n\s*/g, " ")
				.replace(/\$/g, "\\$");
			state.write("$" + latex + "$");
		},
		image: (state, node) => {
			const src = String(node.attrs.src ?? "");
			const alt = String(node.attrs.alt ?? "");
			const title = node.attrs.title ? String(node.attrs.title) : null;
			const align = String(node.attrs.align ?? "center");
			const widthPct =
				typeof node.attrs.widthPct === "number" ? (node.attrs.widthPct as number) : null;
			if ((widthPct === null || widthPct === 100) && align === "center") {
				state.write(
					`![${alt.replace(/]/g, "\\]")}](${src}${title ? ` "${escapeAttribute(title)}"` : ""})`,
				);
				return;
			}
			const styleParts: string[] = [];
			if (widthPct !== null && widthPct !== 100) styleParts.push(`width:${widthPct}%`);
			if (align === "left") styleParts.push("float:left;margin:0 12px 8px 0");
			else if (align === "right") styleParts.push("float:right;margin:0 0 8px 12px");
			else styleParts.push("display:block;margin:0 auto");
			state.write(
				`<img src="${escapeAttribute(src)}" alt="${escapeAttribute(alt)}" style="${escapeAttribute(styleParts.join(";"))}">`,
			);
		},
	},
	{
		...defaultMarkdownSerializer.marks,
		strike: { open: "~~", close: "~~", expelEnclosingWhitespace: true },
		underline: { open: "<u>", close: "</u>", mixable: true, expelEnclosingWhitespace: true },
		textColor: spanMark("hc-color-", "color"),
		highlight: spanMark("hc-highlight-", "color"),
	},
);

export function serializeMarkdown(doc: PMNode): string {
	return serializer.serialize(doc, { tightLists: true }).trim();
}
