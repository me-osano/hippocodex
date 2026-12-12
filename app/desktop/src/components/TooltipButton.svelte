<script lang="ts">
	import Tooltip from "./Tooltip.svelte";
	import type { HTMLButtonAttributes } from "svelte/elements";

	interface TooltipButtonProps extends HTMLButtonAttributes {
		label: string;
		shortcut?: string;
	}

	let { label, shortcut, children, ...rest }: TooltipButtonProps = $props();
</script>

<Tooltip {label} {shortcut}>
	<button type="button" {...rest}>
		{@render children?.()}
	</button>
</Tooltip>