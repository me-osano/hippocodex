<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import TooltipButton from "../shared/TooltipButton.svelte";
	import logoIcon from "../../../../../assets/brand/hippocodex-mono-icon.svg";
	import type { DocumentInfo } from "../../lib/api";
	import type { AppNotification } from "../../lib/notifications";
	import type { TabBorderMode, TabContainerMode } from "../../lib/theme";

	type TabKind = "home" | "document" | "note" | "section";

	interface AppTab {
		id: string;
		kind: TabKind;
		label: string;
		document?: DocumentInfo;
		noteId?: string;
		section?: "library" | "trash" | "tools" | "notes";
	}

	interface TitlebarProps {
		tabs: AppTab[];
		activeTabId: string | null;
		showTabs: boolean;
		/** Tab strip chrome (Settings → Appearance → Tabs). */
		tabContainers?: TabContainerMode;
		tabBorders?: TabBorderMode;
		sidebarOpen: boolean;
		windowMaximized: boolean;
		notifications: AppNotification[];
		notificationsOpen: boolean;
		onToggleNotifications: () => void;
		onClearNotifications: () => void;
		onCloseNotifications: () => void;
		onTabClick: (tab: AppTab) => void;
		onTabClose: (tabId: string) => void;
		/** Drag a tab onto another and dwell (or drop) to join split view. */
		onJoinSplit?: (draggedId: string, targetId: string) => void;
		onNewTab: () => void;
		onToggleSidebar: () => void;
		onCloseWindow: () => void;
		onMinimizeWindow: () => void;
		onToggleMaximize: () => void;
		onOpenPalette: () => void;
	}

	let {
		tabs,
		activeTabId,
		showTabs,
		tabContainers = "individual",
		tabBorders = "focused",
		sidebarOpen,
		windowMaximized,
		notifications,
		notificationsOpen,
		onToggleNotifications,
		onClearNotifications,
		onCloseNotifications,
		onTabClick,
		onTabClose,
		onJoinSplit,
		onNewTab,
		onToggleSidebar,
		onCloseWindow,
		onMinimizeWindow,
		onToggleMaximize,
		onOpenPalette
	}: TitlebarProps = $props();

	let notificationRef: HTMLDivElement | null = $state(null);

	// Drag a tab onto another: dwelling (or dropping) prompts to join
	// the pair into one split-view tab. The prompt survives dragend so
	// it can be confirmed after releasing the tab.
	let dragId = $state<string | null>(null);
	let dropTargetId = $state<string | null>(null);
	let joinPrompt = $state<{
		draggedId: string;
		targetId: string;
		draggedLabel: string;
		targetLabel: string;
		x: number;
		y: number;
	} | null>(null);
	let dwellTimer: ReturnType<typeof setTimeout> | undefined;

	function clearDwell() {
		if (dwellTimer) {
			clearTimeout(dwellTimer);
			dwellTimer = undefined;
		}
	}

	function showJoinPrompt(target: AppTab, rect: DOMRect) {
		dropTargetId = null;
		if (!dragId || !onJoinSplit) return;
		const dragged = tabs.find((t) => t.id === dragId);
		if (!dragged) return;
		joinPrompt = {
			draggedId: dragged.id,
			targetId: target.id,
			draggedLabel: dragged.label,
			targetLabel: target.label,
			x: rect.left + rect.width / 2,
			y: rect.bottom + 8,
		};
	}

	function isJoinTarget(tab: AppTab): boolean {
		// The merged split tab is a valid target: joining replaces its
		// other half (resolved against the active primary in App).
		// Section/home tabs are navigation shells, never split halves.
		return (
			!!dragId &&
			tab.id !== dragId &&
			tab.id !== "home" &&
			tab.kind !== "home" &&
			tab.kind !== "section"
		);
	}

	$effect(() => {
		if (!joinPrompt) return;
		const onDown = (event: PointerEvent) => {
			if (!(event.target as Element).closest(".tab-join-prompt")) joinPrompt = null;
		};
		const onKey = (event: KeyboardEvent) => {
			if (event.key === "Escape") joinPrompt = null;
		};
		window.addEventListener("pointerdown", onDown, true);
		window.addEventListener("keydown", onKey, true);
		return () => {
			window.removeEventListener("pointerdown", onDown, true);
			window.removeEventListener("keydown", onKey, true);
		};
	});

	$effect(() => {
		if (!notificationsOpen) return;
		const onOutside = (event: MouseEvent) => {
			if (!notificationRef?.contains(event.target as Node)) onCloseNotifications();
		};
		const onEscape = (event: KeyboardEvent) => {
			if (event.key === "Escape") onCloseNotifications();
		};
		document.addEventListener("mousedown", onOutside);
		window.addEventListener("keydown", onEscape);
		return () => {
			document.removeEventListener("mousedown", onOutside);
			window.removeEventListener("keydown", onEscape);
		};
	});

	function tabIcon(
		tab: AppTab,
	): "file-pdf" | "home" | "note" | "book" | "trash" | "tools" | "pencil" {
		if (tab.kind === "document") return "file-pdf";
		if (tab.kind === "note") return "note";
		if (tab.kind === "section") {
			if (tab.section === "library") return "book";
			if (tab.section === "trash") return "trash";
			if (tab.section === "tools") return "tools";
			return "pencil";
		}
		return "home";
	}
