<script lang="ts">
	import { onMount } from "svelte";
	import { getVersion } from "@tauri-apps/api/app";
	import Icon from "../shared/Icons.svelte";
	import { checkForUpdate, downloadAndInstallUpdate } from "../../lib/updater";
	import MenuSelect from "../shared/MenuSelect.svelte";
	import PasswordInput from "../shared/PasswordInput.svelte";
	import EncryptWorkspaceDialog from "../dialogs/EncryptWorkspaceDialog.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import { DEFAULT_NOTES_SETTINGS, DOCUMENT_SURFACE_OPTIONS, THEME_OPTIONS } from "../../lib/theme";
	import wordmarkBanner from "../../../../../assets/brand/hippocodex-wordmark.svg";
	import { UI_FONT_OPTIONS, type UiFontId } from "../../lib/fonts";
	import type { StartupSettings } from "../../lib/startup";
	import type { LibrarySettings } from "../../lib/librarySettings";
	import { libreofficeInfo, type LibreOfficeInfo } from "../../lib/api";
	import { shortcutGroups } from "../../lib/shortcuts";
	import {
		DEFAULT_AVATARS,
		defaultAvatarSvgDataUrl,
		rasterizeDefaultAvatar,
		type DefaultAvatar,
	} from "../../lib/avatars";

	import "../../styles/shortcuts.css";
	import type { Appearance, NotesSettings } from "../../lib/theme";
	import type { LocalIdentity, Workspace } from "../../lib/identity";
	import type { StorageHealth, StorageUsage, VaultStatus } from "../../lib/api";
	import { formatBytes } from "../../lib/format";

	const modKey =
		typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "")
			? "⌘"
			: "Ctrl";

	type SettingsTab = "appearance" | "notes" | "reading" | "workspaces" | "account" | "app" | "tools" | "shortcuts" | "about";

	const TABS: Array<{
		id: SettingsTab;
		label: string;
		icon: "gear" | "settings" | "pencil" | "book" | "vault" | "user" | "keyboard" | "library" | "tools";
		keywords: string;
	}> = [
		{
			id: "appearance",
			label: "Appearance",
			icon: "settings",
			keywords: "theme light dark matte lavish pure black paper effects blur motion text scale tabs containers borders close"
		},
		{
			id: "account",
			label: "Account",
			icon: "user",
			keywords: "username profile avatar picture"
		},
		{
			id: "notes",
			label: "Notes",
			icon: "pencil",
			keywords: "notes autosave delay milliseconds versions notelist note list title divider font family size default mode line spacing bottom padding table corner radius formatting menu line numbers wrap tab size"
		},
		{
			id: "reading",
			label: "Reading",
			icon: "book",
			keywords: "reading width comfortable wide full pdf resume reading state position zoom page magnification default"
		},
		{
			id: "workspaces",
			label: "Workspaces",
			icon: "vault",
			keywords: "create rename delete activate vault"
		},
		{
			id: "tools",
			label: "Tools",
			icon: "tools",
			keywords: "import store presentations powerpoint pptx pdf convert libreoffice documents files"
		},
		{
			id: "shortcuts",
			label: "Shortcuts",
			icon: "keyboard",
			keywords: "keyboard shortcuts hotkeys keys"
		},
		{
			id: "app",
			label: "App",
			icon: "gear",
			keywords: "updates check download install startup launch login autostart tray close background storage database disk usage blobs cache search index verify workspace size"
		},
		{
			id: "about",
			label: "About",
			icon: "book",
			keywords: "version privacy license support"
		}
	];

	const TAB_SESSION_OPTIONS = [
		{ value: "clear", label: "Clear tabs" },
		{ value: "restore", label: "Restore tabs" }
	] as const;

	const TAB_CONTAINER_OPTIONS = [
		{ value: "individual", label: "Individual containers" },
		{ value: "grouped", label: "Grouped container" }
	] as const;

	const TAB_BORDER_OPTIONS = [
		{ value: "focused", label: "Focused tab" },
		{ value: "all", label: "All tabs" }
	] as const;

	const NOTE_FONT_OPTIONS = [
		{ value: "system", label: "System UI" },
		{ value: "sans", label: "Sans" },
		{ value: "inter", label: "Inter" },
		{ value: "geist", label: "Geist" },
		{ value: "manrope", label: "Manrope" },
		{ value: "google-sans", label: "Google Sans" },
		{ value: "serif", label: "Serif" },
		{ value: "handwriting", label: "Handwriting" },
		{ value: "mono", label: "Mono" }
	] as const;

	const UI_FONT_MENU_OPTIONS = UI_FONT_OPTIONS.map((option) => ({
		value: option.id,
		label: option.label,
	}));

	const NOTE_LINE_HEIGHT_OPTIONS = [
		{ value: "1.5", label: "1.5" },
		{ value: "1.6", label: "1.6" },
		{ value: "1.7", label: "1.7" },
		{ value: "1.8", label: "1.8" },
		{ value: "custom", label: "Custom" }
	] as const;

	const NOTE_MODE_OPTIONS = [
		{ value: "editing", label: "Editing" },
		{ value: "reading", label: "Reading" }
	] as const;

	const NOTE_TAB_SIZE_OPTIONS = [
		{ value: "2", label: "2 spaces" },
		{ value: "4", label: "4 spaces" },
		{ value: "8", label: "8 spaces" }
	] as const;

	const VERSION_LIMIT_OPTIONS = [
		{ value: "10", label: "10 versions" },
		{ value: "25", label: "25 versions" },
		{ value: "50", label: "50 versions" },
		{ value: "100", label: "100 versions" }
	] as const;

	interface SettingsPanelProps {
		open: boolean;
		identity: LocalIdentity;
		appearance: Appearance;
		notesSettings: NotesSettings;
		textScale: number;
		uiFont: UiFontId;
		startup: StartupSettings;
		librarySettings: LibrarySettings;
		/** Tessdata language codes present on this install (OCR). */
		ocrLanguages?: string[];
		/** Version found by a startup update check, if any. */
		updateAvailableVersion?: string | null;
		/** True while the open note has unsaved changes (install guard). */
		hasUnsavedNotes?: boolean;
		onClose: () => void;
		onAppearanceChange: (next: Appearance) => void;
		onTextScaleStep: (direction: 1 | -1) => void;
		onUiFontChange: (next: UiFontId) => void;
		onStartupChange: (next: StartupSettings) => void;
		onLibraryChange: (next: LibrarySettings) => void;
		onDocumentTabsChange: (enabled: boolean) => void;
		onNotesSettingsChange: (next: NotesSettings) => void;
		onUsernameSave: (username: string) => Promise<void>;
		canChoosePicture?: boolean;
		onChoosePicture: () => Promise<void>;
		onClearPicture: () => Promise<void>;
		/** Pick a built-in default avatar (rasterized by the shell). */
		onSelectDefaultAvatar?: (preset: DefaultAvatar) => Promise<void>;
		onAddWorkspaceRequest?: () => void;
		onWorkspaceRename: (id: string, name: string) => Promise<void>;
		onWorkspaceDelete: (id: string) => Promise<void>;
		onWorkspaceActivate: (id: string) => Promise<void>;
		onRebuildSearchIndex?: () => Promise<number>;
		onVerifyStorage?: () => Promise<StorageHealth>;
		onGetStorageUsage?: () => Promise<StorageUsage>;
		/** Reopen the post-update changelog wizard for this version (About tab). */
		onShowWhatsNew?: () => void;
		vaultStatus?: VaultStatus | null;
		onLockVault?: () => Promise<void>;
		onEncryptWorkspace?: (passphrase: string) => Promise<void>;
		onChangeVaultPassphrase?: (oldPassphrase: string, newPassphrase: string) => Promise<void>;
	}

	let {
		open,
		identity,
		appearance,
		notesSettings,
		textScale,
		uiFont,
		startup,
		librarySettings,
		ocrLanguages = [],
		updateAvailableVersion = null,
		hasUnsavedNotes = false,
		onClose,
		onAppearanceChange,
		onTextScaleStep,
		onUiFontChange,
		onStartupChange,
		onLibraryChange,
		onDocumentTabsChange,
		onNotesSettingsChange,
		onUsernameSave,
		canChoosePicture = true,
		onChoosePicture,
		onClearPicture,
		onSelectDefaultAvatar,
		onAddWorkspaceRequest,
		onWorkspaceRename,
		onWorkspaceDelete,
		onWorkspaceActivate,
		onRebuildSearchIndex,
		onVerifyStorage,
		onGetStorageUsage,
		onShowWhatsNew,
		vaultStatus = null,
		onLockVault,
		onEncryptWorkspace,
		onChangeVaultPassphrase
	}: SettingsPanelProps = $props();

	let tab = $state<SettingsTab>("appearance");
	let loInfo = $state<LibreOfficeInfo | null>(null);
	let loProbed = $state(false);
	onMount(() => {
		void libreofficeInfo()
			.then((v) => {
				loInfo = v;
				loProbed = true;
			})
			.catch(() => {
				loProbed = true;
			});
	});
	// Built-in avatar presets: rasterized PNGs are generated once so
	// the currently selected preset can be recognised (exact data-URL
	// match with what the shell persists) and ringed in the chooser.
	// Until a preset's PNG is ready its thumbnail uses the inline SVG.
	let presetDataUrls = $state<Record<string, string>>({});
	let choosingPresetId = $state<string | null>(null);
	onMount(() => {
		void (async () => {
			for (const preset of DEFAULT_AVATARS) {
				try {
					const url = await rasterizeDefaultAvatar(preset);
					presetDataUrls = { ...presetDataUrls, [preset.id]: url };
				} catch {
					/* thumbnail falls back to the inline SVG */
				}
			}
		})();
	});

	function isPresetSelected(id: string): boolean {
		const url = presetDataUrls[id];
		return !!url && identity.account.avatarDataUrl === url;
	}

	async function chooseDefaultAvatar(preset: DefaultAvatar) {
		if (!onSelectDefaultAvatar || choosingPresetId) return;
		choosingPresetId = preset.id;
		try {
			await onSelectDefaultAvatar(preset);
		} finally {
			choosingPresetId = null;
		}
	}

	let settingsSearch = $state("");
	let error = $state<string | null>(null);
	let busy = $state(false);
	let rebuildResult = $state<string | null>(null);
	let storageHealth = $state<StorageHealth | null>(null);
	let storageUsage = $state<StorageUsage | null>(null);
	let storageLoading = $state(false);
	let storageError = $state<string | null>(null);

	async function loadStorageUsage(force = false) {
		if (!onGetStorageUsage || storageLoading) return;
		if (storageUsage && !force) return;
		storageLoading = true;
		storageError = null;
		try {
			storageUsage = await onGetStorageUsage();
		} catch (cause) {
			storageError = cause instanceof Error ? cause.message : String(cause);
		} finally {
			storageLoading = false;
		}
	}

	$effect(() => {
		if (open && tab === "app") void loadStorageUsage();
	});

	const storageSegments = $derived.by(() => {
		const u = storageUsage;
		if (!u || u.total_bytes <= 0) return [];
		const sum = (pick: (w: StorageUsage["workspaces"][number]) => number) =>
			u.workspaces.reduce((acc, w) => acc + pick(w), 0);
		return [
			{ key: "db", label: "Databases", bytes: sum((w) => w.database_bytes), cls: "storage-seg-db" },
			{ key: "blobs", label: "Library files", bytes: sum((w) => w.blobs_bytes), cls: "storage-seg-blobs" },
			{ key: "att", label: "Attachments", bytes: sum((w) => w.attachments_bytes), cls: "storage-seg-att" },
			{ key: "cache", label: "Page cache", bytes: u.cache_bytes, cls: "storage-seg-cache" },
			{ key: "other", label: "Other app data", bytes: u.other_bytes, cls: "storage-seg-other" },
		].filter((seg) => seg.bytes > 0);
	});

	function storageWsName(id: string): string {
		return (
			identity.workspaces.find((w) => w.id === id)?.name ??
			(id === "default" ? "Default" : id)
		);
	}

	function storagePct(bytes: number): number {
		const total = storageUsage?.total_bytes ?? 0;
		return total > 0 ? (bytes / total) * 100 : 0;
	}

	// App updates (Settings → App). Manual check always available;
	// startup check only when appearance.autoUpdateCheck is on.
	let appVersion = $state("");
	let updateBusy = $state<"checking" | "downloading" | null>(null);
	let updateProgress = $state(0);
	let updateError = $state<string | null>(null);
	let checkedUpToDate = $state(false);
	let locallyFoundVersion = $state<string | null>(null);
	const pendingUpdateVersion = $derived(locallyFoundVersion ?? updateAvailableVersion);

	$effect(() => {
		if (open && !appVersion) {
			void getVersion()
				.then((v) => (appVersion = v))
				.catch(() => undefined);
		}
	});

	async function runUpdateCheck() {
		updateBusy = "checking";
		updateError = null;
		checkedUpToDate = false;
		try {
			const info = await checkForUpdate();
			locallyFoundVersion = info?.version ?? null;
			checkedUpToDate = !info;
		} catch (cause) {
			const msg = cause instanceof Error ? cause.message : String(cause);
			updateError = `Could not check for updates (${msg}).`;
		} finally {
			updateBusy = null;
		}
	}

	async function runUpdateInstall() {
		if (hasUnsavedNotes) {
			updateError = "Save your open note before installing the update.";
			return;
		}
		updateBusy = "downloading";
		updateProgress = 0;
		updateError = null;
		try {
			await downloadAndInstallUpdate((pct) => (updateProgress = pct));
		} catch (cause) {
			updateError = `Update failed: ${String(cause)}`;
			updateBusy = null;
		}
	}
	let usernameDraft = $derived(identity.account.username);
	let renamingId = $state<string | null>(null);
	let renameInputEl: HTMLInputElement | null = $state(null);

	$effect(() => {
		if (renamingId) {
			const frame = requestAnimationFrame(() => {
				renameInputEl?.focus();
				renameInputEl?.select();
			});
			return () => cancelAnimationFrame(frame);
		}
	});

	$effect(() => {
		if (!workspaceMenuId) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!((event.target as Element).closest(".workspace-menu-wrap"))) {
				workspaceMenuId = null;
			}
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") workspaceMenuId = null;
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		window.addEventListener("keydown", onKeyDown, true);
		return () => {
			window.removeEventListener("pointerdown", onPointerDown, true);
			window.removeEventListener("keydown", onKeyDown, true);
		};
	});
	let renameDraft = $state("");
	let closeRef: HTMLButtonElement | null = $state(null);
	let skipRenameBlur = false;
	let workspaceMenuId = $state<string | null>(null);
	let vaultNewPassphrase = $state("");
	let vaultOldPassphrase = $state("");
	let vaultConfirmPassphrase = $state("");
	// Encrypt-workspace dialog (opened from a workspace's ⋯ menu).
	let encryptDialogOpen = $state(false);
	let encryptBusy = $state(false);
	let encryptError = $state<string | null>(null);

	async function confirmEncryptWorkspace(passphrase: string) {
		if (!onEncryptWorkspace) return;
		encryptBusy = true;
		encryptError = null;
		try {
			await onEncryptWorkspace(passphrase);
			encryptDialogOpen = false;
		} catch (cause) {
			encryptError = cause instanceof Error ? cause.message : String(cause);
		} finally {
			encryptBusy = false;
		}
	}

	function activeWorkspace(identity: LocalIdentity): Workspace {
		return identity.workspaces.find((w) => w.id === identity.activeWorkspaceId) ?? identity.workspaces[0];
	}

	function normalizeWorkspaceName(name: string): string {
		return name.trim().slice(0, 40);
	}

	function normalizeUsername(name: string): string {
		return name.trim().slice(0, 40);
	}

	function commitWorkspaceRename(ws: Workspace) {
		if (renamingId !== ws.id) return;
		renamingId = null;
		const name = normalizeWorkspaceName(renameDraft);
		if (name && name !== ws.name) {
			void run(async () => {
				await onWorkspaceRename(ws.id, name);
			});
		}
	}

	async function run(action: () => Promise<void>) {
		busy = true;
		error = null;
		try {
			await action();
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "That setting could not be saved.";
		} finally {
			busy = false;
		}
	}

	const current = $derived(activeWorkspace(identity));
	const normalizedSearch = $derived(settingsSearch.trim().toLowerCase());
	const visibleTabs = $derived(TABS.filter((item) => `${item.label} ${item.keywords}`.toLowerCase().includes(normalizedSearch)));

	$effect(() => {
		if (normalizedSearch && visibleTabs.length === 1) tab = visibleTabs[0].id;
	});

	$effect(() => {
		if (open) {
			error = null;
			requestAnimationFrame(() => closeRef?.focus());
		}
	});

	$effect(() => {
		usernameDraft = identity.account.username;
	});

	$effect(() => {
		if (open) {
			requestAnimationFrame(() => closeRef?.focus());
		}
	});

	// Map OCR language codes to user-friendly display names.
	// Internal codes (e.g. "eng") are passed to Tesseract;
	// display names are shown in the UI.
	const ocrLanguageLabels: Record<string, string> = {
		eng: "English (en-US)",
	};
