import { DEFAULT_ACCOUNT_NAME, normalizeUsername } from "./identity";

export function greetingForTime(date = new Date(), username = DEFAULT_ACCOUNT_NAME): string {
  const hour = date.getHours();
  const name = normalizeUsername(username).toUpperCase();
  if (hour < 12) return `GOOD MORNING ${name}!`;
  if (hour < 18) return `GOOD AFTERNOON ${name}!`;
  return `GOOD EVENING ${name}!`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const exponent = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** exponent;
  const precision = exponent === 0 || value >= 10 ? 0 : 1;
  return `${value.toFixed(precision)} ${units[exponent]}`;
}

export function formatRelativeDate(timestamp: number, now = Date.now()): string {
  const elapsed = Math.max(0, now - timestamp);
  const minute = 60_000;
  const hour = 60 * minute;
  const day = 24 * hour;

  if (elapsed < minute) return "just now";
  if (elapsed < hour) return `${Math.floor(elapsed / minute)} min ago`;
  if (elapsed < day) {
    const hours = Math.floor(elapsed / hour);
    return `${hours} ${hours === 1 ? "hour" : "hours"} ago`;
  }
  if (elapsed < 7 * day) {
    const days = Math.floor(elapsed / day);
    return `${days} ${days === 1 ? "day" : "days"} ago`;
  }
  return new Intl.DateTimeFormat(undefined, {
    month: "short",
    day: "numeric",
    year: new Date(timestamp).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric",
  }).format(timestamp);
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function basename(path: string): string {
  const normalized = path.replace(/\\/g, "/");
  const index = normalized.lastIndexOf("/");
  return index === -1 ? normalized : normalized.slice(index + 1);
}

/** Filename without its extension ("paper.pdf" → "paper"; dotfiles kept). */
export function stripExtension(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

/**
 * Library display name: explicit rename first, then (Markdown) the
 * title derived from the document content, then the original filename
 * with its extension omitted — matching how notes take their name.
 */
export function libraryDisplayName(doc: {
  title: string | null;
  content_title?: string | null;
  original_name: string;
}): string {
  return doc.title || doc.content_title || stripExtension(doc.original_name);
}

/**
 * Default Hippobundle export filename:
 * `<collection>.ymmddhhmm.hippobundle` — e.g.
 * `library.2612152240.hippobundle` for 2026-12-15 22:40.
 * Whole-library exports (no collection) use the `library` base.
 * Collection names are filename-sanitized (lowercased, runs of
 * unsafe characters collapsed to `-`).
 */
export function bundleExportFileName(
	collection: string | null | undefined,
	now = new Date(),
): string {
	const base =
		(collection ?? "")
			.trim()
			.toLowerCase()
			.replace(/[^a-z0-9._-]+/g, "-")
			.replace(/^[.\-]+/, "")
			.replace(/[.\-]+$/, "")
			.slice(0, 64) || "library";
	const p2 = (n: number) => String(n).padStart(2, "0");
	const stamp =
		`${p2(now.getFullYear() % 100)}${p2(now.getMonth() + 1)}${p2(now.getDate())}` +
		`${p2(now.getHours())}${p2(now.getMinutes())}`;
	return `${base}.${stamp}.hippobundle`;
}

export function displayPath(path: string | undefined): string | undefined {
  if (!path) return undefined;
  const normalized = path.replace(/\\/g, "/");
  const parts = normalized.split("/").filter(Boolean);
  if (parts.length <= 3) return normalized;
  return `…/${parts.slice(-2).join("/")}`;
}

export function formatDateOnly(unixSecs: number): string {
	return new Date(unixSecs * 1000).toLocaleDateString(undefined, {
		month: "short",
		day: "numeric",
		year: "numeric",
	});
}

/**
 * Notes-list timestamp: relative ("Edited 4min ago", "Edited 12 hours
 * ago", "Edited 4 days ago") for the last 7 days, then an absolute
 * date-time ("Edited Jan 20, 10:30 PM").
 */
export function formatEditedWhen(unixSecs: number, now = Date.now()): string {
	const elapsed = Math.max(0, now - unixSecs * 1000);
	const minute = 60_000;
	const hour = 60 * minute;
	const day = 24 * hour;
	if (elapsed < minute) return "Edited just now";
	if (elapsed < hour) return `Edited ${Math.floor(elapsed / minute)}min ago`;
	if (elapsed < day) {
		const hours = Math.floor(elapsed / hour);
		return `Edited ${hours} ${hours === 1 ? "hour" : "hours"} ago`;
	}
	if (elapsed < 7 * day) {
		const days = Math.floor(elapsed / day);
		return `Edited ${days} ${days === 1 ? "day" : "days"} ago`;
	}
	return `Edited ${formatWhen(unixSecs)}`;
}

/**
 * Compact display label for a note revision counter.
 *
 * The numeric suffix cycles 001–999, then carries into the final
 * letter (`001aaa` → `999aaa` → `001aab` … → `999aaz` → `001aba`),
 * then the middle and first letters in base-26 order. After
 * `999zzz` the label wraps to `001aaa`. This is display-only: the
 * underlying revision remains the exact storage/concurrency token.
 */
export function formatNoteVersion(revision: number): string {
	const cycle = 999 * 26 * 26 * 26;
	const safeRevision = Number.isFinite(revision) && revision > 0 ? Math.floor(revision) : 1;
	const zeroBased = (safeRevision - 1) % cycle;
	const letterBlock = Math.floor(zeroBased / 999);
	const numericPart = (zeroBased % 999) + 1;
	const third = letterBlock % 26;
	const second = Math.floor(letterBlock / 26) % 26;
	const first = Math.floor(letterBlock / 26 / 26) % 26;
	const letter = (n: number) => String.fromCharCode(97 + n);
	return `${String(numericPart).padStart(3, "0")}${letter(first)}${letter(second)}${letter(third)}`;
}

export function formatWhen(unixSecs: number): string {
	return new Date(unixSecs * 1000).toLocaleDateString(undefined, {
		month: "short",
		day: "numeric",
		hour: "2-digit",
		minute: "2-digit",
	});
}
