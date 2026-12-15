import { describe, expect, it } from "vitest";
import {
	clampTextScale,
	nextTextScale,
	parseTextScale,
	textScaleLabel,
} from "./textScale";

describe("parseTextScale", () => {
	it("defaults to 1 for missing or invalid values", () => {
		expect(parseTextScale(null)).toBe(1);
		expect(parseTextScale(undefined)).toBe(1);
		expect(parseTextScale("junk")).toBe(1);
	});
	it("parses factors and migrates legacy percents", () => {
		expect(parseTextScale("1.25")).toBe(1.25);
		expect(parseTextScale("125")).toBe(1.25);
		expect(parseTextScale("90")).toBe(0.9);
	});
	it("clamps to the supported range", () => {
		expect(parseTextScale("50")).toBe(0.8);
		expect(parseTextScale("999")).toBe(2);
		expect(clampTextScale(Number.NaN)).toBe(1);
		expect(clampTextScale(0.1)).toBe(0.8);
	});
});

describe("nextTextScale", () => {
	it("steps through the discrete scale and stops at the ends", () => {
		expect(nextTextScale(1, 1)).toBe(1.1);
		expect(nextTextScale(1, -1)).toBe(0.9);
		expect(nextTextScale(2, 1)).toBe(2);
		expect(nextTextScale(0.8, -1)).toBe(0.8);
	});
	it("labels as a percentage", () => {
		expect(textScaleLabel(1.1)).toBe("110%");
		expect(textScaleLabel(0.8)).toBe("80%");
	});
});
