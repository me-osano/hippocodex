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
};

/** CSS color with the annotation's opacity applied (for inline styles). */
export function markColorWithOpacity(color: string, opacity: number): string {
	const pct = Math.round(Math.min(1, Math.max(0, opacity)) * 100);
	return `color-mix(in srgb, ${color} ${pct}%, transparent)`;
}
