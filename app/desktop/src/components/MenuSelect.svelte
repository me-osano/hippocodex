<script lang="ts">
	import { onMount, onDestroy, type Snippet } from "svelte";
	import Icon from "./Icons.svelte";
	import Tooltip from "./Tooltip.svelte";

	export interface MenuSelectOption<T extends string> {
		value: T;
		label: string;
		description?: string;
		swatch?: string;
	}

	interface MenuSelectProps<T extends string> {
		value: T;
		options: readonly MenuSelectOption<T>[];
		onChange: (value: T) => void;
		label: string;
		class?: string;
		buttonClass?: string;
		disabled?: boolean;
		align?: "left" | "right";
		hideChevron?: boolean;
		hideValueSwatch?: boolean;
		renderValue?: Snippet<[MenuSelectOption<T>]>;
		split?: boolean;
		onMainClick?: () => void;
		dropdownLabel?: string;
		/** Suppress the hover tooltip (aria-labels are kept). */
		hideTooltip?: boolean;
		/** Face text when no option matches the value (not a list entry). */
		placeholder?: string;
	}

	let {
		value,
		options,
		onChange,
		label,
		class: className = "",
		buttonClass = "",
		disabled = false,
		align = "left",
		hideChevron = false,
		hideValueSwatch = false,
		renderValue,
		split = false,
		onMainClick,
		dropdownLabel,
		hideTooltip = false,
		placeholder
	}: MenuSelectProps<string> = $props();

	let open = $state(false);
	let activeIndex = $state(0);
	let wrapRef: HTMLDivElement | null = $state(null);
	let buttonRef: HTMLButtonElement | null = $state(null);
	let optionRefs: (HTMLButtonElement | null)[] = $state([]);
	let menuId = `menu-${Math.random().toString(36).slice(2)}`;

	const current = $derived(options.find((o) => o.value === value) ?? options[0]);
	const hasValue = $derived(options.some((o) => o.value === value));

	function openMenu(index?: number) {
		activeIndex = index ?? Math.max(0, options.findIndex((o) => o.value === value));
		open = true;
	}

	/** Trigger clicks toggle: a second click closes the menu. */
	function toggleMenu() {
		if (open) open = false;
		else openMenu();
	}

	function choose(option: MenuSelectOption<string>) {
		onChange(option.value);
		open = false;
		buttonRef?.focus();
	}

	function onTriggerKeyDown(event: KeyboardEvent) {
		if (event.key === "ArrowDown" || event.key === "ArrowUp") {
			event.preventDefault();
			openMenu(event.key === "ArrowUp" ? options.length - 1 : undefined);
		} else if (event.key === "Enter" || event.key === " ") {
			event.preventDefault();
			toggleMenu();
		}
	}

	function onMenuKeyDown(event: KeyboardEvent) {
		if (event.key === "ArrowDown") {
			event.preventDefault();
			activeIndex = (activeIndex + 1) % options.length;
		} else if (event.key === "ArrowUp") {
			event.preventDefault();
			activeIndex = (activeIndex - 1 + options.length) % options.length;
		} else if (event.key === "Home") {
			event.preventDefault();
			activeIndex = 0;
		} else if (event.key === "End") {
			event.preventDefault();
			activeIndex = options.length - 1;
		} else if (event.key === "Enter" || event.key === " ") {
			event.preventDefault();
			choose(options[activeIndex]);
		} else if (event.key === "Escape") {
			event.preventDefault();
			open = false;
			buttonRef?.focus();
		}
	}

	function handleOutsideClick(event: MouseEvent) {
		if (wrapRef && !wrapRef.contains(event.target as Node)) {
			open = false;
		}
	}

	$effect(() => {
		if (!open) return;
		const onPointerDown = (event: PointerEvent) => {
			if (!wrapRef?.contains(event.target as Node)) open = false;
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				open = false;
				buttonRef?.focus();
			}
		};
		document.addEventListener("pointerdown", onPointerDown);
		document.addEventListener("keydown", onKeyDown);
		return () => {
			document.removeEventListener("pointerdown", onPointerDown);
			document.removeEventListener("keydown", onKeyDown);
		};
	});

	$effect(() => {
		if (open) optionRefs[activeIndex]?.focus();
	});
</script>

