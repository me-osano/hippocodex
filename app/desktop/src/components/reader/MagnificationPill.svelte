<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";

	interface MagnificationPillProps {
		/** Current magnification in percent (e.g. 143 for 143%). */
		percent: number;
		/** Active menu key: "fit-page" | "fit-width" | "automatic" | a
		 *  preset percent as a string ("50", "100", …) | "" when a custom
		 *  (non-preset) magnification is active. */
		current: string;
		onZoomIn: () => void;
		onZoomOut: () => void;
		onSelect: (key: string) => void;
		disabled?: boolean;
	}

	let {
		percent,
		current,
		onZoomIn,
		onZoomOut,
		onSelect,
		disabled = false,
	}: MagnificationPillProps = $props();

	const FIT_ITEMS = [
		{ key: "fit-page", label: "Fit Page" },
		{ key: "fit-width", label: "Fit Width" },
		{ key: "automatic", label: "Automatic" },
	];
	const PRESETS = [50, 75, 100, 125, 150, 175, 200];

	let open = $state(false);
	let rootEl = $state<HTMLDivElement | null>(null);

	$effect(() => {
		if (!open) return;
		const onPointerDown = (event: PointerEvent) => {
			if (rootEl && !rootEl.contains(event.target as Node)) open = false;
		};
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") open = false;
		};
		window.addEventListener("pointerdown", onPointerDown, true);
		window.addEventListener("keydown", onKeyDown);
		return () => {
			window.removeEventListener("pointerdown", onPointerDown, true);
			window.removeEventListener("keydown", onKeyDown);
		};
	});

	function pick(key: string) {
		open = false;
		onSelect(key);
	}
</script>

