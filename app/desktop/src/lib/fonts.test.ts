import { beforeEach, describe, expect, it } from "vitest";
import {
	applyUiFont,
	isUiFontId,
	persistUiFont,
	readUiFont,
	UI_FONT_STORAGE_KEY,
} from "./fonts";

function stubBrowser(initial: Record<string, string> = {}) {
	const store = new Map(Object.entries(initial));
	(globalThis as { window?: unknown }).window = {
		localStorage: {
			getItem: (k: string) => store.get(k) ?? null,
			setItem: (k: string, v: string) => void store.set(k, String(v)),
		},
	};
	(globalThis as { document?: unknown }).document = {
		documentElement: { dataset: {} as Record<string, string> },
	};
	return store;
}

describe("ui font choice", () => {
	beforeEach(() => {
		stubBrowser();
	});

	it("validates ids", () => {
		expect(isUiFontId("inter")).toBe(true);
		expect(isUiFontId("geist")).toBe(true);
		expect(isUiFontId("manrope")).toBe(true);
		expect(isUiFontId("google-sans")).toBe(true);
		expect(isUiFontId("roboto")).toBe(true);
		expect(isUiFontId("system")).toBe(true);
		expect(isUiFontId("comic-sans")).toBe(false);
		expect(isUiFontId(undefined)).toBe(false);
	});

	it("defaults to system when nothing is stored", () => {
		expect(readUiFont()).toBe("system");
	});

	it("reads a persisted choice and falls back on garbage", () => {
		stubBrowser({ [UI_FONT_STORAGE_KEY]: "roboto" });
		expect(readUiFont()).toBe("roboto");
		stubBrowser({ [UI_FONT_STORAGE_KEY]: "bogus" });
		expect(readUiFont()).toBe("system");
	});

	it("persist + apply round-trips through storage and dataset", () => {
		persistUiFont("google-sans");
		expect(readUiFont()).toBe("google-sans");
		applyUiFont("google-sans");
		const doc = (globalThis as { document: { documentElement: { dataset: Record<string, string> } } })
			.document;
		expect(doc.documentElement.dataset.uiFont).toBe("google-sans");
	});
});
