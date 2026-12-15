// Headless Markdown <-> ProseMirror round-trip checks for lib/editor.ts.
// Run: node scripts/check-editor-roundtrip.mjs   (from app/desktop)
import { parseMarkdown, serializeMarkdown } from "../src/lib/editor.ts";

let failures = 0;
function check(name, input, mustContain) {
	const doc = parseMarkdown(input);
	const out = serializeMarkdown(doc);
	const ok = mustContain.every((s) => out.includes(s));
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

check(
	"display math block",
	"$$\n\\frac{a}{b} + x^2\n$$\n",
	["$$", "\\frac{a}{b} + x^2"],
);

check(
	"aligned sized image html",
	'<img src="hippo-attach://localhost/abc123" alt="pic" style="width:50%;float:left;margin:0 12px 8px 0">\n',
	['<img src="hippo-attach://localhost/abc123" alt="pic" style="width:50%;float:left;margin:0 12px 8px 0">'],
);

check("empty", "", []);

check("plain paragraphs", "First para.\n\nSecond para.\n", ["First para.", "Second para."]);

if (failures > 0) {
	console.error(`${failures} round-trip check(s) failed`);
	process.exit(1);
}
console.log("all round-trip checks passed");
