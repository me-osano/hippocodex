<script lang="ts">
	import Tooltip from "./Tooltip.svelte";
	import type { HTMLButtonAttributes } from "svelte/elements";

	interface TooltipButtonProps extends HTMLButtonAttributes {
		label: string;
		shortcut?: string;
		tooltipAlign?: "start" | "center" | "end";
		/** Suppress the hover tooltip (aria-label is kept). */
		hideTooltip?: boolean;
	}

	let { label, shortcut, tooltipAlign, hideTooltip = false, children, ...rest }: TooltipButtonProps = $props();
</script>

<Tooltip label={hideTooltip ? "" : label} {shortcut} align={tooltipAlign}>
	<button type="button" {...rest}>
		{@render children?.()}
	</button>
</Tooltip>