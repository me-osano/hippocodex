<script lang="ts">
	import Icon from "./Icons.svelte";

	interface PasswordInputProps {
		value?: string;
		id?: string;
		placeholder?: string;
		ariaLabel?: string;
		autocomplete?: string;
		disabled?: boolean;
		required?: boolean;
		minlength?: number;
		class?: string;
		/** Forwarded to the inner <input> (e.g. for programmatic focus). */
		inputEl?: HTMLInputElement | null;
	}

	let {
		value = $bindable(""),
		id = undefined,
		placeholder = undefined,
		ariaLabel = undefined,
		autocomplete = undefined,
		disabled = false,
		required = false,
		minlength = undefined,
		class: className = "",
		inputEl = $bindable(null),
	}: PasswordInputProps = $props();

	let show = $state(false);
</script>

<div class="password-field-wrap">
	<input
		bind:this={inputEl}
		{id}
		type={show ? "text" : "password"}
		bind:value
		{placeholder}
		aria-label={ariaLabel}
		autocomplete={autocomplete as HTMLInputElement["autocomplete"]}
		{disabled}
		{required}
		{minlength}
		class={className}
	/>
	<button
		type="button"
		class="password-toggle"
		aria-label={show ? "Hide passphrase" : "Show passphrase"}
		aria-pressed={show}
		{disabled}
		onclick={() => (show = !show)}
	>
		<Icon name={show ? "eye-off" : "eye"} size={15} />
	</button>
</div>

<style>
	.password-field-wrap {
		position: relative;
		display: block;
	}

	.password-field-wrap :global(input) {
		width: 100%;
		box-sizing: border-box;
		padding-right: 2.4rem;
	}

	.password-toggle {
		position: absolute;
		top: 50%;
		right: 4px;
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		padding: 0;
		transform: translateY(-50%);
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--ink-faint);
		cursor: pointer;
	}

	.password-toggle:hover:not(:disabled) {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.password-toggle:disabled {
		opacity: 0.4;
		cursor: default;
	}
</style>
