<script lang="ts">
	import { onMount, onDestroy, untrack } from "svelte";
	import { currentMonitor, getCurrentWindow, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/window";
	import { invoke } from "@tauri-apps/api/core";
	import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
	import { listen } from "@tauri-apps/api/event";
	import {
		addDocumentToCollection,
		addTagToDocument,
		closeDocument,
		createCollection,
		createTag,
		deleteCollection,
		deleteDocument,
		deleteTag,
		deleteWorkspace as deleteWorkspaceCmd,
		emptyTrash,
		ensureWorkspace as ensureWorkspaceCmd,
		engineStatus,
		exportBundle,
		exportBundleDialog,
		exportDocument,
		exportDocumentDialog,
		importBundle,
		importBundleDialog,
		importDocument,
		importFiles,
		listCollections,
		pickDirectoryDialog,
		scanImportFolder,
		listJobs,
		listLibrary,
		listTags,
		openAnyDocument,
		openDocument,
		openDocumentDialog,
		openDocumentsDialog,
		openLibraryDocument as openLibraryDocumentCmd,
		previewImport,
		removeDocumentFromCollection,
		removeTagFromDocument,
		renameCollection,
		renameDocument,
		renameTag,
		restoreDocument,
		searchFacets,
		searchLibrary,
		ocrStatus,
		setOcrLanguage,
		deleteNote,
		listNotes,
		getNote,
		getDocumentPageText,
		listTrashedNotes,
		restoreNote,
		createNote,
		ensureDocumentNoteId,
		loadAvatar,
		pickAvatarDialog,
		rebuildSearchIndex,
		verifyLibraryStorage,
		getStorageUsage,
		switchWorkspace as switchWorkspaceCmd,
		changeVaultPassphrase as changeVaultPassphraseCmd,
		encryptCurrentWorkspace as encryptCurrentWorkspaceCmd,
		lockVault as lockVaultCmd,
		prepareForExit,
		unlockVault as unlockVaultCmd,
		vaultStatus as vaultStatusCmd,
		trashDocument,
		type VaultStatus,
		type DocumentInfo,
		type ImportPreviewItem,
		type ImportReport,
		type LibraryDocument,
		type LibraryOpenResult,
		type OpenFileResult,
		type OpenResult,
		type NoteSummary,
		type ReadingPosition,
	} from "./lib/api";
	import Titlebar from "./components/shell/Titlebar.svelte";
	import AddWorkspaceDialog from "./components/dialogs/AddWorkspaceDialog.svelte";
	import FocusModeButton from "./components/shared/FocusModeButton.svelte";
	import Icon from "./components/shared/Icons.svelte";
	import PasswordInput from "./components/shared/PasswordInput.svelte";
	import { checkForUpdate } from "./lib/updater";
	import TooltipButton from "./components/shared/TooltipButton.svelte";
	import Sidebar from "./components/shell/Sidebar.svelte";
	import HomeView from "./components/shell/HomeView.svelte";
	import PdfReader from "./components/reader/PdfReader.svelte";
	import LibraryView from "./components/library/LibraryView.svelte";
	import ImportDialog from "./components/dialogs/ImportDialog.svelte";
	import type { ImportProgress } from "./components/dialogs/ImportDialog.svelte";
	import HippobundleDialog from "./components/dialogs/HippobundleDialog.svelte";
	import type { HippobundleExportResult } from "./components/dialogs/HippobundleDialog.svelte";
	import SplitPicker from "./components/shell/SplitPicker.svelte";
	import ShortcutHelp from "./components/shell/ShortcutHelp.svelte";
	import ChangelogWizard from "./components/dialogs/ChangelogWizard.svelte";
	import {
		changelogSince,
		markChangelogSeen,
		readSeenVersion,
		type ChangelogEntry,
	} from "./lib/changelog";
	import { getVersion } from "@tauri-apps/api/app";
	import { MAX_NOTIFICATIONS, type AppNotification } from "./lib/notifications";
	import CommandPalette from "./components/shell/CommandPalette.svelte";
	import UnsavedChangesDialog from "./components/dialogs/UnsavedChangesDialog.svelte";
	import type { PaletteEntry } from "./components/shell/CommandPalette.svelte";
	import {
		activeWorkspace as resolveActiveWorkspace,
		persistIdentity,
		readIdentity,
		type LocalIdentity,
	} from "./lib/identity";
	import {
		applyAppearance,
		persistAppearance,
		persistNotesSettings,
		readAppearance,
		readNotesSettings,
		type Appearance,
		type NotesSettings,
	} from "./lib/theme";
	import { rasterizeDefaultAvatar, type DefaultAvatar } from "./lib/avatars";
	import { basename, clamp, formatRelativeDate, libraryDisplayName, stripExtension } from "./lib/format";
	import { WELCOME_MARKDOWN, WELCOME_NOTE_ID } from "./lib/welcome";
	import {
		applyTextScale,
		nextTextScale,
		persistTextScale,
		readTextScale,
	} from "./lib/textScale";
	import {
		applyUiFont,
		persistUiFont,
		readUiFont,
		type UiFontId,
	} from "./lib/fonts";
	import { persistStartupSettings, readStartupSettings, type StartupSettings } from "./lib/startup";
	import {
		persistLibrarySettings,
		readLibrarySettings,
		type LibrarySettings,
	} from "./lib/librarySettings";
	import {
		addExternalRecent,
		clearExternalRecents,
		loadExternalRecents,
		removeExternalRecent,
		type ExternalRecent,
	} from "./lib/recents";

	import "./styles/shell.css";

	type View = "home" | "reader" | "library" | "trash" | "document" | "tools" | "notes";
	type ToastTone = "info" | "error";

	/** Shell sections that get their own titlebar tab once visited.
	 *  Notes is a navigation target only — it never gets a standalone
	 *  section tab, because notes always open as a specific note tab. */
	type SectionView = "library" | "trash" | "tools" | "notes";
	/** The first tab slot mirrors section navigation: it can show Home
	 *  or a section (never Notes), changing in place as the user
	 *  navigates from it. Documents never open *into* the first tab. */
	type FirstTabSection = "home" | "library" | "trash" | "tools";
	const SECTION_LABELS: Record<SectionView, string> = {
		library: "Library",
		trash: "Trash",
		tools: "Tools",
		notes: "Notes",
	};

	interface AppTab {
		id: string;
		kind: "home" | "document" | "note" | "section";
		label: string;
		document?: DocumentInfo;
		noteId?: string;
		section?: SectionView;
	}

	const SIDEBAR_WIDTH_KEY = "hippocodex.sidebar.width.v1";
	const SIDEBAR_OPEN_KEY = "hippocodex.sidebar.open.v1";
	const RECENTS_HIDDEN_KEY = "hippocodex.recents.hidden.v1";
	const WINDOW_STATE_KEY = "hippocodex.window-state.v1";

	function readStoredNumber(key: string, fallback: number): number {
		try {
			const raw = window.localStorage.getItem(key);
			const value = raw ? Number.parseFloat(raw) : Number.NaN;
			return Number.isFinite(value) ? value : fallback;
		} catch {
			return fallback;
		}
	}

	function readStoredBool(key: string, fallback: boolean): boolean {
		try {
			const raw = window.localStorage.getItem(key);
			return raw === "true" ? true : raw === "false" ? false : fallback;
		} catch {
			return fallback;
		}
	}

	interface StoredWindowState {
		width: number;
		height: number;
		x: number;
		y: number;
		maximized: boolean;
	}

	function readStoredWindowState(): StoredWindowState | null {
		try {
			const raw = window.localStorage.getItem(WINDOW_STATE_KEY);
			if (!raw) return null;
			const parsed: unknown = JSON.parse(raw);
			if (!parsed || typeof parsed !== "object") return null;
			const value = parsed as Partial<StoredWindowState>;
			const numbers = [value.width, value.height, value.x, value.y];
			if (!numbers.every((item) => typeof item === "number" && Number.isFinite(item))) {
				return null;
			}
			return {
				width: value.width as number,
				height: value.height as number,
				x: value.x as number,
				y: value.y as number,
				maximized: value.maximized === true,
			};
		} catch {
			return null;
		}
	}

	function persistWindowStateValue(state: StoredWindowState) {
		try {
			window.localStorage.setItem(WINDOW_STATE_KEY, JSON.stringify(state));
		} catch {
			/* storage may be unavailable */
		}
	}

	type AppWindow = ReturnType<typeof getCurrentWindow>;
	let windowStateTimer: ReturnType<typeof setTimeout> | undefined;
	let windowCloseFlushed = false;

	async function persistWindowStateNow(win: AppWindow) {
		try {
			const previous = readStoredWindowState();
			const maximized = await win.isMaximized();
			const fullscreen = await win.isFullscreen();
			if (maximized || fullscreen) {
				// Geometry while maximized/fullscreen is the screen's, not the
				// window's; keep the last normal geometry and only record the flag.
				persistWindowStateValue({
					width: previous?.width ?? 1280,
					height: previous?.height ?? 840,
					x: previous?.x ?? 0,
					y: previous?.y ?? 0,
					maximized,
				});
				return;
			}
			const size = await win.outerSize();
			const position = await win.outerPosition();
			// A hidden window (close-to-tray race) may report 0 geometry;
			// never overwrite the last good normal geometry with zeros.
			persistWindowStateValue({
				width: size.width > 0 ? size.width : (previous?.width ?? 1280),
				height: size.height > 0 ? size.height : (previous?.height ?? 840),
				x: size.width > 0 ? position.x : (previous?.x ?? 0),
				y: size.width > 0 ? position.y : (previous?.y ?? 0),
				maximized: false,
			});
		} catch (cause) {
			console.error("Failed to persist window state:", cause);
		}
	}

	function scheduleWindowStateSave(win: AppWindow) {
		clearTimeout(windowStateTimer);
		windowStateTimer = setTimeout(() => {
			void persistWindowStateNow(win);
		}, 400);
	}

	async function restoreWindowState(win: AppWindow) {
		const saved = readStoredWindowState();
		if (!saved) return;
		try {
			let { width, height, x, y } = saved;
			const monitor = await currentMonitor().catch(() => null);
			if (monitor) {
				const monitorWidth = monitor.size.width;
				const monitorHeight = monitor.size.height;
				width = clamp(width, 760, Math.max(760, monitorWidth));
				height = clamp(height, 520, Math.max(520, monitorHeight));
				// Keep a usable part of the window onscreen if its monitor changed.
				x = clamp(x, monitor.position.x - width + 160, monitor.position.x + monitorWidth - 160);
				y = clamp(y, monitor.position.y, monitor.position.y + monitorHeight - 48);
			} else {
				width = clamp(width, 760, 7680);
				height = clamp(height, 520, 4320);
			}
			await Promise.all([
				win.setSize(new PhysicalSize(width, height)),
				win.setPosition(new PhysicalPosition(x, y)),
			]);
			if (saved.maximized) {
				await win.maximize();
				windowMaximized = true;
			}
		} catch (cause) {
			console.error("Failed to restore window state:", cause);
		}
	}

	function readHiddenRecents(): string[] {
		try {
			const raw = window.localStorage.getItem(RECENTS_HIDDEN_KEY);
			const parsed: unknown = raw ? JSON.parse(raw) : [];
			return Array.isArray(parsed) ? parsed.filter((item): item is string => typeof item === "string") : [];
		} catch {
			return [];
		}
	}

	let appearance = $state(readAppearance());
	// Session-only tab-strip visibility: explicit "open in new tab /
	// split" actions reveal the strip without rewriting the persisted
	// Show-document-tabs setting (which defaults to disabled).
	let tabsForceVisible = $state(false);
	const tabsVisible = $derived(appearance.showTabs || tabsForceVisible);
	let notesSettings = $state<NotesSettings>(readNotesSettings());
	let settingsOpen = $state(false);
	let textScale = $state(readTextScale());
	let uiFont = $state<UiFontId>(readUiFont());
	let startup = $state<StartupSettings>(readStartupSettings());
	let librarySettings = $state<LibrarySettings>(readLibrarySettings());

	// Lazy screens (docs/PERFORMANCE.md): heavy views load on first
	// use, then warm at idle ~1.5s after launch so a first open is
	// fast without paying their parse cost at cold start.
	let NotesViewComp =
		$state<(typeof import("./components/notes/NotesView.svelte"))["default"] | null>(null);
	let DocumentViewComp =
		$state<(typeof import("./components/reader/DocumentView.svelte"))["default"] | null>(null);
	let ToolsViewComp =
		$state<(typeof import("./components/tools/ToolsView.svelte"))["default"] | null>(null);
	let SettingsPanelComp =
		$state<(typeof import("./components/shell/SettingsPanel.svelte"))["default"] | null>(null);
	async function loadNotesView() {
		if (!NotesViewComp) {
			try {
				NotesViewComp = (await import("./components/notes/NotesView.svelte")).default;
			} catch { /* chunk load failed; retry on next need */ }
		}
	}
	async function loadDocumentView() {
		if (!DocumentViewComp) {
			try {
				DocumentViewComp = (await import("./components/reader/DocumentView.svelte")).default;
			} catch { /* chunk load failed; retry on next need */ }
		}
	}
	async function loadToolsView() {
		if (!ToolsViewComp) {
			try {
				ToolsViewComp = (await import("./components/tools/ToolsView.svelte")).default;
			} catch { /* chunk load failed; retry on next need */ }
		}
	}
	async function loadSettingsPanel() {
		if (!SettingsPanelComp) {
			try {
				SettingsPanelComp = (await import("./components/shell/SettingsPanel.svelte")).default;
			} catch { /* chunk load failed; retry on next need */ }
		}
	}
	$effect(() => {
		if (view === "notes" || splitNoteId) void loadNotesView();
	});
	$effect(() => {
		if (view === "document" || (splitTab && splitTab.kind !== "pdf")) void loadDocumentView();
	});
	$effect(() => {
		if (view === "tools") void loadToolsView();
	});
	$effect(() => {
		if (settingsOpen) void loadSettingsPanel();
	});
	$effect(() => {
		const t = setTimeout(() => {
			const warm = () => {
				void loadNotesView();
				void loadDocumentView();
				void loadToolsView();
				void loadSettingsPanel();
			};
			if ("requestIdleCallback" in window)
				window.requestIdleCallback(warm, { timeout: 4000 });
			else warm();
		}, 1500);
		return () => clearTimeout(t);
	});

	let ocrLanguages = $state<string[]>([]);
	// Version found by a startup/manual update check (Settings → About
	// offers the install); null when nothing is pending.
	let availableUpdateVersion = $state<string | null>(null);

	function changeAppearance(next: Appearance) {
		const languageChanged = next.ocrLanguage !== appearance.ocrLanguage;
		appearance = next;
		persistAppearance(next);
		if (languageChanged) {
			void setOcrLanguage(next.ocrLanguage).catch((cause) =>
				showToast(String(cause), "error"),
			);
		}
	}

	function changeNotesSettings(next: NotesSettings) {
		notesSettings = next;
		persistNotesSettings(next);
	}

	function changeUiFont(next: UiFontId) {
		uiFont = next;
		persistUiFont(next);
		applyUiFont(next);
	}

	function changeLibrarySettings(next: LibrarySettings) {
		librarySettings = next;
		persistLibrarySettings(next);
	}

	// Mirror the Library convert-on-import setting to the backend
	// (initial sync + every change) so import paths can act on it.
	$effect(() => {
		void invoke("set_tool_availability", {
			convertPptxOnImport: librarySettings.convertPptxToPdfOnImport,
			pptxTool: librarySettings.pptxToolEnabled,
			xlsxTool: librarySettings.xlsxToolEnabled,
			wordLibreOffice: librarySettings.wordLibreOfficePreferred,
		}).catch(() => undefined);
	});

	function changeStartup(next: StartupSettings) {
		startup = next;
		persistStartupSettings(next);
		const syncOs = next.launchAtLogin ? enableAutostart() : disableAutostart();
		void syncOs.catch((cause) => showToast(String(cause), "error"));
		void invoke("set_tray_enabled", {
			enabled: next.launchAtLogin || next.closeToTray,
			closeToTray: next.closeToTray,
		}).catch(() => undefined);
	}

	function stepTextScale(direction: 1 | -1) {
		textScale = nextTextScale(textScale, direction);
		persistTextScale(textScale);
	}

	$effect(() => {
		void applyTextScale(textScale);
	});
	let identity = $state<LocalIdentity>(readIdentity());
	let activeWorkspace = $derived(resolveActiveWorkspace(identity));

	let view = $state<View>("home");
	// Multi-tab documents (previous-build parity): every opened document
	// lives in docTabs; doc/fileDoc/position are projections of the
	// active tab. splitTabId references the tab shown in the split pane.
	type DocTab =
		| { id: string; kind: "pdf"; info: DocumentInfo; position: ReadingPosition | null; managed: boolean }
		| { id: string; kind: "file"; file: OpenFileResult };
	let docTabs = $state<DocTab[]>([]);
	let activeDocTabId = $state<string | null>(null);
	let splitTabId = $state<string | null>(null);
	// Split other half can also be a note, or empty (picker). Exactly
	// one of splitTabId / splitNoteId / splitOpenEmpty is set at a time
	// (helpers below maintain the invariant); the titlebar renders the
	// pair as ONE merged tab ("A | B"). The pair may also be anchored
	// on the Notes workspace (notes + notes, or notes + document):
	// splitPrimaryNoteId then holds the primary (left) note and the
	// right pane reuses splitTabId / splitNoteId / splitOpenEmpty.
	let splitPrimaryNoteId = $state<string | null>(null);
	let splitPrimaryNoteLabel = $state("");
	let splitNoteId = $state<string | null>(null);
	let splitNoteLabel = $state("");
	let splitOpenEmpty = $state(false);
	let splitNotes = $state<NoteSummary[]>([]);
	const hasSplit = $derived(
		splitPrimaryNoteId !== null || splitTabId !== null || splitNoteId !== null || splitOpenEmpty,
	);
	// A split pair exists on the Notes workspace (left = notes list +
	// editor for splitPrimaryNoteId, right = the split pane).
	const notesSplit = $derived(view === "notes" && splitPrimaryNoteId !== null);

	function setSplitDoc(id: string) {
		splitTabId = id;
		splitNoteId = null;
		splitNoteLabel = "";
		splitOpenEmpty = false;
	}

	/** Anchor a split pair on the Notes workspace: the given note is
	 *  the primary (left) surface; the right pane starts empty
	 *  (picker) unless a side was already chosen. */
	function setSplitPrimaryNote(id: string, label?: string) {
		splitPrimaryNoteId = id;
		if (label) splitPrimaryNoteLabel = label;
		if (splitTabId === null && splitNoteId === null) splitOpenEmpty = true;
	}
	function setSplitNote(id: string, label: string) {
		splitTabId = null;
		splitNoteId = id;
		splitNoteLabel = label;
		splitOpenEmpty = false;
	}

	/** Open `noteId` beside the current surface: beside the primary
	 *  document when one is showing, otherwise beside the current
	 *  note in the Notes workspace (notes + notes split). A no-op
	 *  when the note is already the side pane / primary. */
	function openNoteInSplit(noteId: string, label: string) {
		ensureTabsEnabled();
		if (splitNoteId === noteId) return;
		const primaryNote = activeNoteTabId
			? (noteTabs.find((t) => t.id === activeNoteTabId)?.noteId ?? null)
			: null;
		if (hasPrimaryDocument) {
			setSplitNote(noteId, label);
			return;
		}
		if (view === "notes" && primaryNote && primaryNote !== noteId) {
			setSplitPrimaryNote(
				primaryNote,
				noteTabs.find((t) => t.noteId === primaryNote)?.label,
			);
			setSplitNote(noteId, label);
			return;
		}
		// No primary surface yet: the note becomes the split's left
		// half with an empty (picker) right half.
		setSplitPrimaryNote(noteId, label);
		pendingNoteFocus = { id: noteId, nonce: Date.now() };
		view = "notes";
	}
	function clearSplit() {
		splitTabId = null;
		splitPrimaryNoteId = null;
		splitPrimaryNoteLabel = "";
		splitNoteId = null;
		splitNoteLabel = "";
		splitOpenEmpty = false;
	}
	// Note tabs (previous-build parity): "Open in new tab" on a note row
	// opens a titlebar tab targeted at that note.
	let noteTabs = $state<Array<{ id: string; noteId: string; label: string }>>([]);
	// Sections visited this session, in visit order — each gains a
	// titlebar tab (changing section/view shows in tabs), closable like
	// any other tab. Reset on workspace switch.
	let visitedSections = $state<SectionView[]>([]);
	// What the first tab slot currently shows (section-changing first
	// tab; see FirstTabSection). The slot's section is never also in
	// visitedSections.
	let firstTabSection = $state<FirstTabSection>("home");
	// Extra Home tabs from the titlebar "+" (each is its own tab shell
	// showing the default Home view; the base "home" tab always exists).
	let extraHomeTabs = $state<string[]>([]);
	let homeTabSeq = 0;
	let activeHomeTabId = $state<string | null>(null);
	let activeNoteTabId = $state<string | null>(null);
	let workerDocId: string | null = null;
	const activeDocTab = $derived(docTabs.find((t) => t.id === activeDocTabId) ?? null);
	const splitTab = $derived(docTabs.find((t) => t.id === splitTabId) ?? null);
	const doc = $derived(activeDocTab?.kind === "pdf" ? activeDocTab.info : null);
	const fileDoc = $derived(activeDocTab?.kind === "file" ? activeDocTab.file : null);
	const docInLibrary = $derived(
		activeDocTab
			? activeDocTab.kind === "pdf"
				? activeDocTab.managed
				: activeDocTab.file.in_library
			: false,
	);
	const position = $derived(activeDocTab?.kind === "pdf" ? activeDocTab.position : null);
	let hiddenRecentIds = $state<string[]>(readHiddenRecents());
	// Recents = library documents (by last_opened_at) merged with
	// external opens tracked in localStorage (see lib/recents.ts).
	// External entries whose hash is now in the library are dropped in
	// favour of the library entry.
	let externalRecents = $state<ExternalRecent[]>(loadExternalRecents());

	let libraryDocs = $state<LibraryDocument[]>([]);
	let trashedNotes = $state<NoteSummary[]>([]);
	let notesSyncVersion = $state(0);
	// Library document id → collection names (notes list filter).
	const noteDocumentCollections = $derived.by(() => {
		const map: Record<string, string[]> = {};
		for (const d of libraryDocs) {
			if (d.collections.length > 0) map[d.id] = d.collections;
		}
		return map;
	});
	// Library document id → display metadata (note Properties dialog).
	const noteDocumentMeta = $derived.by(() => {
		const map: Record<string, import("./components/notes/NotePropertiesDialog.svelte").LinkedDocumentMeta> =
			{};
		for (const d of libraryDocs) {
			map[d.id] = {
				title: libraryDisplayName(d),
				originalName: d.original_name,
				kind: d.kind,
				collections: d.collections,
				tags: d.tags,
				fileSize: d.file_size,
			};
		}
		return map;
	});
	let visibleRecents = $derived.by<DocumentInfo[]>(() => {
		const libEntries: DocumentInfo[] = libraryDocs
			.filter((d) => d.deleted_at_unix == null)
			.map((d) => ({
				id: d.id,
				title: libraryDisplayName(d),
				author: d.author,
				page_count: d.page_count,
				page_sizes: [],
				needs_password: d.needs_password,
				source_path: null,
				kind: d.kind,
				opened_at: d.last_opened_at,
				external_path: null,
			}));
		const libHashes = new Set(libEntries.map((d) => d.id));
		const extEntries: DocumentInfo[] = externalRecents
			.filter((e) => !libHashes.has(e.hash))
			.map((e) => ({
				id: e.id,
				title: e.name,
				author: null,
				page_count: e.pageCount,
				page_sizes: [],
				needs_password: false,
				source_path: e.path,
				kind: e.kind,
				opened_at: Math.floor(e.openedAt / 1000),
				external_path: e.path,
			}));
		return [...libEntries, ...extEntries]
			.sort((a, b) => (b.opened_at ?? 0) - (a.opened_at ?? 0))
			.filter((item) => !hiddenRecentIds.includes(item.id))
			.slice(0, 10);
	});
	let collectionsList = $state<Array<{ id: string; name: string }>>([]);
	let tagsList = $state<Array<{ id: string; name: string }>>([]);
	let libraryBusy = $state(false);
	let importDialogOpen = $state(false);
	let importItems = $state<ImportPreviewItem[]>([]);
	let importProgress = $state<ImportProgress | null>(null);
	let hippobundleOpen = $state(false);
	let paletteOpen = $state(false);
	let shortcutsOpen = $state(false);
	// Post-update changelog wizard: shown on the first launch whose
	// version differs from the last-seen one (see lib/changelog).
	let changelogOpen = $state(false);
	let changelogEntries = $state<ChangelogEntry[]>([]);
	let changelogVersion = $state("");

	async function checkChangelogWizard() {
		let current = "";
		try {
			current = await getVersion();
		} catch {
			// Non-Tauri preview: mirror tauri.conf's version.
			current = "0.3.6";
		}
		if (!current) return;
		changelogVersion = current;
		const seen = readSeenVersion();
		const entries = changelogSince(seen, current);
		if (!entries.length) {
			// Up to date (or downgrade): record silently, no wizard.
			if (seen !== current) markChangelogSeen(current);
			return;
		}
		changelogEntries = entries;
		changelogOpen = true;
	}

	function finishChangelogWizard() {
		if (changelogVersion) markChangelogSeen(changelogVersion);
		changelogOpen = false;
		changelogEntries = [];
	}

	/** Reopen the changelog wizard for the running version
	 *  (Settings → About \u2192 What's new). */
	async function showWhatsNew() {
		let current = changelogVersion;
		if (!current) {
			try {
				current = await getVersion();
			} catch {
				current = "0.3.6";
			}
		}
		const entries = changelogSince(null, current);
		if (!entries.length) {
			showToast(`Hippocodex ${current} \u2014 no release highlights on file.`, "info");
			return;
		}
		changelogVersion = current;
		changelogEntries = entries;
		changelogOpen = true;
	}
	let pendingNoteFocus = $state<{ id: string; nonce: number } | null>(null);

	// Unsaved-note guard (previous-build parity): leaving the Notes
	// workspace, opening a document, switching workspace, or closing
	// the window with a dirty draft asks Save / Don't save / Cancel.
	let notesDirty = $state(false);
	let notesDirtyLabel = $state("Untitled note");
	let noteSaver = $state<{ save: () => Promise<boolean>; discard: () => void } | null>(null);
	let pendingNoteClose = $state<(() => void) | null>(null);
	let noteSaveBusy = $state(false);

	/** True when the action must wait for the unsaved-changes dialog. */
	function deferForUnsaved(action: () => void): boolean {
		if (view === "notes" && notesDirty && noteSaver) {
			pendingNoteClose = action; // latest navigation wins
			return true;
		}
		return false;
	}

	function guardNoteClose(action: () => void) {
		if (!deferForUnsaved(action)) action();
	}

	async function savePendingNoteClose() {
		const action = pendingNoteClose;
		const saver = noteSaver;
		if (!action || !saver) return;
		noteSaveBusy = true;
		try {
			if (await saver.save()) {
				pendingNoteClose = null;
				notesDirty = false;
				action();
			}
		} finally {
			noteSaveBusy = false;
		}
	}

	function discardPendingNoteClose() {
		const action = pendingNoteClose;
		pendingNoteClose = null;
		noteSaver?.discard();
		notesDirty = false;
		action?.();
	}

	/**
	 * Place an opened note in the tab strip. Default opens reuse the
	 * current note tab slot (changing notes in the Notes view changes
	 * the note in the current tab); an explicit "Open in new tab"
	 * appends its own tab instead. A note that already has a tab
	 * simply activates it.
	 */
	function upsertNoteTab(noteId: string, label: string, opts?: { newTab?: boolean }) {
		const tid = `note-${noteId}`;
		const existing = noteTabs.find((t) => t.id === tid);
		if (existing) {
			if (existing.label !== label) {
				noteTabs = noteTabs.map((t) => (t.id === tid ? { ...t, label } : t));
			}
			activeNoteTabId = tid;
			return;
		}
		if (!opts?.newTab && activeNoteTabId && noteTabs.some((t) => t.id === activeNoteTabId)) {
			noteTabs = noteTabs.map((t) =>
				t.id === activeNoteTabId ? { id: tid, noteId, label } : t,
			);
			activeNoteTabId = tid;
			return;
		}
		noteTabs = [...noteTabs, { id: tid, noteId, label }];
		activeNoteTabId = tid;
	}

	/** "Open in notes" from a library Markdown document's toolbar:
	 *  resolve (registering if needed) its linked editable note. */
	async function openDocumentNote(documentId: string) {
		try {
			const noteId = await ensureDocumentNoteId(documentId);
			if (!noteId) {
				showToast("This Markdown file is too large to open as a note.", "error");
				return;
			}
			openNoteById(noteId);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	/** Library heading "New note": create an untitled note and open it. */
	async function handleNewNoteFromLibrary() {
		try {
			const id =
				typeof crypto !== "undefined" && "randomUUID" in crypto
					? crypto.randomUUID()
					: `note-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
			const note = await createNote(id, "# Untitled\n\n");
			openNoteById(note.id);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	function openNoteById(id: string) {
		pendingNoteFocus = { id, nonce: Date.now() };
		view = "notes";
		if (noteTabs.some((t) => t.noteId === id)) {
			activeNoteTabId = `note-${id}`;
			return;
		}
		void listNotes()
			.then((notes) => {
				const n = notes.find((x) => x.id === id);
				upsertNoteTab(id, n?.title || "Untitled note");
			})
			.catch(() => upsertNoteTab(id, "Untitled note"));
	}

	function toggleShortcuts() {
		if (shortcutsOpen) {
			shortcutsOpen = false;
			return;
		}
		settingsOpen = false;
		shortcutsOpen = true;
	}
	// Bundle awaiting its passphrase (encrypted-import retry without
	// re-picking the file).
	let pendingBundlePath = $state<string | null>(null);
	let pendingGotoPage: number | null = null;
	// Search-hit target page for file (non-PDF) tabs, consumed by
	// the presentation viewer to scroll to the responsible slide.
	let fileInitialPage = $state<number | null>(null);
	const libraryCount = $derived(
		libraryDocs.filter((item) => item.deleted_at_unix === null).length,
	);
	const trashCount = $derived(libraryDocs.length - libraryCount);

	// Seed the shipped Welcome.md as the first note of each workspace,
	// once it is unlocked and opened. A per-workspace localStorage flag
	// makes it one-time: afterwards the note is an ordinary note, so
	// editing or deleting it sticks across restarts.
	let welcomeSeededFor: string | null = null;
	$effect(() => {
		const workspaceId = activeWorkspace.id;
		if (vaultLocked || welcomeSeededFor === workspaceId) return;
		const flagKey = `hippocodex.welcomeSeeded.v1.${workspaceId}`;
		try {
			if (window.localStorage.getItem(flagKey)) {
				welcomeSeededFor = workspaceId;
				return;
			}
		} catch {
			/* storage unavailable: fall through to the note-list check */
		}
		welcomeSeededFor = workspaceId;
		void (async () => {
			try {
				const notes = await listNotes();
				if (!notes.some((n) => n.id === WELCOME_NOTE_ID)) {
					await createNote(WELCOME_NOTE_ID, WELCOME_MARKDOWN);
				}
				try {
					window.localStorage.setItem(flagKey, "1");
				} catch {
					/* flag is best-effort alongside the in-memory guard */
				}
			} catch {
				// Best-effort seed; a failed run retries next activation.
				if (welcomeSeededFor === workspaceId) welcomeSeededFor = null;
			}
		})();
	});

	let focusMode = $state(false);
	let addWorkspaceOpen = $state(false);
	let vault = $state<VaultStatus | null>(null);
	let vaultPassphrase = $state("");
	let vaultError = $state<string | null>(null);
	let vaultBusy = $state(false);
	let vaultInputEl: HTMLInputElement | null = $state(null);
	const vaultLocked = $derived(!!vault?.locked);
	$effect(() => {
		if (!vaultLocked) return;
		const frame = requestAnimationFrame(() => vaultInputEl?.focus());
		return () => cancelAnimationFrame(frame);
	});
	let sidebarOpen = $state(readStoredBool(SIDEBAR_OPEN_KEY, true));
	let sidebarWidth = $state(
		Math.min(480, Math.max(240, readStoredNumber(SIDEBAR_WIDTH_KEY, 286))),
	);
	let windowMaximized = $state(false);
	let busy = $state(false);
	let dropActive = $state(false);
	let passwordPath = $state<string | null>(null);
	let passwordLibraryId = $state<string | null>(null);
	let passwordInput = $state("");
	let passwordError = $state<string | null>(null);
	let passwordInputEl: HTMLInputElement | null = $state(null);
	let toast = $state<{ message: string; tone: ToastTone } | null>(null);

	let toastTimer: ReturnType<typeof setTimeout> | undefined;

	let notifications = $state<AppNotification[]>([]);
	let notificationsOpen = $state(false);
	let noticeSeq = 0;

	function showToast(message: string, tone: ToastTone = "info") {
		toast = { message, tone };
		noticeSeq += 1;
		notifications = [
			{ id: noticeSeq, message, tone, at: Date.now() },
			...notifications,
		].slice(0, MAX_NOTIFICATIONS);
		clearTimeout(toastTimer);
		toastTimer = setTimeout(() => (toast = null), tone === "error" ? 7000 : 4000);
	}

	/** Tab/pane display name for a document tab: the library display
	 *  name (user rename, else original filename) for managed docs;
	 *  metadata title / basename for external previews. */
	function docTabLabel(t: DocTab): string {
		const libId = t.kind === "pdf" ? t.info.id : t.file.document_id;
		const lib = libraryDocs.find((d) => d.id === libId);
		if (lib) return libraryDisplayName(lib);
		return t.kind === "pdf"
			? (t.info.title ?? t.info.source_path?.split("/").pop() ?? "Document")
			: (t.file.title ?? stripExtension(t.file.path.split("/").pop() ?? "Document"));
	}

	// Section navigation reuses the current tab (previous-build
	// placeSection parity): arriving at a section while a section tab is
	// active replaces that slot in place; arriving from a document/note
	// tab reuses the target's existing slot or appends a new one so the
	// document stays available. Keyed on view *changes* only — a
	// document opened from a section may take over that section's tab
	// (see placeDocTab), which must not be instantly re-added.
	// Explicit tab clicks set suppressSectionReplace so activating a
	// tab never rewrites the strip.
	let lastViewForSectionTab: View | null = null;
	let suppressSectionReplace = false;
	$effect(() => {
		const entered = view;
		if (entered === lastViewForSectionTab) return;
		const prev = lastViewForSectionTab;
		lastViewForSectionTab = entered;
		const suppress = suppressSectionReplace;
		suppressSectionReplace = false;
		const isSection = (v: View | null): v is SectionView =>
			v === "library" || v === "trash" || v === "tools" || v === "notes";
		const prevSection: SectionView | null =
			prev === "library" || prev === "trash" || prev === "tools" ? prev : null;
		if (entered === "notes") {
			// No standalone Notes tab: notes always open as a specific
			// note tab, so entering Notes never creates a section slot
			// (and clears any stale one).
			if (visitedSections.includes("notes")) {
				visitedSections = visitedSections.filter((s) => s !== "notes");
			}
			return;
		}
		if (isSection(entered)) {
			if (entered === firstTabSection) {
				// Already the first tab's section: just activate it.
				// (No force-reveal: plain navigation must not show
				// the strip when the setting is disabled.)
				return;
			}
			if (suppress) {
				if (!untrack(() => visitedSections.includes(entered))) {
					visitedSections = [...visitedSections, entered];
				}
				return;
			}
			const wasFirstSlot =
				(prev === "home" && !activeHomeTabId && firstTabSection === "home") ||
				(prevSection !== null && prevSection === firstTabSection);
			if (wasFirstSlot) {
				// The first tab changes section in place.
				firstTabSection = entered;
				visitedSections = visitedSections.filter((s) => s !== entered);
			} else if (prevSection && prevSection !== entered) {
				const at = Math.max(0, visitedSections.indexOf(prevSection));
				const next = visitedSections.filter((s) => s !== entered && s !== prevSection);
				next.splice(Math.min(at, next.length), 0, entered);
				visitedSections = next;
			} else if (prev === "home" && activeHomeTabId) {
				// An extra Home shell is taken over by the new section;
				// the base Home tab always remains.
				const extraHome = activeHomeTabId;
				extraHomeTabs = extraHomeTabs.filter((h) => h !== extraHome);
				activeHomeTabId = null;
				if (!visitedSections.includes(entered)) {
					visitedSections = [...visitedSections, entered];
				}
			} else if (!visitedSections.includes(entered)) {
				visitedSections = [...visitedSections, entered];
			}
			// No force-reveal here either: arriving at a section
			// updates the tab model, but the strip only shows when
			// the setting (or an explicit tab action) allows it.
		} else if (entered === "home" && !suppress) {
			if (prevSection && prevSection === firstTabSection) {
				// The first tab changes back to Home.
				firstTabSection = "home";
			} else if (prevSection) {
				// Home takes over the current section tab's slot.
				visitedSections = visitedSections.filter((s) => s !== prevSection);
			} else if (!activeHomeTabId && firstTabSection !== "home") {
				firstTabSection = "home";
			}
		}
	});

	const tabs = $derived.by<AppTab[]>(() => {
		// First slot: Home, or whichever section it was navigated to.
		const next: AppTab[] =
			firstTabSection === "home"
				? [{ id: "home", kind: "home", label: "Home" }]
				: [
						{
							id: `section-${firstTabSection}`,
							kind: "section",
							label: SECTION_LABELS[firstTabSection],
							section: firstTabSection,
						},
					];
		for (const id of extraHomeTabs) {
			next.push({ id, kind: "home", label: "Home" });
		}
		for (const section of visitedSections) {
			if (section === firstTabSection) continue;
			next.push({
				id: `section-${section}`,
				kind: "section",
				label: SECTION_LABELS[section],
				section,
			});
		}
		const docLabel = docTabLabel;
		for (const t of docTabs) {
			next.push({
				id: t.id,
				kind: "document",
				label: docLabel(t),
				document: t.kind === "pdf" ? t.info : undefined,
			});
		}
		for (const t of noteTabs) {
			next.push({ id: t.id, kind: "note", label: t.label, noteId: t.noteId });
		}
		// Split pair renders as ONE merged tab ("A | B") at the primary's
		// position; the other half's own tab is folded into it.
		if (hasSplit && splitPrimaryNoteId && view === "notes") {
			const primaryTab = noteTabs.find((t) => t.noteId === splitPrimaryNoteId);
			const otherLabel = splitTab
				? splitTitle
				: splitNoteId
					? splitNoteLabel || "Note"
					: "Open…";
			const merged: AppTab = {
				id: "split",
				kind: "note",
				label: `${primaryTab?.label ?? splitPrimaryNoteLabel ?? "Note"} | ${otherLabel}`,
				noteId: splitPrimaryNoteId,
			};
			const otherId = splitTabId ?? (splitNoteId ? `note-${splitNoteId}` : null);
			const filtered = next.filter((t) => t.id !== otherId);
			const at = primaryTab ? filtered.findIndex((t) => t.id === primaryTab.id) : -1;
			if (at >= 0) filtered[at] = merged;
			else filtered.splice(1, 0, merged);
			return filtered;
		}
		if (hasSplit && activeDocTab) {
			const otherLabel = splitTab
				? splitTitle
				: splitNoteId
					? splitNoteLabel || "Note"
					: "Open…";
			const merged: AppTab = {
				id: "split",
				kind: "document",
				label: `${docLabel(activeDocTab)} | ${otherLabel}`,
				document: activeDocTab.kind === "pdf" ? activeDocTab.info : undefined,
			};
			const otherId = splitTabId ?? (splitNoteId ? `note-${splitNoteId}` : null);
			const filtered = next.filter((t) => t.id !== otherId);
			const at = filtered.findIndex((t) => t.id === activeDocTab.id);
			if (at >= 0) filtered[at] = merged;
			else filtered.splice(1, 0, merged);
			return filtered;
		}
		return next;
	});
	const activeTabId = $derived(
		view === "reader" || view === "document"
			? hasSplit
				? "split"
				: (activeDocTabId ?? "home")
			: view === "home"
				? (activeHomeTabId ?? "home")
				: view === "notes"
					? notesSplit
						? "split"
						: (activeNoteTabId ?? "")
					: `section-${view}`,
	);

	/** Explicit "Open in new tab" / "Open in split view" actions reveal
	 *  the tab strip (session-only) so the resulting tab is visible and
	 *  reachable — without flipping the persisted setting, whose
	 *  default stays disabled. Passive navigation (opening views,
	 *  selecting/opening notes or documents) must NOT call this: the
	 *  persisted setting stays authoritative there. */
	function ensureTabsEnabled() {
		tabsForceVisible = true;
	}

	/** Opened notes show in tabs: any note opened/selected in the Notes
	 *  workspace (list click, creation, search deep link) reuses the
	 *  current note tab (see upsertNoteTab); later title edits just
	 *  relabel it. The embedded split-pane instance only relabels —
	 *  it must not hijack the main note tab slot. */
	function onNoteTitleChange(noteId: string, title: string) {
		if (splitPrimaryNoteId && view === "notes" && noteId !== splitNoteId) {
			splitPrimaryNoteId = noteId;
			splitPrimaryNoteLabel = title;
		}
		if (splitNoteId === noteId) {
			splitNoteLabel = title;
			const tid = `note-${noteId}`;
			if (noteTabs.some((t) => t.id === tid && t.label !== title)) {
				noteTabs = noteTabs.map((t) => (t.id === tid ? { ...t, label: title } : t));
			}
			return;
		}
		upsertNoteTab(noteId, title);
	}

	function openNoteInNewTab(noteId: string, label: string) {
		ensureTabsEnabled();
		upsertNoteTab(noteId, label, { newTab: true });
		openNoteById(noteId);
	}
	const accountName = $derived(identity.account.username);

	function setSidebarOpen(value: boolean) {
		sidebarOpen = value;
		try {
			window.localStorage.setItem(SIDEBAR_OPEN_KEY, String(value));
		} catch {
			/* storage may be unavailable */
		}
	}

	const focusEligible = $derived(
		view === "notes" || (view === "reader" && !!doc) || (view === "document" && !!fileDoc),
	);
	// Focus mode only makes sense on a document surface; leaving one
	// (close, palette navigation, tab switch) always exits it.
	$effect(() => {
		if (focusMode && !focusEligible) focusMode = false;
	});

	function toggleFocusMode() {
		if (!focusMode && !focusEligible) return;
		focusMode = !focusMode;
	}

	function toggleSidebar() {
		setSidebarOpen(!sidebarOpen);
	}

	function setSidebarWidth(width: number) {
		sidebarWidth = width;
		try {
			window.localStorage.setItem(SIDEBAR_WIDTH_KEY, String(width));
		} catch {
			/* storage may be unavailable */
		}
	}

	// Recents derive from libraryDocs + externalRecents; refreshing the
	// library is therefore refreshing recents.
	async function refreshRecent() {
		await refreshLibrary();
	}

	function recordExternalRecent(
		documentId: string,
		name: string,
		kind: DocumentInfo["kind"],
		path: string,
		pageCount: number,
	) {
		const hash = documentId.replace(/^external:/, "");
		unhideRecentIds([hash, documentId]);
		externalRecents = addExternalRecent(externalRecents, {
			id: documentId.startsWith("external:") ? documentId : `external:${hash}`,
			hash,
			name,
			kind,
			path,
			pageCount,
			openedAt: Date.now(),
		});
	}

	// Reopening a document always brings it back to Recents, even if it
	// was previously removed/cleared (hidden ids are otherwise sticky).
	function unhideRecentIds(ids: string[]) {
		const next = hiddenRecentIds.filter((id) => !ids.includes(id));
		if (next.length === hiddenRecentIds.length) return;
		hiddenRecentIds = next;
		try {
			window.localStorage.setItem(RECENTS_HIDDEN_KEY, JSON.stringify(next));
		} catch {
			/* storage may be unavailable */
		}
	}

	function removeRecent(id: string) {
		if (externalRecents.some((e) => e.id === id)) {
			externalRecents = removeExternalRecent(externalRecents, id);
			return;
		}
		hiddenRecentIds = [...hiddenRecentIds, id];
		try {
			window.localStorage.setItem(RECENTS_HIDDEN_KEY, JSON.stringify(hiddenRecentIds));
		} catch {
			/* storage may be unavailable */
		}
	}

	function clearRecents() {
		externalRecents = clearExternalRecents();
		hiddenRecentIds = libraryDocs.filter((d) => d.deleted_at_unix == null).map((d) => d.id);
		try {
			window.localStorage.setItem(RECENTS_HIDDEN_KEY, JSON.stringify(hiddenRecentIds));
		} catch {
			/* storage may be unavailable */
		}
	}

	async function refreshLibrary() {
		try {
			const [docs, cols, tgs] = await Promise.all([
				listLibrary(),
				listCollections(),
				listTags(),
			]);
			libraryDocs = docs;
			try {
				const all = await listTrashedNotes();
				// Sidebar section keeps only notes without a library entry
				// of their own (companions); entries list in Trash proper.
				trashedNotes = all.filter((n) => {
					const entryId = n.document_id ?? `note:${n.id}`;
					const d = libraryDocs.find((x) => x.id === entryId);
					return !d || d.kind !== "markdown";
				});
			} catch {
				/* keep previous snapshot */
			}
			try {
				splitNotes = await listNotes();
			} catch {
				/* keep previous snapshot */
			}
			collectionsList = cols.map(([id, name]) => ({ id, name }));
			tagsList = tgs.map(([id, name]) => ({ id, name }));
		} catch {
			/* keep the previous snapshot; the library re-syncs on next refresh */
		}
	}

	/** Notes changed in a NotesView (create/trash/delete/tags): bump the
	 *  sync version so peer Notes instances refresh their lists, and
	 *  refresh shell library state (trashed notes, split picker). */
	function handleNotesChanged() {
		notesSyncVersion += 1;
		void refreshLibrary();
		void listNotes()
			.then((n) => (splitNotes = n))
			.catch(() => {});
	}

	/** Library-side note mutations: library state is already refreshed
	 *  by runLibraryMutation; just bump the version for Notes peers. */
	function bumpNotesSync() {
		notesSyncVersion += 1;
	}

	async function runLibraryMutation(action: () => Promise<void>, success?: string) {
		libraryBusy = true;
		try {
			await action();
			await refreshLibrary();
			if (success) showToast(success);
		} catch (cause) {
			showToast(String(cause), "error");
		} finally {
			libraryBusy = false;
		}
	}

	function restoreTrashedNote(id: string) {
		void runLibraryMutation(() => restoreNote(id), "Note restored.").then(() =>
			bumpNotesSync(),
		);
	}
	function deleteForeverNote(id: string) {
		void runLibraryMutation(() => deleteNote(id), "Note deleted permanently.").then(() =>
			bumpNotesSync(),
		);
	}

	function trashLibraryDocument(id: string) {
		void runLibraryMutation(() => trashDocument(id), "Moved to trash.").then(() =>
			bumpNotesSync(),
		);
	}

	function restoreLibraryDocument(id: string) {
		void runLibraryMutation(() => restoreDocument(id), "Restored to library.").then(() =>
			bumpNotesSync(),
		);
	}

	function deleteForeverDocument(id: string) {
		void runLibraryMutation(() => deleteDocument(id), "Deleted forever.").then(() =>
			bumpNotesSync(),
		);
	}

	function bulkTrashDocuments(ids: string[]) {
		void runLibraryMutation(async () => {
			for (const id of ids) await trashDocument(id);
		}, `Moved ${ids.length} to trash.`).then(() => bumpNotesSync());
	}

	function bulkRestoreDocuments(ids: string[]) {
		void runLibraryMutation(async () => {
			for (const id of ids) await restoreDocument(id);
		}, `Restored ${ids.length}.`).then(() => bumpNotesSync());
	}

	function bulkDeleteForeverDocuments(ids: string[]) {
		void runLibraryMutation(async () => {
			for (const id of ids) await deleteDocument(id);
		}, `Deleted ${ids.length} forever.`).then(() => bumpNotesSync());
	}

	function emptyTrashDocuments() {
		void runLibraryMutation(async () => {
			const count = await emptyTrash();
			showToast(count === 0 ? "Trash is already empty." : `Deleted ${count} forever.`);
		}).then(() => bumpNotesSync());
	}

	function createNamedLabel(kind: "collection" | "tag", name: string) {
		const list = kind === "collection" ? collectionsList : tagsList;
		if (list.some((item) => item.name.toLowerCase() === name.toLowerCase())) {
			showToast(`A ${kind} named “${name}” already exists.`, "error");
			return;
		}
		if (kind === "collection") {
			void runLibraryMutation(() => createCollection(crypto.randomUUID(), name));
		} else {
			void runLibraryMutation(() => createTag(crypto.randomUUID(), name));
		}
	}

	function renameNamedLabel(kind: "collection" | "tag", id: string, name: string) {
		if (kind === "collection") {
			void runLibraryMutation(() => renameCollection(id, name));
		} else {
			void runLibraryMutation(() => renameTag(id, name));
		}
	}

	function deleteNamedLabel(kind: "collection" | "tag", id: string) {
		if (kind === "collection") {
			void runLibraryMutation(() => deleteCollection(id), "Collection deleted.");
		} else {
			void runLibraryMutation(() => deleteTag(id), "Tag deleted.");
		}
	}

	function toggleDocumentCollection(documentId: string, collectionId: string, add: boolean) {
		void runLibraryMutation(() =>
			add
				? addDocumentToCollection(documentId, collectionId)
				: removeDocumentFromCollection(documentId, collectionId),
		);
	}

	function toggleDocumentTag(documentId: string, tagId: string, add: boolean) {
		void runLibraryMutation(() =>
			add ? addTagToDocument(documentId, tagId) : removeTagFromDocument(documentId, tagId),
		);
	}

	/** Bulk add one collection/tag to many documents (bulk selection bar). */
	async function bulkAddLabel(ids: string[], kind: "collection" | "tag", labelId: string) {
		await runLibraryMutation(async () => {
			for (const id of ids) {
				if (kind === "collection") await addDocumentToCollection(id, labelId);
				else await addTagToDocument(id, labelId);
			}
		});
	}

	// Hippobundle dialog handlers (ported from the previous build): the
	// dialog owns passphrase/collection state and shows inline errors and
	// reports; these throw on failure so the dialog can display them.
	async function handleExportHippobundle(
		collection: string | null,
		passphrase: string | null,
	): Promise<HippobundleExportResult | null> {
		const dest = await exportBundleDialog(collection);
		if (!dest) return null;
		libraryBusy = true;
		try {
			const report = await exportBundle(dest, passphrase ?? undefined, collection ?? undefined);
			return { path: dest, ...report };
		} finally {
			libraryBusy = false;
		}
	}

	async function handleImportHippobundle(
		passphrase: string | null,
	): Promise<ImportReport | null> {
		try {
			const path =
				passphrase && pendingBundlePath ? pendingBundlePath : await importBundleDialog();
			if (!path) return null;
			libraryBusy = true;
			try {
				const report = await importBundle(path, passphrase ?? undefined);
				pendingBundlePath = null;
				await refreshLibrary();
				return report;
			} catch (cause) {
				// Encrypted bundle without (or with a wrong) passphrase: keep the
				// picked file so the retry from the dialog reuses it.
				if (String(cause).includes("passphrase is required")) {
					pendingBundlePath = path;
				}
				throw cause;
			} finally {
				libraryBusy = false;
			}
		} catch (cause) {
			libraryBusy = false;
			throw cause;
		}
	}

	function closeHippobundle() {
		if (libraryBusy) return;
		hippobundleOpen = false;
		pendingBundlePath = null;
	}

	function openLibraryDocument(document: LibraryDocument) {
		void openLibraryById(document.id);
	}

	/** Open (or re-activate) a library document in its own tab. */
	async function openLibraryDocumentNewTab(id: string) {
		ensureTabsEnabled();
		const mdDoc = libraryDocs.find((d) => d.id === id);
		if (mdDoc?.kind === "markdown") {
			try {
				const noteId = await ensureDocumentNoteId(id);
				if (noteId) {
					openNoteInNewTab(noteId, mdDoc.title || mdDoc.original_name);
					return;
				}
			} catch {
				/* fall through to the document viewer */
			}
		}
		try {
			const result = await openLibraryDocumentCmd(id);
			if (result.kind === "pdf" && result.pdf) await adopt(result.pdf, { newTab: true });
			else if (result.file) adoptFile(result.file, { newTab: true });
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	// Unified import dialog (mirrors the previous Hippocodex build): pick
	// files/folders in rounds, review with dedup status, optionally assign
	// a collection, then import in batches with progress.
	function openImportDialog() {
		importItems = [];
		importProgress = null;
		importDialogOpen = true;
	}

	function closeImportDialog() {
		if (libraryBusy) return;
		importDialogOpen = false;
		importItems = [];
		importProgress = null;
	}

	async function addImportPaths(paths: string[]) {
		if (paths.length === 0 || libraryBusy) return;
		const known = new Set(importItems.map((item) => item.path));
		const additions: string[] = [];
		for (const path of paths) {
			if (known.has(path)) continue;
			known.add(path);
			additions.push(path);
		}
		const duplicateCount = paths.length - additions.length;
		if (duplicateCount > 0) {
			showToast(
				duplicateCount === 1
					? "1 document was already in the import list."
					: `${duplicateCount} documents were already in the import list.`,
			);
		}
		if (additions.length === 0) return;
		try {
			const previewed = await previewImport(additions);
			importItems = [...importItems, ...previewed];
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function pickImportFiles() {
		try {
			const paths = await openDocumentsDialog();
			if (paths.length > 0) await addImportPaths(paths);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function pickImportFolder() {
		try {
			const dir = await pickDirectoryDialog();
			if (!dir) return;
			const paths = await scanImportFolder(dir);
			if (paths.length === 0) {
				showToast("No supported documents were found in that folder.");
				return;
			}
			await addImportPaths(paths);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	function removeImportFile(path: string) {
		importItems = importItems.filter((item) => item.path !== path);
	}

	async function confirmImport(collectionId: string | null) {
		const paths = importItems.filter((item) => item.status === "new").map((item) => item.path);
		if (paths.length === 0) return;
		const collectionName = collectionId
			? (collectionsList.find((c) => c.id === collectionId)?.name ?? null)
			: null;
		libraryBusy = true;
		importProgress = {
			label: `Importing 0 of ${paths.length} documents…`,
			current: 0,
			total: paths.length,
		};
		let importedCount = 0;
		let existingCount = 0;
		let failedCount = 0;
		try {
			for (let offset = 0; offset < paths.length; offset += 8) {
				const batch = paths.slice(offset, offset + 8);
				let report;
				try {
					report = await importFiles(batch);
				} catch (cause) {
					await refreshLibrary();
					showToast(
						`Import stopped after ${importedCount} completed documents. The current batch may be partially imported: ${String(cause)}`,
						"error",
					);
					return;
				}
				importedCount += report.imported;
				existingCount += report.existing;
				failedCount += report.failed;
				const done = Math.min(offset + batch.length, paths.length);
				importProgress = {
					label: collectionName
						? `Imported ${done} of ${paths.length}; assigning collection…`
						: `Importing ${done} of ${paths.length} documents…`,
					current: done,
					total: paths.length,
				};
				if (collectionId && report.imported_ids.length > 0) {
					try {
						for (const id of report.imported_ids) {
							await addDocumentToCollection(id, collectionId);
						}
					} catch (cause) {
						await refreshLibrary();
						showToast(
							`Imported documents, but some could not be assigned to “${collectionName}”: ${String(cause)}`,
							"error",
						);
						return;
					}
				}
			}
			await refreshLibrary();
			const parts = [`Imported ${importedCount}`];
			if (existingCount > 0) parts.push(`${existingCount} already in library`);
			if (failedCount > 0) parts.push(`${failedCount} failed`);
			showToast(
				parts.join(" · ") +
					(collectionName && importedCount > 0
						? ` · added to “${collectionName}”.`
						: "."),
			);
		} catch (cause) {
			showToast(String(cause), "error");
		} finally {
			libraryBusy = false;
			importProgress = null;
			importDialogOpen = false;
			importItems = [];
		}
	}

	async function exportLibraryDocument(document: LibraryDocument) {
		libraryBusy = true;
		try {
			const dest = await exportDocumentDialog(document.original_name);
			if (!dest) return;
			await exportDocument(document.id, dest);
			showToast(`Exported a copy to ${dest.split("/").pop() ?? dest}`);
		} catch (cause) {
			showToast(String(cause), "error");
		} finally {
			libraryBusy = false;
		}
	}

	function renameLibraryDocument(id: string, title: string) {
		void runLibraryMutation(() => renameDocument(id, title), "Renamed.");
	}

	async function refreshVaultStatus() {
		try {
			vault = await vaultStatusCmd();
			identity = {
				...identity,
				workspaces: identity.workspaces.map((w) =>
					w.id === identity.activeWorkspaceId
						? { ...w, encrypted: vault?.is_vault ?? false, locked: vault?.locked ?? false }
						: w,
				),
			};
			persistIdentity(identity);
		} catch {
			vault = null;
		}
	}

	async function submitVaultUnlock() {
		if (vaultBusy || !vaultPassphrase) return;
		vaultBusy = true;
		vaultError = null;
		try {
			await unlockVaultCmd(vaultPassphrase);
			vaultPassphrase = "";
			await refreshVaultStatus();
			await refreshLibrary();
			await refreshRecent();
			showToast("Vault unlocked.");
		} catch (cause) {
			vaultError = String(cause);
		} finally {
			vaultBusy = false;
		}
	}

	async function lockActiveVault() {
		try {
			await lockVaultCmd();
			await refreshVaultStatus();
			showToast("Vault locked.");
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function encryptActiveWorkspace(passphrase: string) {
		await encryptCurrentWorkspaceCmd(passphrase);
		identity = {
			...identity,
			workspaces: identity.workspaces.map((w) =>
				w.id === identity.activeWorkspaceId ? { ...w, encrypted: true } : w,
			),
		};
		persistIdentity(identity);
		await refreshVaultStatus();
	}

	async function changeActiveVaultPassphrase(oldPassphrase: string, newPassphrase: string) {
		await changeVaultPassphraseCmd(oldPassphrase, newPassphrase);
	}

	async function doSwitchWorkspace(id: string) {
		docTabs = [];
		activeDocTabId = null;
		clearSplit();
		noteTabs = [];
		activeNoteTabId = null;
		visitedSections = [];
		firstTabSection = "home";
		extraHomeTabs = [];
		activeHomeTabId = null;
		workerDocId = null;
		await switchWorkspaceCmd(id);
		await refreshVaultStatus();
		view = "home";
		await refreshLibrary();
		await refreshRecent();
	}

	async function activateWorkspace(id: string) {
		if (id === identity.activeWorkspaceId) return;
		if (deferForUnsaved(() => void activateWorkspace(id))) return;
		try {
			await doSwitchWorkspace(id);
			identity = { ...identity, activeWorkspaceId: id };
			persistIdentity(identity);
			const name = identity.workspaces.find((w) => w.id === id)?.name ?? "workspace";
			showToast(`Switched to ${name}.`);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function createWorkspace(name: string, passphrase?: string) {
		const id = `ws-${crypto.randomUUID().slice(0, 8)}`;
		try {
			await ensureWorkspaceCmd(id);
			identity = {
				...identity,
				workspaces: [
					...identity.workspaces,
					{ id, name, isDefault: false, encrypted: !!passphrase, locked: false },
				],
			};
			persistIdentity(identity);
			await activateWorkspace(id);
			if (passphrase) {
				await encryptActiveWorkspace(passphrase);
				showToast(`Workspace "${name}" created and encrypted.`);
			}
		} catch (cause) {
			showToast(String(cause), "error");
			// The Add Workspace dialog surfaces the same error inline.
			throw cause;
		}
	}

	async function deleteWorkspace(id: string) {
		try {
			await deleteWorkspaceCmd(id);
			identity = {
				...identity,
				workspaces: identity.workspaces.filter((w) => w.id !== id),
			};
			persistIdentity(identity);
			showToast("Workspace deleted.");
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	function renameWorkspace(id: string, name: string) {
		identity = {
			...identity,
			workspaces: identity.workspaces.map((w) => (w.id === id ? { ...w, name } : w)),
		};
		persistIdentity(identity);
	}

	async function chooseAvatar() {
		try {
			const path = await pickAvatarDialog();
			if (!path) return;
			const avatarDataUrl = await loadAvatar(path);
			identity = { ...identity, account: { ...identity.account, avatarDataUrl } };
			persistIdentity(identity);
			showToast("Profile picture updated.");
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function clearAvatar() {
		identity = { ...identity, account: { ...identity.account, avatarDataUrl: null } };
		persistIdentity(identity);
	}

	async function selectDefaultAvatar(preset: DefaultAvatar) {
		try {
			const avatarDataUrl = await rasterizeDefaultAvatar(preset);
			identity = { ...identity, account: { ...identity.account, avatarDataUrl } };
			persistIdentity(identity);
			showToast("Profile picture updated.");
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	function renameUser(name: string) {
		identity = { ...identity, account: { ...identity.account, username: name } };
		persistIdentity(identity);
	}

	function openLibraryDocumentAtPage(document: LibraryDocument, page: number) {
		pendingGotoPage = page;
		openLibraryDocument(document);
	}

	// Command palette (Ctrl/Cmd+K): local actions + FTS document search.
	// Filter tokens (`tag:`, `collection:`, `has:pdf`) are stripped
	// before the FTS query and applied to hit metadata here; full
	// query syntax arrives with SEARCH.md Stage 2.
	const paletteEntries = $derived.by<PaletteEntry[]>(() => [
		{ id: "open-file", label: "Open file…", hint: "Ctrl O", group: "Actions", run: () => void pickAndOpen() },
		{ id: "go-home", label: "Go to Home", hint: "", group: "Navigate", run: () => goHome() },
		{ id: "go-library", label: "Go to Library", hint: "", group: "Navigate", run: () => guardNoteClose(() => (view = "library")) },
		{ id: "go-tools", label: "Go to Tools", hint: "", group: "Navigate", run: () => guardNoteClose(() => (view = "tools")) },
		{ id: "go-notes", label: "Go to Notes", hint: "", group: "Navigate", run: () => (view = "notes") },
		{ id: "go-trash", label: "Go to Trash", hint: "", group: "Navigate", run: () => guardNoteClose(() => (view = "trash")) },
		{ id: "import-files", label: "Import files into library…", hint: "", group: "Actions", run: () => openImportDialog() },
		{ id: "hippobundle", label: "Hippobundle export / import…", hint: "", group: "Actions", run: () => (hippobundleOpen = true) },
		{ id: "toggle-sidebar", label: "Toggle sidebar", hint: "", group: "Actions", run: () => toggleSidebar() },
		{ id: "fullscreen", label: "Toggle fullscreen", hint: "F11", group: "Actions", run: () => void toggleFullscreen() },
		{ id: "open-settings", label: "Open settings", hint: "Ctrl ,", group: "Actions", run: () => (settingsOpen = true) },
		{ id: "open-shortcuts", label: "Keyboard shortcuts", hint: "?", group: "Actions", run: () => toggleShortcuts() },
		...visibleRecents.map((recent) => {
			const opened = recent.opened_at ?? 0;
			const dayStart = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
			const diffDays = Math.floor((dayStart(new Date()) - dayStart(new Date(opened * 1000))) / 86_400_000);
			const bucket = diffDays <= 0 ? "Today" : diffDays === 1 ? "Yesterday" : diffDays <= 7 ? "Past 7 days" : "Older";
			return {
				id: `recent-${recent.id}`,
				label: recent.title ?? recent.source_path?.split(/[\/]/).pop() ?? recent.id,
				hint: [recent.kind, opened ? formatRelativeDate(opened * 1000) : null].filter(Boolean).join(" · "),
				group: bucket,
				recent: true,
				scopeKind: (recent.kind === "markdown" ? "note" : "document") as "note" | "document",
				previewKind: "document" as const,
				previewId: recent.id,
				run: () => openRecent(recent),
			};
		}),
	]);

	async function searchPaletteText(query: string): Promise<PaletteEntry[]> {
		const tokens = [...query.matchAll(/(tag|collection|has):(\S+)/gi)].map((m) => ({
			kind: m[1].toLowerCase(),
			value: m[2].toLowerCase(),
		}));
		const textQuery = query.replace(/(tag|collection|has):\S+/gi, " ").trim();
		if (!textQuery) return [];
		const hits = await searchLibrary(textQuery);
		const byId = new Map(libraryDocs.map((d) => [d.id, d]));
		const passing: typeof hits = [];
		for (const hit of hits) {
			if (hit.kind === "note") {
				const passes = tokens.every((token) => {
					if (token.kind === "tag" || token.kind === "collection") return false;
					if (token.kind === "has") return token.value === "note";
					return true;
				});
				if (passes) passing.push(hit);
				continue;
			}
			const doc = byId.get(hit.document_id);
			if (!doc || doc.deleted_at_unix != null) continue;
			const passes = tokens.every((token) => {
				if (token.kind === "tag") return doc.tags.some((t) => t.toLowerCase() === token.value);
				if (token.kind === "collection") return doc.collections.some((c) => c.toLowerCase() === token.value);
				if (token.kind === "has") return token.value === "pdf" ? doc.kind === "pdf" : false;
				return true;
			});
			if (passes) passing.push(hit);
		}
		// Group per-hit rows into one entry per note/document (first hit
		// wins as the open target), carrying the hit count for the badge.
		const groups = new Map<string, typeof passing>();
		for (const hit of passing) {
			const key = `${hit.kind}:${hit.document_id}`;
			const group = groups.get(key);
			if (group) group.push(hit);
			else groups.set(key, [hit]);
		}
		const entries: PaletteEntry[] = [];
		for (const groupHits of groups.values()) {
			const first = groupHits[0];
			const hitCount = groupHits.length;
			if (first.kind === "note") {
				const summary = splitNotes.find((n) => n.id === first.document_id);
				const hint = [
					"Note",
					summary ? formatRelativeDate(summary.updated_at * 1000) : null,
					...(summary?.tags.slice(0, 3).map((t) => `#${t}`) ?? []),
				]
					.filter(Boolean)
					.join(" · ");
				entries.push({
					id: `note-${first.document_id}`,
					label: first.title ?? "Note",
					hint,
					group: "Notes",
					snippet: first.snippet,
					previewKind: "note",
					previewId: first.document_id,
					hits: hitCount,
					hitSource: "Body",
					run: () => openNoteById(first.document_id),
				});
				continue;
			}
			const doc = byId.get(first.document_id)!;
			const hint = [
				doc.collections.length > 0 ? doc.collections.join(", ") : "Library",
				formatRelativeDate(doc.last_opened_at * 1000),
				...doc.tags.slice(0, 3).map((t) => `#${t}`),
				first.page != null ? `Page ${first.page + 1}` : null,
			]
				.filter(Boolean)
				.join(" · ");
			entries.push({
				id: `doc-${first.document_id}`,
				label: libraryDisplayName(doc),
				hint,
				group: "Documents",
				snippet: first.snippet,
				previewKind: "document",
				previewId: doc.id,
				previewPage: first.page,
				hits: hitCount,
				hitSource: groupHits.some((h) => h.page != null) ? "Body" : "Title",
				run: () => {
					if (first.page != null) openLibraryDocumentAtPage(doc, first.page);
					else openLibraryDocument(doc);
				},
			});
		}
		return entries;
	}

	/** Plain-text content for the palette preview pane (no rich
	 *  rendering — tables/checklists stay text; matches highlight). */
	async function loadPalettePreviewText(entry: PaletteEntry): Promise<string | null> {
		try {
			if (entry.previewKind === "note" && entry.previewId) {
				const note = await getNote(entry.previewId);
				return note?.body ?? null;
			}
			if (entry.previewKind === "document" && entry.previewId) {
				// Hit page plus its neighbours, so preview context can
				// cross page boundaries (not just the single hit page).
				const hitPage = entry.previewPage ?? 0;
				const doc = libraryDocs.find((d) => d.id === entry.previewId);
				const maxPage = doc ? Math.max(0, doc.page_count - 1) : hitPage + 1;
				const pages = [hitPage - 1, hitPage, hitPage + 1].filter(
					(pg) => pg >= 0 && pg <= maxPage,
				);
				const texts = await Promise.all(
					pages.map((pg) =>
						getDocumentPageText(entry.previewId!, pg).catch(() => null),
					),
				);
				return texts.filter(Boolean).join("\n") || null;
			}
		} catch {
			return null;
		}
		return null;
	}

	function upsertTab(tab: DocTab): DocTab {
		docTabs = docTabs.some((t) => t.id === tab.id)
			? docTabs.map((t) => (t.id === tab.id ? tab : t))
			: [...docTabs, tab];
		return tab;
	}

	/**
	 * Remove the currently active shell tab (section / extra Home /
	 * note) from the strip — a document opened by default takes over
	 * the current tab instead of spawning a new one (previous-build
	 * placeOpenedDocumentTab parity). The base Home tab always remains.
	 */
	function takeOverActiveTab() {
		const id = activeTabId;
		if (id.startsWith("section-")) {
			const section = id.slice("section-".length) as SectionView;
			// Documents never open into the first tab: if the taken-over
			// slot is the first tab's section, the first tab reverts to
			// Home instead of disappearing.
			if (section === firstTabSection) firstTabSection = "home";
			else visitedSections = visitedSections.filter((s) => s !== section);
		} else if (id.startsWith("home-")) {
			extraHomeTabs = extraHomeTabs.filter((h) => h !== id);
			if (activeHomeTabId === id) activeHomeTabId = null;
		} else if (id.startsWith("note-")) {
			noteTabs = noteTabs.filter((t) => t.id !== id);
			if (activeNoteTabId === id) activeNoteTabId = null;
		}
	}

	/**
	 * Place an opened document:
	 * - already open → activate its tab;
	 * - default open → reuse the current document tab slot, or take
	 *   over the active shell tab (no new tab appears);
	 * - explicit "Open in new tab" → append a new tab.
	 */
	function placeDocTab(tab: DocTab, opts?: { newTab?: boolean }) {
		const existing = docTabs.find((t) => t.id === tab.id);
		if (existing) {
			docTabs = docTabs.map((t) => (t.id === tab.id ? tab : t));
			activeDocTabId = tab.id;
			return;
		}
		if (!opts?.newTab) {
			const current = activeDocTabId
				? docTabs.find((t) => t.id === activeDocTabId)
				: null;
			if (current && current.id !== splitTabId) {
				docTabs = docTabs.map((t) => (t.id === current.id ? tab : t));
				activeDocTabId = tab.id;
				return;
			}
			takeOverActiveTab();
		}
		docTabs = [...docTabs, tab];
		activeDocTabId = tab.id;
	}

	function updateTabPosition(id: string, pos: ReadingPosition) {
		docTabs = docTabs.map((t) =>
			t.id === id && t.kind === "pdf" ? { ...t, position: pos } : t,
		);
	}

	/** Make a tab primary. PDF tabs reload into the single-document
	 *  worker when needed (fresh position from the backend). */
	async function activateDocTab(id: string, forceReload = false) {
		if (deferForUnsaved(() => void activateDocTab(id, forceReload))) return;
		const tab = docTabs.find((t) => t.id === id);
		if (!tab) return;
		if (tab.kind === "pdf" && (forceReload || workerDocId !== tab.info.id)) {
			try {
				const opened: OpenResult | null =
					tab.managed && !tab.info.id.startsWith("external:")
						? ((await openLibraryDocumentCmd(tab.info.id)).pdf ?? null)
						: tab.info.source_path
							? await openDocument(tab.info.source_path)
							: null;
				if (!opened) {
					showToast("Could not reopen this PDF in its tab.", "error");
					return;
				}
				const newTab: DocTab = {
					id: `doc-${opened.info.id}`,
					kind: "pdf",
					info: opened.info,
					position: appearance.resumeReading ? opened.position : tab.position,
					managed: opened.in_library,
				};
				docTabs = docTabs.map((t) => (t.id === id ? newTab : t));
				// Promoting the split tab to primary clears the split pane.
				if (splitTabId === id) clearSplit();
				activeDocTabId = newTab.id;
				workerDocId = opened.info.id;
				view = "reader";
				return;
			} catch (cause) {
				showToast(String(cause), "error");
				return;
			}
		}
		// Promoting the split tab to primary clears the split pane.
		if (splitTabId === id) clearSplit();
		splitPrimaryNoteId = null;
		activeDocTabId = id;
		view = tab.kind === "pdf" ? "reader" : "document";
	}

	/** Close a tab (primary or split). Activates a neighbour when the
	 *  closed tab was primary; the split reference clears with its tab. */
	async function closeTabById(id: string) {
		const idx = docTabs.findIndex((t) => t.id === id);
		if (idx < 0) return;
		const closed = docTabs[idx];
		const wasActive = id === activeDocTabId;
		const wasSplit = id === splitTabId;
		docTabs = docTabs.filter((t) => t.id !== id);
		if (wasSplit) clearSplit();
		if (wasActive) {
			const next = docTabs[Math.min(idx, docTabs.length - 1)] ?? null;
			if (next) {
				await activateDocTab(next.id);
			} else {
				activeDocTabId = null;
				if (closed.kind === "pdf") {
					await closeDocument().catch(() => undefined);
					workerDocId = null;
				}
				// Back to where the document came from: library documents
				// return to the Library; external previews to Home.
				const closedInLibrary =
					closed.kind === "pdf" ? closed.managed : closed.file.in_library;
				view = closedInLibrary ? "library" : "home";
			}
		} else if (closed.kind === "pdf" && workerDocId === closed.info.id) {
			await closeDocument().catch(() => undefined);
			workerDocId = null;
			if (activeDocTab?.kind === "pdf") await activateDocTab(activeDocTab.id, true);
		}
		void refreshRecent();
		void refreshLibrary();
	}

	function adoptFile(result: OpenFileResult, opts?: { newTab?: boolean }) {
		if (deferForUnsaved(() => adoptFile(result, opts))) return;
		fileInitialPage = pendingGotoPage;
		pendingGotoPage = null;
		unhideRecentIds([result.document_id, result.document_id.replace(/^external:/, "")]);
		if (!result.in_library) {
			recordExternalRecent(
				result.document_id,
				result.title ?? basename(result.path),
				result.kind,
				result.path,
				result.presentation?.slides.length ?? 1,
			);
		}
		const tab: DocTab = {
			id: `file-${result.document_id}`,
			kind: "file",
			file: result,
		};
		placeDocTab(tab, opts);
		passwordPath = null;
		passwordLibraryId = null;
		passwordInput = "";
		passwordError = null;
		view = "document";
		void refreshRecent();
		void refreshLibrary();
	}

	async function adopt(result: OpenResult, opts?: { newTab?: boolean }) {
		if (deferForUnsaved(() => void adopt(result, opts))) return;
		unhideRecentIds([result.info.id, result.info.id.replace(/^external:/, "")]);
		if (!result.in_library && result.info.source_path) {
			recordExternalRecent(
				result.info.id,
				result.info.title ?? basename(result.info.source_path),
				result.info.kind,
				result.info.source_path,
				result.info.page_count,
			);
		}
		let tabPosition: ReadingPosition | null;
		if (pendingGotoPage !== null) {
			tabPosition = {
				page: pendingGotoPage,
				zoom: result.position?.zoom ?? 1.5,
				scroll_offset: result.position?.scroll_offset ?? 0,
			};
			pendingGotoPage = null;
		} else {
			// Settings → Reading: when resume is off, opens start at
			// the first page instead of the stored position.
			tabPosition = appearance.resumeReading ? result.position : null;
		}
		const tab: DocTab = {
			id: `doc-${result.info.id}`,
			kind: "pdf",
			info: result.info,
			position: tabPosition,
			managed: result.in_library,
		};
		placeDocTab(tab, opts);
		workerDocId = result.info.id;
		// A PDF primary cannot coexist with a PDF split (single-doc worker).
		if (splitTab?.kind === "pdf" && splitTab.id !== tab.id) {
			docTabs = docTabs.filter((t) => t.id !== splitTab.id);
			clearSplit();
		}
		passwordPath = null;
		passwordInput = "";
		passwordError = null;
		view = "reader";
		void refreshRecent();
		void refreshLibrary();
	}

	const SUPPORTED_EXTENSIONS = new Set([
		"pdf", "md", "markdown", "mkd", "txt", "text", "log", "csv", "tsv",
		"png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "docx", "xlsx", "pptx", "epub", "htm",
		"rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "rb", "java", "c", "h", "cpp",
		"cc", "cxx", "hpp", "cs", "go", "php", "sh", "bash", "zsh", "pl", "lua", "r", "sql",
		"swift", "kt", "scala", "hs", "css", "scss", "less", "html", "xml", "json", "yaml",
		"yml", "toml", "ini",
	]);

	function hasSupportedExtension(path: string): boolean {
		const ext = path.split(".").pop()?.toLowerCase() ?? "";
		return SUPPORTED_EXTENSIONS.has(ext) || !path.split("/").pop()?.includes(".");
	}

	async function openPath(path: string, password?: string) {
		if (path.toLowerCase().endsWith(".pdf")) {
			await openPdfPath(path, password);
			return;
		}
		busy = true;
		try {
			const result = await openAnyDocument(path);
			if (result.kind === "pdf") {
				// Magic bytes say PDF (e.g. a managed blob): use the engine.
				await openPdfPath(path);
				return;
			}
			adoptFile(result);
		} catch (cause) {
			showToast(String(cause), "error");
		} finally {
			busy = false;
		}
	}

	async function openPdfPath(path: string, password?: string) {
		busy = true;
		try {
			const result = await openDocument(path, password);
			await adopt(result);
		} catch (cause) {
			const message = String(cause);
			if (message.toLowerCase().includes("password")) {
				passwordPath = path;
				passwordError = password ? "That passphrase did not work." : null;
			} else {
				showToast(message, "error");
			}
		} finally {
			busy = false;
		}
	}

	async function pickAndOpen() {
		try {
			const path = await openDocumentDialog();
			if (path) await openPath(path);
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	// Split view (previous-build parity): splitTabId references the tab
	// shown in the second pane beside the primary viewer. The PDFium
	// worker is single-document, so a PDF split is refused while the
	// primary pane shows a PDF (and opening a PDF primary drops a PDF split).
	// A primary document counts as loaded even while the user browses
	// Library/Home — split opens against it and returns to its tab.
	const hasPrimaryDocument = $derived(!!doc || !!fileDoc);
	const splitTitle = $derived.by(() => {
		if (splitTab) {
			return docTabLabel(splitTab);
		}
		if (splitNoteId) return splitNoteLabel || "Note";
		if (splitOpenEmpty) return "Open a document or note";
		return "";
	});

	// Notes for the empty-split picker, loaded on demand.
	$effect(() => {
		if (!splitOpenEmpty) return;
		let cancelled = false;
		void listNotes()
			.then((n) => {
				if (!cancelled) splitNotes = n;
			})
			.catch(() => {
				if (!cancelled) splitNotes = [];
			});
		return () => {
			cancelled = true;
		};
	});

	/** Join two tabs into one split pair (titlebar drag-to-join).
	 *  A document side becomes primary when present; two notes pair
	 *  left-to-right as target | dragged. PDF+PDF is refused
	 *  (single-doc PDFium worker), as elsewhere. */
	async function joinSplit(draggedId: string, targetId: string) {
		ensureTabsEnabled();
		type Side =
			| { kind: "doc"; tab: DocTab }
			| { kind: "note"; noteId: string; label: string };
		const resolve = (id: string): Side | null => {
			if (id === "split") {
				return activeDocTab ? { kind: "doc", tab: activeDocTab } : null;
			}
			const docTab = docTabs.find((t) => t.id === id);
			if (docTab) return { kind: "doc", tab: docTab };
			const noteTab = noteTabs.find((t) => t.id === id);
			if (noteTab) return { kind: "note", noteId: noteTab.noteId, label: noteTab.label };
			return null;
		};
		const a = resolve(draggedId);
		const b = resolve(targetId);
		if (!a || !b) return;
		// Note + note: target note is primary (left), dragged fills right.
		if (a.kind === "note" && b.kind === "note") {
			if (a.noteId === b.noteId) return;
			ensureTabsEnabled();
			setSplitPrimaryNote(b.noteId, b.label);
			setSplitNote(a.noteId, a.label);
			activeNoteTabId = `note-${b.noteId}`;
			pendingNoteFocus = { id: b.noteId, nonce: Date.now() };
			view = "notes";
			return;
		}
		const primary = b.kind === "doc" ? b : a.kind === "doc" ? a : null;
		if (!primary || primary.kind !== "doc") {
			showToast("Split view needs a document on one side — join onto a document tab.", "info");
			return;
		}
		const other = primary === b ? a : b;
		if (
			primary.tab.kind === "pdf" &&
			other.kind === "doc" &&
			other.tab.kind === "pdf"
		) {
			showToast(
				"Split view supports one PDF at a time — close the current PDF first.",
				"info",
			);
			return;
		}
		await activateDocTab(primary.tab.id);
		if (activeDocTabId !== primary.tab.id) return; // deferred by unsaved-note guard
		if (other.kind === "doc") {
			setSplitDoc(other.tab.id);
			if (other.tab.kind === "pdf") workerDocId = other.tab.info.id;
		} else {
			setSplitNote(other.noteId, other.label);
		}
	}

	function canSplitOpen(): boolean {
		ensureTabsEnabled();
		return true;
	}

	function adoptSplit(result: LibraryOpenResult) {
		if (deferForUnsaved(() => adoptSplit(result))) return;
		if (result.kind === "pdf" && result.pdf) {
			if (doc) {
				showToast(
					"Split view supports one PDF at a time — close the current PDF first.",
					"info",
				);
				return;
			}
			if (!hasPrimaryDocument) {
				// First half opens normally; the other half starts empty
				// (picker) so a split pair can grow from either side.
				void adopt(result.pdf).then(() => {
					if (activeDocTabId) splitOpenEmpty = true;
				});
				return;
			}
			if (splitTab?.kind === "pdf") {
				docTabs = docTabs.filter((t) => t.id !== splitTab.id);
			}
			const tab: DocTab = {
				id: `doc-${result.pdf.info.id}`,
				kind: "pdf",
				info: result.pdf.info,
				position: result.pdf.position,
				managed: result.pdf.in_library,
			};
			upsertTab(tab);
			setSplitDoc(tab.id);
			workerDocId = result.pdf.info.id;
			view = "document";
			return;
		}
		if (result.file) {
			if (!hasPrimaryDocument) {
				adoptFile(result.file);
				splitOpenEmpty = true;
				return;
			}
			if (fileDoc?.document_id === result.file.document_id) {
				view = "document";
				return;
			}
			const tab: DocTab = {
				id: `file-${result.file.document_id}`,
				kind: "file",
				file: result.file,
			};
			upsertTab(tab);
			setSplitDoc(tab.id);
			view = doc ? "reader" : "document";
		}
	}

	async function openSplitFromLibrary(id: string) {
		if (!canSplitOpen()) return;
		const mdDoc = libraryDocs.find((d) => d.id === id);
		if (mdDoc?.kind === "markdown") {
			try {
				const noteId = await ensureDocumentNoteId(id);
				if (noteId) {
					openNoteInSplit(noteId, mdDoc.title || mdDoc.original_name);
					return;
				}
			} catch {
				/* fall through to the document viewer */
			}
		}
		try {
			adoptSplit(await openLibraryDocumentCmd(id));
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	async function openSplitFromPath(path: string) {
		if (!canSplitOpen()) return;
		try {
			const file = await openAnyDocument(path);
			if (file.kind === "pdf") {
				if (doc) {
					showToast(
						"Split view supports one PDF at a time — close the current PDF first.",
						"info",
					);
					return;
				}
				const opened = await openDocument(path);
				if (!hasPrimaryDocument) {
					void adopt(opened).then(() => {
						if (activeDocTabId) splitOpenEmpty = true;
					});
					return;
				}
				if (splitTab?.kind === "pdf") {
					docTabs = docTabs.filter((t) => t.id !== splitTab.id);
				}
				const tab: DocTab = {
					id: `doc-${opened.info.id}`,
					kind: "pdf",
					info: opened.info,
					position: opened.position,
					managed: opened.in_library,
				};
				upsertTab(tab);
				setSplitDoc(tab.id);
				workerDocId = opened.info.id;
				view = "document";
			} else if (!hasPrimaryDocument) {
				adoptFile(file);
				splitOpenEmpty = true;
			} else {
				const tab: DocTab = {
					id: `file-${file.document_id}`,
					kind: "file",
					file,
				};
				upsertTab(tab);
				setSplitDoc(tab.id);
				view = doc ? "reader" : "document";
			}
		} catch (cause) {
			showToast(String(cause), "error");
		}
	}

	function openSplitRecent(document: DocumentInfo) {
		if (document.external_path) void openSplitFromPath(document.external_path);
		else void openSplitFromLibrary(document.id);
	}

	async function closeSplit() {
		if (splitTabId) await closeTabById(splitTabId);
		else clearSplit();
	}

	async function closeCurrent() {
		if (activeDocTab) await closeTabById(activeDocTab.id);
		else view = "home";
	}

	function openRecent(document: DocumentInfo) {
		if (document.external_path) {
			void openPath(document.external_path);
			return;
		}
		void openLibraryById(document.id);
	}

	async function openLibraryById(id: string, password?: string) {
		// Library Markdown always opens in the Notes view as its linked
		// editable note; external Markdown files keep the Markdown
		// viewer (openPath path). Falls through when no note can be
		// ensured (e.g. document too large for a note).
		const mdDoc = libraryDocs.find((d) => d.id === id);
		if (mdDoc?.kind === "markdown" && !password) {
			try {
				const noteId = await ensureDocumentNoteId(id);
				if (noteId) {
					openNoteById(noteId);
					return;
				}
			} catch {
				/* fall through to the document viewer */
			}
		}
		busy = true;
		try {
			const result = await openLibraryDocumentCmd(id, password);
			passwordLibraryId = null;
			passwordError = null;
			passwordInput = "";
			if (result.kind === "pdf" && result.pdf) await adopt(result.pdf);
			else if (result.file) adoptFile(result.file);
		} catch (cause) {
			const message = String(cause);
			if (message.toLowerCase().includes("password")) {
				passwordLibraryId = id;
				passwordError = password ? "That passphrase did not work." : null;
			} else {
				showToast(message, "error");
			}
		} finally {
			busy = false;
		}
	}

	/** Copy the currently previewed external document into the library
	 *  and continue reading the managed copy. */
	async function importCurrentExternal() {
		const path =
			view === "document" && fileDoc ? fileDoc.path : (doc?.source_path ?? null);
		if (!path || docInLibrary) return;
		const oldTabId = activeDocTabId;
		busy = true;
		try {
			const result = await importDocument(path);
			if (result.kind === "pdf" && result.pdf) await adopt(result.pdf);
			else if (result.file) adoptFile(result.file);
			// The managed copy gets a new tab id; drop the external preview tab.
			if (oldTabId && activeDocTabId !== oldTabId) {
				docTabs = docTabs.filter((t) => t.id !== oldTabId);
				if (splitTabId === oldTabId && activeDocTabId) setSplitDoc(activeDocTabId);
			}
			showToast("Added to library.");
		} catch (cause) {
			showToast(String(cause), "error");
		} finally {
			busy = false;
		}
	}

	function submitPassword() {
		if (passwordLibraryId) {
			void openLibraryById(passwordLibraryId, passwordInput);
			return;
		}
		if (!passwordPath) return;
		void openPath(passwordPath, passwordInput);
	}

	function handleTabClick(tab: AppTab) {
		if (tab.id === "split") {
			// Merged split tab: activating it returns to the primary pane.
			if (notesSplit) {
				view = "notes";
				return;
			}
			if (activeDocTabId) void activateDocTab(activeDocTabId);
			return;
		}
		if (tab.kind === "section" && tab.section) {
			// Section tab: navigate like the sidebar entry for it, but
			// activating an existing tab never rewrites the strip.
			const section = tab.section;
			suppressSectionReplace = true;
			if (section === "notes") view = "notes";
			else guardNoteClose(() => (view = section));
			return;
		}
		if (tab.kind === "document") void activateDocTab(tab.id);
		else if (tab.kind === "note" && tab.noteId) {
			suppressSectionReplace = true;
			activeNoteTabId = tab.id;
			openNoteById(tab.noteId);
		} else if (tab.kind === "home") {
			suppressSectionReplace = true;
			activeHomeTabId = tab.id === "home" ? null : tab.id;
			guardNoteClose(() => (view = "home"));
		} else guardNoteClose(() => (view = "home"));
	}

	function handleTabClose(tabId: string) {
		if (tabId === "home") return;
		if (tabId.startsWith("section-")) {
			const section = tabId.slice("section-".length) as SectionView;
			if (section === firstTabSection) firstTabSection = "home";
			else visitedSections = visitedSections.filter((s) => s !== section);
			if (view === section) guardNoteClose(() => (view = "home"));
			return;
		}
		if (tabId.startsWith("home-")) {
			extraHomeTabs = extraHomeTabs.filter((id) => id !== tabId);
			if (activeHomeTabId === tabId) activeHomeTabId = null;
			return;
		}
		if (tabId === "split") {
			void closeSplit();
			return;
		}
		if (tabId.startsWith("note-")) {
			const idx = noteTabs.findIndex((t) => t.id === tabId);
			if (idx < 0) return;
			const wasActive = activeNoteTabId === tabId;
			noteTabs = noteTabs.filter((t) => t.id !== tabId);
			if (wasActive && view === "notes") {
				const next = noteTabs[Math.min(idx, noteTabs.length - 1)] ?? null;
				if (next) {
					// Another note tab remains: activate its neighbour.
					activeNoteTabId = next.id;
					openNoteById(next.noteId);
				} else {
					// Last opened note closed: back to Home.
					activeNoteTabId = null;
					guardNoteClose(() => (view = "home"));
				}
			} else if (wasActive) {
				activeNoteTabId =
					noteTabs[Math.min(idx, noteTabs.length - 1)]?.id ?? null;
			}
			return;
		}
		void closeTabById(tabId);
	}

	function goHome() {
		activeHomeTabId = null;
		guardNoteClose(() => (view = "home"));
	}

	function handleNewTab() {
		// "+" adds a fresh tab at the default Home view (previous-build
		// parity) instead of opening a document.
		guardNoteClose(() => {
			homeTabSeq += 1;
			const id = `home-${homeTabSeq}`;
			extraHomeTabs = [...extraHomeTabs, id];
			activeHomeTabId = id;
			view = "home";
		});
	}

	async function minimizeWindow() {
		if (!("__TAURI_INTERNALS__" in window)) return;
		try {
			await getCurrentWindow().minimize();
		} catch (cause) {
			console.error("Failed to minimize window:", cause);
		}
	}

	async function toggleMaximizeWindow() {
		if (!("__TAURI_INTERNALS__" in window)) return;
		try {
			const win = getCurrentWindow();
			if (await win.isMaximized()) await win.unmaximize();
			else await win.maximize();
			windowMaximized = await win.isMaximized();
		} catch (cause) {
			console.error("Failed to toggle maximized window:", cause);
		}
	}

	async function closeWindow() {
		if ("__TAURI_INTERNALS__" in window) {
			await getCurrentWindow()
				.close()
				.catch((cause) => console.error("Failed to close window:", cause));
		}
	}

	async function toggleFullscreen() {
		if (!("__TAURI_INTERNALS__" in window)) return;
		const win = getCurrentWindow();
		try {
			await win.setFullscreen(!(await win.isFullscreen()));
		} catch (cause) {
			console.error("Failed to toggle fullscreen:", cause);
		}
	}

	function handleKeys(event: KeyboardEvent) {
		const mod = event.ctrlKey || event.metaKey;
		if (event.key === "F11") {
			event.preventDefault();
			void toggleFullscreen();
			return;
		}
		if (mod && event.shiftKey && event.key.toLowerCase() === "f") {
			event.preventDefault();
			toggleFocusMode();
			return;
		}
		if (mod && event.key.toLowerCase() === "o") {
			event.preventDefault();
			void pickAndOpen();
		}
		if (mod && event.key.toLowerCase() === "k") {
			event.preventDefault();
			paletteOpen = !paletteOpen;
		}
		if (mod && event.key === ",") {
			event.preventDefault();
			settingsOpen = !settingsOpen;
		}
		if (event.key === "Escape" && settingsOpen) {
			settingsOpen = false;
		}
		if (event.key === "?" && !mod) {
			const target = event.target as HTMLElement | null;
			const typing =
				target instanceof HTMLInputElement ||
				target instanceof HTMLTextAreaElement ||
				target instanceof HTMLSelectElement ||
				target?.isContentEditable === true;
			if (!typing) {
				event.preventDefault();
				toggleShortcuts();
			}
		}
		if (event.key === "Escape" && (passwordPath || passwordLibraryId)) {
			passwordPath = null;
			passwordLibraryId = null;
			passwordError = null;
			passwordInput = "";
		}
	}

	onMount(() => {
		void checkChangelogWizard();
		void engineStatus()
			.then((status) => {
				if (!status.library_path) {
					showToast(
						"PDF engine not found. Build with the pdfium feature or set PDFIUM_LIB_PATH.",
						"error",
					);
				}
			})
			.catch(() => undefined);
		void refreshRecent();
		void refreshLibrary();
		void refreshVaultStatus();
		if (appearance.autoUpdateCheck) {
			// Offline-first: only when explicitly enabled. One check a
			// few seconds after launch; failures stay silent.
			setTimeout(() => {
				void checkForUpdate()
					.then((info) => {
						if (info) {
							availableUpdateVersion = info.version;
							showToast(
								`Update available: Hippocodex ${info.version} — open Settings → About to install.`,
								"info",
							);
						}
					})
					.catch(() => undefined);
			}, 4000);
		}
		void ocrStatus()
			.then((status) => {
				ocrLanguages = status.languages;
				if (appearance.ocrLanguage !== "eng") {
					void setOcrLanguage(appearance.ocrLanguage).catch(() => undefined);
				}
			})
			.catch(() => undefined);

		if (!("__TAURI_INTERNALS__" in window)) return;

		const cleanups: Array<() => void> = [];
		const win = getCurrentWindow();

		void listen<OpenResult>("hippo:document-opened", (event) => {
			if (doc?.id === event.payload.info.id) return;
			void adopt(event.payload);
		})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);

		void listen<OpenFileResult>("hippo:file-opened", (event) => {
			if (fileDoc?.path === event.payload.path && view === "document") return;
			adoptFile(event.payload);
		})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);

		void win
			.onDragDropEvent((event) => {
				if (event.payload.type === "enter" || event.payload.type === "over") {
					dropActive = true;
					return;
				}
				dropActive = false;
				if (event.payload.type === "drop") {
					const paths = event.payload.paths.filter(hasSupportedExtension);
					if (paths.length === 1) void openPath(paths[0]);
					else if (paths.length > 1) {
						openImportDialog();
						void addImportPaths(paths);
					}
					else
						showToast(
							"Drop a PDF, Markdown, text, code, or image file to open it.",
							"error",
						);
				}
			})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);

		void win
			.isMaximized()
			.then((value) => (windowMaximized = value))
			.catch(() => undefined);
		void win
			.onResized(() => {
				void win.isMaximized().then((value) => (windowMaximized = value)).catch(() => undefined);
				scheduleWindowStateSave(win);
			})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);
		void win
			.onMoved(() => scheduleWindowStateSave(win))
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);
		// Flush window state on close: without this, unmaximizing and
		// closing within the 400 ms debounce window loses the save and
		// the next launch restores maximized=true again.
		async function flushWindowStateAndDrafts() {
			clearTimeout(windowStateTimer);
			// Flush, but never let a hung IPC keep the window open.
			await Promise.race([
				Promise.all([
					persistWindowStateNow(win),
					// Wipe session-decrypted vault blobs before exit.
					prepareForExit().catch(() => undefined),
				]),
				new Promise((resolve) => setTimeout(resolve, 1000)),
			]).catch(() => undefined);
		}
		async function finishWindowClose(forceQuit = false) {
			if (windowCloseFlushed) return;
			windowCloseFlushed = true;
			await flushWindowStateAndDrafts();
			await win.destroy().catch(() => undefined);
			// With a tray present, destroying the window does not exit
			// the process; tray-quit must ask Rust to exit explicitly.
			if (forceQuit) await invoke("quit_app").catch(() => undefined);
		}
		void listen("hippo:quit-requested", async () => {
			if (deferForUnsaved(() => void finishWindowClose(true))) return;
			await finishWindowClose(true);
		})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);
		void win
			.onCloseRequested(async (event) => {
				if (windowCloseFlushed) return;
				event.preventDefault();
				if (startup.closeToTray) {
					// Hide to the tray instead of quitting. Hide FIRST
					// (Rust also hides synchronously via on_window_event);
					// the draft/geometry flush continues against the
					// hidden window — it must never block the hide.
					await win.hide().catch(() => undefined);
					await flushWindowStateAndDrafts();
					return;
				}
				// Unsaved note draft: ask first (previous-build parity);
				// Save/Discard run the pending close, Cancel keeps it open.
				// With a tray present, destroying the window alone would
				// leave a windowless zombie process (tray "Show" could
				// never reopen it) — quit the process explicitly.
				const trayEnabled = startup.launchAtLogin || startup.closeToTray;
				if (deferForUnsaved(() => void finishWindowClose(trayEnabled))) return;
				await finishWindowClose(trayEnabled);
			})
			.then((unlisten) => cleanups.push(unlisten))
			.catch(() => undefined);
		// The window starts hidden; show it only once the saved geometry
		// (incl. maximized) has been applied, so launch never paints at
		// the config size and then jumps.
		void (async () => {
			const silent = await invoke<boolean>("get_started_silent").catch(() => false);
			try {
				await restoreWindowState(win);
			} catch {
				/* restore already logs; showing must not depend on it */
			}
			// Autostart launches stay hidden in the tray until the user
			// asks for the window (tray click / second launch).
			if (!silent) {
				try {
					await win.show();
				} catch {
					/* Rust fallback timer will show the window */
				}
			}
		})();
		// Sync OS autostart registration + tray presence with settings
		// (non-blocking; failures surface only via the settings toggle).
		void (async () => {
			try {
				const on = await autostartEnabled();
				if (startup.launchAtLogin && !on) await enableAutostart();
				else if (!startup.launchAtLogin && on) await disableAutostart();
			} catch { /* plugin unavailable (e.g. browser harness) */ }
			void invoke("set_tray_enabled", {
				enabled: startup.launchAtLogin || startup.closeToTray,
				closeToTray: startup.closeToTray,
			}).catch(() => undefined);
		})();

		return () => {
			cleanups.forEach((cleanup) => cleanup());
		};
	});

	onDestroy(() => {
		clearTimeout(toastTimer);
		clearTimeout(windowStateTimer);
	});

	$effect(() => {
		if (!passwordPath && !passwordLibraryId) return;
		const frame = requestAnimationFrame(() => passwordInputEl?.focus());
		return () => cancelAnimationFrame(frame);
	});

	$effect(() => {
		applyAppearance(appearance);
		applyUiFont(uiFont);
	});
