// Interface font choice (Settings → Appearance). Bundled subset
// woff2 files live in public/fonts/ (see styles/app.css @font-face);
// "system" uses the OS UI stack with no webfont download. Applied
// via the data-ui-font attribute on <html>, mirroring theme.ts;
// the index.html pre-paint script sets it before first frame.

export type UiFontId = "inter" | "geist" | "manrope" | "google-sans" | "roboto" | "system";

export const UI_FONT_STORAGE_KEY = "hippocodex.uiFont.v1";

export interface UiFontOption {
	id: UiFontId;
	label: string;
	description: string;
	/** CSS font-family used to preview the option in its own face. */
	previewFamily: string;
}

export const UI_FONT_OPTIONS: readonly UiFontOption[] = [
	{
		id: "system",
		label: "System",
		description: "Your operating system's UI font (default).",
		previewFamily: "system-ui",
	},
	{
		id: "inter",
		label: "Inter",
		description: "Clean, highly legible UI sans.",
		previewFamily: "Inter",
	},
	{
		id: "geist",
		label: "Geist",
		description: "Vercel's clean grotesque — the Hippocodex brand sans.",
		previewFamily: "Geist",
	},
	{
		id: "manrope",
		label: "Manrope",
		description: "Geometric sans with a scholarly, rounded finish.",
		previewFamily: "Manrope",
	},
	{
		id: "google-sans",
		label: "Google Sans",
		description: "Rounded geometric sans.",
		previewFamily: "Google Sans",
	},
	{
		id: "roboto",
		label: "Roboto",
		description: "Familiar Android-style sans.",
		previewFamily: "Roboto",
	},
];

export function isUiFontId(value: unknown): value is UiFontId {
	return (
		typeof value === "string" && UI_FONT_OPTIONS.some((option) => option.id === value)
	);
}

export function readUiFont(): UiFontId {
	try {
		const raw = window.localStorage.getItem(UI_FONT_STORAGE_KEY);
		return isUiFontId(raw) ? raw : "system";
	} catch {
		return "system";
	}
}

export function persistUiFont(id: UiFontId): void {
	try {
		window.localStorage.setItem(UI_FONT_STORAGE_KEY, id);
	} catch {
		// Storage may be unavailable; the in-memory choice still applies.
	}
}

export function applyUiFont(id: UiFontId): void {
	document.documentElement.dataset.uiFont = id;
}
