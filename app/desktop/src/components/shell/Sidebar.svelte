<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import WorkspaceMenu from "./WorkspaceMenu.svelte";
	import type { DocumentInfo } from "../../lib/api";
	import type { LocalIdentity, Workspace } from "../../lib/identity";
	import { basename, stripExtension } from "../../lib/format";

	type SidebarView = "home" | "reader" | "library" | "trash" | "document" | "tools" | "notes";

	interface SidebarProps {
		open: boolean;
		width: number;
		view: SidebarView;
		recents: DocumentInfo[];
		identity: LocalIdentity;
		activeWorkspace: Workspace;
		onOpenFile: () => void;
		onGoHome: () => void;
		onGoLibrary: () => void;
		onGoTrash: () => void;
		onGoTools: () => void;
		onGoNotes: () => void;
		onOpenSettings: () => void;
		libraryCount: number;
		trashCount: number;
		onOpenRecent: (document: DocumentInfo) => void;
		onRemoveRecent: (id: string) => void;
		onClearRecents: () => void;
		onWidthChange: (width: number) => void;
		shortcutsOpen: boolean;
		onToggleShortcuts: () => void;
		onActivateWorkspace: (id: string) => void;
		onAddWorkspace: () => void;
		onRenameUser: (name: string) => void;
		showLockVault?: boolean;
		onLockVault?: () => void;
	}

	let {
		open,
		width,
		view,
		recents,
		identity,
		activeWorkspace,
		onOpenFile,
		onGoHome,
		onGoLibrary,
		onGoTrash,
		onGoTools,
		onGoNotes,
		onOpenSettings,
		libraryCount,
		trashCount,
		onOpenRecent,
		onRemoveRecent,
		onClearRecents,
		onWidthChange,
		shortcutsOpen,
		onToggleShortcuts,
		onActivateWorkspace,
		onAddWorkspace,
		onRenameUser,
		showLockVault = false,
		onLockVault
	}: SidebarProps = $props();

	let menuOpen = $state(false);

	// The workspace menu portals to <body> with fixed positioning:
	// absolutely positioned inside the (possibly collapsed) sidebar it
	// was clipped by the sidebar's own box and invisible from the rail.
	let menuAnchor = $state<{ x: number; y: number } | null>(null);

	function portal(node: HTMLElement) {
		document.body.appendChild(node);
		return {
			destroy() {
				node.remove();
			},
		};
	}

	function toggleMenu(event: MouseEvent) {
		const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
		menuAnchor = { x: rect.left, y: rect.top };
		menuOpen = !menuOpen;
	}

	const menuLeft = $derived(
		Math.min(Math.max(menuAnchor?.x ?? 8, 8), Math.max(8, window.innerWidth - 280)),
	);
	const menuBottom = $derived(
		Math.max(8, window.innerHeight - (menuAnchor?.y ?? 0) + 8),
	);

	$effect(() => {
		if (!menuOpen) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!(event.target as Element | null)?.closest(".workspace-switch, .workspace-menu-portal")) {
				menuOpen = false;
			}
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") menuOpen = false;
		};
		document.addEventListener("pointerdown", onPointerDown);
		document.addEventListener("keydown", onKeyDown);
		return () => {
			document.removeEventListener("pointerdown", onPointerDown);
			document.removeEventListener("keydown", onKeyDown);
		};
	});

	let resizing = $state(false);
	let resizeStartX = 0;
	let resizeStartWidth = 0;

	const KIND_LABELS: Record<string, string> = {
		pdf: "PDF",
		markdown: "Markdown",
		text: "Text",
		code: "Code",
		image: "Image",
		word: "Word",
		pptx: "PowerPoint",
	};

	function documentName(document: DocumentInfo): string {
		return document.title ?? stripExtension(basename(document.source_path ?? document.id));
	}

	function recentMeta(document: DocumentInfo): string {
		const label = KIND_LABELS[document.kind] ?? "Document";
		if (document.kind === "pptx") {
			return document.page_count > 0
				? `${label} · ${document.page_count} ${document.page_count === 1 ? "slide" : "slides"}`
				: label;
		}
		if (document.kind !== "pdf") return label;
		return `${label} · ${document.page_count} ${document.page_count === 1 ? "page" : "pages"}`;
	}

	function handleResizeStart(event: PointerEvent) {
		if (!open) return;
		event.preventDefault();
		resizing = true;
		resizeStartX = event.clientX;
		resizeStartWidth = width;
		window.addEventListener("pointermove", handleResizeMove);
		window.addEventListener("pointerup", handleResizeEnd);
		window.addEventListener("pointercancel", handleResizeEnd);
	}

	function handleResizeMove(event: PointerEvent) {
		if (!resizing) return;
		const maxWidth = Math.min(480, window.innerWidth - 420);
		const next = Math.max(240, Math.min(maxWidth, resizeStartWidth + event.clientX - resizeStartX));
		onWidthChange(next);
	}

	function handleResizeEnd() {
		if (!resizing) return;
		resizing = false;
		window.removeEventListener("pointermove", handleResizeMove);
		window.removeEventListener("pointerup", handleResizeEnd);
		window.removeEventListener("pointercancel", handleResizeEnd);
	}

	$effect(() => {
		return () => {
			window.removeEventListener("pointermove", handleResizeMove);
			window.removeEventListener("pointerup", handleResizeEnd);
			window.removeEventListener("pointercancel", handleResizeEnd);
		};
	});
