import {
	Schema,
	type Attrs,
	type Node as PMNode,
	type NodeSpec,
	type NodeType,
} from "prosemirror-model";
import { Plugin } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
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

const baseNodes = basicSchema.spec.nodes.update("code_block", {
	...basicSchema.spec.nodes.get("code_block")!,
	attrs: { language: { default: null } },
});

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
		toDOM: (node: PMNode) => [
			"li",
			{ class: "task-item", "data-checked": String(node.attrs.checked) },
			[
				"input",
				{
					type: "checkbox",
					class: "task-checkbox",
					...(node.attrs.checked ? { checked: "checked" } : {}),
				},
			],
			0,
		],
	},
};

const nodes = baseNodes
	.append(addListNodes(baseNodes, "paragraph block*", "block"))
	.append(taskNodes)
	.append(
		tableNodes({
			tableGroup: "block",
			cellContent: "block*",
			cellAttributes: {},
		}),
	);

const marks = basicSchema.spec.marks.addToEnd("strike", {
	parseDOM: [{ tag: "s" }, { tag: "del" }, { style: "text-decoration=line-through" }],
	toDOM: () => ["s"],
});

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

// html:false — raw HTML in Markdown is dropped on import into the rich
// editor (it stays available verbatim in Source mode; nothing is
// injected into the editor DOM from markup).
const tokenizer = new MarkdownIt("default", { html: false, linkify: true, typographer: false });
tokenizer.enable(["table", "strikethrough"]);

const parser = new MarkdownParser(editorSchema, tokenizer, tokens as never);

// markdown-it emits inline content directly inside th/td (no paragraph
// tokens), but table cells hold blocks: without a wrapper paragraph,
// createAndFill would drop the cell on close. Open/close one explicitly.
type ParseStateLike = {
	openNode: (type: NodeType, attrs: Attrs | null) => void;
	closeNode: () => PMNode | null;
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

export function parseMarkdown(markdown: string): PMNode {
	const doc = parser.parse(markdown);
	const json = convertTasks(doc.toJSON() as JsonNode)[0] as JsonNode;
	return editorSchema.nodeFromJSON(json);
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

function inlineText(node: PMNode): string {
	let out = "";
	node.descendants((child) => {
		if (child.isText) {
			let t = (child.text ?? "").replace(/\|/g, "\\|");
			const markNames = new Set(child.marks.map((m) => m.type.name));
			if (markNames.has("code")) {
				out += `\`${t}\``;
			} else {
				if (markNames.has("strong")) t = `**${t}**`;
				if (markNames.has("em")) t = `*${t}*`;
				if (markNames.has("strike")) t = `~~${t}~~`;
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

function renderTable(state: MarkdownSerializerState, node: PMNode) {
	const rows: PMNode[] = [];
	node.forEach((child) => rows.push(child));
	if (rows.length === 0) return;
	const headerIndex = rows.findIndex((row) =>
		row.content.content.some((cell) => cell.type.name === "table_header"),
	);
	const headerIdx = headerIndex >= 0 ? headerIndex : 0;
	const ordered = [rows[headerIdx], ...rows.filter((_, i) => i !== headerIdx)];
	const renderRow = (row: PMNode) => {
		const cells: string[] = [];
		row.forEach((cell) => cells.push(cellText(cell)));
		return `| ${cells.join(" | ")} |`;
	};
	state.ensureNewLine();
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
	state.ensureNewLine();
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
	},
	{
		...defaultMarkdownSerializer.marks,
		strike: { open: "~~", close: "~~", expelEnclosingWhitespace: true },
	},
);

export function serializeMarkdown(doc: PMNode): string {
	return serializer.serialize(doc, { tightLists: true }).trim();
}
