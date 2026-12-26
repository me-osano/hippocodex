import { describe, expect, it } from "vitest";
import { CHANGELOG, changelogSince, compareVersions } from "./changelog";

describe("compareVersions", () => {
	it("compares dotted numerics segment by segment", () => {
		expect(compareVersions("0.4.0", "0.3.6")).toBeGreaterThan(0);
		expect(compareVersions("0.3.6", "0.4.0")).toBeLessThan(0);
		expect(compareVersions("0.3.6", "0.3.6")).toBe(0);
		expect(compareVersions("1.0.0", "0.9.9")).toBeGreaterThan(0);
	});

	it("tolerates a leading v and missing segments", () => {
		expect(compareVersions("v0.3.6", "0.3.6")).toBe(0);
		expect(compareVersions("0.3", "0.3.0")).toBe(0);
		expect(compareVersions("0.3.1", "0.3")).toBeGreaterThan(0);
	});
});

describe("changelogSince", () => {
	it("shows only the current entry when nothing was seen before", () => {
		expect(changelogSince(null, "0.3.6").map((e) => e.version)).toEqual(["0.3.6"]);
	});

	it("shows every entry after the seen version, newest first", () => {
		expect(changelogSince("0.3.5", "0.4.0").map((e) => e.version)).toEqual([
			"0.4.0",
			"0.3.6",
		]);
		expect(changelogSince("0.3.4", "0.3.6").map((e) => e.version)).toEqual([
			"0.3.6",
			"0.3.5",
		]);
	});

	it("shows nothing when up to date or downgrading", () => {
		expect(changelogSince("0.3.6", "0.3.6")).toEqual([]);
		expect(changelogSince("0.4.0", "0.3.6")).toEqual([]);
	});

	it("shows nothing for a version with no entry", () => {
		expect(changelogSince(null, "9.9.9")).toEqual([]);
	});

	it("keeps CHANGELOG newest-first and duplicate-free", () => {
		const versions = CHANGELOG.map((e) => e.version);
		expect(new Set(versions).size).toBe(versions.length);
		for (let i = 1; i < versions.length; i++) {
			expect(compareVersions(versions[i - 1], versions[i])).toBeGreaterThan(0);
		}
	});
});
