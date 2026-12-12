<script lang="ts">
	import { onMount } from "svelte";
	import Icon from "./Icons.svelte";
	import MenuSelect from "./MenuSelect.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import type { Appearance, LocalIdentity, Workspace, ThemeOption } from "../lib/theme";
	import type { LocalIdentity as Identity } from "../lib/identity";

	type SettingsTab = "appearance" | "editor" | "reading" | "workspaces" | "account" | "about";

	const TABS: Array<{ id: SettingsTab; label: string; icon: string; keywords: string }> = [
		{
			id: "appearance",
			label: "Appearance",
			icon: "gear",
			keywords: "theme light dark amoled paper effects blur motion text scale tabs containers borders close"
		},
		{
			id: "editor",
			label: "Editor",
			icon: "pencil",
			keywords: "notes autosave versions notelist note list font family size default mode line height formatting menu line numbers wrap tab size"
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
			id: "account",
			label: "Account",
			icon: "user",
			keywords: "username profile avatar picture"
		},
		{
			id: "about",
			label: "About",
			icon: "book",
			keywords: "version privacy license support"
		}
	];

	const THEME_OPTIONS: ThemeOption[] = [
		{ id: "light", label: "Light", description: "Clean light theme for daytime reading", swatch: { bg: "#ffffff", surface: "#f5f5f5", ink: "#1a1a1a", accent: "#3b5bdb" } },
		{ id: "dark", label: "Dark", description: "Easy on the eyes in low light", swatch: { bg: "#18181b", surface: "#1f1f23", ink: "#fafafa", accent: "#7c9cff" } },
		{ id: "amoled", label: "AMOLED", description: "True black for OLED screens", swatch: { bg: "#000000", surface: "#111111", ink: "#fafafa", accent: "#7c9cff" } },
		{ id: "sepia", label: "Sepia", description: "Warm paper tone for long reading sessions", swatch: { bg: "#f4ecd8", surface: "#ebe3d0", ink: "#3d3629", accent: "#8b6d3a" } }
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

	const READING_WIDTH_OPTIONS = [
		{ value: "comfortable", label: "Comfortable (720px)" },
		{ value: "wide", label: "Wide (960px)" },
		{ value: "full", label: "Full width" }
	] as const;

	const NOTE_FONT_OPTIONS = [
		{ value: "system", label: "System UI" },
		{ value: "serif", label: "Serif" },
		{ value: "sans", label: "Sans" },
		{ value: "mono", label: "Mono" }
	] as const;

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

	const DOCUMENT_SURFACE_OPTIONS = [
		{ value: "light", label: "Light" },
		{ value: "dark", label: "Dark" }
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
		onClose: () => void;
		onAppearanceChange: (next: Appearance) => void;
		onTextScaleStep: (direction: 1 | -1) => void;
		onDocumentTabsChange: (enabled: boolean) => void;
		onNotesSettingsChange: (next: NotesSettings) => void;
		onUsernameSave: (username: string) => Promise<void>;
		canChoosePicture?: boolean;
		onChoosePicture: () => Promise<void>;
		onClearPicture: () => Promise<void>;
		onCreateWorkspace: (name: string) => void | Promise<void>;
		onCreateEncryptedWorkspace: (name: string, passphrase: string) => void | Promise<void>;
		onRequestAddWorkspace?: () => void;
		onWorkspaceRename: (id: string, name: string) => Promise<void>;
		onWorkspaceDelete: (id: string) => Promise<void>;
		onWorkspaceActivate: (id: string) => Promise<void>;
		onWorkspaceLock: (id: string) => Promise<void>;
		onWorkspaceChangePassphrase: (id: string, oldPassphrase: string, newPassphrase: string) => Promise<void>;
	}

	let {
		open,
		identity,
		appearance,
		notesSettings,
		textScale,
		onClose,
		onAppearanceChange,
		onTextScaleStep,
		onDocumentTabsChange,
		onNotesSettingsChange,
		onUsernameSave,
		canChoosePicture = true,
		onChoosePicture,
		onClearPicture,
		onCreateWorkspace,
		onCreateEncryptedWorkspace,
		onRequestAddWorkspace,
		onWorkspaceRename,
		onWorkspaceDelete,
		onWorkspaceActivate,
		onWorkspaceLock,
		onWorkspaceChangePassphrase
	}: SettingsPanelProps = $props();

	let tab = $state<SettingsTab>("appearance");
	let settingsSearch = $state("");
	let error = $state<string | null>(null);
	let busy = $state(false);
	let usernameDraft = $derived(identity.account.username);
	let renamingId = $state<string | null>(null);
	let renameDraft = $state("");
	let passphraseAction = $state<{ kind: "change"; id: string; name: string } | null>(null);
	let closeRef: HTMLButtonElement | null = $state(null);
	let skipRenameBlur = false;
	let workspaceMenuId = $state<string | null>(null);
	let updateStatus = $state<string | null>(null);
	let checkingUpdate = $state(false);

	function activeWorkspace(identity: LocalIdentity): Workspace {
		return identity.workspaces.find((w) => w.id === identity.activeWorkspaceId) ?? identity.workspaces[0];
	}

	function normalizeWorkspaceName(name: string): string {
		return name.trim().slice(0, 40);
	}

	function normalizeUsername(name: string): string {
		return name.trim().slice(0, 40);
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
</script>

{#if open}
	<div class="settings-overlay" role="dialog" aria-modal="true" aria-labelledby="settings-title">
		<div class="settings-panel" tabindex="-1">
			<header class="settings-header">
				<h1 id="settings-title">Settings</h1>
				<div class="settings-search">
					<Icon name="search" size={16} />
					<input
						type="search"
						placeholder="Search settings…"
						value={settingsSearch}
						oninput={(e) => settingsSearch = (e.target as HTMLInputElement).value}
						aria-label="Search settings"
					/>
				</div>
				<TooltipButton
					bind:this={closeRef}
					onclick={onClose}
					label="Close settings (Esc)"
					aria-label="Close settings"
				>
					<Icon name="close" size={16} />
				</TooltipButton>
			</header>

			{#if error}
				<p class="settings-error" role="alert">{error}</p>
			{/if}

			<div class="settings-body">
				<div class="settings-tabs" role="tablist" aria-label="Settings categories">
					{#each TABS as item}
						<button
							role="tab"
							aria-selected={tab === item.id}
							aria-controls={`settings-panel-${item.id}`}
							id={`settings-tab-${item.id}`}
							class={`settings-tab ${tab === item.id ? "is-active" : ""}`}
							onclick={() => tab = item.id}
						>
							<Icon name={item.icon} size={16} />
							<span>{item.label}</span>
						</button>
					{/each}
				</div>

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
												key={option.id}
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

								<div class="settings-field">
									<span id="settings-text-size">Text size</span>
									<div class="scale-control" role="group" aria-labelledby="settings-text-size">
										<button type="button" class="tool-button" onclick={() => onTextScaleStep(-1)}>A−</button>
										<span class="scale-value" aria-live="polite">{textScale}%</span>
										<button type="button" class="tool-button" onclick={() => onTextScaleStep(1)}>A+</button>
									</div>
								</div>
							</div>

							<div class="settings-group">
								<h3 class="settings-group-title">Tabs</h3>

								<div class="settings-field">
									<span id="settings-doc-tabs">Document tabs</span>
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
											aria-checked={appearance.documentTabs}
											aria-labelledby="settings-document-tabs-label"
											class={`settings-switch ${appearance.documentTabs ? "is-on" : ""}`}
											onclick={() => onDocumentTabsChange(!appearance.documentTabs)}
										>
											<span class="settings-switch-thumb"></span>
										</button>
									</div>
								</div>

								<div class="settings-field">
									<span id="settings-tab-session">Tab session</span>
									<MenuSelect
										value={appearance.tabSession}
										options={TAB_SESSION_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabSession: value as typeof appearance.tabSession })}
										label="Tab session"
										align="right"
									/>
								</div>

								<div class="settings-field">
									<span id="settings-tab-container">Tab container</span>
									<MenuSelect
										value={appearance.tabContainer}
										options={TAB_CONTAINER_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabContainer: value as typeof appearance.tabContainer })}
										label="Tab container"
										align="right"
									/>
								</div>

								<div class="settings-field">
									<span id="settings-tab-border">Tab border</span>
									<MenuSelect
										value={appearance.tabBorder}
										options={TAB_BORDER_OPTIONS}
										onChange={(value) => onAppearanceChange({ ...appearance, tabBorder: value as typeof appearance.tabBorder })}
										label="Tab border"
										align="right"
									/>
								</div>
							</div>
						</section>
					{:else if tab === "editor"}
						<section class="settings-section" aria-labelledby="settings-editor-heading">
							<h2 id="settings-editor-heading">Editor</h2>
							<p class="settings-lede">Local note and editor defaults. Changes apply to note editors in this app.</p>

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
									<span class="settings-row-label">Line height</span>
									<p class="settings-help">Vertical spacing between lines in note editors.</p>
								</div>
								<MenuSelect
									value={String(notesSettings.lineHeight)}
									options={NOTE_LINE_HEIGHT_OPTIONS}
									onChange={(value) => onNotesSettingsChange({ ...notesSettings, lineHeight: value === "custom" ? 1.5 : Number(value) })}
									label="Line height"
									align="right"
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

							<div class="settings-field">
								<span id="settings-reading-width">Reading width</span>
								<MenuSelect
									value={appearance.readingWidth}
									options={READING_WIDTH_OPTIONS}
									onChange={(value) => onAppearanceChange({ ...appearance, readingWidth: value as typeof appearance.readingWidth })}
									label="Reading width"
									align="right"
								/>
							</div>

							<div class="settings-field">
								<span id="settings-pdf-surface">PDF surface</span>
								<MenuSelect
									value={appearance.documentSurface}
									options={DOCUMENT_SURFACE_OPTIONS}
									onChange={(value) => onAppearanceChange({ ...appearance, documentSurface: value as typeof appearance.documentSurface })}
									label="PDF surface"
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

							<div class="settings-toggle-row">
								<div class="settings-toggle-copy">
									<label id="settings-pdf-dark-mode-label" class="settings-row-label" for="settings-pdf-dark-mode">
										Force dark mode for PDFs
									</label>
									<p class="settings-help">Applies dark theme to PDF content regardless of app theme.</p>
								</div>
								<button
									id="settings-pdf-dark-mode"
									type="button"
									role="switch"
									aria-checked={appearance.pdfDarkMode}
									aria-labelledby="settings-pdf-dark-mode-label"
									class={`settings-switch ${appearance.pdfDarkMode ? "is-on" : ""}`}
									onclick={() => onAppearanceChange({ ...appearance, pdfDarkMode: !appearance.pdfDarkMode })}
								>
									<span class="settings-switch-thumb"></span>
								</button>
							</div>
						</section>
					{:else if tab === "workspaces"}
						<section class="settings-section" aria-labelledby="settings-workspaces-heading">
							<h2 id="settings-workspaces-heading">Workspaces</h2>
							<p class="settings-lede">Workspaces are isolated libraries with their own documents, notes, and settings.</p>

							<div class="settings-row">
								<div>
									<span class="settings-row-label">Active workspace</span>
									<p class="settings-help">The workspace currently in use.</p>
								</div>
								<MenuSelect
									value={current.id}
									options={identity.workspaces.map((w) => ({ value: w.id, label: w.name + (w.encrypted ? " 🔒" : "") }))}
									onChange={(id) => onWorkspaceActivate(id)}
									label="Active workspace"
									align="right"
								/>
							</div>

							<div class="workspace-list" role="list" aria-label="Workspaces">
								{#each identity.workspaces as ws}
									<div class={`workspace-item ${ws.id === current.id ? "is-active" : ""} ${ws.encrypted ? "is-encrypted" : ""}`} role="listitem">
										<div class="workspace-info">
											<span class="workspace-icon" aria-hidden="true">
												{#if ws.encrypted}
													<Icon name="lock" size={16} />
												{:else}
													<Icon name="vault" size={16} />
												{/if}
											</span>
											<div class="workspace-details">
												<span class="workspace-name">{ws.name}</span>
												<span class="workspace-id">{ws.id}</span>
											</div>
										</div>
										<div class="workspace-actions">
											<TooltipButton
												label={ws.id === current.id ? "Current workspace" : "Switch to this workspace"}
												aria-label={ws.id === current.id ? "Current workspace" : "Switch to this workspace"}
												onclick={() => ws.id !== current.id && onWorkspaceActivate(ws.id)}
												disabled={ws.id === current.id}
											>
												<Icon name="open" size={14} />
											</TooltipButton>
											<TooltipButton
												label="Rename workspace"
												aria-label="Rename workspace"
												onclick={() => { renamingId = ws.id; renameDraft = ws.name; }}
											>
												<Icon name="pencil" size={14} />
											</TooltipButton>
											{#if !ws.encrypted}
												<TooltipButton
													label="Encrypt workspace"
													aria-label="Encrypt workspace"
													onclick={() => { passphraseAction = { kind: "change", id: ws.id, name: ws.name }; }}
												>
													<Icon name="lock" size={14} />
												</TooltipButton>
											{/if}
											<TooltipButton
												label="Delete workspace"
												aria-label="Delete workspace"
												onclick={() => { if (confirm(`Delete workspace "${ws.name}"? This cannot be undone.`)) onWorkspaceDelete(ws.id); }}
												class="is-danger"
											>
												<Icon name="trash" size={14} />
											</TooltipButton>
										</div>
									</div>
								{/each}
							</div>

							<div class="settings-row">
								<button
									type="button"
									class="tool-button tool-button-primary"
									onclick={() => { const name = prompt("New workspace name:"); if (name) onCreateWorkspace(name); }}
								>
									<Icon name="plus" size={14} /> New workspace
								</button>
								<button
									type="button"
									class="tool-button"
									onclick={() => { const name = prompt("New encrypted workspace name:"); const pass = prompt("Passphrase:"); if (name && pass) onCreateEncryptedWorkspace(name, pass); }}
								>
									<Icon name="lock" size={14} /> New encrypted workspace
								</button>
							</div>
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
								<label for="settings-avatar">Avatar</label>
								<div class="avatar-preview">
									{#if identity.account.avatarDataUrl}
										<img src={identity.account.avatarDataUrl} alt="" />
									{:else}
										<div class="avatar-placeholder"><Icon name="user" size={24} /></div>
									{/if}
								</div>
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
							</div>
						</section>
					{:else if tab === "about"}
						<section class="settings-section" aria-labelledby="settings-about-heading">
							<h2 id="settings-about-heading">About</h2>
							<p class="settings-lede">Hippocodex v2 — Offline-first document reader.</p>
							<p>Version 0.1.0</p>
							<p class="settings-help">Built with Tauri, Svelte 5, and PDFium.</p>
							<p class="settings-help">No telemetry. No network. Your data stays on your device.</p>
						</section>
					{/if}
				</div>
			</div>
		</div>
	</div>
{/if}

<style>
	.settings-overlay {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.5);
		display: flex;
		align-items: center;
		justify-content: center;
		z-index: 1000;
		animation: fadeIn 0.15s ease-out;
	}

	@keyframes fadeIn {
		from { opacity: 0; }
		to { opacity: 1; }
	}

	.settings-panel {
		background: var(--surface);
		color: var(--ink);
		border: 1px solid var(--border);
		border-radius: 12px;
		width: min(900px, 95vw);
		max-height: 90vh;
		display: flex;
		flex-direction: column;
		overflow: hidden;
		box-shadow: 0 24px 48px rgba(0, 0, 0, 0.3);
		animation: slideUp 0.2s ease-out;
	}

	@keyframes slideUp {
		from { opacity: 0; transform: translateY(16px); }
		to { opacity: 1; transform: translateY(0); }
	}

	.settings-header {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 16px 20px;
		border-bottom: 1px solid var(--border);
		background: var(--surface-elevated);
	}

	.settings-header h1 {
		font-size: 16px;
		font-weight: 600;
		margin: 0;
		flex: 1;
	}

	.settings-search {
		position: relative;
		flex: 1;
		max-width: 320px;
	}

	.settings-search input {
		width: 100%;
		padding: 8px 12px 8px 36px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		outline: none;
		transition: border-color 0.15s, box-shadow 0.15s;
	}

	.settings-search input:focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-alpha);
	}

	.settings-error {
		margin: 12px 20px;
		padding: 10px 14px;
		background: var(--danger-bg);
		color: var(--danger);
		border: 1px solid var(--danger-border);
		border-radius: 8px;
		font-size: 13px;
	}

	.settings-body {
		display: flex;
		flex: 1;
		overflow: hidden;
	}

	.settings-tabs {
		width: 200px;
		border-right: 1px solid var(--border);
		padding: 12px 8px;
		overflow-y: auto;
		background: var(--surface-elevated);
		flex-shrink: 0;
	}

	.settings-tab {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		padding: 10px 12px;
		border: none;
		background: transparent;
		color: var(--ink-muted);
		font-size: 13px;
		font-weight: 500;
		border-radius: 8px;
		cursor: pointer;
		text-align: left;
		transition: background 0.15s, color 0.15s;
	}

	.settings-tab:hover {
		background: var(--hover);
		color: var(--ink);
	}

	.settings-tab.is-active {
		background: var(--accent-alpha);
		color: var(--accent);
	}

	.settings-content {
		flex: 1;
		padding: 24px;
		overflow-y: auto;
	}

	.settings-section {
		max-width: 640px;
	}

	.settings-section h2 {
		font-size: 18px;
		font-weight: 600;
		margin: 0 0 4px;
	}

	.settings-lede {
		color: var(--ink-muted);
		font-size: 13px;
		margin: 0 0 24px;
	}

	.settings-group {
		margin-bottom: 28px;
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
		margin: 0 0 16px;
	}

	.settings-field {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 16px;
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

	.avatar-preview {
		width: 64px;
		height: 64px;
		border-radius: 50%;
		overflow: hidden;
		background: var(--surface);
		border: 1px solid var(--border);
		display: flex;
		align-items: center;
		justify-content: center;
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
		gap: 8px;
		margin-top: 8px;
	}

	.workspace-list {
		margin: 16px 0;
	}

	.workspace-item {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 12px 16px;
		border: 1px solid var(--border);
		border-radius: 8px;
		margin-bottom: 8px;
		background: var(--surface);
		transition: border-color 0.15s, background 0.15s;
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

	.workspace-id {
		font-size: 11px;
		color: var(--ink-muted);
		font-family: monospace;
	}

	.workspace-actions {
		display: flex;
		gap: 4px;
	}

	.theme-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
		gap: 10px;
		margin-bottom: 10px;
	}

	.theme-option {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 8px;
		padding: 12px;
		border: 2px solid var(--border);
		border-radius: 10px;
		background: var(--surface);
		cursor: pointer;
		transition: border-color 0.15s, box-shadow 0.15s;
	}

	.theme-option:hover {
		border-color: var(--accent);
	}

	.theme-option.is-selected {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px var(--accent-alpha);
	}

	.theme-swatch {
		width: 60px;
		height: 60px;
		border-radius: 8px;
		background: var(--swatch-bg);
		position: relative;
		border: 1px solid var(--border);
	}

	.theme-swatch-check {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		background: rgba(0, 0, 0, 0.3);
		border-radius: 7px;
		color: white;
	}

	.theme-option-name {
		font-size: 12px;
		font-weight: 500;
		color: var(--ink);
		text-align: center;
	}

	@media (max-width: 700px) {
		.settings-body {
			flex-direction: column;
		}

		.settings-tabs {
			width: 100%;
			border-right: none;
			border-bottom: 1px solid var(--border);
			display: flex;
			overflow-x: auto;
			padding: 8px;
		}

		.settings-tab {
			white-space: nowrap;
			padding: 8px 12px;
		}

		.settings-content {
			padding: 16px;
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