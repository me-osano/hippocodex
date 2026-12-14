// App updates via tauri-plugin-updater (signed GitHub Releases
// latest.json). Offline-first stance: checks only run when the user
// asks (Settings → About) or has explicitly enabled the startup
// check; both call into here. See docs/RELEASING.md.
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

export interface UpdateInfo {
	version: string;
	notes?: string;
}

let pending: Update | null = null;

/** Check for a newer signed release. Returns info when one exists. */
export async function checkForUpdate(): Promise<UpdateInfo | null> {
	let update: Update | null;
	try {
		update = await check({ timeout: 20_000 });
	} catch (cause) {
		const msg = String(cause);
		// The plugin's raw error for a missing/invalid feed is opaque;
		// the common cause is that no release has been published yet
		// (e.g. the repo is still private, so the endpoint 404s).
		if (/valid release JSON|404|not found/i.test(msg)) {
			throw new Error(
				"No published release found yet — the update feed goes live when a version tag is pushed to a public repository",
			);
		}
		throw cause;
	}
	pending = update ?? null;
	return update
		? { version: update.version, notes: update.body ?? undefined }
		: null;
}

export function hasPendingUpdate(): boolean {
	return pending !== null;
}

/** Download + install the pending update, then relaunch into it. */
export async function downloadAndInstallUpdate(
	onProgress?: (percent: number) => void,
): Promise<void> {
	if (!pending) throw new Error("No update has been checked yet.");
	let total = 0;
	let downloaded = 0;
	await pending.downloadAndInstall((event) => {
		if (event.event === "Started") {
			total = event.data.contentLength ?? 0;
		} else if (event.event === "Progress") {
			downloaded += event.data.chunkLength;
			if (total > 0) onProgress?.(Math.min(100, Math.round((downloaded / total) * 100)));
		} else if (event.event === "Finished") {
			onProgress?.(100);
		}
	});
	await relaunch();
}