</script>

<svelte:window onkeydown={handleKeys} oncontextmenu={(event) => event.preventDefault()} />

<div
	class={`app-shell ${sidebarOpen ? "is-sidebar-open" : ""} ${focusMode ? "is-focus-mode" : ""} ${dropActive ? "is-drop-target" : ""}`}
	data-platform="desktop"
	style={`--sidebar-width: ${sidebarWidth}px;`}
>
	<Titlebar
		{tabs}
		{activeTabId}
		showTabs={tabsVisible}
		tabContainers={appearance.tabContainers}
		tabBorders={appearance.tabBorders}
		{sidebarOpen}
		{windowMaximized}
		onTabClick={handleTabClick}
		onTabClose={handleTabClose}
		onJoinSplit={(draggedId, targetId) => void joinSplit(draggedId, targetId)}
		onNewTab={handleNewTab}
		onToggleSidebar={toggleSidebar}
		onCloseWindow={closeWindow}
		onMinimizeWindow={minimizeWindow}
		onToggleMaximize={toggleMaximizeWindow}
		onOpenPalette={() => (paletteOpen = true)}
		{notifications}
		{notificationsOpen}
		onToggleNotifications={() => (notificationsOpen = !notificationsOpen)}
		onClearNotifications={() => (notifications = [])}
		onCloseNotifications={() => (notificationsOpen = false)}
	/>

	<Sidebar
		open={sidebarOpen}
		width={sidebarWidth}
		view={view}
		recents={visibleRecents}
		{identity}
		{activeWorkspace}
		onOpenFile={() => void pickAndOpen()}
		onGoHome={() => goHome()}
		onGoLibrary={() => guardNoteClose(() => (view = "library"))}
		onGoTrash={() => guardNoteClose(() => (view = "trash"))}
		onGoTools={() => guardNoteClose(() => (view = "tools"))}
		onGoNotes={() => (view = "notes")}
		onOpenSettings={() => (settingsOpen = true)}
		onActivateWorkspace={(id) => void activateWorkspace(id)}
		onAddWorkspace={() => (addWorkspaceOpen = true)}
		onRenameUser={renameUser}
		showLockVault={!!vault?.is_vault && !vault.locked}
		onLockVault={() => void lockActiveVault()}
		{libraryCount}
		{trashCount}
		onOpenRecent={openRecent}
		onRemoveRecent={removeRecent}
		onClearRecents={clearRecents}
		onWidthChange={setSidebarWidth}
		{shortcutsOpen}
		onToggleShortcuts={toggleShortcuts}
	/>

	<main class="app-main">
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div
			id="document-panel"
			class="workspace"
			role={tabsVisible ? "tabpanel" : "region"}
			aria-label="Document viewer"
			tabindex={0}
		>
			{#if (view === "reader" && doc) || (view === "document" && fileDoc)}
				<div class={`document-split ${hasSplit ? "is-split" : ""}`}>
					<div class="document-pane">
						{#if view === "reader" && doc}
							{#key doc.id}
								<PdfReader
									info={doc}
									{position}
									managed={docInLibrary}
									onAddToLibrary={() => void importCurrentExternal()}
									onClose={() => void closeCurrent()}
									onToast={showToast}
									{focusMode}
									onToggleFocusMode={toggleFocusMode}
									onPositionChange={(p) =>
										activeDocTab && updateTabPosition(activeDocTab.id, p)}
								/>
							{/key}
						{:else if fileDoc}
							{#if DocumentViewComp}<DocumentViewComp
								result={fileDoc}
								initialPage={fileInitialPage}
								onAddToLibrary={() => void importCurrentExternal()}
								onOpenInNotes={() => void openDocumentNote(fileDoc.document_id)}
								onClose={() => void closeCurrent()}
								{focusMode}
								onToggleFocusMode={toggleFocusMode}
								wordTheme={notesSettings.wordDocumentTheme}
								sheetTheme={notesSettings.sheetDocumentTheme}
							/>{:else}<div class="view-loading">Loading…</div>{/if}
						{/if}
					</div>
					{#if hasSplit}
						<div class="document-pane document-pane-split">
							<div class="document-pane-bar">
								<span class="document-pane-title" title={splitTitle}>{splitTitle}</span>
								<div class="document-pane-actions">
									<FocusModeButton
										class="tool-button"
										active={focusMode}
										onToggle={toggleFocusMode}
									/>
									<TooltipButton
										class="tool-button"
										onclick={() => void closeSplit()}
										aria-label="Close split view"
										label="Close split view"
									>
										<Icon name="close" size={15} />
									</TooltipButton>
								</div>
							</div>
							{#if splitTab}
								{#if splitTab.kind === "pdf"}
									{#key splitTab.info.id}
										<PdfReader
											info={splitTab.info}
											position={splitTab.position}
											managed={splitTab.managed}
											onClose={() => void closeSplit()}
											onToast={showToast}
											{focusMode}
											onToggleFocusMode={toggleFocusMode}
											onPositionChange={(p) => updateTabPosition(splitTab.id, p)}
										/>
									{/key}
								{:else}
									{#if DocumentViewComp}<DocumentViewComp
										inSplit
										result={splitTab.file}
										onOpenInNotes={() => void openDocumentNote(splitTab.file.document_id)}
										onClose={() => void closeSplit()}
										{focusMode}
										onToggleFocusMode={toggleFocusMode}
										wordTheme={notesSettings.wordDocumentTheme}
										sheetTheme={notesSettings.sheetDocumentTheme}
									/>{:else}<div class="view-loading">Loading…</div>{/if}
								{/if}
							{:else if splitNoteId}
								{#key splitNoteId}
									{#if NotesViewComp}<NotesViewComp
										embeddedNoteId={splitNoteId}
										onToast={showToast}
										{notesSettings}
										onNotesSettingsChange={changeNotesSettings}
										documentCollections={noteDocumentCollections}
										documentMeta={noteDocumentMeta}
										onOpenDocumentSplit={(id) => void openSplitFromLibrary(id)}
										onOpenNoteSplit={(note) => openNoteInSplit(note.id, note.title || "Untitled note")}
										onOpenNoteInNewTab={(noteId, label) => openNoteInNewTab(noteId, label)}
										onNoteTitleChange={onNoteTitleChange}
										notesSyncVersion={notesSyncVersion}
										onNotesChanged={handleNotesChanged}
									/>{:else}<div class="view-loading">Loading…</div>{/if}
								{/key}
							{:else}
								<SplitPicker
									documents={libraryDocs}
									notes={splitNotes}
													onPickDocument={(id) => void openSplitFromLibrary(id)}
													onPickNote={(note) =>
														openNoteInSplit(note.id, note.title || "Untitled note")}
								/>
							{/if}
						</div>
					{/if}
				</div>
			{:else if view === "tools"}
				{#if ToolsViewComp}<ToolsViewComp documents={libraryDocs} onToast={showToast} toolSettings={librarySettings} onToolSettingsChange={changeLibrarySettings} />{:else}<div class="view-loading">Loading…</div>{/if}
			{:else if view === "notes" && notesSplit}
				<div class="document-split is-split">
					<div class="document-pane">
						{#if NotesViewComp}<NotesViewComp
							onToast={showToast}
							{notesSettings}
							focusNote={pendingNoteFocus}
							onFocusNoteHandled={(nonce) => {
								if (pendingNoteFocus?.nonce === nonce) pendingNoteFocus = null;
							}}
							{focusMode}
							onToggleFocusMode={toggleFocusMode}
							onNotesSettingsChange={changeNotesSettings}
							documentCollections={noteDocumentCollections}
							documentMeta={noteDocumentMeta}
							onOpenDocumentSplit={(id) => void openSplitFromLibrary(id)}
							onOpenNoteSplit={(note) => openNoteInSplit(note.id, note.title || "Untitled note")}
							onOpenNoteInNewTab={(noteId, label) => openNoteInNewTab(noteId, label)}
							onNavigateNote={(id) => {
								guardNoteClose(() => {
									pendingNoteFocus = { id, nonce: Date.now() };
								});
							}}
							onDirtyChange={(dirtyFlag, label) => {
								notesDirty = dirtyFlag;
								if (label) notesDirtyLabel = label;
							}}
							registerSaver={(saver) => (noteSaver = saver)}
							onNoteTitleChange={onNoteTitleChange}
							notesSyncVersion={notesSyncVersion}
							onNotesChanged={handleNotesChanged}
						/>{:else}<div class="view-loading">Loading…</div>{/if}
					</div>
					<div class="document-pane document-pane-split">
						<div class="document-pane-bar">
							<span class="document-pane-title" title={splitTitle}>{splitTitle}</span>
							<div class="document-pane-actions">
								<FocusModeButton
									class="tool-button"
									active={focusMode}
									onToggle={toggleFocusMode}
								/>
								<TooltipButton
									class="tool-button"
									onclick={() => void closeSplit()}
									aria-label="Close split view"
									label="Close split view"
								>
									<Icon name="close" size={15} />
								</TooltipButton>
							</div>
						</div>
						{#if splitTab}
							{#if splitTab.kind === "pdf"}
								{#key splitTab.info.id}
									<PdfReader
										info={splitTab.info}
										position={splitTab.position}
										managed={splitTab.managed}
										onClose={() => void closeSplit()}
										onToast={showToast}
										{focusMode}
										onToggleFocusMode={toggleFocusMode}
										onPositionChange={(p_) => updateTabPosition(splitTab.id, p_)}
									/>
								{/key}
							{:else}
								{#if DocumentViewComp}<DocumentViewComp
									inSplit
									result={splitTab.file}
									onOpenInNotes={() => void openDocumentNote(splitTab.file.document_id)}
									onClose={() => void closeSplit()}
									{focusMode}
									onToggleFocusMode={toggleFocusMode}
									wordTheme={notesSettings.wordDocumentTheme}
									sheetTheme={notesSettings.sheetDocumentTheme}
								/>{:else}<div class="view-loading">Loading…</div>{/if}
							{/if}
						{:else if splitNoteId}
							{#key splitNoteId}
								{#if NotesViewComp}<NotesViewComp
									embeddedNoteId={splitNoteId}
									onToast={showToast}
									{notesSettings}
									onNotesSettingsChange={changeNotesSettings}
									documentCollections={noteDocumentCollections}
									documentMeta={noteDocumentMeta}
									onOpenDocumentSplit={(id) => void openSplitFromLibrary(id)}
									onOpenNoteSplit={(note) => openNoteInSplit(note.id, note.title || "Untitled note")}
									onOpenNoteInNewTab={(noteId, label) => openNoteInNewTab(noteId, label)}
									onNoteTitleChange={onNoteTitleChange}
									notesSyncVersion={notesSyncVersion}
									onNotesChanged={handleNotesChanged}
								/>{:else}<div class="view-loading">Loading…</div>{/if}
							{/key}
						{:else}
							<SplitPicker
								documents={libraryDocs}
								notes={splitNotes}
								onPickDocument={(id) => void openSplitFromLibrary(id)}
								onPickNote={(note) =>
									openNoteInSplit(note.id, note.title || "Untitled note")}
							/>
						{/if}
					</div>
				</div>
			{:else if view === "notes"}
				{#if NotesViewComp}<NotesViewComp
					onToast={showToast}
					{notesSettings}
					focusNote={pendingNoteFocus}
					onFocusNoteHandled={(nonce) => {
						if (pendingNoteFocus?.nonce === nonce) pendingNoteFocus = null;
					}}
					{focusMode}
					onToggleFocusMode={toggleFocusMode}
					onNotesSettingsChange={changeNotesSettings}
					documentCollections={noteDocumentCollections}
					documentMeta={noteDocumentMeta}
					onOpenDocumentSplit={(id) => void openSplitFromLibrary(id)}
					onOpenNoteSplit={(note) => openNoteInSplit(note.id, note.title || "Untitled note")}
					onOpenNoteInNewTab={(noteId, label) => openNoteInNewTab(noteId, label)}
					onNavigateNote={(id) => {
						guardNoteClose(() => {
							pendingNoteFocus = { id, nonce: Date.now() };
						});
					}}
					onDirtyChange={(dirtyFlag, label) => {
						notesDirty = dirtyFlag;
						if (label) notesDirtyLabel = label;
					}}
					registerSaver={(saver) => (noteSaver = saver)}
					onNoteTitleChange={onNoteTitleChange}
					notesSyncVersion={notesSyncVersion}
					onNotesChanged={handleNotesChanged}
				/>{:else}<div class="view-loading">Loading…</div>{/if}
			{:else if view === "library" || view === "trash"}
				<LibraryView
					documents={libraryDocs}
					{view}
					collections={collectionsList}
					tags={tagsList}
					busy={libraryBusy}
					onOpenDocument={openLibraryDocument}
					onOpenDocumentAtPage={openLibraryDocumentAtPage}
					onOpenDocumentSplit={(doc) => void openSplitFromLibrary(doc.id)}
					onOpenDocumentNewTab={(doc) => void openLibraryDocumentNewTab(doc.id)}
					onImportFile={openImportDialog}
					onExportDocument={(document) => void exportLibraryDocument(document)}
					onListJobs={(id) => listJobs(id)}
					onHippobundle={() => (hippobundleOpen = true)}
					onTrashDocument={trashLibraryDocument}
					onRestoreDocument={restoreLibraryDocument}
					onDeleteForever={deleteForeverDocument}
					trashedNotes={trashedNotes}
					onRestoreNote={restoreTrashedNote}
					onDeleteNoteForever={deleteForeverNote}
					onEmptyTrash={emptyTrashDocuments}
					onBulkTrash={bulkTrashDocuments}
					onBulkAddLabel={bulkAddLabel}
					onBulkRestore={bulkRestoreDocuments}
					onBulkDeleteForever={bulkDeleteForeverDocuments}
					onCreateCollection={(name) => createNamedLabel("collection", name)}
					onRenameCollection={(id, name) => renameNamedLabel("collection", id, name)}
					onDeleteCollection={(id) => deleteNamedLabel("collection", id)}
					onCreateTag={(name) => createNamedLabel("tag", name)}
					onRenameTag={(id, name) => renameNamedLabel("tag", id, name)}
					onDeleteTag={(id) => deleteNamedLabel("tag", id)}
					onRenameDocument={renameLibraryDocument}
					onToggleDocumentCollection={toggleDocumentCollection}
					onToggleDocumentTag={toggleDocumentTag}
					onSearchText={(query) => searchLibrary(query)}
					onSearchFacets={(query) => searchFacets(query)}
					onOpenNote={openNoteById}
					onGoLibrary={() => (view = "library")}
					onNewNote={() => void handleNewNoteFromLibrary()}
				/>
			{:else}
				<HomeView
					recents={visibleRecents}
					{accountName}
					onOpen={() => void pickAndOpen()}
					onOpenRecent={openRecent}
					onOpenRecentSplit={openSplitRecent}
					onImport={() => openImportDialog()}
				/>
			{/if}
		</div>
	</main>

	{#if sidebarOpen}
		<div class="sidebar-backdrop" aria-hidden="true" onclick={() => setSidebarOpen(false)}></div>
	{/if}

	{#if dropActive}
		<div class="drop-overlay">Drop a PDF to open it</div>
	{/if}

	{#if toast}
		<div class={`toast ${toast.tone === "error" ? "is-error" : ""}`} role="status">
			{toast.message}
			<button type="button" class="toast-dismiss" aria-label="Dismiss" onclick={() => (toast = null)}>
				×
			</button>
		</div>
	{/if}

	{#if importDialogOpen}
		<ImportDialog
			items={importItems}
			collections={collectionsList}
			busy={libraryBusy}
			progress={importProgress}
			onClose={closeImportDialog}
			onPickFiles={() => void pickImportFiles()}
			onPickFolder={() => void pickImportFolder()}
			onRemoveFile={removeImportFile}
			onConfirm={(collectionId) => void confirmImport(collectionId)}
		/>
	{/if}

	<CommandPalette
		open={paletteOpen}
		entries={paletteEntries}
		onClose={() => (paletteOpen = false)}
		searchDocumentText={searchPaletteText}
				loadPreviewText={loadPalettePreviewText}
	/>

	<ShortcutHelp open={shortcutsOpen} onClose={() => (shortcutsOpen = false)} />
	<ChangelogWizard
		open={changelogOpen}
		entries={changelogEntries}
		currentVersion={changelogVersion}
		onFinish={finishChangelogWizard}
	/>

	<UnsavedChangesDialog
		open={pendingNoteClose !== null}
		sources={[notesDirtyLabel]}
		busy={noteSaveBusy}
		onSave={() => void savePendingNoteClose()}
		onDiscard={discardPendingNoteClose}
		onCancel={() => {
							pendingNoteClose = null;
							pendingNoteFocus = null;
						}}
	/>

	<AddWorkspaceDialog
		open={addWorkspaceOpen}
		onClose={() => (addWorkspaceOpen = false)}
		onCreate={async (name) => {
			await createWorkspace(name);
		}}
		onCreateEncrypted={async (name, passphrase) => {
			await createWorkspace(name, passphrase);
		}}
	/>

	{#if SettingsPanelComp}<SettingsPanelComp
		open={settingsOpen}
		{identity}
		{appearance}
		{notesSettings}
		{textScale}
		{uiFont}
		{startup}
		{librarySettings}
		{ocrLanguages}
		updateAvailableVersion={availableUpdateVersion}
		hasUnsavedNotes={notesDirty}
		onClose={() => (settingsOpen = false)}
		onAppearanceChange={changeAppearance}
		onTextScaleStep={stepTextScale}
		onUiFontChange={changeUiFont}
		onStartupChange={changeStartup}
		onLibraryChange={changeLibrarySettings}
		onDocumentTabsChange={(enabled) => {
			// The persisted setting is authoritative: clear any
			// session-only force-visibility so disabling hides the
			// strip immediately (and enabling needs no override).
			tabsForceVisible = false;
			changeAppearance({ ...appearance, showTabs: enabled });
		}}
		onNotesSettingsChange={changeNotesSettings}
		onUsernameSave={async (name) => renameUser(name)}
		onChoosePicture={chooseAvatar}
		onClearPicture={clearAvatar}
		onSelectDefaultAvatar={selectDefaultAvatar}
		onRebuildSearchIndex={async () => rebuildSearchIndex()}
		onVerifyStorage={async () => verifyLibraryStorage()}
		onGetStorageUsage={async () => getStorageUsage()}
		onShowWhatsNew={() => void showWhatsNew()}
		onAddWorkspaceRequest={() => (addWorkspaceOpen = true)}
		onWorkspaceRename={async (id, name) => {
			renameWorkspace(id, name);
		}}
		onWorkspaceDelete={async (id) => {
			await deleteWorkspace(id);
		}}
		onWorkspaceActivate={async (id) => {
			await activateWorkspace(id);
		}}
		vaultStatus={vault}
		onLockVault={async () => { await lockActiveVault(); }}
		onEncryptWorkspace={async (passphrase) => { await encryptActiveWorkspace(passphrase); }}
		onChangeVaultPassphrase={async (oldPassphrase, newPassphrase) => {
			await changeActiveVaultPassphrase(oldPassphrase, newPassphrase);
		}}
	/>{:else}<div class="view-loading">Loading…</div>{/if}

	{#if hippobundleOpen}
		<HippobundleDialog
			workspaceName={activeWorkspace.name}
			workspaceEncrypted={activeWorkspace.encrypted}
			collections={collectionsList}
			busy={libraryBusy}
			onClose={closeHippobundle}
			onExport={handleExportHippobundle}
			onImport={handleImportHippobundle}
		/>
	{/if}

	{#if vaultLocked}
		<div class="password-backdrop" role="presentation">
			<div
				class="password-dialog"
				role="dialog"
				aria-modal="true"
				aria-labelledby="vault-heading"
			>
				<form
					class="password-form"
					onsubmit={(event) => {
						event.preventDefault();
						void submitVaultUnlock();
					}}
				>
					<h2 id="vault-heading">Vault locked</h2>
					<p class="password-hint">
						This workspace is encrypted at rest. Enter its passphrase to unlock it on
						this device. Nothing is uploaded or shared.
					</p>
					<label for="vault-passphrase">Passphrase</label>
					<PasswordInput
						id="vault-passphrase"
						bind:inputEl={vaultInputEl}
						bind:value={vaultPassphrase}
						autocomplete="current-password"
						ariaLabel="Vault passphrase"
					/>
					{#if vaultError}
						<p class="password-error">{vaultError}</p>
					{/if}
					<div class="password-actions">
						<button type="submit" class="btn-primary" disabled={vaultBusy || !vaultPassphrase}>
							{vaultBusy ? "Unlocking…" : "Unlock"}
						</button>
					</div>
				</form>
			</div>
		</div>
	{/if}

	{#if passwordPath || passwordLibraryId}
		<div class="password-backdrop" role="presentation">
			<div
				class="password-dialog"
				role="dialog"
				aria-modal="true"
				aria-labelledby="password-heading"
			>
				<form
					class="password-form"
					onsubmit={(event) => {
						event.preventDefault();
						submitPassword();
					}}
				>
					<h2 id="password-heading">Password required</h2>
					<p>This PDF is protected. The passphrase stays on this device.</p>
					<PasswordInput
						bind:inputEl={passwordInputEl}
						bind:value={passwordInput}
						placeholder="Password"
						ariaLabel="PDF password"
					/>
					{#if passwordError}
						<p class="password-error">{passwordError}</p>
					{/if}
					<div class="password-actions">
						<button
							type="button"
							class="btn-secondary"
							onclick={() => {
								passwordPath = null;
								passwordLibraryId = null;
								passwordError = null;
								passwordInput = "";
							}}
						>
							Cancel
						</button>
						<button type="submit" class="btn-primary" disabled={busy || !passwordInput}>
							{busy ? "Unlocking…" : "Unlock"}
						</button>
					</div>
				</form>
			</div>
		</div>
	{/if}
</div>

<style>
	.toast {
		display: flex;
		align-items: flex-start;
		gap: 10px;
	}

	.toast-dismiss {
		flex: 0 0 auto;
		width: 20px;
		height: 20px;
		padding: 0;
		border: 0;
		border-radius: 4px;
		background: transparent;
		color: currentColor;
		font-size: 15px;
		line-height: 1;
		opacity: 0.7;
	}

	.toast-dismiss:hover {
		opacity: 1;
	}

	/* Split document view (previous-build parity): two 50% panes. */
	.document-split {
		display: flex;
		flex: 1;
		min-height: 0;
		min-width: 0;
	}

	.document-split.is-split > .document-pane {
		width: 50%;
		min-width: 0;
	}

	.document-pane {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-height: 0;
		min-width: 0;
		border-right: 1px solid var(--line);
	}

	.document-pane:last-child {
		border-right: 0;
	}

	.document-pane-bar {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 34px;
		padding: 4px 10px;
		border-bottom: 1px solid var(--line);
		background: var(--bg-elevated);
		color: var(--ink-soft);
		font-size: 11px;
		flex: 0 0 auto;
	}

	.document-pane-title {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.document-pane-actions {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	.password-backdrop {
		position: fixed;
		inset: 0;
		z-index: 200;
		display: grid;
		place-items: center;
		background: color-mix(in srgb, var(--bg) 30%, rgb(8 8 10 / 55%));
		backdrop-filter: blur(3px);
	}

	.password-dialog {
		width: min(380px, calc(100vw - 48px));
		padding: 22px;
		border: 1px solid var(--line-strong);
		border-radius: 12px;
		background: var(--surface);
		box-shadow: var(--shadow-float);
	}

	.password-form {
		display: flex;
		flex-direction: column;
		gap: 12px;
	}

	.password-dialog h2 {
		margin: 0;
		font-family: var(--font-serif);
		font-size: 21px;
		font-weight: 600;
	}

	.password-dialog p {
		margin: 0;
		color: var(--ink-soft);
		font-size: 12.5px;
		line-height: 1.5;
	}

	.password-dialog :global(input) {
		height: 36px;
		padding: 0 10px;
		border: 1px solid var(--line-strong);
		border-radius: 7px;
		background: var(--bg-elevated);
		color: var(--ink);
		font-size: 13px;
		outline: none;
	}

	.password-dialog :global(input:focus) {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 18%, transparent);
	}

	.password-error {
		color: var(--danger) !important;
	}

	.password-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 4px;
	}

	.app-shell.is-drop-target .workspace::after {
		position: absolute;
		z-index: 40;
		inset: 8px;
		border: 2px dashed var(--accent);
		border-radius: 12px;
		background: color-mix(in srgb, var(--accent-soft) 82%, transparent);
		content: "";
		pointer-events: none;
	}
</style>
