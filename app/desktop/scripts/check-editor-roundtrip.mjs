// Headless Markdown <-> ProseMirror round-trip checks for lib/editor.ts.
// Run: node scripts/check-editor-roundtrip.mjs   (from app/desktop)
import { EditorState, TextSelection } from "prosemirror-state";
import { chainCommands, splitBlock } from "prosemirror-commands";
import { splitListItem } from "prosemirror-schema-list";
import {
	parseMarkdown,
	serializeMarkdown,
	editorSchema,
	exitEmptyStyledLine,
	splitTaskItem,
	codeBlockKeymap,
} from "../src/lib/editor.ts";

let failures = 0;
function check(name, input, mustContain, mustNotContain = []) {
	const doc = parseMarkdown(input);
	const out = serializeMarkdown(doc);
	const ok =
		mustContain.every((s) => out.includes(s)) &&
		mustNotContain.every((s) => !out.includes(s));
	console.log(`${ok ? "PASS" : "FAIL"} ${name}\n--- output ---\n${out}\n--------------`);
	if (!ok) failures += 1;
}

check(
	"headings/marks/lists",
	"# Title\n\nSome **bold** and *italic* and ~~strike~~ and `code` text with a [link](https://example.com).\n\n- one\n- two\n\n1. first\n2. second\n\n> quoted\n\n```js\nconst x = 1;\n```\n\n---\n",
	["# Title", "**bold**", "*italic*", "~~strike~~", "`code`", "[link](https://example.com)", "* one", "1. first", "> quoted", "```js", "---"],
);

check(
	"blockquote multi-paragraph",
	"> line one\n>\n> line two\n",
	["> line one", ">", "> line two"],
);

check(
	"nested blockquote",
	"> outer\n>\n> > inner\n",
	["> outer", "> > inner"],
);

check(
	"gfm table",
	"| Name | Value |\n| --- | --- |\n| alpha | 1 |\n| beta | 2 |\n",
	["| Name | Value |", "| --- | --- |", "| alpha | 1 |", "| beta | 2 |"],
);

check(
	"table colwidths persist",
	"<!-- hippocodex:cols=120,240,180 -->\n| Name | Value | Extra |\n| --- | --- | --- |\n| alpha | 1 | x |\n| beta | 2 | y |\n",
	["<!-- hippocodex:cols=120,240,180 -->", "| Name | Value | Extra |", "| alpha | 1 | x |"],
);

check(
	"table colwidths partial (one dragged column)",
	"<!-- hippocodex:cols=300,0,0 -->\n| Name | Value | Extra |\n| --- | --- | --- |\n| alpha | 1 | x |\n",
	["<!-- hippocodex:cols=300,0,0 -->", "| Name | Value | Extra |"],
);

check(
	"rich table cells persist (lists/tasks)",
	'<!-- hippocodex:cells=[[null,null],[{"v":"middle","h":"start","content":[{"type":"bullet_list","content":[{"type":"list_item","content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]}]},{"type":"list_item","content":[{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}]}]},{"v":"middle","h":"start","content":[{"type":"task_list","content":[{"type":"task_item","attrs":{"checked":false},"content":[{"type":"paragraph","content":[{"type":"text","text":"task one"}]}]},{"type":"task_item","attrs":{"checked":true},"content":[{"type":"paragraph","content":[{"type":"text","text":"task two"}]}]}]}]}]] -->\n| H1 | H2 |\n| --- | --- |\n| a b | task one task two |\n',
	["hippocodex:cells=", "| H1 | H2 |", "| ab |", "task onetask two"],
);

check(
	"paragraph after table stays outside it",
	"| A | B |\n| --- | --- |\n| 1 | 2 |\n\nAfter the table.\n",
	["| 1 | 2 |", "After the table."],
	["| After the table."],
);

check(
	"task list",
	"- [ ] first task\n- [x] done task\n\n- plain item\n",
	["- [ ] first task", "- [x] done task", "* plain item"],
);

