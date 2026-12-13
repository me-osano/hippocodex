<script lang="ts">
	import Icon from "./Icons.svelte";

	interface AddWorkspaceDialogProps {
		open: boolean;
		onClose: () => void;
		onCreate: (name: string) => void | Promise<void>;
		onCreateEncrypted: (name: string, passphrase: string) => void | Promise<void>;
	}

	let { open, onClose, onCreate, onCreateEncrypted }: AddWorkspaceDialogProps = $props();

	// Mirrors MIN_PASSPHRASE_CHARS in the native vault envelope validation.
	const MIN_PASSPHRASE_CHARS = 12;

	let name = $state("");
	let encrypted = $state(false);
	let passphrase = $state("");
	let confirmation = $state("");
	let busy = $state(false);
	let error = $state<string | null>(null);
	let showPassphrase = $state(false);
	let nameInputEl: HTMLInputElement | null = $state(null);

	$effect(() => {
		if (!open) return;
		name = "";
		encrypted = false;
		passphrase = "";
		confirmation = "";
		busy = false;
		error = null;
		showPassphrase = false;
		const frame = requestAnimationFrame(() => nameInputEl?.focus());
		return () => cancelAnimationFrame(frame);
	});

	function handleWindowKeys(event: KeyboardEvent) {
		if (open && event.key === "Escape" && !busy) onClose();
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		const trimmed = name.trim();
		if (!trimmed || busy) return;
		if (encrypted) {
			if (!passphrase) {
				error = "Enter a passphrase to create an encrypted workspace.";
				return;
			}
			if (passphrase !== confirmation) {
				error = "The passphrases do not match.";
				return;
			}
			if (passphrase.length < MIN_PASSPHRASE_CHARS) {
				error = `Use a passphrase with at least ${MIN_PASSPHRASE_CHARS} characters.`;
				return;
			}
		}
		error = null;
		busy = true;
		try {
			if (encrypted) await onCreateEncrypted(trimmed, passphrase);
			else await onCreate(trimmed);
			onClose();
		} catch (cause) {
			error =
				cause instanceof Error && cause.message.trim()
					? cause.message
					: "The workspace could not be created.";
		} finally {
			busy = false;
		}
	}
</script>

<svelte:window onkeydown={handleWindowKeys} />

