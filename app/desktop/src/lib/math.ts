/**
 * Minimal LaTeX-subset renderer for note math (offline, no KaTeX):
 * fractions, roots, super/subscripts, large operators, common function
 * names, Greek/symbol commands, accents, font commands, simple
 * environments (matrices/cases/aligned), \text, spacing and delimiters.
 * Anything unsupported renders as a visibly-marked raw command instead
 * of throwing — notes must never break on odd input.
 *
 * There is only inline math: the single `math_inline` node is rendered
 * in text style (compact fractions, side scripts), so equations sit in
 * the text flow without inflating line height.
 */

const SYMBOLS: Record<string, string> = {
	alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ε", varepsilon: "ε",
	zeta: "ζ", eta: "η", theta: "θ", vartheta: "ϑ", iota: "ι", kappa: "κ",
	lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", pi: "π", rho: "ρ", sigma: "σ",
	varsigma: "ς", tau: "τ", upsilon: "υ", phi: "φ", varphi: "φ", chi: "χ",
	psi: "ψ", omega: "ω",
	Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π",
	Sigma: "Σ", Upsilon: "Υ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
	cdot: "·", times: "×", div: "÷", pm: "±", mp: "∓", le: "≤", leq: "≤",
	ge: "≥", geq: "≥", ne: "≠", neq: "≠", approx: "≈", equiv: "≡", cong: "≅",
	sim: "∼", simeq: "≃", propto: "∝", infty: "∞",
	to: "→", rightarrow: "→", leftarrow: "←", Rightarrow: "⇒", Leftarrow: "⇐",
	leftrightarrow: "↔", Leftrightarrow: "⇔", uparrow: "↑", downarrow: "↓",
	mapsto: "↦", in: "∈", notin: "∉", cup: "∪", cap: "∩",
	emptyset: "∅", varnothing: "∅", forall: "∀", exists: "∃", nexists: "∄",
	nabla: "∇", partial: "∂", angle: "∠", degree: "°", prime: "′",
	ell: "ℓ", hbar: "ℏ", triangle: "△", square: "□", diamond: "◇",
	setminus: "∖", subset: "⊂", subseteq: "⊆", supset: "⊃", supseteq: "⊇",
	nsubset: "⊄", perp: "⊥", parallel: "∥", mid: "∣", nmid: "∤",
	land: "∧", lor: "∨", neg: "¬", top: "⊤", bot: "⊥",
	cdots: "⋯", ldots: "…", dots: "…", oplus: "⊕", otimes: "⊗",
	aleph: "ℵ", Re: "ℜ", Im: "ℑ", wp: "℘",
};

/** Large operators: rendered bigger, scripts sit to the side (inline). */
const OPERATORS: Record<string, string> = {
	sum: "∑",
	prod: "∏",
	int: "∫",
	oint: "∮",
	bigcup: "⋃",
	bigcap: "⋂",
	bigvee: "⋁",
	bigwedge: "⋀",
};

/** Upright function names — one atom, never letter-by-letter italics. */
const FUNCTIONS = new Set([
	"sin", "cos", "tan", "csc", "sec", "cot", "sinh", "cosh", "tanh",
	"arcsin", "arccos", "arctan", "log", "ln", "lg", "exp", "min", "max",
	"sup", "inf", "lim", "det", "gcd", "arg", "ker", "dim", "hom", "tr",
]);

/** Accent commands -> the mark drawn above the argument (CSS ::before). */
const ACCENTS: Record<string, string> = {
	hat: "^",
	widehat: "^",
	tilde: "~",
	widetilde: "~",
	bar: "¯",
	vec: "→",
	dot: "˙",
	ddot: "¨",
	acute: "´",
	grave: "`",
	breve: "˘",
	check: "ˇ",
	mathring: "°",
};

const ENV_DELIMS: Record<string, [string, string]> = {
	pmatrix: ["(", ")"],
	bmatrix: ["[", "]"],
	Bmatrix: ["{", "}"],
	vmatrix: ["|", "|"],
	Vmatrix: ["‖", "‖"],
	cases: ["{", ""],
};

const DOUBLE_STRUCK: Record<string, string> = {
	C: "ℂ", H: "ℍ", N: "ℕ", P: "ℙ", Q: "ℚ", R: "ℝ", Z: "ℤ",
};

const CAL_GRAPHIC: Record<string, string> = {
	A: "𝒜", B: "ℬ", C: "𝒞", E: "ℰ", F: "ℱ", G: "𝒢", H: "ℋ", I: "ℐ",
	J: "𝒥", K: "𝒦", L: "ℒ", M: "ℳ", N: "𝒩", O: "𝒪", P: "𝒫", Q: "𝒬",
	R: "ℛ", S: "𝒮", T: "𝒯", U: "𝒰", V: "𝒱", W: "𝒲", Z: "𝒵",
};

