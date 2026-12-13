<script lang="ts">
	import Icon from "./Icons.svelte";
	import TooltipButton from "./TooltipButton.svelte";

	interface FocusModeButtonProps {
		active: boolean;
		onToggle: () => void;
		class?: string;
	}

	let { active, onToggle, class: className = "tool-button" }: FocusModeButtonProps = $props();

	const label = $derived(active ? "Exit focus mode" : "Enter focus mode");
</script>

<TooltipButton
	class={className}
	onclick={onToggle}
	aria-label={label}
	aria-pressed={active}
	label={label}
	shortcut="Ctrl+Shift+F"
>
	<Icon name={active ? "unfit" : "fit"} size={16} />
</TooltipButton>
