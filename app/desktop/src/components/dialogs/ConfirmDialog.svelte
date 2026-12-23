<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";

	interface ConfirmDialogProps {
		open: boolean;
		eyebrow: string;
		title: string;
		body: string;
		confirmLabel: string;
		cancelLabel?: string;
		/** Danger styling for the confirm action; initial focus always
		 *  goes to Cancel so a stray Enter cannot confirm destruction. */
		danger?: boolean;
		busy?: boolean;
		onConfirm: () => void;
		onCancel: () => void;
	}

	let {
		open,
		eyebrow,
		title,
		body,
		confirmLabel,
		cancelLabel = "Cancel",
		danger = false,
		busy = false,
		onConfirm,
		onCancel,
	}: ConfirmDialogProps = $props();

	const uid = `confirm-${Math.random().toString(36).slice(2)}`;
	const titleId = `${uid}-title`;
	const bodyId = `${uid}-body`;
	let dialogRef: HTMLDivElement | null = $state(null);
	let confirmRef: HTMLButtonElement | null = $state(null);
	let cancelRef: HTMLButtonElement | null = $state(null);

	$effect(() => {
		if (!open) return;
		cancelRef?.focus();
	});

	function handleWindowKeys(event: KeyboardEvent) {
		if (!open) return;
		if (event.key === "Escape") {
			event.preventDefault();
			if (!busy) onCancel();
			return;
		}
		// Arrow keys cycle through the action buttons (Cancel /
		// Confirm), wrapping around; the Tab trap below still applies.
		if (["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"].includes(event.key)) {
			const buttons = [cancelRef, confirmRef].filter(
				(b): b is HTMLButtonElement => !!b && !b.disabled,
			);
			if (buttons.length === 0) return;
			event.preventDefault();
			const dir = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
			const idx = buttons.indexOf(document.activeElement as HTMLButtonElement);
			const next =
				idx === -1
					? dir > 0
						? 0
						: buttons.length - 1
					: (idx + dir + buttons.length) % buttons.length;
			buttons[next].focus();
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
		class="confirm-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget && !busy) onCancel();
		}}
	>
		<div
			bind:this={dialogRef}
			class="confirm-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby={titleId}
			aria-describedby={bodyId}
			aria-busy={busy}
		>
			<div class="confirm-header">
				<div>
					<span class="library-eyebrow">{eyebrow}</span>
					<h2 id={titleId}>{title}</h2>
				</div>
				<Tooltip label="Close">
					<button
					type="button"
					class="confirm-close"
					aria-label="Cancel"
					disabled={busy}
					onclick={onCancel}
				>
					<Icon name="close" size={15} />
				</button>
				</Tooltip>
			</div>
			<p id={bodyId} class="confirm-copy">{body}</p>
			<div class="confirm-actions">
				<button
					bind:this={cancelRef}
					type="button"
					class="btn-secondary"
					disabled={busy}
					onclick={onCancel}
				>
					{cancelLabel}
				</button>
				<button
					bind:this={confirmRef}
					type="button"
					class={danger ? "btn-danger" : "btn-primary"}
					disabled={busy}
					onclick={onConfirm}
				>
					{busy ? "Working…" : confirmLabel}
				</button>
			</div>
		</div>
	</div>
{/if}

<style>
	.confirm-overlay {
		position: fixed;
		inset: 0;
		z-index: 1200;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
	}

	.confirm-dialog {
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

	.confirm-header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 12px;
	}

	.confirm-header h2 {
		margin: 7px 0 0;
		font-family: var(--font-serif);
		font-size: 20px;
		font-weight: 600;
		letter-spacing: -0.02em;
		line-height: 1.3;
		overflow-wrap: anywhere;
	}

	.confirm-close {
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

	.confirm-close:hover:not(:disabled) {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.confirm-copy {
		margin: 0 0 18px;
		color: var(--ink-soft);
		font-size: 13px;
		line-height: 1.55;
	}

	.confirm-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
	}

	/* Focus is placed programmatically on open (Cancel) and moved by
	   arrow keys — :focus-visible alone would not ring after a mouse
	   click opened the dialog, leaving the focused button invisible. */
	.confirm-actions button:focus,
	.confirm-close:focus {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
</style>