</script>

<aside id="app-sidebar" class="app-sidebar" aria-label="Sidebar">
	<div class="sidebar-rail" aria-label="Sidebar actions">
		<TooltipButton
			class="sidebar-rail-button"
			onclick={onOpenFile}
			aria-label="Open file"
			label="Open file"
			shortcut="Ctrl O"
		>
			<Icon name="open" size={18} />
		</TooltipButton>
		<TooltipButton
			class={`sidebar-rail-button ${view === "home" ? "is-active" : ""}`}
			onclick={onGoHome}
			aria-label="Home"
			aria-pressed={view === "home"}
			label="Home"
		>
			<Icon name="home" size={17} />
		</TooltipButton>
		<TooltipButton
			class={`sidebar-rail-button ${view === "library" ? "is-active" : ""}`}
			onclick={onGoLibrary}
			aria-label={`Library, ${libraryCount} documents`}
			aria-pressed={view === "library"}
			label="Library"
		>
			<Icon name="book" size={17} />
		</TooltipButton>
		<TooltipButton
			class={`sidebar-rail-button ${view === "notes" ? "is-active" : ""}`}
			onclick={onGoNotes}
			aria-label="Notes"
			aria-pressed={view === "notes"}
			label="Notes"
		>
			<Icon name="pencil" size={17} />
		</TooltipButton>
	</div>

	<div class="sidebar-rail-footer" aria-label="Sidebar footer actions">
		<TooltipButton
			class={`sidebar-rail-button ${view === "tools" ? "is-active" : ""}`}
			onclick={onGoTools}
			aria-label="Document tools"
			aria-pressed={view === "tools"}
			label="Document tools"
		>
			<Icon name="tools" size={17} />
		</TooltipButton>
		<TooltipButton
			class={`sidebar-rail-button ${view === "trash" ? "is-active" : ""}`}
			onclick={onGoTrash}
			aria-label={`Trash, ${trashCount} documents`}
			aria-pressed={view === "trash"}
			label="Trash"
		>
			<Icon name="trash" size={17} />
		</TooltipButton>
		<TooltipButton
			class={`sidebar-rail-button ${shortcutsOpen ? "is-active" : ""}`}
			onclick={onToggleShortcuts}
			aria-label="Keyboard shortcuts"
			aria-expanded={shortcutsOpen}
			aria-controls="shortcut-panel"
			label="Keyboard shortcuts"
			shortcut="?"
		>
			<Icon name="keyboard" size={17} />
		</TooltipButton>
		<TooltipButton
			class="sidebar-rail-button"
			onclick={onOpenSettings}
			aria-label="Settings"
			label="Settings (Ctrl+,)"
		>
			<Icon name="gear" size={17} />
		</TooltipButton>
		<div class="workspace-switch workspace-switch-bottom">
			<TooltipButton
				class={`sidebar-rail-button ${menuOpen ? "is-active" : ""}`}
				onclick={toggleMenu}
				aria-label={`Workspaces for ${identity.account.username}, ${activeWorkspace.name}`}
				aria-haspopup="menu"
				aria-expanded={menuOpen}
				label="Workspaces"
			>
				<span class="account-avatar account-avatar-small">
					{#if identity.account.avatarDataUrl}
						<img src={identity.account.avatarDataUrl} alt="" />
					{:else}
						<Icon name="user" size={18} />
					{/if}
				</span>
			</TooltipButton>
			{#if menuOpen && menuAnchor}
				<div
					use:portal
					class="workspace-menu-portal"
					style="left: {menuLeft}px; bottom: {menuBottom}px"
				>
					<WorkspaceMenu
						{identity}
						onActivate={onActivateWorkspace}
						{onAddWorkspace}
						{onRenameUser}
						onClose={() => (menuOpen = false)}
					/>
				</div>
			{/if}
		</div>
	</div>

	<button type="button" class="sidebar-open-button" onclick={onOpenFile}>
		<Icon name="open" size={16} />
		<span>Open file</span>
		<span class="sidebar-shortcut">Ctrl O</span>
	</button>

	<nav class="sidebar-nav" aria-label="Workspace">
		<button
			type="button"
			class={`sidebar-nav-button ${view === "home" ? "is-active" : ""}`}
			onclick={onGoHome}
			aria-current={view === "home" ? "page" : undefined}
		>
			<Icon name="home" size={16} />
			<span>Home</span>
		</button>
		<button
			type="button"
			class={`sidebar-nav-button ${view === "library" ? "is-active" : ""}`}
			onclick={onGoLibrary}
			aria-current={view === "library" ? "page" : undefined}
		>
			<Icon name="book" size={16} />
			<span>Library</span>
			<span class="sidebar-trash-count">{libraryCount}</span>
		</button>
		<button
			type="button"
			class={`sidebar-nav-button ${view === "notes" ? "is-active" : ""}`}
			onclick={onGoNotes}
			aria-current={view === "notes" ? "page" : undefined}
		>
			<Icon name="pencil" size={16} />
			<span>Notes</span>
		</button>
	</nav>

	<section class="sidebar-recents" aria-label="Recent documents">
		<div class="sidebar-section-heading">
			<span>Recents</span>
			<button type="button" onclick={onClearRecents} disabled={recents.length === 0}>
				Clear
			</button>
		</div>
		<div class="sidebar-list">
			{#if recents.length === 0}
				<p class="sidebar-empty">
					Files you open appear here. Hippocodex reads them where they are — it never copies
					or uploads them.
				</p>
			{:else}
				{#each recents as recent (recent.id)}
					<div class="recent-item">
						<button type="button" class="recent-row" onclick={() => onOpenRecent(recent)}>
							<span class="recent-name">{documentName(recent)}</span>
							<span class="recent-meta">{recentMeta(recent)}</span>
						</button>
						<TooltipButton
							class="recent-remove"
							onclick={() => onRemoveRecent(recent.id)}
							aria-label={`Remove ${documentName(recent)} from recents`}
							label="Remove from recents"
						>
							<Icon name="close" size={14} />
						</TooltipButton>
					</div>
				{/each}
			{/if}
		</div>
	</section>

	<footer class="sidebar-footer" aria-label="Sidebar footer">
		<p class="privacy-note">
			<Icon name="lock" size={12} />
			Files stay on this device.
		</p>
		<div class="sidebar-footer-actions">
			<button
				type="button"
				class={`sidebar-footer-action sidebar-tools-toggle ${view === "tools" ? "is-active" : ""}`}
				onclick={onGoTools}
				aria-pressed={view === "tools"}
			>
				<Icon name="tools" size={15} />
				<span>Tools</span>
			</button>
			<button
				type="button"
				class={`sidebar-footer-action sidebar-trash-toggle ${view === "trash" ? "is-active" : ""}`}
				onclick={onGoTrash}
				aria-pressed={view === "trash"}
			>
				<Icon name="trash" size={15} />
				<span>Trash</span>
				<span class="sidebar-trash-count">{trashCount}</span>
			</button>
		</div>
		<div class="sidebar-footer-utilities">
			<div class="workspace-switch workspace-switch-bottom">
				<button
					type="button"
					class="sidebar-account-toggle-bar"
					title={`${identity.account.username} · ${activeWorkspace.name}`}
					aria-haspopup="menu"
					aria-expanded={menuOpen}
					aria-controls="workspace-menu"
					aria-label={`Switch workspace for ${identity.account.username}, ${activeWorkspace.name}`}
					onclick={toggleMenu}
				>
					<span class="account-avatar account-avatar-small">
						{#if identity.account.avatarDataUrl}
							<img src={identity.account.avatarDataUrl} alt="" />
						{:else}
							<Icon name="user" size={17} />
						{/if}
					</span>
					<span class="sidebar-account-copy">
						<span class="sidebar-account-label">{identity.account.username}</span>
						<span class="sidebar-account-sub">{activeWorkspace.name}</span>
					</span>
				</button>
				{#if menuOpen && menuAnchor}
					<div
						use:portal
						id="workspace-menu"
						class="workspace-menu-portal"
						style="left: {menuLeft}px; bottom: {menuBottom}px"
					>
						<WorkspaceMenu
							{identity}
							onActivate={onActivateWorkspace}
							{onAddWorkspace}
							{onRenameUser}
							onClose={() => (menuOpen = false)}
						/>
					</div>
				{/if}
			</div>
			{#if showLockVault && onLockVault}
				<TooltipButton
					class="sidebar-utility-button"
					onclick={onLockVault}
					aria-label="Lock vault"
					label="Lock vault"
				>
					<Icon name="lock" size={16} />
				</TooltipButton>
			{/if}
			<TooltipButton
				class={`sidebar-utility-button ${shortcutsOpen ? "is-active" : ""}`}
				onclick={onToggleShortcuts}
				aria-label="Keyboard shortcuts"
				aria-expanded={shortcutsOpen}
				aria-controls="shortcut-panel"
				label="Keyboard shortcuts"
				shortcut="?"
			>
				<Icon name="keyboard" size={16} />
			</TooltipButton>
			<TooltipButton
				class="sidebar-utility-button"
				onclick={onOpenSettings}
				aria-label="Settings"
				label="Settings (Ctrl+,)"
			>
				<Icon name="gear" size={16} />
			</TooltipButton>
		</div>
	</footer>
</aside>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
	class={`sidebar-resizer ${resizing ? "is-active" : ""}`}
	role="separator"
	aria-label="Resize sidebar"
	aria-orientation="vertical"
	aria-valuemin={240}
	aria-valuemax={480}
	aria-valuenow={width}
	tabindex={open ? 0 : -1}
	onpointerdown={handleResizeStart}
	onkeydown={(event) => {
		if (event.key === "ArrowLeft") onWidthChange(Math.max(240, width - 16));
		if (event.key === "ArrowRight") onWidthChange(Math.min(480, width + 16));
	}}
></div>
