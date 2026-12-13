import { Schema, type Attrs, type Node as PMNode, type NodeType } from "prosemirror-model";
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

const nodes = baseNodes.append(addListNodes(baseNodes, "paragraph block*", "block"))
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

export function parseMarkdown(markdown: string): PMNode {
	return parser.parse(markdown);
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