</script>

{#if open}
	<div class="settings-overlay" role="dialog" aria-modal="true" aria-labelledby="settings-title">
		<div class="settings-panel" tabindex="-1">
			<nav class="settings-nav" aria-label="Settings sections">
				<span class="settings-nav-title">Settings</span>
				<label class="settings-search">
					<Icon name="search" size={14} />
					<input
						type="search"
						placeholder="Search settings"
						value={settingsSearch}
						oninput={(e) => settingsSearch = (e.target as HTMLInputElement).value}
						aria-label="Search settings"
					/>
				</label>
				{#each visibleTabs as item}
					<button
						type="button"
						id={`settings-tab-${item.id}`}
						class={tab === item.id ? "is-active" : ""}
						aria-current={tab === item.id ? "page" : undefined}
						onclick={() => {
							tab = item.id;
							error = null;
						}}
					>
						<Icon name={item.icon} size={15} />
						{item.label}
					</button>
				{/each}
				{#if visibleTabs.length === 0}
					<span class="settings-search-empty" role="status">No matching sections</span>
				{/if}
			</nav>

			<div class="settings-body">
				<header class="settings-header">
					<h1 id="settings-title">{TABS.find((item) => item.id === tab)?.label}</h1>
					<button
						bind:this={closeRef}
						type="button"
						class="settings-close"
						onclick={onClose}
						aria-label="Close settings"
					>
						<Icon name="close" size={16} />
					</button>
				</header>

				{#if error}
					<p class="settings-error" role="alert">{error}</p>
				{/if}

				<div class="settings-content" role="tabpanel" id={`settings-panel-${tab}`} aria-labelledby={`settings-tab-${tab}`}>
					{#if tab === "appearance"}
						<section class="settings-section" aria-labelledby="settings-appearance-heading">
							<h2 id="settings-appearance-heading">Appearance</h2>
							<p class="settings-lede">Theme and reading controls apply only to this app's chrome.</p>

							<div class="settings-group">
								<h3 class="settings-group-title">Theme &amp; reading</h3>
								<div class="settings-field">
									<span id="settings-theme-label">Theme</span>
									<div
										class="theme-grid settings-theme-grid"
										role="group"
										aria-labelledby="settings-theme-label"
										aria-describedby="settings-theme-help"
									>
										{#each THEME_OPTIONS as option}
											<TooltipButton
												class={`theme-option ${option.id === appearance.theme ? "is-selected" : ""}`}
												style={`--swatch-bg: ${option.swatch.bg}; --swatch-surface: ${option.swatch.surface}; --swatch-ink: ${option.swatch.ink}; --swatch-accent: ${option.swatch.accent}`}
												aria-pressed={option.id === appearance.theme}
												label={option.description}
												onclick={() => onAppearanceChange({ ...appearance, theme: option.id })}
											>
												<span class="theme-swatch" aria-hidden="true">
													{#if option.id === appearance.theme}
														<span class="theme-swatch-check"><Icon name="check" size={10} /></span>
													{/if}
												</span>
												<span class="theme-option-name">{option.label}</span>
											</TooltipButton>
										{/each}
									</div>
									<p id="settings-theme-help" class="settings-help">{(THEME_OPTIONS.find((o) => o.id === appearance.theme) ?? THEME_OPTIONS[0]).description}</p>
								</div>

								<div class="settings-toggle-row">
									<div class="settings-toggle-copy">
										<label id="settings-reduce-effects-label" class="settings-row-label" for="settings-reduce-effects">
											Reduce effects
										</label>
										<p class="settings-help">Disables blur and motion where possible.</p>
									</div>
									<button
										id="settings-reduce-effects"
										type="button"
										role="switch"
										aria-checked={appearance.reduceEffects}
										aria-labelledby="settings-reduce-effects-label"
										class={`settings-switch ${appearance.reduceEffects ? "is-on" : ""}`}
										onclick={() => onAppearanceChange({ ...appearance, reduceEffects: !appearance.reduceEffects })}
									>
										<span class="settings-switch-thumb"></span>
									</button>
								</div>

							</div>

							<div class="settings-group">
								<h3 class="settings-group-title">Typography</h3>

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Interface font</span>
										<p class="settings-help">
											{(UI_FONT_OPTIONS.find((o) => o.id === uiFont) ?? UI_FONT_OPTIONS[0]).description}
											<span
												style={`font-family: ${(UI_FONT_OPTIONS.find((o) => o.id === uiFont) ?? UI_FONT_OPTIONS[0]).previewFamily}; margin-inline-start: 6px;`}
											>AaBbCc 0123</span>
										</p>
									</div>
									<MenuSelect
										value={uiFont}
										options={UI_FONT_MENU_OPTIONS}
										onChange={(value) => onUiFontChange(value as UiFontId)}
										label="Interface font"
										align="right"
									/>
								</div>

								<div class="settings-row">
									<div>
										<span class="settings-row-label" id="settings-text-size">Interface text size</span>
										<p class="settings-help">Scales interface text. Note editors have their own size in Editor settings.</p>
									</div>
									<div class="scale-control" role="group" aria-labelledby="settings-text-size">
										<button type="button" class="tool-button" onclick={() => onTextScaleStep(-1)}>A−</button>
										<span class="scale-value" aria-live="polite">{Math.round(textScale * 100)}%</span>
										<button type="button" class="tool-button" onclick={() => onTextScaleStep(1)}>A+</button>
									</div>
								</div>
							</div>


							<div class="settings-group">
								<h3 class="settings-group-title">Tabs</h3>

								<div class="settings-toggle-row">
									<div class="settings-toggle-copy">
										<label id="settings-document-tabs-label" class="settings-row-label" for="settings-document-tabs">
											Show document tabs
										</label>
										<p class="settings-help">Tabs appear in the titlebar when more than one document is open.</p>
									</div>
									<button
										id="settings-document-tabs"
										type="button"
										role="switch"
										aria-checked={appearance.showTabs}
										aria-labelledby="settings-document-tabs-label"
										class={`settings-switch ${appearance.showTabs ? "is-on" : ""}`}
										onclick={() => onDocumentTabsChange(!appearance.showTabs)}
									>
										<span class="settings-switch-thumb"></span>
									</button>
								</div>

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Tab session</span>
										<p class="settings-help">Whether tabs are cleared or restored when the app restarts.</p>
									</div>
									<MenuSelect
										value={appearance.tabSession}
										options={TAB_SESSION_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabSession: value as typeof appearance.tabSession })}
										label="Tab session"
										align="right"
									/>
								</div>

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Tab container</span>
										<p class="settings-help">Each tab in its own outlined container, or all tabs in one shared container.</p>
									</div>
									<MenuSelect
										value={appearance.tabContainers}
										options={TAB_CONTAINER_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabContainers: value as typeof appearance.tabContainers })}
										label="Tab container"
										align="right"
									/>
								</div>

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Tab border</span>
										<p class="settings-help">Outline only the active tab, or every tab.</p>
									</div>
									<MenuSelect
										value={appearance.tabBorders}
										options={TAB_BORDER_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabBorders: value as typeof appearance.tabBorders })}
										label="Tab border"
										align="right"
									/>
								</div>
							</div>
						</section>
					{:else if tab === "notes"}
						<section class="settings-section" aria-labelledby="settings-notes-heading">
							<h2 id="settings-notes-heading">Notes</h2>
							<p class="settings-lede">Note defaults and table styling. Changes apply to note editors in this app.</p>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-default-notelist-label" class="settings-row-label" for="settings-default-notelist">
										Default notelist
									</label>
									<p class="settings-help">Show the note list by default when opening a note.</p>
								</div>
								<button
									id="settings-default-notelist"
									type="button"
									role="switch"
									aria-checked={notesSettings.showNoteListByDefault}
									aria-labelledby="settings-default-notelist-label"
									class={`settings-switch ${notesSettings.showNoteListByDefault ? "is-on" : ""}`}
									onclick={() => onNotesSettingsChange({ ...notesSettings, showNoteListByDefault: !notesSettings.showNoteListByDefault })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-notes-autosave-label" class="settings-row-label" for="settings-notes-autosave">
										Autosave notes
									</label>
									<p class="settings-help">Saves a new local version after a short pause while you type. Manual saves still work.</p>
								</div>
								<button
									id="settings-notes-autosave"
									type="button"
									role="switch"
									aria-checked={notesSettings.autosave}
									aria-labelledby="settings-notes-autosave-label"
									class={`settings-switch ${notesSettings.autosave ? "is-on" : ""}`}
									onclick={() => onNotesSettingsChange({ ...notesSettings, autosave: !notesSettings.autosave })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class={notesSettings.autosave ? "settings-row" : "settings-row is-disabled"}>
								<div>
									<span class="settings-row-label">Autosave delay</span>
									<p class="settings-help">How long to wait after you stop typing before autosaving, in milliseconds (100–10000).</p>
								</div>
								<input
									type="number"
									min="100"
									max="10000"
									step="100"
									value={notesSettings.autosaveDelayMs}
									disabled={!notesSettings.autosave}
									onchange={(e) => {
										const ms = Number((e.target as HTMLInputElement).value);
										onNotesSettingsChange({
											...notesSettings,
											autosaveDelayMs: Number.isFinite(ms)
												? Math.round(Math.min(10000, Math.max(100, ms)))
												: DEFAULT_NOTES_SETTINGS.autosaveDelayMs,
										});
									}}
									class="settings-number-input"
									aria-label="Autosave delay in milliseconds"
								/>
							</div>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-typewriter-label" class="settings-row-label" for="settings-typewriter">
										Typewriter mode
									</label>
									<p class="settings-help">Keeps the line you're typing centred with space after the last line, so you never strain at the bottom edge. Shortcut: Ctrl+T.</p>
								</div>
								<button
									id="settings-typewriter"
									type="button"
									role="switch"
									aria-checked={notesSettings.typewriterMode}
									aria-labelledby="settings-typewriter-label"
									class={`settings-switch ${notesSettings.typewriterMode ? "is-on" : ""}`}
									onclick={() => onNotesSettingsChange({ ...notesSettings, typewriterMode: !notesSettings.typewriterMode })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-row">
								<div class="settings-toggle-copy">
									<label id="settings-title-divider-label" class="settings-row-label" for="settings-title-divider">
										Title divider
									</label>
									<p class="settings-help">Hairline under a note's opening heading. Off by default; the space below the title stays either way.</p>
								</div>
								<button
									id="settings-title-divider"
									type="button"
									role="switch"
									aria-checked={notesSettings.showTitleDivider}
									aria-labelledby="settings-title-divider-label"
									class={`settings-switch ${notesSettings.showTitleDivider ? "is-on" : ""}`}
									onclick={() => onNotesSettingsChange({ ...notesSettings, showTitleDivider: !notesSettings.showTitleDivider })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-row">
								<div class="settings-toggle-copy">
									<label id="settings-toc-label" class="settings-row-label" for="settings-toc">
										Table of contents
									</label>
									<p class="settings-help">Floating outline button in the note editor listing headings; click one to jump there. On by default.</p>
								</div>
								<button
									id="settings-toc"
									type="button"
									role="switch"
									aria-checked={notesSettings.showTableOfContents}
									aria-labelledby="settings-toc-label"
									class={`settings-switch ${notesSettings.showTableOfContents ? "is-on" : ""}`}
									onclick={() => onNotesSettingsChange({ ...notesSettings, showTableOfContents: !notesSettings.showTableOfContents })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Maximum saved versions</span>
									<p class="settings-help">
										Keeps this many recent versions per note. Older versions are deleted after a save; the current text is always kept.
									</p>
								</div>
								<MenuSelect
									value={String(notesSettings.maxVersions)}
									options={VERSION_LIMIT_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, maxVersions: Number(value) })}
									label="Maximum saved versions"
									align="right"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Font family</span>
									<p class="settings-help">Default typeface used in note editors.</p>
								</div>
								<MenuSelect
									value={notesSettings.fontFamily}
									options={NOTE_FONT_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, fontFamily: value as typeof notesSettings.fontFamily })}
									label="Font family"
									align="right"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Font size</span>
									<p class="settings-help">Default text size in note editors (px).</p>
								</div>
								<input
									type="number"
									min="10"
									max="24"
									value={notesSettings.fontSize}
									onchange={(e) => onNotesSettingsChange({ ...notesSettings, fontSize: Number((e.target as HTMLInputElement).value) })}
									class="settings-number-input"
									aria-label="Font size in pixels"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Body line spacing</span>
									<p class="settings-help">Vertical spacing between lines of body text in note editors. Lists and tables sit 0.2 tighter.</p>
								</div>
								<MenuSelect
									value={String(notesSettings.lineHeight)}
									options={NOTE_LINE_HEIGHT_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, lineHeight: value === "custom" ? 1.5 : Number(value) })}
									label="Body line spacing"
									align="right"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Editor bottom padding</span>
									<p class="settings-help">Trailing space below the last line in note editors (px).</p>
								</div>
								<input
									type="number"
									min="0"
									max="240"
									value={notesSettings.bottomPadding}
									onchange={(e) => onNotesSettingsChange({ ...notesSettings, bottomPadding: Number((e.target as HTMLInputElement).value) })}
									class="settings-number-input"
									aria-label="Editor bottom padding in pixels"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Table corner radius</span>
									<p class="settings-help">Corner rounding of note tables (px).</p>
								</div>
								<input
									type="number"
									min="0"
									max="20"
									value={notesSettings.tableCornerRadius}
									onchange={(e) => onNotesSettingsChange({ ...notesSettings, tableCornerRadius: Number((e.target as HTMLInputElement).value) })}
									class="settings-number-input"
									aria-label="Table corner radius in pixels"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Default mode</span>
									<p class="settings-help">Whether new notes open in editing or reading mode.</p>
								</div>
								<MenuSelect
									value={notesSettings.defaultMode}
									options={NOTE_MODE_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, defaultMode: value as typeof notesSettings.defaultMode })}
									label="Default mode"
									align="right"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Tab size</span>
									<p class="settings-help">Number of spaces a tab inserts in code blocks.</p>
								</div>
								<MenuSelect
									value={String(notesSettings.tabSize)}
									options={NOTE_TAB_SIZE_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, tabSize: Number(value) })}
									label="Tab size"
									align="right"
								/>
							</div>
						</section>
					{:else if tab === "reading"}
						<section class="settings-section" aria-labelledby="settings-reading-heading">
							<h2 id="settings-reading-heading">Reading</h2>
							<p class="settings-lede">Reading view and PDF defaults.</p>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Word document background</span>
									<p class="settings-help">Use a light or dark page for Word previews. Text color adjusts automatically.</p>
								</div>
								<MenuSelect
									value={notesSettings.wordDocumentTheme}
									options={DOCUMENT_SURFACE_OPTIONS}
									onChange={(v) =>
										onNotesSettingsChange({
											...notesSettings,
											wordDocumentTheme: v === "dark" ? "dark" : "light",
										})}
									label="Word document background"
									align="right"
								/>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Excel sheet background</span>
									<p class="settings-help">Use a light or dark sheet for Excel previews. Text color adjusts automatically.</p>
								</div>
								<MenuSelect
									value={notesSettings.sheetDocumentTheme}
									options={DOCUMENT_SURFACE_OPTIONS}
									onChange={(v) =>
										onNotesSettingsChange({
											...notesSettings,
											sheetDocumentTheme: v === "dark" ? "dark" : "light",
										})}
									label="Excel sheet background"
									align="right"
								/>
							</div>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-resume-reading-label" class="settings-row-label" for="settings-resume-reading">
										Resume reading position
									</label>
									<p class="settings-help">Remembers your scroll position and zoom level per document.</p>
								</div>
								<button
									id="settings-resume-reading"
									type="button"
									role="switch"
									aria-checked={appearance.resumeReading}
									aria-labelledby="settings-resume-reading-label"
									class={`settings-switch ${appearance.resumeReading ? "is-on" : ""}`}
									onclick={() => onAppearanceChange({ ...appearance, resumeReading: !appearance.resumeReading })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label" id="settings-ocr-language-label">OCR language</span>
									<p class="settings-help">
										{#if ocrLanguages.length > 0}
											Language for recognizing scanned pages (applies to new OCR runs;
											already-indexed pages keep their recognized text).
										{:else}
											No OCR language data found on this install — run
											<code>scripts/fetch-tesseract.sh</code> and build with
											<code>--features ocr</code>.
										{/if}
									</p>
								</div>
								<MenuSelect
									value={appearance.ocrLanguage}
									options={(ocrLanguages.length > 0 ? ocrLanguages : [appearance.ocrLanguage]).map(
										(lang) => ({
											value: lang,
											label: ocrLanguageLabels[lang] ?? lang,
										}),
									)}
									disabled={ocrLanguages.length === 0}
									onChange={(v) => onAppearanceChange({ ...appearance, ocrLanguage: v })}
									label="OCR language"
									align="right"
								/>
							</div>

						</section>
					{:else if tab === "workspaces"}
						<section class="settings-section" aria-labelledby="settings-workspaces-heading">
							<h2 id="settings-workspaces-heading">Workspaces</h2>
							<p class="settings-lede">Workspaces are isolated libraries with their own documents, notes, and settings.</p>

							<p class="settings-help settings-workspace-hint">
								Click a workspace to switch to it. The active workspace is highlighted; use
								its ⋯ menu to rename, encrypt, or delete.
							</p>

							<div class="workspace-list" role="list" aria-label="Workspaces">
								{#each identity.workspaces as ws}
									<div class={`workspace-item ${ws.id === current.id ? "is-active" : ""} ${ws.encrypted ? "is-encrypted" : ""}`} role="listitem">
										{#if renamingId === ws.id}
											<div class="workspace-info">
											<span class="workspace-icon" aria-hidden="true">
												{#if ws.encrypted}
													<Icon name="lock" size={16} />
												{:else}
													<Icon name="vault" size={16} />
												{/if}
											</span>
												<input
													class="workspace-rename-input"
													bind:this={renameInputEl}
													bind:value={renameDraft}
													aria-label="Workspace name"
													maxlength={40}
													onkeydown={(event) => {
														if (event.key === "Enter") {
															commitWorkspaceRename(ws);
														} else if (event.key === "Escape") {
															skipRenameBlur = true;
															renamingId = null;
														}
													}}
													onblur={() => {
														if (skipRenameBlur) {
															skipRenameBlur = false;
															return;
														}
														commitWorkspaceRename(ws);
													}}
												/>
											</div>
											{:else}
												<button
													type="button"
													class="workspace-main"
													disabled={busy || ws.id === current.id}
													aria-current={ws.id === current.id ? "true" : undefined}
													aria-label={ws.id === current.id
														? `${ws.name} (active workspace)`
														: `Switch to workspace ${ws.name}`}
													onclick={() => {
														if (ws.id !== current.id) {
															void run(async () => {
																await onWorkspaceActivate(ws.id);
															});
														}
													}}
												>
													<span class="workspace-icon" aria-hidden="true">
														{#if ws.encrypted}
															<Icon name="lock" size={16} />
														{:else}
															<Icon name="vault" size={16} />
														{/if}
													</span>
													<span class="workspace-details">
														<span class="workspace-name">
															{ws.name}
															{#if ws.id === current.id}
																<span class="workspace-active-badge">Active</span>
															{/if}
														</span>
														<span class="workspace-id">
															{ws.encrypted
																? ws.locked
																	? "Encrypted · locked"
																	: "Encrypted"
																: "Not encrypted"}
														</span>
													</span>
												</button>
											{/if}
										<div class="workspace-menu-wrap">
											<TooltipButton
												class="tool-button workspace-menu-button"
												label="Workspace actions"
												aria-label={`Actions for ${ws.name}`}
												aria-expanded={workspaceMenuId === ws.id}
												aria-haspopup="menu"
												onclick={() =>
													(workspaceMenuId = workspaceMenuId === ws.id ? null : ws.id)}
											>
												<Icon name="more-horizontal" size={16} />
											</TooltipButton>
											{#if workspaceMenuId === ws.id}
												<div class="workspace-action-menu" role="menu" aria-label="Workspace actions">
													{#if ws.id === current.id && !ws.encrypted && onEncryptWorkspace}
														<button
															type="button"
															role="menuitem"
															onclick={() => {
																workspaceMenuId = null;
																encryptError = null;
																encryptDialogOpen = true;
															}}
														>
															<Icon name="lock" size={13} /> Encrypt this workspace…
														</button>
													{/if}
													<button
														type="button"
														role="menuitem"
														onclick={() => {
															workspaceMenuId = null;
															renamingId = ws.id;
															renameDraft = ws.name;
														}}
													>
														<Icon name="pencil" size={13} /> Rename workspace
													</button>
													<div class="workspace-action-divider"></div>
													<button
														type="button"
														role="menuitem"
														class="is-danger"
														disabled={ws.id === current.id ||
															identity.workspaces.length <= 1}
														onclick={() => {
															workspaceMenuId = null;
															if (confirm(`Delete workspace "${ws.name}"? This cannot be undone.`))
																onWorkspaceDelete(ws.id);
														}}
													>
														<Icon name="trash" size={13} /> Delete workspace
													</button>
												</div>
											{/if}
										</div>
									</div>
								{/each}
							</div>

							<div class="settings-row">
								<button
									type="button"
									class="tool-button tool-button-primary"
									onclick={() => onAddWorkspaceRequest?.()}
								>
									<Icon name="plus" size={14} /> New workspace
								</button>
							</div>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Encrypted vault</span>
									<p class="settings-help">
										{#if vaultStatus?.is_vault}
											This workspace is encrypted at rest (database, documents, and note
											attachments). It {vaultStatus.locked ? "is locked" : "is unlocked"}.
										{:else}
											This workspace is stored unencrypted. Encrypting protects its database and
											files with a passphrase — lose the passphrase and the workspace cannot
											be recovered. Use the active workspace’s ⋯ menu above to encrypt it.
										{/if}
									</p>
								</div>
							</div>

							{#if vaultStatus?.is_vault}
								{#if onChangeVaultPassphrase && !vaultStatus.locked}
									<div class="settings-field">
										<label for="settings-vault-old">Current passphrase</label>
										<PasswordInput
											id="settings-vault-old"
											bind:value={vaultOldPassphrase}
											class="settings-text-input"
											autocomplete="current-password"
										/>
									</div>
									<div class="settings-field">
										<label for="settings-vault-new">New passphrase</label>
										<PasswordInput
											id="settings-vault-new"
											bind:value={vaultNewPassphrase}
											class="settings-text-input"
											placeholder="12+ characters"
											autocomplete="new-password"
										/>
										<PasswordInput
											bind:value={vaultConfirmPassphrase}
											class="settings-text-input"
											placeholder="Confirm new passphrase"
											ariaLabel="Confirm new passphrase"
											autocomplete="new-password"
										/>
										<button
											type="button"
											class="tool-button"
											disabled={busy ||
												vaultOldPassphrase.length === 0 ||
												vaultNewPassphrase.length < 12 ||
												vaultNewPassphrase !== vaultConfirmPassphrase}
											onclick={async () => {
												await run(async () => {
													await onChangeVaultPassphrase(
														vaultOldPassphrase,
														vaultNewPassphrase,
													);
													vaultOldPassphrase = "";
													vaultNewPassphrase = "";
													vaultConfirmPassphrase = "";
												});
											}}
										>
											{busy ? "Changing…" : "Change passphrase"}
										</button>
									</div>
								{/if}
								{#if onLockVault && !vaultStatus.locked}
									<div class="settings-row">
										<button
											type="button"
											class="tool-button"
											disabled={busy}
											onclick={async () => { await run(async () => { await onLockVault(); }); }}
										>
											<Icon name="lock" size={14} /> Lock vault now
										</button>
									</div>
								{/if}
							{/if}
						</section>
					{:else if tab === "account"}
						<section class="settings-section" aria-labelledby="settings-account-heading">
							<h2 id="settings-account-heading">Account</h2>
							<p class="settings-lede">Your local profile. Nothing leaves this device.</p>

							<div class="settings-field">
								<label for="settings-username">Username</label>
								<input
									id="settings-username"
									type="text"
									value={usernameDraft}
									oninput={(e) => usernameDraft = (e.target as HTMLInputElement).value}
									maxlength={40}
									class="settings-text-input"
								/>
								<button
									type="button"
									class="tool-button tool-button-primary"
									onclick={async () => { await onUsernameSave(normalizeUsername(usernameDraft)); }}
									disabled={busy || usernameDraft.trim() === identity.account.username}
								>
									{busy ? "Saving…" : "Save"}
								</button>
							</div>

							<div class="settings-field">
								<span id="settings-avatar-label">Avatar</span>
								<div class="avatar-row">
									<div class="avatar-preview" role="img" aria-label="Current avatar">
										{#if identity.account.avatarDataUrl}
											<img src={identity.account.avatarDataUrl} alt="" />
										{:else}
											<div class="avatar-placeholder"><Icon name="user" size={24} /></div>
										{/if}
									</div>
									<div class="avatar-main">
										<div class="avatar-actions">
											{#if canChoosePicture}
												<button
													type="button"
													class="tool-button"
													onclick={onChoosePicture}
													disabled={busy}
												>
													{identity.account.avatarDataUrl ? "Change" : "Choose"} picture
												</button>
												{#if identity.account.avatarDataUrl}
													<button
														type="button"
														class="tool-button is-danger"
														onclick={onClearPicture}
														disabled={busy}
													>
														Remove
													</button>
												{/if}
											{/if}
										</div>
										{#if onSelectDefaultAvatar}
											<p class="settings-help avatar-choices-label" id="settings-avatar-presets-label">
												Or pick a built-in avatar:
											</p>
											<div class="avatar-choices" role="group" aria-labelledby="settings-avatar-presets-label">
												{#each DEFAULT_AVATARS as preset (preset.id)}
													<button
														type="button"
														class={`avatar-choice ${isPresetSelected(preset.id) ? "is-selected" : ""}`}
														disabled={busy || choosingPresetId !== null}
														aria-pressed={isPresetSelected(preset.id)}
														aria-label={`Use ${preset.label} avatar`}
														title={preset.label}
														onclick={() => void chooseDefaultAvatar(preset)}
													>
														<img
															src={presetDataUrls[preset.id] ?? defaultAvatarSvgDataUrl(preset)}
															alt=""
														/>
													</button>
												{/each}
											</div>
										{/if}
									</div>
								</div>
							</div>
						</section>
					{:else if tab === "app"}
							<section class="settings-section" aria-labelledby="settings-app-heading">
								<h2 id="settings-app-heading">App</h2>
								<p class="settings-lede">Updates and startup behaviour for Hippocodex on this device.</p>

								<div class="settings-group">
									<h3 class="settings-group-title">Updates</h3>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">App updates</span>
									<p class="settings-help">
										{#if updateBusy === "downloading"}
											Downloading update… {updateProgress}%
										{:else if pendingUpdateVersion}
											Version {pendingUpdateVersion} is available.
										{:else if checkedUpToDate}
											You’re up to date.
										{:else if updateError}
											{updateError}
										{:else}
											Checks fetch the signed release manifest from GitHub; nothing is
											downloaded until you install.
										{/if}
									</p>
								</div>
								{#if pendingUpdateVersion && updateBusy !== "downloading"}
									<button
										type="button"
										class="btn-primary"
										disabled={updateBusy !== null}
										onclick={() => void runUpdateInstall()}
									>
										{updateBusy === "checking" ? "Checking…" : `Install ${pendingUpdateVersion}`}
									</button>
								{:else}
									<button
										type="button"
										class="tool-button"
										disabled={updateBusy !== null}
										onclick={() => void runUpdateCheck()}
									>
										{updateBusy === "checking" ? "Checking…" : "Check for updates"}
									</button>
								{/if}
							</div>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-auto-update-label" class="settings-row-label" for="settings-auto-update">
										Check for updates on startup
									</label>
									<p class="settings-help">
										Off by default (offline-first). When on, one check runs a few
										seconds after launch and notifies you if an update exists.
									</p>
								</div>
								<button
									id="settings-auto-update"
									type="button"
									role="switch"
									aria-checked={appearance.autoUpdateCheck}
									aria-labelledby="settings-auto-update-label"
									class={`settings-switch ${appearance.autoUpdateCheck ? "is-on" : ""}`}
									onclick={() => onAppearanceChange({ ...appearance, autoUpdateCheck: !appearance.autoUpdateCheck })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>
								</div>

								<div class="settings-group">
									<h3 class="settings-group-title">Startup</h3>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-launch-login-label" class="settings-row-label" for="settings-launch-login">Launch at login</label>
									<p class="settings-help">Start Hippocodex hidden in the tray when you sign in. Reopen it from the tray icon.</p>
								</div>
								<button
									id="settings-launch-login"
									type="button"
									role="switch"
									aria-checked={startup.launchAtLogin}
									aria-labelledby="settings-launch-login-label"
									class={`settings-switch ${startup.launchAtLogin ? "is-on" : ""}`}
									onclick={() => onStartupChange({ ...startup, launchAtLogin: !startup.launchAtLogin })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-close-tray-label" class="settings-row-label" for="settings-close-tray">Close to tray</label>
									<p class="settings-help">Closing the window hides it to the tray instead of quitting. Quit fully from the tray icon.</p>
								</div>
								<button
									id="settings-close-tray"
									type="button"
									role="switch"
									aria-checked={startup.closeToTray}
									aria-labelledby="settings-close-tray-label"
									class={`settings-switch ${startup.closeToTray ? "is-on" : ""}`}
									onclick={() => onStartupChange({ ...startup, closeToTray: !startup.closeToTray })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>
								</div>

								<div class="settings-group">
									<h3 class="settings-group-title">Storage</h3>

									<div class="storage-summary">
										<div class="storage-total-row">
											<div>
												<span class="settings-row-label">On this device</span>
												<p class="settings-help">
													Databases, library files, attachments, and cache across
													every workspace, measured from disk.
												</p>
											</div>
											<div class="storage-total-side">
												<span class="storage-total-value">
													{storageUsage
														? formatBytes(storageUsage.total_bytes)
														: storageLoading
															? "Measuring…"
															: "—"}
												</span>
												<button
													type="button"
													class="tool-button"
													disabled={storageLoading || !onGetStorageUsage}
													onclick={() => void loadStorageUsage(true)}
												>
													{storageLoading ? "Measuring…" : "Refresh"}
												</button>
											</div>
										</div>
										{#if storageSegments.length > 0}
											<div
												class="storage-bar"
												role="img"
												aria-label={`Storage breakdown: ${storageSegments.map((seg) => `${seg.label} ${formatBytes(seg.bytes)}`).join(", ")}`}
											>
												{#each storageSegments as seg (seg.key)}
													<span
														class={`storage-seg ${seg.cls}`}
														style={`width: ${storagePct(seg.bytes)}%`}
														title={`${seg.label}: ${formatBytes(seg.bytes)}`}
													></span>
												{/each}
											</div>
											<ul class="storage-legend">
												{#each storageSegments as seg (seg.key)}
													<li>
														<span class={`storage-dot ${seg.cls}`} aria-hidden="true"></span>
														<span class="storage-legend-label">{seg.label}</span>
														<span class="storage-legend-bytes">{formatBytes(seg.bytes)}</span>
													</li>
												{/each}
											</ul>
										{/if}
										{#if storageError}
											<p class="settings-help storage-error">
												Could not measure storage: {storageError}
											</p>
										{:else if storageUsage}
											<p class="settings-help storage-path" title={storageUsage.data_dir}>
												{storageUsage.data_dir}
											</p>
										{/if}
									</div>

									{#if storageUsage}
										<div class="storage-workspaces">
											{#each storageUsage.workspaces as ws (ws.id)}
												<div class="storage-ws-row">
													<div class="storage-ws-head">
														<span class="storage-ws-name">{storageWsName(ws.id)}</span>
														{#if ws.active}
															<span class="lo-version-badge">Active</span>
														{/if}
														{#if ws.locked_vault}
															<span class="lo-version-badge">Locked vault</span>
														{/if}
														<span class="storage-ws-total">{formatBytes(ws.total_bytes)}</span>
													</div>
													<div class="storage-ws-bar" aria-hidden="true">
														<span style={`width: ${storagePct(ws.total_bytes)}%`}></span>
													</div>
													<p class="settings-help storage-ws-sub">
														Database {formatBytes(ws.database_bytes)} · Files {formatBytes(
															ws.blobs_bytes,
														)}{#if ws.attachments_bytes > 0}
															· Attachments {formatBytes(ws.attachments_bytes)}{/if}{#if ws.documents !== null}
															· {ws.documents} document{ws.documents === 1 ? "" : "s"}{/if}
													</p>
												</div>
											{/each}
										</div>
									{/if}

									{#if onRebuildSearchIndex}
										<div class="settings-row">
											<div>
												<span class="settings-row-label">Search index</span>
												<p class="settings-help">
													Rebuilds the disposable full-text index from stored page texts and
													notes. Safe to run any time; results are identical.
													{#if rebuildResult} Last rebuild: {rebuildResult}.{/if}
												</p>
											</div>
											<button
												type="button"
												class="tool-button"
												disabled={busy}
												onclick={async () => {
													await run(async () => {
														const rows = await onRebuildSearchIndex();
														rebuildResult = `${rows} indexed rows`;
													});
													void loadStorageUsage(true);
												}}
											>
												{busy ? "Rebuilding…" : "Rebuild"}
											</button>
										</div>
									{/if}

									{#if onVerifyStorage}
										<div class="settings-row">
											<div>
												<span class="settings-row-label">Library storage</span>
												<p class="settings-help">
													Re-hashes every stored blob against its document id and reports
													missing or corrupt copies and orphaned files in this workspace.
													{#if storageHealth}
														<br />
														Checked {storageHealth.checked} documents: {storageHealth.ok} OK
														{#if storageHealth.missing_count > 0}
															· {storageHealth.missing_count} missing ({storageHealth.missing
																.map((id) => id.slice(0, 8))
																.join(", ")})
														{/if}
														{#if storageHealth.corrupt_count > 0}
															· {storageHealth.corrupt_count} corrupt ({storageHealth.corrupt
																.map((id) => id.slice(0, 8))
																.join(", ")})
														{/if}
														{#if storageHealth.orphan_blobs > 0}
															· {storageHealth.orphan_blobs} orphaned file(s)
														{/if}
													{/if}
												</p>
											</div>
											<button
												type="button"
												class="tool-button"
												disabled={busy}
												onclick={async () => {
													await run(async () => {
														storageHealth = await onVerifyStorage();
													});
													void loadStorageUsage(true);
												}}
											>
												{busy ? "Verifying…" : "Verify"}
											</button>
										</div>
									{/if}
								</div>
							</section>
{:else if tab === "tools"}
							<section class="settings-section" aria-labelledby="settings-library-heading">
								<h2 id="settings-tools-heading">Tools</h2>
								<p class="settings-lede">Conversion tools and how imported documents are stored in this workspace's library.</p>

								<div class="lo-status-card">
									<span class="lo-status-icon"><Icon name="presentation" size={20} /></span>
									<div class="lo-status-copy">
										{#if loInfo}
											<p class="lo-status-title">
												LibreOffice <span class="lo-version-badge">{loInfo.version || "detected"}</span>
											</p>
											<p class="lo-status-sub">
												Detected at <span class="lo-status-path">{loInfo.path}</span> — PowerPoint,
												Excel, and Word PDF conversions will use it.
											</p>
										{:else if !loProbed}
											<p class="lo-status-title">LibreOffice</p>
											<p class="lo-status-sub">Checking this system…</p>
										{:else}
											<p class="lo-status-title">LibreOffice not detected</p>
											<p class="lo-status-sub">
												Install LibreOffice to enable faithful PowerPoint/Excel → PDF conversion.
												Tools that need it say so in the Tools view.
											</p>
										{/if}
									</div>
									<span class="lo-status-dot" class:is-on={loInfo != null} aria-hidden="true"></span>
								</div>

								<div class="settings-group">
									<h3 class="settings-group-title">Conversion tools</h3>

									<div class="settings-toggle-row">
										<div class="settings-toggle-copy">
											<label id="settings-pptx-tool-label" class="settings-row-label" for="settings-pptx-tool">PowerPoint → PDF tool</label>
											<p class="settings-help">Show the PowerPoint → PDF conversion in Tools (requires LibreOffice).</p>
										</div>
										<button
											id="settings-pptx-tool"
											type="button"
											role="switch"
											aria-checked={librarySettings.pptxToolEnabled}
											aria-labelledby="settings-pptx-tool-label"
											class={`settings-switch ${librarySettings.pptxToolEnabled ? "is-on" : ""}`}
											onclick={() =>
												onLibraryChange({
													...librarySettings,
													pptxToolEnabled: !librarySettings.pptxToolEnabled,
												})}
											>
											<span class="settings-switch-thumb"></span>
										</button>
									</div>

									<div class="settings-toggle-row">
										<div class="settings-toggle-copy">
											<label id="settings-xlsx-tool-label" class="settings-row-label" for="settings-xlsx-tool">Excel → PDF tool</label>
											<p class="settings-help">Show the Excel → PDF conversion in Tools (requires LibreOffice).</p>
										</div>
										<button
											id="settings-xlsx-tool"
											type="button"
											role="switch"
											aria-checked={librarySettings.xlsxToolEnabled}
											aria-labelledby="settings-xlsx-tool-label"
											class={`settings-switch ${librarySettings.xlsxToolEnabled ? "is-on" : ""}`}
											onclick={() =>
												onLibraryChange({
													...librarySettings,
													xlsxToolEnabled: !librarySettings.xlsxToolEnabled,
												})}
											>
											<span class="settings-switch-thumb"></span>
										</button>
									</div>

									<div class="settings-toggle-row">
										<div class="settings-toggle-copy">
											<label id="settings-word-lo-label" class="settings-row-label" for="settings-word-lo">Prefer LibreOffice for Word → PDF</label>
											<p class="settings-help">Convert Word documents with LibreOffice when available; otherwise the simple laid-out converter is used.</p>
										</div>
										<button
											id="settings-word-lo"
											type="button"
											role="switch"
											aria-checked={librarySettings.wordLibreOfficePreferred}
											aria-labelledby="settings-word-lo-label"
											class={`settings-switch ${librarySettings.wordLibreOfficePreferred ? "is-on" : ""}`}
											onclick={() =>
												onLibraryChange({
													...librarySettings,
													wordLibreOfficePreferred: !librarySettings.wordLibreOfficePreferred,
												})}
											>
											<span class="settings-switch-thumb"></span>
										</button>
									</div>


								</div>

								<div class="settings-group">
									<h3 class="settings-group-title">Presentations</h3>

									<div class="settings-toggle-row">
										<div class="settings-toggle-copy">
											<label id="settings-pptx-pdf-label" class="settings-row-label" for="settings-pptx-pdf">Convert presentations to PDF on import</label>
											<p class="settings-help">
												When importing a PowerPoint presentation, store the LibreOffice-converted PDF
												instead of the original file. Decks open in the PDF reader and index per
												page. When this is off (or LibreOffice is unavailable/fails), presentations
												are stored as-is and open in the presentation viewer.
											</p>
											{#if loInfo}
												<p class="settings-help">LibreOffice detected — imports will convert with it.</p>
											{:else if loProbed}
												<p class="settings-help">LibreOffice not detected — install it to enable conversion (Tools → PowerPoint → PDF uses it too).</p>
											{/if}
										</div>
										<button
											id="settings-pptx-pdf"
											type="button"
											role="switch"
											aria-checked={librarySettings.convertPptxToPdfOnImport}
											aria-labelledby="settings-pptx-pdf-label"
											class={`settings-switch ${librarySettings.convertPptxToPdfOnImport ? "is-on" : ""}`}
											onclick={() =>
												onLibraryChange({
													...librarySettings,
													convertPptxToPdfOnImport: !librarySettings.convertPptxToPdfOnImport,
												})}
										>
											<span class="settings-switch-thumb"></span>
										</button>
									</div>
								</div>
							</section>
{:else if tab === "shortcuts"}
							<section class="settings-section" aria-labelledby="settings-shortcuts-heading">
								<h2 id="settings-shortcuts-heading">Shortcuts</h2>
								<p class="settings-lede">Keyboard shortcuts, also available from the sidebar sheet (? key).</p>

								<div class="shortcut-groups">
									{#each shortcutGroups(modKey) as group (group.title)}
										<section>
											<h3>{group.title}</h3>
											<dl>
												{#each group.shortcuts as shortcut, i (`${shortcut.label}-${i}`)}
													<div class="shortcut-row">
														<dt>{shortcut.label}</dt>
														<dd>
															{#each shortcut.keys as key, j (`${key}-${j}`)}
																<kbd>{key}</kbd>
															{/each}
														</dd>
													</div>
												{/each}
											</dl>
										</section>
									{/each}
								</div>

								<p class="shortcut-footnote">
									Most shortcuts are inactive while typing in a text field. Everything runs locally.
								</p>
							</section>
{:else if tab === "about"}
												<section class="settings-section" aria-labelledby="settings-about-heading">
							<h2 id="settings-about-heading">About</h2>
							<div class="about-banner">
								<img class="settings-about-wordmark" src={wordmarkBanner} alt="Hippocodex — Read · Search · Explore" />
								<p class="about-intro">
									Offline-first document reader with a local library, full-text
									search, and rich-text notes. No telemetry — your data stays
									on your device.
								</p>
							</div>

							<div class="settings-group">
								<div class="settings-row">
									<div>
										<span class="settings-row-label">Version</span>
										<p class="settings-help">Running build on this device.</p>
									</div>
									<span class="about-info-value">{appVersion || "…"}</span>
								</div>

								{#if onShowWhatsNew}
									<div class="settings-row">
										<div>
											<span class="settings-row-label">What's new</span>
											<p class="settings-help">Highlights of this release.</p>
										</div>
										<button type="button" class="tool-button" onclick={onShowWhatsNew}>
											View highlights
										</button>
									</div>
								{/if}

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Built with</span>
										<p class="settings-help">Desktop app and document engine.</p>
									</div>
									<span class="about-info-value">Tauri · Svelte 5 · PDFium</span>
								</div>

								<div class="settings-row">
									<div>
										<span class="settings-row-label">Privacy</span>
										<p class="settings-help">Hippocodex runs entirely offline unless you check for updates.</p>
									</div>
									<span class="about-info-value">No telemetry</span>
								</div>
							</div>
						</section>
					{/if}
				</div>
			</div>
		</div>
	</div>

	<EncryptWorkspaceDialog
		open={encryptDialogOpen}
		workspaceName={current.name}
		busy={encryptBusy}
		error={encryptError}
		onConfirm={(passphrase) => void confirmEncryptWorkspace(passphrase)}
		onCancel={() => {
			if (!encryptBusy) encryptDialogOpen = false;
		}}
	/>
{/if}

<style>
	.settings-overlay {
		position: fixed;
		inset: 0;
		z-index: 1000;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
		animation: fadeIn 0.15s ease-out;
	}

	@keyframes fadeIn {
		from { opacity: 0; }
		to { opacity: 1; }
	}

	.settings-panel {
		display: grid;
		grid-template-columns: 212px minmax(0, 1fr);
		width: min(880px, 95vw);
		height: min(680px, 90vh);
		overflow: hidden;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--bg-elevated);
		color: var(--ink);
		box-shadow: var(--shadow-float);
		animation: slideUp 0.2s ease-out;
	}

	@keyframes slideUp {
		from { opacity: 0; transform: translateY(16px); }
		to { opacity: 1; transform: translateY(0); }
	}

	.settings-header {
		position: sticky;
		top: -26px;
		z-index: 2;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		margin: -26px -32px 22px;
		padding: 26px 32px 14px;
		background: var(--bg-elevated);
	}

	.settings-header h1 {
		margin: 0;
		color: var(--ink);
		font-size: 17px;
		font-weight: 700;
	}

	.settings-close {
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border: 1px solid transparent;
		border-radius: 7px;
		background: transparent;
		color: var(--ink-faint);
		cursor: pointer;
		flex-shrink: 0;
	}

	.settings-close:hover {
		border-color: var(--line);
		background: var(--surface);
		color: var(--ink);
	}

	.settings-search {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 34px;
		margin: 0 2px 6px;
		padding: 0 9px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--bg-elevated);
		color: var(--ink-faint);
	}

	.settings-search:focus-within {
		border-color: var(--accent);
		color: var(--accent);
	}

	.settings-search input {
		flex: 1;
		width: 100%;
		min-width: 0;
		height: 30px;
		padding: 0;
		border: 0;
		outline: 0;
		background: transparent;
		color: var(--ink);
		font-size: 11.5px;
	}

	.settings-search input::placeholder {
		color: var(--ink-faint);
	}

	.settings-search-empty {
		padding: 8px;
		color: var(--ink-faint);
		font-size: 11px;
	}

	.settings-error {
		margin: 0 0 16px;
		padding: 9px 11px;
		border: 1px solid rgb(212 102 107 / 40%);
		border-radius: 8px;
		background: rgb(212 102 107 / 10%);
		color: var(--ink);
		font-size: 12px;
	}

	.settings-body {
		position: relative;
		min-width: 0;
		overflow-y: auto;
		padding: 26px 32px 34px;
	}

	.settings-nav {
		display: flex;
		flex-direction: column;
		gap: 4px;
		padding: 20px 14px;
		border-right: 1px solid var(--line);
		/* Follows the main window sidebar palette (--sidebar-bg),
		   which sits darker than the content panel in every theme. */
		background: var(--sidebar-bg);
		overflow-y: auto;
	}

	.settings-nav-title {
		padding: 0 8px 14px;
		color: var(--ink-faint);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: 0.09em;
		text-transform: uppercase;
	}

	.settings-nav button {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		padding: 10px 12px;
		border: 0;
		border-radius: 8px;
		background: transparent;
		color: var(--ink-soft);
		font-size: 12.5px;
		text-align: left;
		cursor: pointer;
	}

	.settings-nav button:hover,
	.settings-nav button.is-active {
		background: var(--accent-soft);
		color: var(--ink);
	}

	.settings-nav button.is-active {
		font-weight: 700;
	}

	.settings-content {
		min-width: 0;
	}

	.settings-section {
		max-width: 680px;
	}

	.settings-section h2 {
		margin: 0 0 8px;
		color: var(--ink);
		font-size: 16px;
		font-weight: 700;
	}

	.settings-lede {
		margin: 0 0 26px;
		color: var(--ink-faint);
		font-size: 12.5px;
		line-height: 1.6;
	}

	.about-banner {
		display: flex;
		flex-direction: column;
		align-items: center;
		margin-bottom: 26px;
		padding: 20px 18px 16px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--surface-elevated);
	}

	.settings-about-wordmark {
		display: block;
		width: 100%;
		max-width: 440px;
		height: auto;
		padding: 10px 18px;
		border-radius: 12px;
		/* The transparent wordmark's light lettering needs a dark ground
		   in every theme; obsidian plum is the brand ground. */
		background: #1b102b;
		box-sizing: border-box;
	}

	.about-intro {
		margin: 14px 0 0;
		max-width: 460px;
		text-align: center;
		font-size: 12.5px;
		line-height: 1.55;
		color: var(--ink-muted);
	}

	.about-info-value {
		flex: none;
		font-size: 13px;
		font-weight: 500;
		color: var(--ink);
		text-align: right;
		font-variant-numeric: tabular-nums;
	}

	.settings-group {
		margin-bottom: 34px;
	}

	.settings-group:last-child {
		margin-bottom: 0;
	}

	.settings-group-title {
		font-size: 12px;
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--ink-muted);
		margin: 0 0 18px;
	}

	.settings-workspace-hint {
		margin: 0 0 16px;
	}

	/* Previous-build layout: label above, control full-width below.
	   (Row layout squeezed wide controls like the theme grid.) */
	.settings-field {
		display: flex;
		flex-direction: column;
		gap: 9px;
		margin-bottom: 20px;
	}

	.settings-field:last-child {
		margin-bottom: 0;
	}

	.settings-field > span {
		min-width: 180px;
		font-size: 13px;
		font-weight: 500;
		color: var(--ink);
	}

	.settings-field > div {
		flex: 1;
	}

	.settings-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 16px;
	}

	.settings-row:last-child {
		margin-bottom: 0;
	}

	.settings-row > div {
		flex: 1;
	}

	.settings-row-label {
		display: block;
		font-size: 13px;
		font-weight: 500;
		color: var(--ink);
		margin-bottom: 4px;
	}

	.settings-help {
		font-size: 12px;
		color: var(--ink-muted);
		margin: 0;
	}

	.settings-toggle-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
	}

	.settings-toggle-copy {
		flex: 1;
	}

	/* Rows read as one spaced list: generous padding, hairline
	   separators between direct section/group rows. */
	.settings-section > .settings-row,
	.settings-section > .settings-toggle-row,
	.settings-group > .settings-row,
	.settings-group > .settings-toggle-row {
		padding: 15px 2px;
		border-bottom: 1px solid var(--line);
		margin-bottom: 0;
	}

	.settings-section > .settings-row:last-child,
	.settings-section > .settings-toggle-row:last-child,
	.settings-group > .settings-row:last-child,
	.settings-group > .settings-toggle-row:last-child {
		border-bottom: 0;
	}

	.settings-row.is-disabled .settings-row-label,
	.settings-row.is-disabled .settings-help {
		opacity: 0.55;
	}

	/* Storage summary (Settings → App): total, proportional
	   breakdown bar + legend, and per-workspace rows. */
	.storage-summary {
		padding: 14px;
		margin-bottom: 18px;
		border: 1px solid var(--line);
		border-radius: 12px;
		background: var(--surface-elevated);
	}

	.storage-total-row {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
	}

	.storage-total-side {
		display: flex;
		flex: none;
		flex-direction: column;
		align-items: flex-end;
		gap: 8px;
	}

	.storage-total-value {
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 600;
		letter-spacing: -0.01em;
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}

	.storage-bar {
		display: flex;
		height: 8px;
		margin-top: 14px;
		border-radius: 999px;
		overflow: hidden;
		background: var(--line);
	}

	.storage-seg {
		display: block;
		height: 100%;
	}

	.storage-seg-db {
		background: var(--accent);
	}

	.storage-seg-blobs {
		background: var(--success, var(--accent));
	}

	.storage-seg-att {
		background: var(--highlight);
	}

	.storage-seg-cache {
		background: var(--ink-faint);
	}

	.storage-seg-other {
		background: var(--line-strong);
	}

	.storage-legend {
		display: flex;
		flex-direction: column;
		gap: 6px;
		margin: 12px 0 0;
		padding: 0;
		list-style: none;
	}

	.storage-legend li {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 12px;
		color: var(--ink-soft);
	}

	.storage-dot {
		flex: none;
		width: 9px;
		height: 9px;
		border-radius: 3px;
	}

	.storage-legend-label {
		flex: 1;
	}

	.storage-legend-bytes {
		color: var(--ink);
		font-variant-numeric: tabular-nums;
	}

	.storage-path {
		margin-top: 12px;
		font-family: var(--font-mono, monospace);
		font-size: 11px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.storage-error {
		margin-top: 12px;
		color: var(--danger);
	}

	.storage-workspaces {
		margin-bottom: 18px;
	}

	.storage-ws-row {
		padding: 12px 2px;
		border-bottom: 1px solid var(--line);
	}

	.storage-ws-row:last-child {
		border-bottom: 0;
	}

	.storage-ws-head {
		display: flex;
		align-items: center;
		gap: 8px;
	}

	.storage-ws-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--ink);
	}

	.storage-ws-total {
		margin-left: auto;
		font-size: 13px;
		font-weight: 600;
		font-variant-numeric: tabular-nums;
	}

	.storage-ws-bar {
		height: 4px;
		margin-top: 8px;
		border-radius: 999px;
		background: var(--line);
		overflow: hidden;
	}

	.storage-ws-bar span {
		display: block;
		height: 100%;
		background: var(--accent);
	}

	.storage-ws-sub {
		margin-top: 6px;
	}

	.lo-status-card {
		display: flex;
		align-items: flex-start;
		gap: 12px;
		padding: 14px;
		margin-bottom: 18px;
		border: 1px solid var(--line);
		border-radius: 12px;
		background: var(--surface-elevated);
	}
	.lo-status-icon {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 40px;
		height: 40px;
		flex: none;
		border-radius: 10px;
		background: var(--accent-soft);
		color: var(--ink);
	}
	.lo-status-copy {
		flex: 1;
		min-width: 0;
	}
	.lo-status-title {
		margin: 0 0 3px;
		font-size: 14px;
		font-weight: 600;
		color: var(--ink);
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
	}
	.lo-version-badge {
		padding: 1px 8px;
		border-radius: 999px;
		background: var(--accent-soft);
		color: var(--ink);
		font-size: 11px;
		font-weight: 600;
		font-variant-numeric: tabular-nums;
	}
	.lo-status-sub {
		margin: 0;
		font-size: 12.5px;
		line-height: 1.45;
		color: var(--ink-soft);
	}
	.lo-status-path {
		font-family: var(--font-mono);
		font-size: 11.5px;
		word-break: break-all;
	}
	.lo-status-dot {
		width: 9px;
		height: 9px;
		margin-top: 5px;
		flex: none;
		border-radius: 50%;
		background: var(--ink-faint);
		opacity: 0.5;
	}
	.lo-status-dot.is-on {
		background: #3fae5a;
		opacity: 1;
		box-shadow: 0 0 0 3px color-mix(in srgb, #3fae5a 22%, transparent);
	}

	.settings-switch {
		position: relative;
		width: 44px;
		height: 26px;
		border: 1px solid var(--border);
		border-radius: 13px;
		background: var(--surface);
		cursor: pointer;
		transition: border-color 0.15s, background 0.15s;
		flex-shrink: 0;
	}

	.settings-switch.is-on {
		background: var(--accent);
		border-color: var(--accent);
	}

	.settings-switch:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	.settings-switch-thumb {
		position: absolute;
		top: 2px;
		left: 2px;
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--ink);
		box-shadow: 0 1px 3px rgba(0, 0, 0, 0.3);
		transition: transform 0.15s ease-out;
	}

	.settings-switch.is-on .settings-switch-thumb {
		transform: translateX(18px);
		background: var(--accent-ink);
	}

	.scale-control {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 8px;
	}

	.tool-button {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 8px 12px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		transition: background 0.15s, border-color 0.15s, color 0.15s;
	}

	.tool-button:hover {
		background: var(--hover);
	}

	.tool-button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	.tool-button-primary {
		background: var(--accent);
		border-color: var(--accent);
		color: var(--accent-ink);
	}

	.tool-button-primary:hover {
		filter: brightness(1.05);
	}

	.tool-button.is-danger {
		border-color: var(--danger-border);
		color: var(--danger);
	}

	.tool-button.is-danger:hover {
		background: var(--danger-bg);
	}

	.scale-value {
		min-width: 50px;
		text-align: center;
		font-size: 13px;
		font-weight: 500;
		color: var(--ink);
	}

	.settings-number-input {
		width: 80px;
		padding: 8px 10px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		outline: none;
	}

	.settings-number-input:focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-alpha);
	}

	.settings-number-input:disabled {
		opacity: 0.45;
		cursor: default;
	}

	.settings-text-input {
		flex: 1;
		max-width: 280px;
		padding: 8px 12px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		outline: none;
	}

	.settings-text-input:focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-alpha);
	}

	/* flex:0 0 auto + aspect-ratio keep the preview a true circle:
	   the surrounding .settings-field gives direct div children
	   flex:1, whose 0% basis otherwise overrides the height and
	   stretches the "circle" into an oval. */
	.avatar-preview {
		flex: 0 0 auto;
		width: 64px;
		height: 64px;
		aspect-ratio: 1 / 1;
		box-sizing: border-box;
		border-radius: 50%;
		overflow: hidden;
		background: var(--surface);
		border: 1px solid var(--border);
		display: flex;
		align-items: center;
		justify-content: center;
	}

	.avatar-row {
		display: flex;
		align-items: flex-start;
		gap: 16px;
	}

	.avatar-main {
		flex: 1;
		min-width: 0;
	}

	.avatar-preview img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}

	.avatar-placeholder {
		color: var(--ink-muted);
	}

	.avatar-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}

	.avatar-choices-label {
		margin-top: 12px;
	}

	.avatar-choices {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 8px;
	}

	.avatar-choice {
		flex: 0 0 auto;
		width: 40px;
		height: 40px;
		padding: 0;
		border: 2px solid transparent;
		border-radius: 50%;
		overflow: hidden;
		background: var(--surface);
		cursor: pointer;
	}

	.avatar-choice img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}

	.avatar-choice:hover:not(:disabled) {
		border-color: var(--line-strong);
	}

	.avatar-choice.is-selected {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 30%, transparent);
	}

	.avatar-choice:disabled {
		opacity: 0.55;
		cursor: default;
	}

	.workspace-list {
		margin: 16px 0;
	}

	.workspace-item {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		padding: 14px 16px;
		border: 1px solid var(--border);
		border-radius: 10px;
		margin-bottom: 10px;
		background: var(--surface);
		transition: border-color 0.15s, background 0.15s;
	}

	/* The row itself is the switch target: clicking a workspace
	   activates it (the old dropdown row is gone). */
	.workspace-main {
		display: flex;
		align-items: center;
		gap: 12px;
		flex: 1;
		min-width: 0;
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}

	.workspace-main:disabled {
		cursor: default;
	}

	.workspace-main:not(:disabled):hover .workspace-name {
		color: var(--accent-strong);
	}

	.workspace-active-badge {
		display: inline-flex;
		align-items: center;
		margin-left: 8px;
		padding: 2px 8px;
		border-radius: 999px;
		background: var(--accent-soft);
		color: var(--accent-strong);
		font-size: 10.5px;
		font-weight: 650;
		vertical-align: 1px;
	}

	.workspace-item:hover {
		border-color: var(--accent);
	}

	.workspace-item.is-active {
		border-color: var(--accent);
		background: var(--accent-alpha);
	}

	.workspace-info {
		display: flex;
		align-items: center;
		gap: 12px;
	}

	.workspace-icon {
		color: var(--accent);
	}

	.workspace-details {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.workspace-name {
		font-weight: 500;
		font-size: 13px;
		color: var(--ink);
	}

	.workspace-rename-input {
		width: 180px;
		height: 28px;
		padding: 0 8px;
		border: 1px solid var(--accent);
		border-radius: 6px;
		background: var(--surface);
		color: var(--ink);
		font-size: 12.5px;
		outline: none;
	}

	.workspace-id {
		font-size: 11px;
		color: var(--ink-muted);
		font-family: monospace;
	}

	.workspace-actions {
		display: flex;
		gap: 4px;
	}

	.workspace-menu-wrap {
		position: relative;
	}

	.workspace-action-menu {
		position: absolute;
		top: calc(100% + 4px);
		right: 0;
		z-index: 60;
		min-width: 196px;
		padding: 5px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--bg-elevated);
		box-shadow: var(--shadow-float);
	}

	.workspace-action-menu button {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		min-height: 32px;
		padding: 7px 9px;
		border: 0;
		border-radius: 5px;
		background: transparent;
		color: var(--ink-soft);
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}

	.workspace-action-menu button:hover:not(:disabled) {
		background: var(--accent-soft);
		color: var(--ink);
	}

	.workspace-action-menu button:disabled {
		opacity: 0.45;
		cursor: default;
	}

	.workspace-action-menu button.is-danger {
		color: var(--danger);
	}

	.workspace-action-divider {
		height: 1px;
		margin: 5px 3px;
		background: var(--line);
	}

	.theme-grid {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 7px;
	}

	.settings-theme-grid {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}

	/* Grid items are Tooltip's wrappers: stretch them (and the option
	   button inside) so cards fill their cells exactly as in the
	   reference build. */
	.theme-grid > :global(.tooltip-wrap) {
		display: flex;
	}

	:global(.theme-option) {
		display: flex;
		flex: 1;
		flex-direction: column;
		align-items: stretch;
		gap: 6px;
		min-width: 0;
		padding: 5px;
		border: 1px solid var(--line);
		border-radius: 9px;
		background: color-mix(in srgb, var(--surface) 70%, transparent);
		color: var(--ink);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}

	:global(.theme-option:hover) {
		border-color: var(--line-strong);
		background: var(--surface);
	}

	:global(.theme-option.is-selected) {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 22%, transparent);
	}

	.theme-swatch {
		position: relative;
		display: block;
		height: 38px;
		overflow: hidden;
		border: 1px solid color-mix(in srgb, var(--ink) 14%, transparent);
		border-radius: 5px;
		background: var(--swatch-bg);
	}

	.theme-swatch::before {
		position: absolute;
		inset: 5px 5px 5px 32%;
		border-radius: 3px;
		background:
			linear-gradient(
				color-mix(in srgb, var(--swatch-ink) 55%, transparent),
				color-mix(in srgb, var(--swatch-ink) 55%, transparent)
			)
				9px 9px / 46% 2px no-repeat,
			linear-gradient(
				color-mix(in srgb, var(--swatch-ink) 34%, transparent),
				color-mix(in srgb, var(--swatch-ink) 34%, transparent)
			)
				9px 14px / 30% 2px no-repeat,
			var(--swatch-surface);
		box-shadow: 0 1px 2px rgb(0 0 0 / 10%);
		content: "";
	}

	.theme-swatch::after {
		position: absolute;
		top: 9px;
		left: 8px;
		width: 9px;
		height: 9px;
		border-radius: 50%;
		background: var(--swatch-accent);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--swatch-accent) 18%, transparent);
		content: "";
	}

	.theme-swatch-check {
		position: absolute;
		top: 4px;
		right: 4px;
		z-index: 1;
		display: flex;
		align-items: center;
		justify-content: center;
		width: 15px;
		height: 15px;
		border-radius: 50%;
		background: var(--accent);
		color: var(--on-accent);
	}

	.theme-option-name {
		padding: 0 1px;
		color: var(--ink);
		font-size: 10.5px;
		font-weight: 600;
		line-height: 1.25;
	}

	@media (max-width: 700px) {
		.settings-panel {
			grid-template-columns: 1fr;
			grid-template-rows: auto 1fr;
		}

		.settings-nav {
			flex-direction: row;
			flex-wrap: wrap;
			align-items: center;
			border-right: none;
			border-bottom: 1px solid var(--line);
			padding: 10px;
			overflow-y: visible;
		}

		.settings-nav-title {
			padding: 0 6px 0 2px;
		}

		.settings-nav button {
			width: auto;
			white-space: nowrap;
			padding: 7px 10px;
		}

		.settings-field {
			flex-direction: column;
			align-items: flex-start;
		}

		.settings-field > span {
			min-width: 0;
		}
	}
</style>