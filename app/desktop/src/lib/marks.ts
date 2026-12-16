/** Shared mark (annotation) styling defaults and palette. */
export const MARK_PALETTE = [
	"#7FD3FF",
	"#FFD966",
	"#9BE15D",
	"#FF9DE2",
	"#FF8A80",
	"#C3A6FF",
] as const;

export const MARK_KIND_DEFAULTS: Record<string, { color: string; opacity: number }> = {
	highlight: { color: "#7FD3FF", opacity: 0.4 },
	underline: { color: "#6BA8E8", opacity: 1 },
	strikethrough: { color: "#E56B6F", opacity: 1 },
	squiggly: { color: "#F2994A", opacity: 1 },
	sticky_note: { color: "#FFD966", opacity: 1 },
	note: { color: "#FFD966", opacity: 1 },
	drawing: { color: "#FF8A80", opacity: 1 },
};

/** CSS color with the annotation's opacity applied (for inline styles).
 *  Hex colours use 8-digit hex alpha (universally supported in
 *  WebKitGTK; color-mix is not relied on for mark visibility). */
export function markColorWithOpacity(color: string, opacity: number): string {
	const clamped = Math.min(1, Math.max(0, opacity));
	if (/^#[0-9a-fA-F]{6}$/.test(color)) {
		const alpha = Math.round(clamped * 255)
			.toString(16)
			.padStart(2, "0");
		return `${color}${alpha}`;
	}
	const pct = Math.round(clamped * 100);
	return `color-mix(in srgb, ${color} ${pct}%, transparent)`;
}
