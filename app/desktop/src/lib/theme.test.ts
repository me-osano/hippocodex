import { beforeEach, describe, expect, it } from "vitest";
import {
	normalizeThemeId,
	readAppearance,
	readNotesSettings,
	NOTES_SETTINGS_STORAGE_KEY,
	compactLineHeight,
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
		expect(normalizeThemeId("hippocodex")).toBe("hippocodex");
		expect(normalizeThemeId("dark")).toBe("dark");
		// Legacy ids from before the renames migrate, not reset.
		expect(normalizeThemeId("whitish")).toBe("light");
		expect(normalizeThemeId("amoled")).toBe("matte-lavish");
		expect(normalizeThemeId("bogus")).toBe("dark");
		expect(normalizeThemeId(undefined)).toBe("dark");
	});
});

describe("compactLineHeight", () => {
	it("sits 0.2 below the body line height", () => {
		expect(compactLineHeight(1.5)).toBe(1.3);
		expect(compactLineHeight(1.8)).toBe(1.6);
		expect(compactLineHeight(2.5)).toBe(2.3);
	});

	it("floors at 1 and rounds away float noise", () => {
		expect(compactLineHeight(1.1)).toBe(1);
		expect(compactLineHeight(1)).toBe(1);
		expect(compactLineHeight(1.65)).toBe(1.45);
	});
});

describe("readNotesSettings", () => {
	beforeEach(() => stubStorage());

	it("defaults: system font, 13px, typewriter off", () => {
		const s = readNotesSettings();
		expect(s.fontFamily).toBe("system");
		expect(s.fontSize).toBe(13);
		expect(s.typewriterMode).toBe(false);
		expect(s.showTitleDivider).toBe(false);
		expect(s.tableCornerRadius).toBe(4);
		expect(s.autosaveDelayMs).toBe(1000);
		expect(s.lineHeight).toBe(1.5);
		expect(s.bottomPadding).toBe(72);
	});

	it("parses and clamps editor bottom padding", () => {
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ bottomPadding: 120 }),
		});
		expect(readNotesSettings().bottomPadding).toBe(120);
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ bottomPadding: 999 }),
		});
		expect(readNotesSettings().bottomPadding).toBe(240);
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ bottomPadding: -5 }),
		});
		expect(readNotesSettings().bottomPadding).toBe(0);
	});

	it("parses stored editor choices incl. handwriting and typewriter", () => {
		stubStorage({
			[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({
				fontFamily: "handwriting",
				fontSize: 20,
				typewriterMode: true,
				autosaveDelayMs: 1500,
			}),
		});
		const s = readNotesSettings();
		expect(s.fontFamily).toBe("handwriting");
		expect(s.fontSize).toBe(20);
		expect(s.typewriterMode).toBe(true);
		expect(s.autosaveDelayMs).toBe(1500);
	});

	it("clamps autosave delay to 100–10000ms", () => {
		for (const [stored, expected] of [[50, 100], [60000, 10000], ["soon", 1000]] as const) {
			stubStorage({
				[NOTES_SETTINGS_STORAGE_KEY]: JSON.stringify({ autosaveDelayMs: stored }),
			});
			expect(readNotesSettings().autosaveDelayMs).toBe(expected);
		}
	});

	it("accepts inter and google-sans editor fonts", () => {
		for (const fontFamily of ["inter", "geist", "manrope", "google-sans"] as const) {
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

	it("document tabs default disabled and honor stored values", () => {
		stubStorage();
		expect(readAppearance().showTabs).toBe(false);

		stubStorage({
			"hippocodex.appearance.v1": JSON.stringify({ showTabs: true }),
		});
		expect(readAppearance().showTabs).toBe(true);

		stubStorage({
			"hippocodex.appearance.v1": JSON.stringify({ showTabs: false }),
		});
		expect(readAppearance().showTabs).toBe(false);
	});
});
