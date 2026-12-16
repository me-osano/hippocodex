import { beforeEach, describe, expect, it } from "vitest";
import {
	normalizeThemeId,
	readAppearance,
	readNotesSettings,
	NOTES_SETTINGS_STORAGE_KEY,
} from "./theme";

function stubStorage(initial: Record<string, string> = {}) {
	const store = new Map(Object.entries(initial));
	(globalThis as { window?: unknown }).window = {
		localStorage: {
			getItem: (k: string) => store.get(k) ?? null,
			setItem: (k: string, v: string) => void store.set(k, String(v)),
		},
	};
	return store;
}

describe("normalizeThemeId", () => {
	it("accepts known themes and falls back to the default", () => {
		expect(normalizeThemeId("paper")).toBe("paper");
		expect(normalizeThemeId("pure-black")).toBe("pure-black");
		expect(normalizeThemeId("matte-lavish")).toBe("matte-lavish");
		expect(normalizeThemeId("light")).toBe("light");
		// Legacy ids from before the renames migrate, not reset.
		expect(normalizeThemeId("whitish")).toBe("light");
		expect(normalizeThemeId("amoled")).toBe("matte-lavish");
		expect(normalizeThemeId("bogus")).toBe("dark");
		expect(normalizeThemeId(undefined)).toBe("dark");
	});
});

describe("readNotesSettings", () => {
	beforeEach(() => stubStorage());

	it("defaults: system font, 13px, typewriter off", () => {
		const s = readNotesSettings();
		expect(s.fontFamily).toBe("system");
		expect(s.fontSize).toBe(13);
		expect(s.typewriterMode).toBe(false);
	});

	it("parses stored editor choices incl. handwriting and typewriter", () => {
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({
				fontFamily: "handwriting",
				fontSize: 20,
				typewriterMode: true,
			}),
		});
		const s = readNotesSettings();
		expect(s.fontFamily).toBe("handwriting");
		expect(s.fontSize).toBe(20);
		expect(s.typewriterMode).toBe(true);
	});

	it("accepts inter and google-sans editor fonts", () => {
		for (const fontFamily of ["inter", "google-sans"] as const) {
			stubStorage({
				[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ fontFamily }),
			});
			expect(readNotesSettings().fontFamily).toBe(fontFamily);
		}
	});

	it("falls back to system for unknown families and clamps size", () => {
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ fontFamily: "bogus", fontSize: 99 }),
		});
		const s = readNotesSettings();
		expect(s.fontFamily).toBe("system");
		expect(s.fontSize).toBe(24);
	});
});

describe("readAppearance", () => {
	it("defaults to dark theme with English OCR", () => {
		stubStorage();
		const a = readAppearance();
		expect(a.theme).toBe("dark");
		expect(a.ocrLanguage).toBe("eng");
	});
});