check(
	"color and highlight spans",
	'A <span class="hc-color-red">red</span> and <span class="hc-highlight-yellow">highlighted</span> words.\n',
	['<span class="hc-color-red">red</span>', '<span class="hc-highlight-yellow">highlighted</span>'],
);

check(
	"underline html",
	"A <u>underlined</u> word.\n",
	["<u>underlined</u>"],
);

check(
	"inline math",
	"Energy is $E = mc^2$ indeed.\n",
	["Energy is $E = mc^2$ indeed."],
);

// Inline-only math: legacy $$…$$ display blocks migrate to the
// single inline node (own paragraph) and re-save as $…$.
check(
	"legacy display math block migrates inline",
	"$$\n\\frac{a}{b} + x^2\n$$\n",
	["$\\frac{a}{b} + x^2$"],
	["$$"],
);

check(
	"legacy $$…$$ mid-text migrates inline",
	"Before $$x^2 + y^2$$ after.\n",
	["Before $x^2 + y^2$ after."],
	["$$"],
);

check(
	"currency dollars stay literal",
	"It costs $5 and $10 in total.\n",
	["It costs $5 and $10 in total."],
);

check(
	"math in table cell round-trips",
	"| Expr | Value |\n| --- | --- |\n| $x^2$ | 4 |\n",
	["| Expr | Value |", "$x^2$", "| 4 |"],
);

check(
	"aligned sized image html",
	'<img src="hippo-attach://localhost/abc123" alt="pic" style="width:50%;float:left;margin:0 12px 8px 0">\n',
	['<img src="hippo-attach://localhost/abc123" alt="pic" style="width:50%;float:left;margin:0 12px 8px 0">'],
);

check("empty", "", []);

check("plain paragraphs", "First para.\n\nSecond para.\n", ["First para.", "Second para."]);

// --- Enter behaviour (mirrors the NotesView Enter chain) ---
const enter = chainCommands(
	exitEmptyStyledLine,
	splitTaskItem,
	splitListItem(editorSchema.nodes.list_item),
	splitBlock,
);

function cursorAfter(doc, needle) {
	let found = null;
	doc.nodesBetween(0, doc.content.size, (node, pos) => {
		if (found != null || !node.isText) return;
		const idx = node.text.indexOf(needle);
		if (idx >= 0) found = pos + idx + needle.length;
	});
	if (found == null) throw new Error(`needle not found: ${needle}`);
	return found;
}

function cursorInEmpty(doc, typeName) {
	let found = null;
	doc.nodesBetween(0, doc.content.size, (node, pos) => {
		if (found == null && node.type.name === typeName && node.content.size === 0) {
			found = pos + 1;
		}
	});
	if (found == null) throw new Error(`empty ${typeName} not found`);
	return found;
}

function checkEnter(name, md, pos, mustContain, mustNotContain = [], times = 1) {
	const doc = parseMarkdown(md);
	let state = EditorState.create({ doc, selection: TextSelection.create(doc, pos) });
	for (let i = 0; i < times; i++) {
		enter(state, (tr) => {
			state = state.apply(tr);
		});
	}
	const out = serializeMarkdown(state.doc);
	const ok =
		mustContain.every((s) => out.includes(s)) &&
		mustNotContain.every((s) => !out.includes(s));
	console.log(`${ok ? "PASS" : "FAIL"} ${name}\n--- output ---\n${out}\n--------------`);
	if (!ok) failures += 1;
}

