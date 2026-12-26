/**
 * In-app changelog for the post-update wizard: concise, user-facing
 * highlights per release (the full Keep-a-Changelog history lives in
 * the repo-root CHANGELOG.md, the release-notes source of truth).
 *
 * The wizard shows on the first launch whose version differs from
 * the last-seen version persisted in localStorage. Entries are
 * newest-first; add a new entry at the top whenever the version is
 * bumped for release.
 */

export interface ChangelogItem {
	title: string;
	body: string;
}

export interface ChangelogEntry {
	version: string;
	/** Release date (ISO). Omit while unreleased. */
	date?: string;
	items: ChangelogItem[];
}

export const CHANGELOG: ChangelogEntry[] = [
	{
		version: "0.4.0",
		date: "2026-12-26",
		items: [
			{
				title: "Notes split view",
				body: "Open two notes side by side — from a note's row menu, the editor toolbar's ⋯ menu, by dragging note tabs together, or the split picker. A note can also split beside a document.",
			},
			{
				title: "Table options for multi-cell selections",
				body: "Selecting cells now opens the table options menu instead of the floating formatting bar, with alignment icon toggles and bold/italic/code formatting applied across every selected cell.",
			},
			{
				title: "Table alignment toggles",
				body: "Vertical and horizontal cell alignment are quick icon toggles in the table options menu, highlighting the selected cells' current alignment.",
			},
			{
				title: "Denser lists and tables",
				body: "List and table text now uses line spacing 0.2 tighter than body text, derived automatically from the body line-spacing setting.",
			},
			{
				title: "Resizable editor bottom padding",
				body: "The trailing space below the last line in the notes editor is now a setting (Settings → Editor), defaulting to 72px.",
			},
			{
				title: "Typewriter mode polish",
				body: "The caret now only jumps to centre while you edit the last line, and normal mode gains a little more trailing space below the text.",
			},
			{
				title: "Table reopen fix",
				body: "Fixed the line after a table being absorbed into the table as an extra row when a note was reopened.",
			},
			{
				title: "Storage settings",
				body: "Settings → App now shows total on-device storage with a per-workspace breakdown (databases, library files, attachments, cache), plus the search-index rebuild and library verification tools.",
			},
			{
				title: "OCR improvements",
				body: "Optional minimum-confidence filtering and configurable contrast stretch for scanned pages, with friendlier language names (\u201cEnglish (en-US)\u201d) in Settings.",
			},
			{
				title: "New note button",
				body: "The new-note icon in the notes list header shows its solid themed background again (white in dark themes, black in light themes).",
			},
		],
	},
	{
		version: "0.3.6",
		date: "2026-12-23",
		items: [
			{
				title: "Rich table cells",
				body: "Lists, tasks, quotes, headings, and multi-block content inside table cells now survive save and reopen.",
			},
			{
				title: "Table cell alignment",
				body: "Vertical (top/middle/bottom) and horizontal (start/center/end) alignment per selected cell, persisted with the note.",
			},
			{
				title: "Inline-only math",
				body: "One unified inline math editor with live preview and snippets; older $$…$$ equations migrate automatically.",
			},
			{
				title: "Compact version labels",
				body: "Note revisions show short cycling labels (001aaa … 999zzz) in Version History and Note Properties.",
			},
			{
				title: "Fixes",
				body: "The document-tabs setting is authoritative again, typewriter mode matches normal-mode behaviour, and the Linux tray uses the KSNI backend with the mono-mark icon.",
			},
		],
	},
	{
		version: "0.3.5",
		date: "2026-12-23",
		items: [
			{
				title: "High-resolution PDF tiles",
				body: "Deep zoom now draws exact-scale tiles over the full-page image for sharp text at any magnification.",
			},
			{
				title: "Document pinch zoom",
				body: "Trackpad pinch zooms the document smoothly and commits on release; whole-window zoom stays reset.",
			},
			{
				title: "Richer command palette",
				body: "Grouped results with hit badges, recent searches, and plain-text previews windowed around the match.",
			},
			{
				title: "Notes extras",
				body: "A floating table of contents, advanced collection/date/tag filters, and a toolbar font switcher (including Geist and Manrope).",
			},
			{
				title: "Hippocodex theme",
				body: "The Obsidian Plum brand palette joins the appearance themes, with teal reserved for search and indexing success.",
			},
		],
	},
];

export const LAST_SEEN_VERSION_KEY = "hippocodex.lastSeenVersion.v1";

/** Compare dotted numeric versions ("0.3.7" vs "0.3.6"); a leading
 *  "v" is ignored, missing segments count as 0, non-numeric segment
 *  suffixes are dropped. Returns <0, 0, or >0 like a comparator. */
export function compareVersions(a: string, b: string): number {
	const parse = (v: string) =>
		v
			.trim()
			.replace(/^v/i, "")
			.split(".")
			.map((seg) => Number.parseInt(seg, 10) || 0);
	const pa = parse(a);
	const pb = parse(b);
	const len = Math.max(pa.length, pb.length);
	for (let i = 0; i < len; i++) {
		const diff = (pa[i] ?? 0) - (pb[i] ?? 0);
		if (diff !== 0) return diff;
	}
	return 0;
}

/**
 * Entries the wizard should page through for an upgrade from
 * `seenVersion` to `currentVersion` (newest first). A missing seen
 * version (fresh install, or first run of a wizard-capable build)
 * shows just the current version's entry; an up-to-date or
 * downgraded seen version shows nothing.
 */
export function changelogSince(
	seenVersion: string | null,
	currentVersion: string,
): ChangelogEntry[] {
	if (!seenVersion) {
		const entry = CHANGELOG.find(
			(e) => compareVersions(e.version, currentVersion) === 0,
		);
		return entry ? [entry] : [];
	}
	if (compareVersions(seenVersion, currentVersion) >= 0) return [];
	return CHANGELOG.filter(
		(e) =>
			compareVersions(e.version, seenVersion) > 0 &&
			compareVersions(e.version, currentVersion) <= 0,
	);
}

export function readSeenVersion(): string | null {
	try {
		return window.localStorage.getItem(LAST_SEEN_VERSION_KEY);
	} catch {
		return null;
	}
}

export function markChangelogSeen(version: string) {
	try {
		window.localStorage.setItem(LAST_SEEN_VERSION_KEY, version);
	} catch {
		/* storage unavailable (private mode): wizard reappears next launch */
	}
}
