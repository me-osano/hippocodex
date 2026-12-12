<script lang="ts">
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";
	import type { DocumentInfo } from "../lib/api";
	import { THEME_OPTIONS, type ThemeId } from "../lib/theme";

	type TabKind = "home" | "document";

	interface AppTab {
		id: string;
		kind: TabKind;
		label: string;
		document?: DocumentInfo;
	}

	interface TitlebarProps {
		tabs: AppTab[];
		activeTabId: string | null;
		showTabs: boolean;
		sidebarOpen: boolean;
		windowMaximized: boolean;
		theme: ThemeId;
		onTabClick: (tab: AppTab) => void;
		onTabClose: (tabId: string) => void;
		onNewTab: () => void;
		onToggleSidebar: () => void;
		onThemeCycle: () => void;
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
		theme,
		onTabClick,
		onTabClose,
		onNewTab,
		onToggleSidebar,
		onThemeCycle,
		onCloseWindow,
		onMinimizeWindow,
		onToggleMaximize,
		onOpenPalette
	}: TitlebarProps = $props();

	const themeLabel = $derived(
		THEME_OPTIONS.find((option) => option.id === theme)?.label ?? "Theme"
	);

	function tabIcon(tab: AppTab): "file-pdf" | "home" {
		return tab.kind === "document" ? "file-pdf" : "home";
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

			<TooltipButton
				class="topbar-theme-toggle"
				onclick={onThemeCycle}
				aria-label={`Theme: ${themeLabel}. Switch theme`}
				label={`Theme · ${themeLabel}`}
			>
				<Icon name="eye" size={16} />
			</TooltipButton>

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

<style>
	:global(.topbar-theme-toggle) {
		display: grid;
		place-items: center;
		width: 30px;
		height: 30px;
		padding: 0;
		border: 0;
		border-radius: 7px;
		background: transparent;
		color: var(--ink-faint);
	}

	:global(.topbar-theme-toggle:hover) {
		background: color-mix(in srgb, var(--ink) 7%, transparent);
		color: var(--ink);
	}
</style>
