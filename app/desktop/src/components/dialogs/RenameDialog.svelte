<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";

	interface RenameDialogProps {
		open: boolean;
		eyebrow: string;
		title: string;
		/** Field label + accessible name for the name input. */
		label: string;
		initialValue: string;
		/** Muted explanation shown above the field. */
		description?: string;
		confirmLabel?: string;
		busy?: boolean;
		onConfirm: (value: string) => void;
		onCancel: () => void;
	}

	let {
		open,
		eyebrow,
		title,
		label,
		initialValue,
		description,
		confirmLabel = "Rename",
		busy = false,
		onConfirm,
		onCancel,
	}: RenameDialogProps = $props();

	const uid = `rename-${Math.random().toString(36).slice(2)}`;
	const titleId = `${uid}-title`;
	const inputId = `${uid}-input`;
	let dialogRef: HTMLDivElement | null = $state(null);
	let inputRef: HTMLInputElement | null = $state(null);
	// svelte-ignore state_referenced_locally -- reseeded from initialValue on every open (see $effect)
	let draft = $state(initialValue);

	// Seed the field from the current name each time the dialog opens
	// and put the selection over the existing text for fast rename.
	$effect(() => {
		if (!open) return;
		draft = initialValue;
		requestAnimationFrame(() => {
			inputRef?.focus();
			inputRef?.select();
		});
	});

	const trimmed = $derived(draft.trim());
	const valid = $derived(
		trimmed.length > 0 && trimmed.length <= 120 && trimmed !== initialValue.trim(),
	);

	function submit() {
		if (!valid || busy) return;
		onConfirm(trimmed);
	}

	function handleWindowKeys(event: KeyboardEvent) {
		if (!open) return;
		if (event.key === "Escape") {
			event.preventDefault();
			if (!busy) onCancel();
			return;
		}
		if (event.key !== "Tab" || !dialogRef) return;
		const focusable = [...dialogRef.querySelectorAll<HTMLElement>(
			'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
		)].filter((el) => el.getClientRects().length > 0);
		if (focusable.length === 0) return;
		const first = focusable[0];
		const last = focusable[focusable.length - 1];
		if (event.shiftKey && document.activeElement === first) {
			event.preventDefault();
			last.focus();
		} else if (!event.shiftKey && document.activeElement === last) {
			event.preventDefault();
			first.focus();
		}
	}
</script>

<svelte:window onkeydown={handleWindowKeys} />

{#if open}
	<div
		class="rename-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget && !busy) onCancel();
		}}
	>
		<div
			bind:this={dialogRef}
			class="rename-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby={titleId}
			aria-busy={busy}
		>
			<div class="rename-header">
				<div>
					<span class="rename-eyebrow">{eyebrow}</span>
					<h2 id={titleId}>{title}</h2>
				</div>
				<Tooltip label="Close">
					<button
						type="button"
						class="rename-close"
						aria-label="Cancel"
						disabled={busy}
						onclick={onCancel}
					>
						<Icon name="close" size={15} />
					</button>
				</Tooltip>
			</div>
			{#if description}
				<p class="rename-copy">{description}</p>
			{/if}
			<form
				class="rename-form"
				onsubmit={(event) => {
					event.preventDefault();
					submit();
				}}
			>
				<label class="rename-field-label" for={inputId}>{label}</label>
				<input
					id={inputId}
					bind:this={inputRef}
					bind:value={draft}
					type="text"
					maxlength={120}
					autocomplete="off"
					disabled={busy}
				/>
				<div class="rename-actions">
					<button
						type="button"
						class="btn-secondary"
						disabled={busy}
						onclick={onCancel}
					>
						Cancel
					</button>
					<button type="submit" class="btn-primary" disabled={busy || !valid}>
						{busy ? "Working…" : confirmLabel}
					</button>
				</div>
			</form>
		</div>
	</div>
{/if}

<style>
	.rename-overlay {
		position: fixed;
		inset: 0;
		z-index: 1200;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
	}

	.rename-dialog {
		width: min(460px, 100%);
		max-height: calc(100dvh - 48px);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 20px 22px 16px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--bg-elevated);
		box-shadow: var(--shadow-float);
	}

	.rename-header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 12px;
	}

	.rename-eyebrow {
		color: var(--ink-faint);
		font-size: 10px;
		font-weight: 650;
		letter-spacing: 0.09em;
		text-transform: uppercase;
	}

	.rename-header h2 {
		margin: 7px 0 0;
		font-family: var(--font-serif);
		font-size: 20px;
		font-weight: 600;
		letter-spacing: -0.02em;
		line-height: 1.3;
		overflow-wrap: anywhere;
	}

	.rename-close {
		display: grid;
		flex: 0 0 auto;
		place-items: center;
		width: 28px;
		height: 28px;
		padding: 0;
		border: 0;
		border-radius: 7px;
		background: transparent;
		color: var(--ink-faint);
		cursor: pointer;
	}

	.rename-close:hover:not(:disabled) {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.rename-copy {
		margin: 0 0 14px;
		color: var(--ink-soft);
		font-size: 13px;
		line-height: 1.55;
	}

	.rename-field-label {
		display: block;
		margin-bottom: 7px;
		color: var(--ink-soft);
		font-size: 12px;
		font-weight: 600;
	}

	.rename-form input {
		width: 100%;
		box-sizing: border-box;
		height: 36px;
		padding: 0 11px;
		border: 1px solid var(--line-strong);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13.5px;
		outline: none;
	}

	.rename-form input:focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent);
	}

	.rename-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 16px;
	}
</style>