/** Structural commands that never counts as "unsupported". */
const KNOWN_COMMANDS = new Set([
	...Object.keys(SYMBOLS),
	...Object.keys(OPERATORS),
	...Object.keys(ACCENTS),
	...FUNCTIONS,
	"frac", "dfrac", "tfrac", "cfrac", "binom", "sqrt", "begin", "end",
	"text", "textit", "textbf", "mathrm", "mathbf", "mathit", "mathsf",
	"mathtt", "mathbb", "mathcal", "boldsymbol", "operatorname",
	"left", "right", "quad", "qquad", "hspace", "vspace",
	"overline", "underline", "overbrace", "underbrace",
	"displaystyle", "textstyle", "limits", "nolimits", "newline",
]);

function escapeHtml(s: string): string {
	return s
		.replace(/&/g, "&amp;")
		.replace(/</g, "&lt;")
		.replace(/>/g, "&gt;");
}

/** Collapse line breaks in edited LaTeX to single spaces: the stored
 *  `$…$` form is one line, and newlines are insignificant in LaTeX. */
export function normalizeMathLatex(value: string): string {
	return value.replace(/\s*\r?\n\s*/g, " ").trim();
}

/** Commands in `latex` the renderer does not support (shown as a hint
 *  in the math editor instead of failing silently). */
export function unknownCommands(latex: string): string[] {
	const out: string[] = [];
	for (const m of latex.matchAll(/\\([a-zA-Z]+)/g)) {
		if (!KNOWN_COMMANDS.has(m[1]) && !out.includes(m[1])) out.push(m[1]);
	}
	return out;
}

export interface MathSnippet {
	label: string;
	insert: string;
	title: string;
	/** First occurrence of this text after insertion becomes the selection. */
	placeholder?: string;
}

/** One-click inserts for the math editors (creation popup + in-place
 *  editor), so common structures need no LaTeX recall. */
export const MATH_SNIPPETS: MathSnippet[] = [
	{ label: "a⁄b", insert: "\\frac{a}{b}", title: "Fraction", placeholder: "a" },
	{ label: "√x", insert: "\\sqrt{x}", title: "Square root", placeholder: "x" },
	{ label: "x²", insert: "x^{2}", title: "Superscript", placeholder: "2" },
	{ label: "x₂", insert: "x_{2}", title: "Subscript", placeholder: "2" },
	{ label: "∑", insert: "\\sum_{i=1}^{n}", title: "Sum", placeholder: "i=1" },
	{ label: "∫", insert: "\\int_{a}^{b}", title: "Integral", placeholder: "a" },
	{ label: "lim", insert: "\\lim_{x \\to 0}", title: "Limit", placeholder: "x \\to 0" },
	{ label: "sin", insert: "\\sin x", title: "Sine", placeholder: "x" },
	{ label: "cos", insert: "\\cos x", title: "Cosine", placeholder: "x" },
	{ label: "tan", insert: "\\tan x", title: "Tangent", placeholder: "x" },
	{ label: "∞", insert: "\\infty", title: "Infinity" },
	{ label: "≤", insert: "\\le", title: "Less than or equal" },
	{ label: "≥", insert: "\\ge", title: "Greater than or equal" },
	{ label: "→", insert: "\\to", title: "Arrow" },
	{ label: "⟨⟩", insert: "\\langle x \\rangle", title: "Angle brackets", placeholder: "x" },
	{ label: "vec", insert: "\\vec{v}", title: "Vector", placeholder: "v" },
	{ label: "(ₙₖ)", insert: "\\binom{n}{k}", title: "Binomial", placeholder: "n" },
	{
		label: "▦",
		insert: "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}",
		title: "Matrix",
		placeholder: "a",
	},
];

/** Insert a snippet into `text` at [start,end); returns the new text
 *  and the selection to restore (the snippet's placeholder if any). */
export function insertMathSnippet(
	text: string,
	start: number,
	end: number,
	snippet: MathSnippet,
): { value: string; selStart: number; selEnd: number } {
	const value = text.slice(0, start) + snippet.insert + text.slice(end);
	const at = snippet.placeholder
		? value.indexOf(snippet.placeholder, start)
		: -1;
	if (at >= 0) {
		return { value, selStart: at, selEnd: at + snippet.placeholder!.length };
	}
	const caret = start + snippet.insert.length;
	return { value, selStart: caret, selEnd: caret };
}

