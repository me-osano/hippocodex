import { describe, expect, it } from "vitest";
import {
	bundleExportFileName,
	displayPath,
	formatBytes,
	formatEditedWhen,
	formatNoteVersion,
	formatRelativeDate,
	greetingForTime,
	libraryDisplayName,
	stripExtension,
} from "./format";

describe("libraryDisplayName", () => {
	it("prefers an explicit rename, then content title, then filename", () => {
		expect(
			libraryDisplayName({ title: "Renamed", content_title: "Content", original_name: "file.pdf" }),
		).toBe("Renamed");
		expect(
			libraryDisplayName({ title: null, content_title: "Content", original_name: "file.pdf" }),
		).toBe("Content");
		expect(
			libraryDisplayName({ title: null, content_title: null, original_name: "paper.pdf" }),
		).toBe("paper");
	});
});

describe("stripExtension", () => {
	it("strips only the last extension and keeps dotfiles", () => {
		expect(stripExtension("paper.pdf")).toBe("paper");
		expect(stripExtension("archive.tar.gz")).toBe("archive.tar");
		expect(stripExtension("noext")).toBe("noext");
		expect(stripExtension(".gitignore")).toBe(".gitignore");
	});
});

describe("formatBytes", () => {
	it("formats common sizes and rejects invalid input", () => {
		expect(formatBytes(0)).toBe("0 B");
		expect(formatBytes(512)).toBe("512 B");
		expect(formatBytes(2048)).toBe("2.0 KB");
		expect(formatBytes(1536)).toBe("1.5 KB");
		expect(formatBytes(-1)).toBe("—");
		expect(formatBytes(Number.NaN)).toBe("—");
	});
});

describe("formatEditedWhen", () => {
	const now = Date.UTC(2026, 0, 20, 22, 30, 0);
	const secs = (msAgo: number) => Math.floor((now - msAgo) / 1000);
	it("uses relative buckets under 7 days and an absolute date beyond", () => {
		expect(formatEditedWhen(secs(30_000), now)).toBe("Edited just now");
		expect(formatEditedWhen(secs(4 * 60_000), now)).toBe("Edited 4min ago");
		expect(formatEditedWhen(secs(12 * 3_600_000), now)).toBe("Edited 12 hours ago");
		expect(formatEditedWhen(secs(1 * 3_600_000), now)).toBe("Edited 1 hour ago");
		expect(formatEditedWhen(secs(4 * 86_400_000), now)).toBe("Edited 4 days ago");
		expect(formatEditedWhen(secs(1 * 86_400_000), now)).toBe("Edited 1 day ago");
		const old = formatEditedWhen(secs(8 * 86_400_000), now);
		// Absolute date-time beyond 7 days (exact day/time is tz-dependent).
		expect(old).toMatch(/^Edited Jan 1[23], /);
	});
});

describe("formatRelativeDate", () => {
	const now = Date.UTC(2026, 0, 15, 12, 0, 0);
	it("buckets recent timestamps", () => {
		expect(formatRelativeDate(now - 10_000, now)).toBe("just now");
		expect(formatRelativeDate(now - 5 * 60_000, now)).toBe("5 min ago");
		expect(formatRelativeDate(now - 2 * 3_600_000, now)).toBe("2 hours ago");
		expect(formatRelativeDate(now - 3 * 86_400_000, now)).toBe("3 days ago");
	});
});

describe("formatNoteVersion", () => {
	it("cycles numeric parts, then carries through the three letters", () => {
		expect(formatNoteVersion(1)).toBe("001aaa");
		expect(formatNoteVersion(2)).toBe("002aaa");
		expect(formatNoteVersion(999)).toBe("999aaa");
		expect(formatNoteVersion(1000)).toBe("001aab");
		expect(formatNoteVersion(1998)).toBe("999aab");
		expect(formatNoteVersion(1999)).toBe("001aac");
		expect(formatNoteVersion(25974)).toBe("999aaz");
		expect(formatNoteVersion(25975)).toBe("001aba");
		expect(formatNoteVersion(675324)).toBe("999azz");
		expect(formatNoteVersion(675325)).toBe("001baa");
	});

	it("wraps after 999zzz and sanitizes invalid counters", () => {
		const cycle = 999 * 26 * 26 * 26;
		expect(formatNoteVersion(cycle)).toBe("999zzz");
		expect(formatNoteVersion(cycle + 1)).toBe("001aaa");
		expect(formatNoteVersion(0)).toBe("001aaa");
		expect(formatNoteVersion(-42)).toBe("001aaa");
		expect(formatNoteVersion(Number.NaN)).toBe("001aaa");
		expect(formatNoteVersion(1.9)).toBe("001aaa");
	});
});

describe("greetingForTime", () => {
	it("greets by time of day with the normalized name", () => {
		expect(greetingForTime(new Date(2026, 0, 1, 9))).toBe("GOOD MORNING USER!");
		expect(greetingForTime(new Date(2026, 0, 1, 15))).toBe("GOOD AFTERNOON USER!");
		expect(greetingForTime(new Date(2026, 0, 1, 21))).toBe("GOOD EVENING USER!");
	});
});

describe("bundleExportFileName", () => {
	const stamp = new Date(2026, 11, 15, 22, 40);
	it("uses library base with yymmddhhmm stamp for whole-library exports", () => {
		expect(bundleExportFileName(null, stamp)).toBe("library.2612152240.hippobundle");
		expect(bundleExportFileName(undefined, stamp)).toBe("library.2612152240.hippobundle");
		expect(bundleExportFileName("", stamp)).toBe("library.2612152240.hippobundle");
	});
	it("uses the sanitized collection name when scoped", () => {
		expect(bundleExportFileName("Study Papers", stamp)).toBe(
			"study-papers.2612152240.hippobundle",
		);
		expect(bundleExportFileName("a/b\\c:d*e?", stamp)).toBe("a-b-c-d-e.2612152240.hippobundle");
	});
	it("zero-pads every stamp field", () => {
		expect(bundleExportFileName("x", new Date(2026, 0, 5, 3, 7))).toBe(
			"x.2601050307.hippobundle",
		);
	});
});

describe("displayPath", () => {
	it("shortens long paths from the tail", () => {
		expect(displayPath("/a/b")).toBe("/a/b");
		expect(displayPath("/a/b/c/d/e.txt")).toBe("…/d/e.txt");
		expect(displayPath(undefined)).toBeUndefined();
	});
});
