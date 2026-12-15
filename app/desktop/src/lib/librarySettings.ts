// Library behaviour settings (Settings → Library), persisted in
// localStorage like the startup settings and mirrored to the backend
// (`set_convert_pptx_on_import`) so import paths can act on them.

export interface LibrarySettings {
	/** Store imported presentations as LibreOffice-converted PDFs
	 *  (when LibreOffice is detected) instead of the original .pptx. */
	convertPptxToPdfOnImport: boolean;
}

export const LIBRARY_STORAGE_KEY = "hippocodex.library.v1";

export const DEFAULT_LIBRARY_SETTINGS: LibrarySettings = {
	convertPptxToPdfOnImport: true,
};

export function readLibrarySettings(): LibrarySettings {
	try {
		const raw = window.localStorage.getItem(LIBRARY_STORAGE_KEY);
		if (!raw) return { ...DEFAULT_LIBRARY_SETTINGS };
		const value = JSON.parse(raw) as Partial<LibrarySettings>;
		return {
			convertPptxToPdfOnImport: value.convertPptxToPdfOnImport !== false,
		};
	} catch {
		return { ...DEFAULT_LIBRARY_SETTINGS };
	}
}

export function persistLibrarySettings(settings: LibrarySettings): void {
	try {
		window.localStorage.setItem(LIBRARY_STORAGE_KEY, JSON.stringify(settings));
	} catch {
		// Storage may be unavailable; the in-memory choice still applies.
	}
}
