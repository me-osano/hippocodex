<script lang="ts">
	import { onMount, onDestroy } from "svelte";

	interface TooltipProps {
		label: string;
		shortcut?: string;
		/** Horizontal anchoring: "start"/"end" pin the tooltip's edge to
		 *  the trigger's edge (for triggers flush against a pane/window
		 *  edge, where centering would push it off-screen or detach
		 *  the arrow); defaults to centered. */
		align?: "start" | "center" | "end";
		children: import("svelte").Snippet;
	}

	let { label, shortcut, align = "center", children }: TooltipProps = $props();

	let triggerRef: HTMLSpanElement | null = $state(null);
	let tooltipRef: HTMLSpanElement | null = $state(null);
	let anchor: { left: number; top: number; right: number; bottom: number; centerX: number } | null = $state(null);
	let size = $state({ width: 0, height: 0 });
	let id = `tooltip-${Math.random().toString(36).slice(2)}`;

	const GAP = 8;
	const EDGE = 8;
	const ARROW_INSET = 12;

	function clamp(value: number, min: number, max: number): number {
		return Math.min(Math.max(value, min), Math.max(min, max));
	}

	function hide() {
		anchor = null;
	}

	function show(event: Event) {
		const target = (event.target as HTMLElement | null)?.closest<HTMLElement>(
			"button, a[href], input, textarea, select, [tabindex]"
		);
		const source =
			target && triggerRef?.contains(target)
				? target
				: triggerRef?.querySelector<HTMLElement>("button, a[href], input, textarea, select, [tabindex]") ?? triggerRef;
		const rect = source?.getBoundingClientRect();
		if (!rect) return;
		anchor = {
			left: rect.left,
			top: rect.top,
			right: rect.right,
			bottom: rect.bottom,
			centerX: rect.left + rect.width / 2
		};
	}

	function handleScroll() {
		hide();
	}

	function handleResize() {
		hide();
	}

	$effect(() => {
		if (!anchor) return;
		const rect = tooltipRef?.getBoundingClientRect();
		if (!rect) return;
		const width = Math.round(rect.width);
		const height = Math.round(rect.height);
		if (width && height && (width !== size.width || height !== size.height)) {
			size = { width, height };
		}
	});

	$effect(() => {
		if (!anchor) return;
		window.addEventListener("scroll", handleScroll, true);
		window.addEventListener("resize", handleResize);
		return () => {
			window.removeEventListener("scroll", handleScroll, true);
			window.removeEventListener("resize", handleResize);
		};
	});

	const tooltipContent = $derived.by(() => {
		if (!anchor) return null;

		const estimatedWidth = Math.min(280, Math.max(88, label.length * 6 + (shortcut?.length ?? 0) * 7 + 24));
		const width = size.width || estimatedWidth;
		const height = size.height || 28;
		const desiredLeft =
			align === "start"
				? anchor.left
				: align === "end"
					? anchor.right - width
					: anchor.centerX - width / 2;
		const left = clamp(desiredLeft, EDGE, window.innerWidth - width - EDGE);
		const spaceBelow = window.innerHeight - anchor.bottom - GAP;
		const spaceAbove = anchor.top - GAP;
		const below = spaceBelow >= height || spaceBelow >= spaceAbove;
		const top = clamp(below ? anchor.bottom + GAP : anchor.top - GAP - height, EDGE, window.innerHeight - height - EDGE);
		const arrowX = clamp(anchor.centerX - left, ARROW_INSET, width - ARROW_INSET);

		return {
			style: `left: ${left}px; top: ${top}px; visibility: ${size.width ? "visible" : "hidden"}; --tooltip-arrow-x: ${arrowX}px`,
			below,
			arrowX
		};
	});
</script>

<span
	bind:this={triggerRef}
	class="tooltip-wrap"
	role="presentation"
	aria-describedby={anchor ? id : undefined}
	onmouseover={(event) => {
		event.stopPropagation();
		show(event);
	}}
	onmouseout={(event) => {
		event.stopPropagation();
		if (!triggerRef?.contains(event.relatedTarget as Node)) hide();
	}}
	onfocusin={(event) => {
		event.stopPropagation();
		show(event);
	}}
	onfocusout={(event) => {
		event.stopPropagation();
		if (!triggerRef?.contains(event.relatedTarget as Node)) hide();
	}}
>
	{@render children()}
	{#if anchor && tooltipContent && label}
		<span
			bind:this={tooltipRef}
			id={id}
			role="tooltip"
			class={`app-tooltip ${tooltipContent.below ? "is-bottom" : "is-top"}`}
			style={tooltipContent.style}
		>
			<span>{label}</span>
			{#if shortcut}
				<kbd>{shortcut}</kbd>
			{/if}
		</span>
	{/if}
</span>

<style>
	.tooltip-wrap {
		display: inline-flex;
		align-items: center;
		min-width: 0;
	}

	.app-tooltip {
		position: fixed;
		z-index: 500;
		display: inline-flex;
		align-items: center;
		gap: 7px;
		max-width: 280px;
		padding: 6px 9px;
		border: 1px solid var(--line-strong);
		border-radius: 7px;
		background: var(--bg-elevated);
		color: var(--ink);
		box-shadow: var(--shadow-float);
		font-size: 11px;
		font-weight: 500;
		line-height: 1.35;
		white-space: nowrap;
		pointer-events: none;
	}

	.app-tooltip.is-bottom {
		animation: tooltip-in-bottom 110ms ease-out;
	}

	.app-tooltip.is-top {
		animation: tooltip-in-top 110ms ease-out;
	}

	.app-tooltip::after {
		position: absolute;
		left: var(--tooltip-arrow-x, 50%);
		width: 7px;
		height: 7px;
		background: var(--bg-elevated);
		content: "";
		transform: translateX(-50%) rotate(45deg);
	}

	.app-tooltip.is-bottom::after {
		top: -4px;
		border-top: 1px solid var(--line-strong);
		border-left: 1px solid var(--line-strong);
	}

	.app-tooltip.is-top::after {
		bottom: -4px;
		border-right: 1px solid var(--line-strong);
		border-bottom: 1px solid var(--line-strong);
	}

	.app-tooltip kbd {
		padding: 1px 5px;
		border: 1px solid var(--line);
		border-radius: 4px;
		background: var(--surface);
		color: var(--ink-faint);
		font-family: inherit;
		font-size: 10px;
		font-weight: 600;
	}

	@keyframes tooltip-in-bottom {
		from {
			opacity: 0;
			transform: translateY(-4px);
		}
		to {
			opacity: 1;
			transform: translateY(0);
		}
	}

	@keyframes tooltip-in-top {
		from {
			opacity: 0;
			transform: translateY(4px);
		}
		to {
			opacity: 1;
			transform: translateY(0);
		}
	}
</style>