<div class="mag-pill {open ? "is-open" : ""}" bind:this={rootEl}>
	<div class="mag-pill-main">
	<Tooltip label="Zoom out">
		<button
			type="button"
			class="mag-pill-btn mag-pill-side mag-pill-side-left"
			onclick={onZoomOut}
			{disabled}
			aria-label="Zoom out"
		>
			<Icon name="minus" size={14} />
		</button>
	</Tooltip>
	<span class="mag-pill-sep" aria-hidden="true"></span>
	<Tooltip label="Magnification">
		<button
			type="button"
			class="mag-pill-btn mag-pill-center"
			onclick={() => (open = !open)}
			{disabled}
			aria-haspopup="menu"
			aria-expanded={open}
			aria-label={`Magnification ${percent} percent. Choose a zoom preset or fit mode.`}
		>
			{percent}%
		</button>
	</Tooltip>
	<span class="mag-pill-sep" aria-hidden="true"></span>
	<Tooltip label="Zoom in">
		<button
			type="button"
			class="mag-pill-btn mag-pill-side mag-pill-side-right"
			onclick={onZoomIn}
			{disabled}
			aria-label="Zoom in"
		>
			<Icon name="plus" size={14} />
		</button>
	</Tooltip>
	</div>

	{#if open}
		<div class="mag-menu" role="menu" aria-label="Magnification">
			{#each FIT_ITEMS as item}
				<button
					type="button"
					role="menuitemradio"
					aria-checked={current === item.key}
					class="mag-menu-item {current === item.key ? "is-current" : ""}"
					onclick={() => pick(item.key)}
				>
					<span class="mag-menu-check">
						{#if current === item.key}<Icon name="check" size={13} />{/if}
					</span>
					{item.label}
				</button>
			{/each}
			<div class="mag-menu-sep" aria-hidden="true"></div>
			{#each PRESETS as preset}
				<button
					type="button"
					role="menuitemradio"
					aria-checked={current === String(preset)}
					class="mag-menu-item {current === String(preset) ? "is-current" : ""}"
					onclick={() => pick(String(preset))}
				>
					<span class="mag-menu-check">
						{#if current === String(preset)}<Icon name="check" size={13} />{/if}
					</span>
					{preset}%
				</button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.mag-pill {
		position: relative;
		display: inline-flex;
		align-items: stretch;
		height: 29px;
		border: 1px solid var(--line-strong, #555);
		border-radius: 999px;
		background: var(--surface);
		color: var(--ink-soft);
		flex: none;
		transition:
			border-color 0.12s ease,
			background-color 0.12s ease,
			box-shadow 0.12s ease;
	}
	.mag-pill:hover {
		border-color: color-mix(in srgb, var(--accent) 45%, var(--line-strong, #555));
		background: var(--surface-elevated, var(--surface));
	}
	.mag-pill:focus-within {
		border-color: var(--accent);
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 16%, transparent);
	}
	.mag-pill.is-open {
		border-color: var(--accent);
	}
	.mag-pill:hover .mag-pill-sep {
		background: color-mix(in srgb, var(--ink) 28%, transparent);
	}
	.mag-pill-btn {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 3px;
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		cursor: pointer;
		/* Fill the pill's full height (the Tooltip wrapper centers
		   its child by default, which left hover fills as half-height
		   rectangles); the clipped main row shapes them to the
		   pill's corner radius. */
		align-self: stretch;
		height: 100%;
	}
	.mag-pill-btn {
		transition:
			background-color 0.12s ease,
			color 0.12s ease;
	}
	/* Hover feedback is the parent container's outline/border
	   (.mag-pill:hover) — segments only darken their glyph, no
	   filled hover rectangles inside the pill. */
	.mag-pill-main {
		border-radius: inherit;
		overflow: hidden;
		display: inline-flex;
		align-items: stretch;
		height: 100%;
	}
	.mag-pill-btn:hover:not(:disabled) {
		background: color-mix(in srgb, var(--accent) 14%, transparent);
		color: var(--ink);
	}
	.mag-pill-btn:active:not(:disabled) {
		background: color-mix(in srgb, var(--accent) 24%, transparent);
	}
	.mag-pill-center:hover:not(:disabled) {
		background: color-mix(in srgb, var(--accent) 18%, transparent);
	}
	.mag-pill.is-open .mag-pill-center {
		background: color-mix(in srgb, var(--accent) 18%, transparent);
		color: var(--ink);
	}
	/* Focus ring comes from the container's :focus-within rule
	   (whole-pill outline), not an inner segment rectangle. */
	.mag-pill-btn:focus-visible {
		outline: none;
	}
	.mag-pill-btn:disabled {
		opacity: 0.4;
		cursor: default;
	}
	.mag-pill-side {
		width: 27px;
	}
	.mag-pill-side-left {
		border-radius: 999px 0 0 999px;
	}
	.mag-pill-side-right {
		border-radius: 0 999px 999px 0;
	}
	.mag-pill-center {
		min-width: 54px;
		padding: 0 8px;
		font-size: 11.5px;
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.mag-pill-sep {
		width: 1px;
		margin: 5px 0;
		background: var(--line, #555);
		flex: none;
	}
	.mag-menu {
		position: absolute;
		right: 0;
		top: calc(100% + 6px);
		min-width: 178px;
		padding: 5px;
		border: 1px solid var(--line, #555);
		border-radius: 10px;
		background: var(--surface-elevated, var(--surface));
		box-shadow: 0 12px 36px rgb(0 0 0 / 0.38);
		z-index: 120;
	}
	.mag-menu-item {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		padding: 6px 9px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--ink);
		font: inherit;
		font-size: 12.5px;
		text-align: left;
		cursor: pointer;
	}
	.mag-menu-item {
		transition: background-color 0.1s ease;
	}
	.mag-menu-item:hover {
		background: var(--accent-soft, #333);
	}
	.mag-menu-item:active {
		background: color-mix(in srgb, var(--accent) 20%, transparent);
	}
	.mag-menu-item.is-current {
		font-weight: 600;
	}
	.mag-menu-item.is-current .mag-menu-check {
		color: var(--accent);
	}
	.mag-menu-check {
		width: 16px;
		flex: none;
		display: inline-flex;
		align-items: center;
		justify-content: center;
	}
	.mag-menu-sep {
		height: 1px;
		background: var(--line, #555);
		margin: 5px 8px;
	}
</style>
