<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import PasswordInput from "../shared/PasswordInput.svelte";

	interface EncryptWorkspaceDialogProps {
		open: boolean;
		workspaceName: string;
		busy?: boolean;
		error?: string | null;
		onConfirm: (passphrase: string) => void;
		onCancel: () => void;
	}

	let {
		open,
		workspaceName,
		busy = false,
		error = null,
		onConfirm,
		onCancel,
	}: EncryptWorkspaceDialogProps = $props();

	const uid = `encrypt-${Math.random().toString(36).slice(2)}`;
	const titleId = `${uid}-title`;
	const bodyId = `${uid}-body`;
	let dialogRef: HTMLDivElement | null = $state(null);
	let firstFieldRef: HTMLInputElement | null = $state(null);
	let passphrase = $state("");
	let confirmation = $state("");

	// Start clean each time the dialog opens, focus the first field.
	$effect(() => {
		if (!open) return;
		passphrase = "";
		confirmation = "";
		const frame = requestAnimationFrame(() => firstFieldRef?.focus());
		return () => cancelAnimationFrame(frame);
	});

	const tooShort = $derived(passphrase.length > 0 && passphrase.length < 12);
	const mismatch = $derived(confirmation.length > 0 && confirmation !== passphrase);
	const canSubmit = $derived(!busy && passphrase.length >= 12 && confirmation === passphrase);

	function submit(event: SubmitEvent) {
		event.preventDefault();
		if (canSubmit) onConfirm(passphrase);
	}

	function handleWindowKeys(event: KeyboardEvent) {
		if (!open) return;
		if (event.key === "Escape") {
			event.preventDefault();
			if (!busy) onCancel();
			return;
		}
		if (event.key !== "Tab" || !dialogRef) return;
		const focusable = [
			...dialogRef.querySelectorAll<HTMLElement>(
				'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
			),
		].filter((el) => el.getClientRects().length > 0);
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
		class="encrypt-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget && !busy) onCancel();
		}}
	>
		<div
			bind:this={dialogRef}
			class="encrypt-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby={titleId}
			aria-describedby={bodyId}
			aria-busy={busy}
		>
			<div class="encrypt-header">
				<div>
					<span class="encrypt-eyebrow">
						<Icon name="lock" size={12} /> Encrypted vault
					</span>
					<h2 id={titleId}>Encrypt “{workspaceName}”</h2>
				</div>
				<Tooltip label="Close">
					<button
					type="button"
					class="encrypt-close"
					aria-label="Cancel"
					disabled={busy}
					onclick={onCancel}
				>
					<Icon name="close" size={15} />
				</button>
				</Tooltip>
			</div>

			<p id={bodyId} class="encrypt-copy">
				This protects the workspace database, documents, and note attachments with a
				passphrase (SQLCipher + encrypted blobs). Encryption happens in place and can take
				a moment on large libraries — don’t close the app until it finishes.
			</p>
			<div class="encrypt-warning" role="note">
				<Icon name="alert" size={14} />
				<span>
					<strong>There is no recovery.</strong> If you lose this passphrase, the workspace
					cannot be opened again. Store it somewhere safe.
				</span>
			</div>

			<form class="encrypt-form" onsubmit={submit}>
				<label class="encrypt-field" for={`${uid}-pass`}>
					<span>Vault passphrase</span>
					<PasswordInput
						id={`${uid}-pass`}
						bind:value={passphrase}
						bind:inputEl={firstFieldRef}
						class="encrypt-text-input"
						placeholder="12+ characters"
						autocomplete="new-password"
					/>
				</label>
				{#if tooShort}
					<p class="encrypt-hint is-error">Use at least 12 characters.</p>
				{/if}
				<label class="encrypt-field" for={`${uid}-confirm`}>
					<span>Confirm passphrase</span>
					<PasswordInput
						id={`${uid}-confirm`}
						bind:value={confirmation}
						class="encrypt-text-input"
						placeholder="Repeat the passphrase"
						autocomplete="new-password"
					/>
				</label>
				{#if mismatch}
					<p class="encrypt-hint is-error">Passphrases don’t match.</p>
				{:else if passphrase.length >= 12 && confirmation.length > 0}
					<p class="encrypt-hint">Passphrases match.</p>
				{/if}

				{#if error}
					<p class="encrypt-error" role="alert">{error}</p>
				{/if}

				<div class="encrypt-actions">
					<button
						type="button"
						class="btn-secondary"
						disabled={busy}
						onclick={onCancel}
					>
						Cancel
					</button>
					<button type="submit" class="btn-primary" disabled={!canSubmit}>
						<Icon name="lock" size={14} />
						{busy ? "Encrypting…" : "Encrypt workspace"}
					</button>
				</div>
			</form>
		</div>
	</div>
{/if}

<style>
	.encrypt-overlay {
		position: fixed;
		inset: 0;
		z-index: 1200;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
	}

	.encrypt-dialog {
		width: min(480px, 100%);
		max-height: calc(100dvh - 48px);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 22px 24px 18px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--bg-elevated);
		color: var(--ink);
		box-shadow: var(--shadow-float);
	}

	.encrypt-header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 12px;
	}

	.encrypt-eyebrow {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		color: var(--ink-faint);
		font-size: 10.5px;
		font-weight: 650;
		letter-spacing: 0.09em;
		text-transform: uppercase;
	}

	.encrypt-header h2 {
		margin: 7px 0 0;
		font-family: var(--font-serif);
		font-size: 21px;
		font-weight: 600;
		letter-spacing: -0.02em;
		line-height: 1.3;
		overflow-wrap: anywhere;
	}

	.encrypt-close {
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

	.encrypt-close:hover:not(:disabled) {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.encrypt-copy {
		margin: 0 0 14px;
		color: var(--ink-soft);
		font-size: 13px;
		line-height: 1.55;
	}

	.encrypt-warning {
		display: flex;
		align-items: flex-start;
		gap: 9px;
		margin-bottom: 18px;
		padding: 11px 13px;
		border: 1px solid rgb(212 102 107 / 40%);
		border-radius: 9px;
		background: rgb(212 102 107 / 10%);
		color: var(--ink);
		font-size: 12.5px;
		line-height: 1.5;
	}

	.encrypt-warning :global(svg) {
		flex: 0 0 auto;
		margin-top: 1px;
		color: var(--danger);
	}

	.encrypt-form {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.encrypt-field {
		display: flex;
		flex-direction: column;
		gap: 7px;
		margin-top: 8px;
		font-size: 13px;
		font-weight: 500;
		color: var(--ink);
	}

	.encrypt-field :global(.encrypt-text-input) {
		width: 100%;
		padding: 9px 12px;
		border: 1px solid var(--line-strong);
		border-radius: 8px;
		background: var(--surface);
		color: var(--ink);
		font-size: 13px;
		outline: none;
	}

	.encrypt-field :global(.encrypt-text-input):focus {
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-alpha);
	}

	.encrypt-hint {
		margin: 2px 0 0;
		color: var(--ink-faint);
		font-size: 12px;
	}

	.encrypt-hint.is-error {
		color: var(--danger);
	}

	.encrypt-error {
		margin: 12px 0 0;
		padding: 9px 11px;
		border: 1px solid rgb(212 102 107 / 40%);
		border-radius: 8px;
		background: rgb(212 102 107 / 10%);
		color: var(--ink);
		font-size: 12px;
	}

	.encrypt-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 20px;
	}
</style>
