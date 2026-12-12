import type { DocumentKind } from "./api";

// External (not-yet-imported) opens tracked for the Recents list, stored
// in localStorage like the previous Hippocodex build. Library documents
// get their recency from SQLite (`last_opened_at`); this list covers
// files opened from disk that were never copied into the library, which
// the documents table knows nothing about. Entries dedupe by content
// hash: once the same bytes enter the library, the library entry wins.
export interface ExternalRecent {
	id: string;
	hash: string;
	name: string;
	kind: DocumentKind;
	path: string;
	pageCount: number;
	openedAt: number;
}

const KEY = "hippocodex.external-recents.v1";
const MAX_RECENTS = 24;

function isExternalRecent(value: unknown): value is ExternalRecent {
	if (!value || typeof value !== "object") return false;
	const entry = value as Partial<ExternalRecent>;
	return (
		typeof entry.id === "string" &&
		typeof entry.hash === "string" &&
		typeof entry.name === "string" &&
		typeof entry.kind === "string" &&
		typeof entry.path === "string" &&
		typeof entry.pageCount === "number" &&
		typeof entry.openedAt === "number"
	);
}

export function loadExternalRecents(): ExternalRecent[] {
	try {
		const raw = window.localStorage.getItem(KEY);
		const parsed: unknown = raw ? JSON.parse(raw) : [];
		if (!Array.isArray(parsed)) return [];
		return parsed
			.filter(isExternalRecent)
			.sort((a, b) => b.openedAt - a.openedAt)
			.slice(0, MAX_RECENTS);
	} catch {
		return [];
	}
}

function persist(recents: ExternalRecent[]) {
	try {
		window.localStorage.setItem(KEY, JSON.stringify(recents.slice(0, MAX_RECENTS)));
	} catch {
		// Storage may be unavailable; recents are a convenience only.
	}
}

export function addExternalRecent(
	recents: ExternalRecent[],
	entry: ExternalRecent,
): ExternalRecent[] {
	const next = [entry, ...recents.filter((item) => item.hash !== entry.hash)].slice(0, MAX_RECENTS);
	persist(next);
	return next;
}

export function removeExternalRecent(recents: ExternalRecent[], id: string): ExternalRecent[] {
	const next = recents.filter((item) => item.id !== id);
	persist(next);
	return next;
}

export function clearExternalRecents(): ExternalRecent[] {
	persist([]);
	return [];
}