{#if open}
	<div
		class="settings-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget && !busy) onClose();
		}}
	>
		<div
			class="unsaved-dialog"
			role="dialog"
			aria-modal="true"
			aria-label="Add workspace"
			aria-busy={busy}
		>
			<div class="unsaved-dialog-header">
				<div>
					<span class="library-eyebrow">Workspace</span>
					<h2>Add workspace</h2>
				</div>
				<button
					type="button"
					class="settings-close"
					aria-label="Close"
					onclick={onClose}
					disabled={busy}
				>
					<Icon name="close" size={15} />
				</button>
			</div>
			<p class="unsaved-dialog-copy">
				Create a new local workspace. Its library and notes stay separate on this device.
			</p>
			{#if error}
				<p class="passphrase-error" role="alert">{error}</p>
			{/if}
			<form class="settings-stack workspace-create-form" onsubmit={submit}>
				<label class="workspace-field" for="add-workspace-name">
					<span>Workspace name</span>
					<input
						bind:this={nameInputEl}
						id="add-workspace-name"
						bind:value={name}
						maxlength={40}
						placeholder="New workspace"
						autocomplete="off"
						disabled={busy}
					/>
				</label>
				<label class="workspace-encrypt-toggle">
					<input type="checkbox" bind:checked={encrypted} disabled={busy} />
					<span class="workspace-encrypt-toggle-copy">
						<span class="workspace-encrypt-toggle-title">Encrypt this workspace</span>
						<span class="workspace-encrypt-toggle-hint">
							Protect the local vault with a passphrase.
						</span>
					</span>
				</label>
				{#if encrypted}
					<div class="workspace-encrypt-fields">
						<label class="workspace-field" for="add-workspace-passphrase">
							<span>Passphrase</span>
							<div class="workspace-passphrase-input">
								<input
									id="add-workspace-passphrase"
									type={showPassphrase ? "text" : "password"}
									bind:value={passphrase}
									autocomplete="new-password"
									disabled={busy}
								/>
								<button
									type="button"
									class="workspace-passphrase-toggle"
									aria-label={showPassphrase ? "Hide passphrase" : "Show passphrase"}
									onclick={() => (showPassphrase = !showPassphrase)}
								>
									<Icon name="eye" size={13} />
								</button>
							</div>
						</label>
						<label class="workspace-field" for="add-workspace-confirm">
							<span>Confirm passphrase</span>
							<div class="workspace-passphrase-input">
								<input
									id="add-workspace-confirm"
									type={showPassphrase ? "text" : "password"}
									bind:value={confirmation}
									autocomplete="new-password"
									disabled={busy}
								/>
								<button
									type="button"
									class="workspace-passphrase-toggle"
									aria-label={showPassphrase ? "Hide passphrase" : "Show passphrase"}
									onclick={() => (showPassphrase = !showPassphrase)}
								>
									<Icon name="eye" size={13} />
								</button>
							</div>
						</label>
						<p class="passphrase-warning">
							Hippocodex cannot recover a lost passphrase. The passphrase stays on this
							device.
						</p>
					</div>
				{/if}
				{#if busy}
					<div class="dialog-progress" role="status" aria-live="polite">
						<span class="progress-circle" aria-hidden="true"></span>
						<div class="dialog-progress-copy">
							<div>
								{encrypted ? "Creating encrypted workspace…" : "Creating workspace…"}
							</div>
							<div class="progress-track" aria-hidden="true"><span></span></div>
						</div>
					</div>
				{/if}
				<div class="unsaved-dialog-actions">
					<button type="button" class="btn-secondary" onclick={onClose} disabled={busy}>
						Cancel
					</button>
					<button type="submit" class="btn-primary" disabled={busy || !name.trim()}>
						<Icon name="plus" size={14} />
						{busy ? "Creating…" : "Add workspace"}
					</button>
				</div>
			</form>
		</div>
	</div>
{/if}

<style>
	.settings-overlay {
		position: fixed;
		inset: 0;
		z-index: 1100;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
	}

	.unsaved-dialog {
		width: min(460px, 100%);
		max-height: calc(100dvh - 48px);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 22px 24px 18px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--bg-elevated);
		box-shadow: var(--shadow-float);
	}

	.unsaved-dialog-header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 14px;
	}

	.unsaved-dialog-header h2 {
		margin: 7px 0 0;
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.unsaved-dialog-copy {
		margin: 0 0 14px;
		color: var(--ink-soft);
		font-size: 12.5px;
		line-height: 1.55;
	}

	.unsaved-dialog-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 18px;
		padding-top: 14px;
		border-top: 1px solid var(--line);
	}

	.settings-close {
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border: 1px solid transparent;
		border-radius: 7px;
		background: transparent;
		color: var(--ink-faint);
		cursor: pointer;
	}

	.settings-close:hover:not(:disabled) {
		border-color: var(--line);
		background: var(--surface);
		color: var(--ink);
	}

	.settings-stack {
		display: flex;
		flex-direction: column;
	}

	.workspace-create-form {
		align-items: stretch;
		gap: 14px;
		margin-top: 6px;
	}

	.workspace-field {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: 6px;
		color: var(--ink-soft);
		font-size: 12px;
		font-weight: 600;
		position: relative;
	}

	.workspace-field > span {
		color: var(--ink);
	}

	.workspace-field input {
		width: 100%;
		height: 32px;
		padding: 0 9px;
		border: 1px solid var(--line);
		border-radius: 7px;
		background: var(--surface);
		color: var(--ink);
		font-size: 12px;
	}

	.workspace-encrypt-toggle {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		padding: 10px 12px;
		border: 1px solid var(--line);
		border-radius: 10px;
		background: var(--surface);
		color: var(--ink);
		cursor: pointer;
	}

	.workspace-encrypt-toggle input[type="checkbox"] {
		width: 16px;
		height: 16px;
		margin: 2px 0 0;
		flex: 0 0 auto;
		accent-color: var(--accent);
	}

	.workspace-encrypt-toggle-copy {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}

	.workspace-encrypt-toggle-title {
		font-size: 12px;
		font-weight: 600;
		color: var(--ink);
	}

	.workspace-encrypt-toggle-hint {
		font-size: 11px;
		line-height: 1.45;
		color: var(--ink-faint);
		font-weight: 400;
	}

	.workspace-encrypt-fields {
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding-left: 2px;
	}

	.workspace-passphrase-input {
		display: flex;
		align-items: center;
		height: 32px;
		padding: 0 4px 0 9px;
		border: 1px solid var(--line);
		border-radius: 7px;
		background: var(--surface);
	}

	.workspace-passphrase-input:focus-within {
		border-color: var(--accent);
	}

	.workspace-passphrase-input input {
		flex: 1;
		min-width: 0;
		width: auto;
		height: 100%;
		padding: 0;
		border: 0;
		border-radius: 0;
		background: transparent;
		outline: none;
	}

	.workspace-passphrase-toggle {
		display: grid;
		flex: 0 0 auto;
		place-items: center;
		width: 26px;
		height: 26px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--ink-soft);
		cursor: pointer;
		line-height: 1;
	}

	.workspace-passphrase-toggle:hover {
		color: var(--ink);
		background: var(--surface);
	}

	.passphrase-error {
		margin: 0 0 14px;
		padding: 9px 11px;
		border: 1px solid rgb(212 102 107 / 40%);
		border-radius: 8px;
		background: rgb(212 102 107 / 10%);
		color: var(--ink);
		font-size: 12px;
	}

	.passphrase-warning {
		margin: 0;
		color: var(--ink-faint);
		font-size: 11px;
		line-height: 1.5;
	}

	.dialog-progress {
		display: flex;
		align-items: center;
		gap: 10px;
		margin-top: 2px;
		color: var(--ink-soft);
		font-size: 12px;
	}

	.dialog-progress-copy {
		flex: 1;
		min-width: 0;
	}

	.progress-track {
		width: 100%;
		height: 6px;
		overflow: hidden;
		border-radius: 999px;
		background: var(--line);
		margin-top: 6px;
	}

	.progress-track > span {
		display: block;
		height: 100%;
		width: 35%;
		border-radius: inherit;
		background: var(--accent);
		animation: progress-indeterminate 1.1s ease-in-out infinite;
	}

	.progress-circle {
		width: 18px;
		height: 18px;
		border: 2px solid var(--line-strong);
		border-top-color: var(--accent);
		border-radius: 50%;
		animation: spin 0.8s linear infinite;
		flex: 0 0 auto;
	}

	@keyframes progress-indeterminate {
		0% {
			transform: translateX(-120%);
		}
		100% {
			transform: translateX(320%);
		}
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}

	.btn-secondary {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 32px;
		padding: 0 14px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: transparent;
		color: var(--ink-soft);
		font-size: 12px;
		font-weight: 600;
		cursor: pointer;
	}

	.btn-secondary:hover:not(:disabled) {
		background: var(--surface);
		color: var(--ink);
	}
</style>