// Task lists continue on Enter from an occupied item (new unchecked item)…
checkEnter("task occupied continues", "- [ ] first task\n", cursorAfter(parseMarkdown("- [ ] first task\n"), "first task"), ["- [ ] first task", "\n- [ ]"]);
checkEnter("checked task continues unchecked", "- [x] done task\n", cursorAfter(parseMarkdown("- [x] done task\n"), "done task"), ["- [x] done task", "\n- [ ]"]);
// …and Enter on an empty item unstyles/exits instead of continuing.
checkEnter("empty task item exits list", "- [ ] first task\n- [ ] \n", cursorInEmpty(parseMarkdown("- [ ] first task\n- [ ] \n"), "paragraph"), ["- [ ] first task"], ["- [ ] first task\n- [ ]"]);
checkEnter("empty bullet item exits list", "- one\n- \n", cursorInEmpty(parseMarkdown("- one\n- \n"), "paragraph"), ["* one"], ["* one\n*"]);
checkEnter("empty heading unstyles", "# \n\npara\n", cursorInEmpty(parseMarkdown("# \n\npara\n"), "heading"), ["para"], ["#"]);
checkEnter("empty blockquote line exits quote", "> quoted\n", cursorAfter(parseMarkdown("> quoted\n"), "quoted"), ["> quoted"], ["\n>"], 2);
// Empty styled line in the MIDDLE of a block unstyles in place: the
// block splits around a fresh plain paragraph at that position.
{
	// A middle empty quote line can't arise from parsing Markdown
	// (stock splitBlock quirks), so construct the doc directly:
	// quote [one, empty, two] with the caret in the empty line.
	const para = (t) => (t ? { type: "paragraph", content: [{ type: "text", text: t }] } : { type: "paragraph" });
	const doc = editorSchema.nodeFromJSON({
		type: "doc",
		content: [{ type: "blockquote", content: [para("one"), para(""), para("two")] }],
	});
	const emptyPos = cursorInEmpty(doc, "paragraph");
	let state = EditorState.create({ doc, selection: TextSelection.create(doc, emptyPos) });
	enter(state, (tr) => {
		state = state.apply(tr);
	});
	const out = serializeMarkdown(state.doc);
	const ok =
		out.includes("> one\n\n\n> two") &&
		state.selection.$from.depth === 1 &&
		state.selection.$from.parent.type.name === "paragraph";
	console.log(`${ok ? "PASS" : "FAIL"} empty middle blockquote line unstyles in place\n--- output ---\n${out}\n--------------`);
	if (!ok) failures += 1;
}
checkEnter(
	"empty middle list item unstyles in place",
	"- one\n- \n- three\n",
	cursorInEmpty(parseMarkdown("- one\n- \n- three\n"), "paragraph"),
	["* one\n\n\n* three"],
);
checkEnter(
	"empty middle task item unstyles in place",
	"- [ ] one\n- [ ] \n- [ ] three\n",
	cursorInEmpty(parseMarkdown("- [ ] one\n- [ ] \n- [ ] three\n"), "paragraph"),
	["- [ ] one\n\n\n- [ ] three"],
);
checkEnter("occupied heading continues as paragraph", "# Title\n", cursorAfter(parseMarkdown("# Title\n"), "Title"), ["# Title"]);

// Code block: Enter inside adds a newline; on the trailing empty line it exits.
{
	const md = "```\ncode\n```\n";
	const doc = parseMarkdown(md);
	let state = EditorState.create({ doc, selection: TextSelection.create(doc, cursorAfter(doc, "code")) });
	const plugin = codeBlockKeymap();
	const view = {
		get state() { return state; },
		dispatch: (tr) => { state = state.apply(tr); },
	};
	plugin.props.handleKeyDown.call(plugin, view, { key: "Enter" });
	plugin.props.handleKeyDown.call(plugin, view, { key: "Enter" });
	const out = serializeMarkdown(state.doc);
	const ok = out.includes("```\ncode\n```") && state.selection.$from.parent.type.name === "paragraph";
	console.log(`${ok ? "PASS" : "FAIL"} code trailing empty line exits\n--- output ---\n${out}\n--------------`);
	if (!ok) failures += 1;
}

if (failures > 0) {
	console.error(`${failures} round-trip check(s) failed`);
	process.exit(1);
}
console.log("all round-trip checks passed");
