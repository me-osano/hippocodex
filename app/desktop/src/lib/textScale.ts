// Discrete, persisted UI text scale (the reference build's model):
// steps are factors, stored as a plain number string, and applied via
// the native webview zoom where available (CSS zoom as fallback).

export const TEXT_SCALE_STORAGE_KEY = "hippocodex.textScale";
// Pre-factor storage used a percent value under this key; migrated on read.
const LEGACY_PERCENT_KEY = "hippocodex.text-scale.v1";

export const TEXT_SCALES = [0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2] as const;

export const MIN_TEXT_SCALE = TEXT_SCALES[0];
export const MAX_TEXT_SCALE = TEXT_SCALES[TEXT_SCALES.length - 1];

export function clampTextScale(value: number): number {
	if (!Number.isFinite(value)) return 1;
	return Math.min(MAX_TEXT_SCALE, Math.max(MIN_TEXT_SCALE, value));
}

export function parseTextScale(value: string | null | undefined): number {
	if (!value) return 1;
	const parsed = Number.parseFloat(value);
	if (!Number.isFinite(parsed)) return 1;
	// Legacy percent values (80–150+) migrate to factors.
	return clampTextScale(parsed > 2 ? parsed / 100 : parsed);
}

export function readTextScale(): number {
	try {
		return parseTextScale(
			window.localStorage.getItem(TEXT_SCALE_STORAGE_KEY) ??
				window.localStorage.getItem(LEGACY_PERCENT_KEY),
		);
	} catch {
		return 1;
	}
}

export function persistTextScale(scale: number): void {
	try {
		window.localStorage.setItem(TEXT_SCALE_STORAGE_KEY, String(clampTextScale(scale)));
	} catch {
		// Keep the in-memory scale even when storage is unavailable.
	}
}

export function nextTextScale(current: number, direction: 1 | -1): number {
	const scale = clampTextScale(current);
	if (direction > 0) {
		return TEXT_SCALES.find((step) => step > scale + 0.001) ?? MAX_TEXT_SCALE;
	}
	return [...TEXT_SCALES].reverse().find((step) => step < scale - 0.001) ?? MIN_TEXT_SCALE;
}

export function textScaleLabel(scale: number): string {
	return `${Math.round(clampTextScale(scale) * 100)}%`;
}

/** Native zoom in Tauri webviews; CSS zoom on <html> as fallback. */
export async function applyTextScale(scale: number): Promise<void> {
	const clamped = clampTextScale(scale);
	try {
		const { getCurrentWebview } = await import("@tauri-apps/api/webview");
		await getCurrentWebview().setZoom(clamped);
		document.documentElement.style.removeProperty("zoom");
		return;
	} catch {
		// Native zoom unavailable (browser dev or missing permission):
		// fall through to CSS zoom.
	}
	document.documentElement.style.zoom = String(clamped);
}
