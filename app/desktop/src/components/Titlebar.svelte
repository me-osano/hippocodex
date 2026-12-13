<script lang="ts">
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import type { DocumentInfo } from "../lib/api";
	import type { AppNotification } from "../lib/notifications";

	type TabKind = "home" | "document" | "note";

	interface AppTab {
		id: string;
		kind: TabKind;
		label: string;
		document?: DocumentInfo;
		noteId?: string;
	}

	interface TitlebarProps {
		tabs: AppTab[];
		activeTabId: string | null;
		showTabs: boolean;
		sidebarOpen: boolean;
		windowMaximized: boolean;
		notifications: AppNotification[];
		notificationsOpen: boolean;
		onToggleNotifications: () => void;
		onClearNotifications: () => void;
		onCloseNotifications: () => void;
		onTabClick: (tab: AppTab) => void;
		onTabClose: (tabId: string) => void;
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
		sidebarOpen,
		windowMaximized,
		notifications,
		notificationsOpen,
		onToggleNotifications,
		onClearNotifications,
		onCloseNotifications,
		onTabClick,
		onTabClose,
		onNewTab,
		onToggleSidebar,
		onCloseWindow,
		onMinimizeWindow,
		onToggleMaximize,
		onOpenPalette
	}: TitlebarProps = $props();

	let notificationRef: HTMLDivElement | null = $state(null);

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

	function tabIcon(tab: AppTab): "file-pdf" | "home" | "note" {
		return tab.kind === "document" ? "file-pdf" : tab.kind === "note" ? "note" : "home";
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
			<Icon name="book" size={19} />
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
				data-tab-containers="individual"
				data-tab-borders="focused"
			>
				{#each tabs as tab}
					<div class="tab-item {tab.kind === 'home' ? 'tab-home-item' : ''} {tab.id === activeTabId ? 'is-active' : ''}">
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
				<button class="tab-add-button" aria-label="New tab" onclick={onNewTab}>
					<Icon name="plus" size={15} />
				</button>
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
								<button type="button" onclick={onCloseNotifications} aria-label="Close notifications">
									<Icon name="close" size={15} />
								</button>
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