interface Atom {
	html: string;
	sup?: string;
	sub?: string;
}

class Parser {
	pos = 0;
	constructor(private src: string) {}

	eof(): boolean {
		return this.pos >= this.src.length;
	}

	peek(): string {
		return this.src[this.pos] ?? "";
	}

	skipSpaces(): void {
		while (!this.eof() && /\s/.test(this.peek())) this.pos++;
	}

	/** Parse a sequence until `}` (when inGroup) or end of input. */
	parseSequence(inGroup: boolean): Atom[] {
		const atoms: Atom[] = [];
		while (!this.eof()) {
			const ch = this.peek();
			if (ch === "}") {
				if (inGroup) break;
				this.pos++; // stray brace: skip
				continue;
			}
			if (/\s/.test(ch)) {
				this.pos++;
				atoms.push({ html: " " });
				continue;
			}
			if (ch === "^" || ch === "_") {
				this.pos++;
				const script = this.parseScriptOperand();
				const base = atoms[atoms.length - 1];
				if (base && base.html.trim() !== "") {
					if (ch === "^") base.sup = script;
					else base.sub = script;
				} else {
					// Script with no base: keep the marker visible.
					atoms.push({ html: `<span class="math-unknown">${ch}</span>` });
				}
				continue;
			}
			atoms.push(this.parseAtom());
		}
		return atoms;
	}

	/** One script operand: a braced group or a single atom. */
	parseScriptOperand(): string {
		this.skipSpaces();
		if (this.peek() === "{") {
			this.pos++;
			return renderAtoms(this.parseSequence(true));
		}
		const atom = this.parseAtom();
		return renderAtom(atom);
	}

	/** A braced group, or a single atom, as rendered HTML (frac args). */
	parseGroupOrAtom(): string {
		this.skipSpaces();
		if (this.peek() === "{") {
			this.pos++;
			const inner = renderAtoms(this.parseSequence(true));
			if (this.peek() === "}") this.pos++;
			return inner;
		}
		return renderAtom(this.parseAtom());
	}

	/** Raw braced-group text (no math parsing), or "" when absent. */
	parseRawGroup(): string {
		this.skipSpaces();
		if (this.peek() !== "{") return "";
		this.pos++;
		const from = this.pos;
		let depth = 1;
		while (!this.eof() && depth > 0) {
			const c = this.peek();
			if (c === "{") depth++;
			else if (c === "}") {
				depth--;
				if (depth === 0) break;
			}
			this.pos++;
		}
		const raw = this.src.slice(from, this.pos);
		if (this.peek() === "}") this.pos++;
		return raw;
	}

	/** Braced group parsed as math (font commands), or "" when absent. */
	parseMathGroup(): string {
		this.skipSpaces();
		if (this.peek() !== "{") return "";
		this.pos++;
		const inner = renderAtoms(this.parseSequence(true));
		if (this.peek() === "}") this.pos++;
		return inner;
	}

	/** Render a detached source fragment (sqrt index, env cells). */
	renderFragment(src: string): string {
		return renderAtoms(new Parser(src).parseSequence(false));
	}

	parseAtom(): Atom {
		this.skipSpaces();
		const ch = this.peek();
		if (ch === "{") {
			this.pos++;
			const inner = renderAtoms(this.parseSequence(true));
			if (this.peek() === "}") this.pos++;
			return { html: inner };
		}
		if (ch === "\\") {
			return this.parseCommand();
		}
		this.pos++;
		if (ch === "~") return { html: '<span class="math-sp1"></span>' };
		if (ch === "'") return { html: "′" };
		const safe = escapeHtml(ch);
		// Letters render italic (math convention); digits/operators upright.
		if (/[a-zA-Z]/.test(ch)) return { html: `<i class="mi">${safe}</i>` };
		return { html: safe };
	}

	/** The delimiter after \left / \right: a char or a command like \{. */
	parseDelimiter(): string {
		this.skipSpaces();
		if (this.peek() !== "\\") {
			const d = this.peek();
			if (d) this.pos++;
			return d === "." ? "" : d;
		}
		this.pos++; // backslash
		const start = this.pos;
		while (!this.eof() && /[a-zA-Z]/.test(this.peek())) this.pos++;
		const named: Record<string, string> = {
			langle: "⟨", rangle: "⟩", lfloor: "⌊", rfloor: "⌋",
			lceil: "⌈", rceil: "⌉", uparrow: "↑", downarrow: "↓",
			Uparrow: "⇑", Downarrow: "⇓",
		};
		if (this.pos > start) {
			const name = this.src.slice(start, this.pos);
			return name === "." ? "" : (named[name] ?? "");
		}
		const c = this.peek();
		this.pos++;
		if (c === "|") return "‖";
		return c === "." ? "" : c;
	}

