/**
 * Minimal LaTeX-subset renderer for note math (offline, no KaTeX):
 * fractions, roots, super/subscripts, limits-style large operators,
 * Greek/symbol commands, \text, spacing and delimiters. Anything
 * unsupported renders as a visibly-marked raw command instead of
 * throwing — notes must never break on odd input.
 */

const SYMBOLS: Record<string, string> = {
	alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ε", zeta: "ζ",
	eta: "η", theta: "θ", iota: "ι", kappa: "κ", lambda: "λ", mu: "μ",
	nu: "ν", xi: "ξ", pi: "π", rho: "ρ", sigma: "σ", tau: "τ", upsilon: "υ",
	phi: "φ", chi: "χ", psi: "ψ", omega: "ω",
	Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π",
	Sigma: "Σ", Upsilon: "Υ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
	cdot: "·", times: "×", div: "÷", pm: "±", mp: "∓", le: "≤", geq: "≥",
	neq: "≠", approx: "≈", equiv: "≡", propto: "∝", infty: "∞",
	to: "→", rightarrow: "→", leftarrow: "←", Rightarrow: "⇒", Leftarrow: "⇐",
	leftrightarrow: "↔", in: "∈", notin: "∉", cup: "∪", cap: "∩",
	emptyset: "∅", forall: "∀", exists: "∃", nabla: "∇", partial: "∂",
	angle: "∠", degree: "°", prime: "′", ell: "ℓ", hbar: "ℏ",
	setminus: "∖", subset: "⊂", supset: "⊃", land: "∧", lor: "∨", neg: "¬",
};

const LIMIT_OPS: Record<string, string> = {
	sum: "∑",
	prod: "∏",
	int: "∫",
	lim: "lim",
};

function escapeHtml(s: string): string {
	return s
		.replace(/&/g, "&amp;")
		.replace(/</g, "&lt;")
		.replace(/>/g, "&gt;");
}

interface Atom {
	html: string;
	sup?: string;
	sub?: string;
	limits?: boolean;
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
					atoms.push({
						html: ch === "^" ? "<sup></sup>" : "<sub></sub>",
					});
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
		const safe = escapeHtml(ch);
		// Letters render italic (math convention); digits/operators upright.
		if (/[a-zA-Z]/.test(ch)) return { html: `<i class="mi">${safe}</i>` };
		return { html: safe };
	}

	parseCommand(): Atom {
		this.pos++; // consume backslash
		const start = this.pos;
		while (!this.eof() && /[a-zA-Z]/.test(this.peek())) this.pos++;
		const name = this.src.slice(start, this.pos);
		if (name === "") {
			// Single-char command: \, \; \  \/ \{ \} etc.
			const c = this.peek();
			this.pos++;
			switch (c) {
				case ",":
					return { html: '<span class="math-sp1"></span>' };
				case ";":
					return { html: '<span class="math-sp2"></span>' };
				case " ":
					return { html: '<span class="math-sp1"></span>' };
				case "{":
					return { html: "{" };
				case "}":
					return { html: "}" };
				case "/":
					return { html: "/" };
				case "%":
					return { html: "%" };
				default:
					return { html: `<span class="math-unknown">\\${escapeHtml(c)}</span>` };
			}
		}
		if (name === "frac" || name === "dfrac" || name === "tfrac") {
			const num = this.parseGroupOrAtom();
			const den = this.parseGroupOrAtom();
			return {
				html: `<span class="math-frac"><span class="math-frac-num">${num}</span><span class="math-frac-den">${den}</span></span>`,
			};
		}
		if (name === "sqrt") {
			let index = "";
			this.skipSpaces();
			if (this.peek() === "[") {
				this.pos++;
				const saved = this.pos;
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
					index = this.src.slice(this.pos, end);
					this.pos = end + 1;
				} else {
					this.pos = saved;
				}
			}
			const body = this.parseGroupOrAtom();
			const sup = index ? `<sup class="math-sqrt-idx">${escapeHtml(index)}</sup>` : "";
			return {
				html: `<span class="math-sqrt">${sup}<span class="math-sqrt-rad">√</span><span class="math-sqrt-body">${body}</span></span>`,
			};
		}
		if (name === "text" || name === "textit" || name === "textbf" || name === "mathrm") {
			// Raw group text (no math parsing inside).
			this.skipSpaces();
			let raw = "";
			if (this.peek() === "{") {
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
				raw = this.src.slice(from, this.pos);
				if (this.peek() === "}") this.pos++;
			}
			const cls = name === "textbf" ? "math-text math-text-bold" : "math-text";
			return { html: `<span class="${cls}">${escapeHtml(raw)}</span>` };
		}
		if (name === "left" || name === "right") {
			// Delimiter follows as its own atom-ish char/command.
			this.skipSpaces();
			let delim = "";
			if (this.peek() === "\\") {
				this.pos++;
				const d = this.peek();
				this.pos++;
				delim = d === "." ? "" : d;
			} else {
				delim = this.peek();
				this.pos++;
			}
			return {
				html: delim ? `<span class="math-delim">${escapeHtml(delim)}</span>` : "",
			};
		}
		if (name === "overline") {
			const inner = this.parseGroupOrAtom();
			return { html: `<span class="math-overline">${inner}</span>` };
		}
		if (name === "quad") return { html: '<span class="math-sp3"></span>' };
		if (name === "qquad") return { html: '<span class="math-sp4"></span>' };
		if (name in LIMIT_OPS) {
			return { html: `<span class="math-op">${LIMIT_OPS[name]}</span>`, limits: true };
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
	if (atom.limits && (atom.sup || atom.sub)) {
		return `<span class="math-limits">${atom.sup ? `<span class="math-limit-sup">${atom.sup}</span>` : ""}${atom.html}${atom.sub ? `<span class="math-limit-sub">${atom.sub}</span>` : ""}</span>`;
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
