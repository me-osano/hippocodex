/**
 * Built-in default avatars: gradient discs with simple white glyphs,
 * defined as inline SVG and rasterized to small PNG data URLs on
 * selection. Rasterizing (rather than storing the SVG) means a
 * chosen default flows through the exact same `avatarDataUrl`
 * storage/validation/rendering as an imported picture — no separate
 * avatar model needed anywhere the picture is displayed.
 */

export interface DefaultAvatar {
	id: string;
	label: string;
	svg: string;
}

function preset(
	id: string,
	label: string,
	from: string,
	to: string,
	body: string,
): DefaultAvatar {
	return {
		id,
		label,
		svg:
			`<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">` +
			`<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
			`<stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/>` +
			`</linearGradient></defs>` +
			`<rect width="128" height="128" fill="url(#g)"/>${body}</svg>`,
	};
}

export const DEFAULT_AVATARS: DefaultAvatar[] = [
	preset(
		"star",
		"Star",
		"#7c5cf6",
		"#4d2bb5",
		`<polygon fill="#ffffff" points="64,24 76,52 106,55 82,74 90,104 64,86 38,104 46,74 22,55 52,52"/>`,
	),
	preset(
		"heart",
		"Heart",
		"#f4729b",
		"#d63a63",
		`<path fill="#ffffff" d="M64 108C28 80 20 58 20 42 20 28 30 20 42 20c9 0 17 5 22 12 5-7 13-12 22-12 12 0 22 8 22 22 0 16-8 38-44 66z"/>`,
	),
	preset(
		"leaf",
		"Leaf",
		"#3dbb7c",
		"#1c7a4a",
		`<path fill="#ffffff" d="M104 24C64 28 32 52 27 98c0 3 2 4 5 4 44-5 68-36 72-74z"/>` +
			`<path fill="none" stroke="#1c7a4a" stroke-opacity="0.35" stroke-width="4" stroke-linecap="round" d="M36 94C48 70 68 50 94 34"/>`,
	),
	preset(
		"sun",
		"Sun",
		"#ffb648",
		"#f07f2e",
		`<circle cx="64" cy="64" r="16" fill="#ffffff"/>` +
			`<path d="M64 28v12M64 88v12M28 64h12M88 64h12M39 39l9 9M80 80l9 9M89 39l-9 9M48 80l-9 9" stroke="#ffffff" stroke-width="7" stroke-linecap="round" fill="none"/>`,
	),
	preset(
		"moon",
		"Moon",
		"#3d5a99",
		"#1d2f57",
		`<path fill="#ffffff" d="M88 14a49 49 0 1 0 26 70A39 39 0 1 1 88 14z"/>`,
	),
	preset(
		"wave",
		"Wave",
		"#35b6d9",
		"#1777b3",
		`<path d="M12 54q13-14 26 0t26 0 26 0 26 0" stroke="#ffffff" stroke-width="8" stroke-linecap="round" fill="none"/>` +
			`<path d="M12 82q13-14 26 0t26 0 26 0 26 0" stroke="#ffffff" stroke-opacity="0.6" stroke-width="8" stroke-linecap="round" fill="none"/>`,
	),
	preset(
		"mountain",
		"Mountain",
		"#5b8dd9",
		"#2f5aa8",
		`<path fill="#ffffff" d="M18 102L52 46l16 24 12-17 30 49z"/>` +
			`<path fill="#ffffff" opacity="0.75" d="M52 46l7 10-6 3-4-5-5 4z"/>`,
	),
	preset(
		"book",
		"Book",
		"#9a6b4f",
		"#6e4530",
		`<path fill="#ffffff" d="M64 32C54 24 38 24 28 28v64c10-4 26-4 36 4 10-8 26-8 36-4V28c-10-4-26-4-36 4z"/>` +
			`<path d="M64 34v60" stroke="#6e4530" stroke-opacity="0.4" stroke-width="3"/>`,
	),
];

/** Inline SVG data URL for direct `<img src>` thumbnail display. */
export function defaultAvatarSvgDataUrl(preset: DefaultAvatar): string {
	return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(preset.svg)}`;
}

function loadImage(src: string): Promise<HTMLImageElement> {
	return new Promise((resolve, reject) => {
		const img = new Image();
		img.onload = () => resolve(img);
		img.onerror = () => reject(new Error("Could not render the default avatar."));
		img.src = src;
	});
}

/** Rasterize a preset to a 128×128 PNG data URL (persistable as-is). */
export async function rasterizeDefaultAvatar(preset: DefaultAvatar): Promise<string> {
	const url = URL.createObjectURL(
		new Blob([preset.svg], { type: "image/svg+xml;charset=utf-8" }),
	);
	try {
		const img = await loadImage(url);
		const canvas = document.createElement("canvas");
		canvas.width = 128;
		canvas.height = 128;
		const ctx = canvas.getContext("2d");
		if (!ctx) throw new Error("Could not render the default avatar.");
		ctx.drawImage(img, 0, 0, 128, 128);
		return canvas.toDataURL("image/png");
	} finally {
		URL.revokeObjectURL(url);
	}
}