	parseEnvironment(name: string): Atom {
		// \begin{array}{cc} carries a column-spec group to skip.
		if (name === "array") this.parseRawGroup();
		const endTag = `\\end{${name}}`;
		const end = this.src.indexOf(endTag, this.pos);
		if (end < 0) {
			return { html: `<span class="math-unknown">\\begin{${escapeHtml(name)}}</span>` };
		}
		const body = this.src.slice(this.pos, end);
		this.pos = end + endTag.length;
		const rows = body
			.split(/\\\\/)
			.map((row) =>
				row
					.split(/(?<!\\)&/)
					.map((cell) => this.renderFragment(cell.trim()))
					.filter((cell, i, all) => cell !== "" || all.length === 1),
			)
			.filter((cells) => cells.length > 0 && cells.some((c) => c !== ""));
		if (rows.length === 0) return { html: "" };
		const inner =
			`<span class="math-env math-env-${escapeHtml(name)}">` +
			rows
				.map(
					(cells) =>
						`<span class="math-env-row">${cells
							.map((c) => `<span class="math-env-cell">${c}</span>`)
							.join("")}</span>`,
				)
				.join("") +
			"</span>";
		const delims = ENV_DELIMS[name];
		if (!delims) return { html: inner };
		const [open, close] = delims;
		return {
			html:
				(open ? `<span class="math-delim">${escapeHtml(open)}</span>` : "") +
				inner +
				(close ? `<span class="math-delim">${escapeHtml(close)}</span>` : ""),
		};
	}