{#snippet renderMenu()}
	{#if open}
		<div
			id={menuId}
			class={`menu-select-menu ${align === "right" ? "is-right" : ""}`}
			role="menu"
			aria-label={label}
			onkeydown={onMenuKeyDown}
			tabindex="-1"
		>
			{#each options as option, index (option.value)}
				<button
					bind:this={optionRefs[index]}
					type="button"
					role="menuitemradio"
					aria-checked={option.value === value}
					class={`menu-select-option ${option.value === value ? "is-selected" : ""}`}
					tabindex={index === activeIndex ? 0 : -1}
					onclick={() => choose(option)}
					onmouseenter={() => (activeIndex = index)}
				>
					<span class="menu-select-check" aria-hidden="true">
						{#if option.value === value}
							<Icon name="check" size={12} />
						{/if}
					</span>
					{#if option.swatch}
						<span
							class="menu-select-swatch"
							style="background: {option.swatch}"
							aria-hidden="true"
						></span>
					{/if}
					<span class="menu-select-option-copy">
						<span>{option.label}</span>
						{#if option.description}
							<small>{option.description}</small>
						{/if}
					</span>
				</button>
			{/each}
		</div>
	{/if}
{/snippet}

{#snippet getMainContent()}
	{#if placeholder && !hasValue}
		<span class="menu-select-placeholder">{placeholder}</span>
	{:else if renderValue && current}
		{@render renderValue(current)}
	{:else if current.swatch && !hideValueSwatch}
		<span class="menu-select-swatch" style="background: {current.swatch}" aria-hidden="true"></span>
	{:else}
		<span class="menu-select-value">{current?.label ?? ""}</span>
	{/if}
{/snippet}

{#if split}
	<div class={`menu-select menu-select-split ${className}`} bind:this={wrapRef}>
		<Tooltip label={hideTooltip ? "" : label}>
			<button
				type="button"
				class={`menu-select-main ${buttonClass}`}
				aria-label={label}
				disabled={disabled}
				onclick={onMainClick}
			>
				{@render getMainContent()}
			</button>
		</Tooltip>
		<Tooltip label={hideTooltip || open ? "" : (dropdownLabel ?? `${label} options`)}>
			<button
				bind:this={buttonRef}
				type="button"
				class={`menu-select-dropdown ${buttonClass} ${open ? "is-open" : ""}`}
				aria-label={dropdownLabel ?? `${label} options`}
				disabled={disabled}
				onclick={toggleMenu}
				onkeydown={onTriggerKeyDown}
				aria-haspopup="menu"
				aria-expanded={open}
				aria-controls={menuId}
			>
				<Icon name="chevron-down" size={14} />
			</button>
			{@render renderMenu()}
		</Tooltip>
	</div>
{:else}
	<div class={`menu-select ${className}`} bind:this={wrapRef}>
		<Tooltip label={hideTooltip || open ? "" : label}>
			<button
				bind:this={buttonRef}
				type="button"
				class={`menu-select-main ${buttonClass} ${open ? "is-open" : ""}`}
				aria-label={label}
				disabled={disabled}
				onclick={toggleMenu}
				onkeydown={onTriggerKeyDown}
				aria-haspopup="menu"
				aria-expanded={open}
				aria-controls={menuId}
			>
				{@render getMainContent()}
				{#if !hideChevron}
					<Icon name="chevron-down" size={14} />
				{/if}
			</button>
			{@render renderMenu()}
		</Tooltip>
	</div>
{/if}

<style>
	.menu-select {
		display: inline-flex;
		position: relative;
	}

	.menu-select-split {
		display: inline-flex;
		gap: 0;
	}

	.menu-select-placeholder {
		color: var(--ink-faint);
		font-weight: 500;
	}

	.menu-select-main {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		padding: 6px 12px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		transition: background 0.15s, border-color 0.15s, color 0.15s;
		white-space: nowrap;
	}

	.menu-select-main:hover:not(:disabled),
	.menu-select-main.is-open {
		background: color-mix(in srgb, var(--ink) 6%, transparent);
	}

	.menu-select-main:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	.menu-select-main:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}

	.menu-select-split .menu-select-main {
		border-top-right-radius: 0;
		border-bottom-right-radius: 0;
		border-right: none;
	}

	.menu-select-dropdown {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 36px;
		padding: 0;
		border: 1px solid var(--line);
		border-left: none;
		border-radius: 0 8px 8px 0;
		background: var(--surface);
		color: var(--ink);
		cursor: pointer;
		transition: background 0.15s, border-color 0.15s;
	}

	.menu-select-dropdown:hover:not(:disabled),
	.menu-select-dropdown.is-open {
		background: color-mix(in srgb, var(--ink) 6%, transparent);
	}

	.menu-select-dropdown:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	.menu-select-dropdown:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}

	.menu-select-menu {
		position: absolute;
		top: calc(100% + 5px);
		left: 0;
		z-index: 200;
		min-width: 172px;
		max-width: 280px;
		max-height: min(320px, 60vh);
		padding: 5px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--bg-elevated);
		box-shadow: var(--shadow-float);
		overflow-y: auto;
	}

	.menu-select-menu.is-right {
		right: 0;
		left: auto;
	}

	.menu-select-option {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		padding: 8px 12px;
		border: none;
		background: transparent;
		color: var(--ink);
		font-size: 13px;
		text-align: left;
		cursor: pointer;
		border-radius: 6px;
		transition: background 0.1s;
	}

	.menu-select-option:hover,
	.menu-select-option:focus {
		background: var(--accent-soft);
		outline: none;
	}

	.menu-select-option.is-selected {
		background: var(--accent-soft);
		color: var(--accent-strong);
	}

	.menu-select-check {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 16px;
		height: 16px;
		flex-shrink: 0;
		color: currentColor;
	}

	.menu-select-swatch {
		width: 16px;
		height: 16px;
		border-radius: 3px;
		flex-shrink: 0;
		border: 1px solid var(--line);
	}

	.menu-select-option-copy {
		display: flex;
		flex-direction: column;
		gap: 2px;
		flex: 1;
		min-width: 0;
	}

	.menu-select-option-copy small {
		font-size: 11px;
		color: var(--ink-faint);
		line-height: 1.3;
	}

	.menu-select-value {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>