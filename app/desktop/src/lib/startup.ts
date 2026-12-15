// Startup behaviour (Settings → Appearance → Startup): launch at
// login (hidden in the tray, via tauri-plugin-autostart with the
// --autostart arg) and close-to-tray. Both default off — offline
// first means no resident process unless the user asks for one.

export interface StartupSettings {
	launchAtLogin: boolean;
	closeToTray: boolean;
}

export const STARTUP_STORAGE_KEY = "hippocodex.startup.v1";

export const DEFAULT_STARTUP_SETTINGS: StartupSettings = {
	launchAtLogin: false,
	closeToTray: false,
};

export function readStartupSettings(): StartupSettings {
	try {
		const raw = window.localStorage.getItem(STARTUP_STORAGE_KEY);
		if (!raw) return { ...DEFAULT_STARTUP_SETTINGS };
		const value = JSON.parse(raw) as Partial<StartupSettings>;
		return {
			launchAtLogin: value.launchAtLogin === true,
			closeToTray: value.closeToTray === true,
		};
	} catch {
		return { ...DEFAULT_STARTUP_SETTINGS };
	}
}

export function persistStartupSettings(settings: StartupSettings): void {
	try {
		window.localStorage.setItem(STARTUP_STORAGE_KEY, JSON.stringify(settings));
	} catch {
		// Storage may be unavailable; the in-memory choice still applies.
	}
}