	parseCommand(): Atom {
		this.pos++; // consume backslash
		const start = this.pos;
		while (!this.eof() && /[a-zA-Z]/.test(this.peek())) this.pos++;
		const name = this.src.slice(start, this.pos);
		if (name === "") {
			// Single-char command: \, \; \  \/ \{ \} \\ etc.
			const c = this.peek();
			this.pos++;
			switch (c) {
				case ",":
					return { html: '<span class="math-sp1"></span>' };
				case ";":
				case ":":
					return { html: '<span class="math-sp2"></span>' };
				case " ":
					return { html: '<span class="math-sp1"></span>' };
				case "!":
					return { html: "" };
				case "{":
					return { html: "{" };
				case "}":
					return { html: "}" };
				case "/":
					return { html: "/" };
				case "%":
					return { html: "%" };
				case "$":
					return { html: "$" };
				case "&":
					return { html: "&amp;" };
				case "#":
					return { html: "#" };
				case "_":
					return { html: "_" };
				case "|":
					return { html: "‖" };
				case "\\":
					return { html: "<br>" };
				default:
					return { html: `<span class="math-unknown">\\${escapeHtml(c)}</span>` };
			}
		}
		if (name === "frac" || name === "dfrac" || name === "tfrac" || name === "cfrac") {
			const num = this.parseGroupOrAtom();
			const den = this.parseGroupOrAtom();
			return {
				html: `<span class="math-frac"><span class="math-frac-num">${num}</span><span class="math-frac-den">${den}</span></span>`,
			};
		}
		if (name === "binom") {
			const top = this.parseGroupOrAtom();
			const bottom = this.parseGroupOrAtom();
			return {
				html: `<span class="math-delim">(</span><span class="math-frac math-frac-noline"><span class="math-frac-num">${top}</span><span class="math-frac-den">${bottom}</span></span><span class="math-delim">)</span>`,
			};
		}
		if (name === "sqrt") {
			let index = "";
			this.skipSpaces();
			if (this.peek() === "[") {
				this.pos++;
				let depth = 0;
				let end = -1;
				for (let i = this.pos; i < this.src.length; i++) {
					if (this.src[i] === "[") depth++;
					else if (this.src[i] === "]") {
						if (depth === 0) { end = i; break; }
						depth--;
					}
				}
				if (end >= 0) {
					// The index is math too (\sqrt[3]{x} is the common case,
					// but \sqrt[\frac{1}{2}]{x} must render, not print raw).
					index = this.renderFragment(this.src.slice(this.pos, end));
					this.pos = end + 1;
				}
			}
			const body = this.parseGroupOrAtom();
			const sup = index ? `<sup class="math-sqrt-idx">${index}</sup>` : "";
			return {
				html: `<span class="math-sqrt">${sup}<span class="math-sqrt-rad">√</span><span class="math-sqrt-body">${body}</span></span>`,
			};
		}
		if (name === "begin") {
			const env = this.parseRawGroup().trim();
			return env ? this.parseEnvironment(env) : { html: "" };
		}
		if (name === "text" || name === "textit" || name === "textbf") {
			// Raw group text (no math parsing inside).
			const raw = this.parseRawGroup();
			const cls = name === "textbf" ? "math-text math-text-bold" : "math-text";
			const italic = name === "textit" ? " math-text-italic" : "";
			return { html: `<span class="${cls}${italic}">${escapeHtml(raw)}</span>` };
		}
		if (name === "mathbb" || name === "mathcal") {
			const map = name === "mathbb" ? DOUBLE_STRUCK : CAL_GRAPHIC;
			const raw = this.parseRawGroup();
			const mapped = [...raw]
				.map((c) => (map[c] ? escapeHtml(map[c]) : escapeHtml(c)))
				.join("");
			return { html: `<span class="math-font-mapped">${mapped}</span>` };
		}
		if (
			name === "mathrm" || name === "mathbf" || name === "mathit" ||
			name === "mathsf" || name === "mathtt" || name === "boldsymbol" ||
			name === "operatorname"
		) {
			// Font applied to a parsed math group; CSS un-italics letters.
			const inner = this.parseMathGroup();
			const cls =
				name === "mathbf" || name === "boldsymbol"
					? "math-font-bold"
					: name === "mathit"
						? "math-font-italic"
						: name === "mathsf"
							? "math-font-sans"
							: name === "mathtt"
								? "math-font-mono"
								: "math-font-upright";
			return { html: `<span class="${cls}">${inner}</span>` };
		}
		if (name === "left" || name === "right") {
			const delim = this.parseDelimiter();
			return {
				html: delim ? `<span class="math-delim">${escapeHtml(delim)}</span>` : "",
			};
		}
		if (name === "overline" || name === "overbrace") {
			const inner = this.parseGroupOrAtom();
			return { html: `<span class="math-overline">${inner}</span>` };
		}
		if (name === "underline" || name === "underbrace") {
			const inner = this.parseGroupOrAtom();
			return { html: `<span class="math-underline">${inner}</span>` };
		}
		if (name in ACCENTS) {
			const inner = this.parseGroupOrAtom();
			return {
				html: `<span class="math-accent" data-accent="${escapeHtml(ACCENTS[name])}">${inner}</span>`,
			};
		}
		if (name === "quad") return { html: '<span class="math-sp3"></span>' };
		if (name === "qquad") return { html: '<span class="math-sp4"></span>' };
		if (name === "hspace") {
			const raw = this.parseRawGroup().trim();
			const em = Math.max(0, Math.min(4, Number.parseFloat(raw) || 0));
			return { html: em ? `<span class="math-sp" style="width:${em}em"></span>` : "" };
		}
		if (name === "vspace" || name === "displaystyle" || name === "textstyle" ||
			name === "limits" || name === "nolimits") {
			if (name === "vspace") this.parseRawGroup();
			// Inline-only math: display/text style and limit placement
			// have one rendering (text style), so these are inert.
			return { html: "" };
		}
		if (name === "newline") return { html: "<br>" };
		if (name in OPERATORS) {
			return { html: `<span class="math-op">${escapeHtml(OPERATORS[name])}</span>` };
		}
		if (FUNCTIONS.has(name)) {
			return { html: `<span class="math-func">${name}</span>` };
		}
		if (name in SYMBOLS) {
			const sym = SYMBOLS[name];
			const italic = /[a-zA-Z]/.test(sym) && sym.length === 1 && sym.charCodeAt(0) < 128;
			return { html: italic ? `<i class="mi">${sym}</i>` : escapeHtml(sym) };
		}
		return { html: `<span class="math-unknown">\\${escapeHtml(name)}</span>` };
	}
}

function renderAtom(atom: Atom): string {
	if (atom.sup && atom.sub) {
		// Both scripts share one column so they align beside the base
		// (the normal ∑_{i}^{n} / x_{i}^{2} inline layout).
		return `${atom.html}<span class="math-scripts"><sup>${atom.sup}</sup><sub>${atom.sub}</sub></span>`;
	}
	return (
		atom.html +
		(atom.sup ? `<sup>${atom.sup}</sup>` : "") +
		(atom.sub ? `<sub>${atom.sub}</sub>` : "")
	);
}

function renderAtoms(atoms: Atom[]): string {
	return atoms.map(renderAtom).join("");
}

/** Render a LaTeX subset expression to HTML. Never throws. */
export function renderMath(latex: string): string {
	try {
		const parser = new Parser(latex);
		return renderAtoms(parser.parseSequence(false));
	} catch {
		return escapeHtml(latex);
	}
}