</script>

<header class="app-topbar" data-tauri-drag-region>
	<div class="topbar-brand" data-tauri-drag-region>
		<TooltipButton
			class="topbar-brand-mark"
			onclick={onToggleSidebar}
			aria-label="Toggle sidebar"
			aria-controls="app-sidebar"
			aria-expanded={sidebarOpen}
			label="Toggle sidebar"
		>
			<img src={logoIcon} alt="" class="topbar-brand-logo" draggable="false" />
		</TooltipButton>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<span class="topbar-brand-name" data-tauri-drag-region ondblclick={onToggleMaximize}>
			Hippocodex
		</span>
	</div>

	<div class="topbar-work" data-tauri-drag-region="false">
		{#if showTabs && tabs.length > 0}
			<div
				class="tab-strip"
				role="tablist"
				aria-label="Open tabs"
				data-tab-containers={tabContainers}
				data-tab-borders={tabBorders}
			>
				{#each tabs as tab}
					<div
						role="presentation"
						class="tab-item {tab.kind === 'home' ? 'tab-home-item' : ''} {tab.id === activeTabId ? 'is-active' : ''} {tab.id === 'split' ? 'is-split-tab' : ''} {dropTargetId === tab.id ? 'is-drop-target' : ''}"
						draggable={(tab.kind === 'document' || tab.kind === 'note') && tab.id !== 'split'}
						ondragstart={(event) => {
							dragId = tab.id;
							if (event.dataTransfer) {
								event.dataTransfer.setData('text/plain', tab.id);
								event.dataTransfer.effectAllowed = 'move';
							}
						}}
						ondragend={() => {
							dragId = null;
							dropTargetId = null;
							clearDwell();
						}}
						ondragover={(event) => {
							if (!isJoinTarget(tab)) return;
							event.preventDefault();
							if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
							if (dropTargetId !== tab.id) {
								dropTargetId = tab.id;
								clearDwell();
								// Capture rect now: currentTarget is gone by timer fire.
								const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
								dwellTimer = setTimeout(() => showJoinPrompt(tab, rect), 650);
							}
						}}
						ondragleave={() => {
							if (dropTargetId === tab.id) {
								dropTargetId = null;
								clearDwell();
							}
						}}
						ondrop={(event) => {
							if (!isJoinTarget(tab)) return;
							event.preventDefault();
							showJoinPrompt(
								tab,
								(event.currentTarget as HTMLElement).getBoundingClientRect(),
							);
							dropTargetId = null;
							clearDwell();
						}}
					>
						<button
							class="tab-button {tab.kind === 'home' ? 'tab-home-button' : ''}"
							role="tab"
							aria-selected={tab.id === activeTabId}
							aria-controls="document-panel"
							aria-label={tab.kind === "document" && tab.document
								? `Document: ${tab.document.title ?? tab.label}`
								: tab.kind === "note"
									? `Note: ${tab.label}`
									: `${tab.label} section`}
							tabindex={tab.id === activeTabId ? 0 : -1}
							onclick={() => onTabClick(tab)}
							onauxclick={(event) => {
								if (event.button === 1) onTabClose(tab.id);
							}}
						>
							<span class="tab-icon">
								<Icon name={tabIcon(tab)} size={13} />
							</span>
							<span class="tab-label">{tab.label}</span>
						</button>
						<button
							class="tab-close"
							tabindex={tab.id === activeTabId ? 0 : -1}
							aria-label={`Close ${tab.label}`}
							onclick={(event) => {
								event.stopPropagation();
								onTabClose(tab.id);
							}}
						>
							<Icon name="close" size={13} />
						</button>
					</div>
				{/each}
				<TooltipButton class="tab-add-button" aria-label="New tab" label="New tab" onclick={onNewTab}>
					<Icon name="plus" size={15} />
				</TooltipButton>
			</div>
		{/if}

		{#if joinPrompt}
			<div
				class="tab-join-prompt"
				role="dialog"
				aria-label="Join split view?"
				style="left: {joinPrompt.x}px; top: {joinPrompt.y}px"
			>
				<p>
					Join <strong>{joinPrompt.draggedLabel}</strong> beside
					<strong>{joinPrompt.targetLabel}</strong> in split view?
				</p>
				<div class="tab-join-actions">
					<button
						type="button"
						class="btn-secondary"
						onclick={() => (joinPrompt = null)}
					>
						Cancel
					</button>
					<button
						type="button"
						class="btn-primary"
						onclick={() => {
							onJoinSplit?.(joinPrompt!.draggedId, joinPrompt!.targetId);
							joinPrompt = null;
						}}
					>
						Join split view
					</button>
				</div>
			</div>
		{/if}

		<div class="topbar-actions" data-tauri-drag-region="false">
			<button
				type="button"
				class="topbar-command-trigger"
				onclick={onOpenPalette}
				aria-label="Search documents or run a command"
			>
				<Icon name="search" size={15} />
				<span>Search or run a command</span>
				<kbd>Ctrl K</kbd>
			</button>

			<div class="notification-control" bind:this={notificationRef}>
				<TooltipButton
					class={`notification-button ${notificationsOpen ? "is-active" : ""}`}
					onclick={onToggleNotifications}
					aria-label="Notifications"
					aria-expanded={notificationsOpen}
					label="Notifications"
				>
					<Icon name="bell" size={17} />
					{#if notifications.length > 0}
						<span class="notification-badge" aria-label="Recent notifications"></span>
					{/if}
				</TooltipButton>
				{#if notificationsOpen}
					<div class="notification-popover" role="dialog" aria-labelledby="notification-heading">
						<div class="notification-header">
							<div class="notification-header-title">
								<strong id="notification-heading">Notifications</strong>
								<span class="notification-count" aria-label={`${notifications.length} recent`}>
									{notifications.length}
								</span>
							</div>
							<div class="notification-header-actions">
								<button
									type="button"
									class="notification-clear-all"
									disabled={notifications.length === 0}
									onclick={onClearNotifications}
								>
									Clear all
								</button>
								<TooltipButton
									onclick={onCloseNotifications}
									aria-label="Close notifications"
									label="Close notifications"
								>
									<Icon name="close" size={15} />
								</TooltipButton>
							</div>
						</div>
						{#if notifications.length === 0}
							<p class="notification-empty">No notifications yet. Recent activity will appear here.</p>
						{:else}
							<ul class="notification-list" aria-live="polite">
								{#each notifications as notice (notice.id)}
									<li class={`notification-item ${notice.tone === "error" ? "is-error" : ""}`}>
										<div class="notification-item-heading">
											<strong>{notice.tone === "error" ? "Attention" : "Activity"}</strong>
											<time datetime={new Date(notice.at).toISOString()}>
												{new Date(notice.at).toLocaleTimeString([], {
													hour: "numeric",
													minute: "2-digit",
												})}
											</time>
										</div>
										<p>{notice.message}</p>
									</li>
								{/each}
							</ul>
						{/if}
					</div>
				{/if}
			</div>

			<div class="window-controls" aria-label="Window controls">
				<TooltipButton class="window-control" onclick={onMinimizeWindow} aria-label="Minimize" label="Minimize">
					<span class="window-control-minimize"></span>
				</TooltipButton>
				<TooltipButton
					class="window-control"
					onclick={onToggleMaximize}
					aria-label={windowMaximized ? "Restore" : "Maximize"}
					label={windowMaximized ? "Restore" : "Maximize"}
				>
					{#if windowMaximized}
						<span class="window-control-restore"></span>
					{:else}
						<span class="window-control-maximize"></span>
					{/if}
				</TooltipButton>
				<TooltipButton
					class="window-control window-control-close"
					onclick={onCloseWindow}
					aria-label="Close"
					label="Close"
				>
					<span class="window-control-close-icon"></span>
				</TooltipButton>
			</div>
		</div>
	</div>
</header>

