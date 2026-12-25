import { describe, expect, it } from "vitest";
import {
	MATH_SNIPPETS,
	insertMathSnippet,
	normalizeMathLatex,
	renderMath,
	unknownCommands,
} from "./math";

describe("renderMath", () => {
	it("renders fractions, scripts and roots", () => {
		expect(renderMath("\\frac{a}{b}")).toContain("math-frac-num");
		expect(renderMath("x^2")).toContain("<sup>2</sup>");
		expect(renderMath("x_{i}")).toContain("<sub>");
		expect(renderMath("\\sqrt{x}")).toContain("math-sqrt-body");
	});

	it("renders a root index as math, not raw text", () => {
		const html = renderMath("\\sqrt[\\frac{1}{2}]{x}");
		expect(html).toContain("math-sqrt-idx");
		expect(html).toContain("math-frac");
		expect(html).not.toContain("\\frac");
	});

	it("renders function names upright as one atom", () => {
		expect(renderMath("\\sin x")).toContain('<span class="math-func">sin</span>');
		expect(renderMath("\\log_2 n")).toContain('<span class="math-func">log</span>');
	});

	it("puts both scripts beside the base in one column", () => {
		const html = renderMath("\\sum_{i=1}^{n}");
		expect(html).toContain("math-scripts");
		expect(html).toContain("math-op");
	});

	it("renders accents, binomials and font commands", () => {
		expect(renderMath("\\hat{x}")).toContain('data-accent="^"');
		expect(renderMath("\\vec{v}")).toContain('data-accent="→"');
		expect(renderMath("\\binom{n}{k}")).toContain("math-frac-noline");
		expect(renderMath("\\mathbb{R}")).toContain("ℝ");
		expect(renderMath("\\mathbf{x}")).toContain("math-font-bold");
	});

	it("renders delimiters from \\left…\\right commands", () => {
		expect(renderMath("\\left\\langle x \\right\\rangle")).toContain("⟨");
		expect(renderMath("\\left\\{ x \\right\\}")).toContain("{");
	});

	it("renders simple matrix environments", () => {
		const html = renderMath("\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}");
		expect(html).toContain("math-env-pmatrix");
		expect(html).toContain("math-env-row");
		expect(html).toContain("(</span>");
	});

	it("marks unsupported commands instead of throwing", () => {
		expect(renderMath("\\frobnicate{x}")).toContain("math-unknown");
		expect(() => renderMath("\\frac{")).not.toThrow();
		expect(() => renderMath("")).not.toThrow();
	});
});

describe("unknownCommands", () => {
	it("lists unsupported commands once, in order", () => {
		expect(unknownCommands("\\sin x + \\wibble + \\frac{a}{b} + \\wibble")).toEqual([
			"wibble",
		]);
	});

	it("is empty for fully supported latex", () => {
		expect(unknownCommands("\\frac{a}{b} + \\sum_{i} \\pi")).toEqual([]);
	});
});

describe("normalizeMathLatex", () => {
	it("collapses newlines to single spaces and trims", () => {
		expect(normalizeMathLatex("  \\frac{a}{b}\n + x^2 \n")).toBe("\\frac{a}{b} + x^2");
	});
});

describe("MATH_SNIPPETS", () => {
	it("places ≥ beside ≤, offers sin/cos/tan, and has no Pi toggle", () => {
		const labels = MATH_SNIPPETS.map((s) => s.label);
		expect(labels).not.toContain("π");
		expect(labels.indexOf("≥")).toBe(labels.indexOf("≤") + 1);
		// Binomial sits immediately before Matrix, at the palette's end.
		expect(labels.indexOf("(ₙₖ)")).toBe(labels.indexOf("▦") - 1);
		for (const fn of ["sin", "cos", "tan"]) {
			const snippet = MATH_SNIPPETS.find((s) => s.label === fn);
			expect(snippet, fn).toBeDefined();
			expect(renderMath(snippet!.insert)).toContain("math-func");
		}
		expect(renderMath("\\ge")).toContain("≥");
	});
});

describe("insertMathSnippet", () => {
	it("inserts at the caret and selects the placeholder", () => {
		const res = insertMathSnippet("", 0, 0, {
			label: "a/b",
			insert: "\\frac{a}{b}",
			title: "Fraction",
			placeholder: "a",
		});
		expect(res.value).toBe("\\frac{a}{b}");
		expect(res.value.slice(res.selStart, res.selEnd)).toBe("a");
	});

	it("replaces the selection and parks the caret for plain inserts", () => {
		const res = insertMathSnippet("x + y", 0, 1, {
			label: "π",
			insert: "\\pi",
			title: "Pi",
		});
		expect(res.value).toBe("\\pi + y");
		expect(res.selStart).toBe(res.selEnd);
	});
});
