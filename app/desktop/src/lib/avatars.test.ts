import { describe, expect, it } from "vitest";
import { DEFAULT_AVATARS, defaultAvatarSvgDataUrl } from "./avatars";

describe("DEFAULT_AVATARS", () => {
	it("offers several uniquely-labelled presets", () => {
		expect(DEFAULT_AVATARS.length).toBeGreaterThanOrEqual(6);
		const ids = DEFAULT_AVATARS.map((p) => p.id);
		expect(new Set(ids).size).toBe(ids.length);
		for (const preset of DEFAULT_AVATARS) {
			expect(preset.label.length).toBeGreaterThan(0);
			expect(preset.svg).toContain("<svg");
			expect(preset.svg).toContain('viewBox="0 0 128 128"');
			expect(preset.svg).toContain("linearGradient");
		}
	});

	it("encodes presets as inline SVG data URLs", () => {
		for (const preset of DEFAULT_AVATARS) {
			const url = defaultAvatarSvgDataUrl(preset);
			expect(url.startsWith("data:image/svg+xml;charset=utf-8,")).toBe(true);
			expect(decodeURIComponent(url.split(",")[1])).toBe(preset.svg);
		}
	});
});
