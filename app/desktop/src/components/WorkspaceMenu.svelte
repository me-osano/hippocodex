<script lang="ts">
	import { untrack } from "svelte";
	import Icon from "./Icons.svelte";
	import type { LocalIdentity } from "../lib/identity";

	interface WorkspaceMenuProps {
		identity: LocalIdentity;
		onActivate: (id: string) => void;
		onAddWorkspace: () => void;
		onDeleteWorkspace: (id: string) => void;
		onRenameWorkspace: (id: string, name: string) => void;
		onRenameUser: (name: string) => void;
		onClose: () => void;
	}

	let {
		identity,
		onActivate,
		onAddWorkspace,
		onDeleteWorkspace,
		onRenameWorkspace,
		onRenameUser,
		onClose,
	}: WorkspaceMenuProps = $props();

	let usernameDraft = $state(untrack(() => identity.account.username));
	let renamingId = $state<string | null>(null);
	let renameDraft = $state("");
	let confirmDeleteId = $state<string | null>(null);
	let renameInputEl: HTMLInputElement | null = $state(null);

	$effect(() => {
		if (renamingId) {
			renameInputEl?.focus();
			renameInputEl?.select();
		}
	});

	function saveUsername() {
		const name = usernameDraft.trim();
		if (name && name !== identity.account.username) onRenameUser(name);
		else usernameDraft = identity.account.username;
	}

	function startRename(id: string, name: string) {
		renamingId = id;
		renameDraft = name;
	}

	function commitRename(id: string) {
		const name = renameDraft.trim();
		renamingId = null;
		if (name) onRenameWorkspace(id, name);
	}
</script>

<div class="workspace-menu" role="menu" aria-label="User and workspaces">
	<div class="workspace-menu-heading">Account</div>
	<form
		class="ws-user-row"
		onsubmit={(event) => {
			event.preventDefault();
			saveUsername();
		}}
	>
		<span class="account-avatar account-avatar-small" aria-hidden="true">
			{#if identity.account.avatarDataUrl}
				<img src={identity.account.avatarDataUrl} alt="" />
			{:else}
				<Icon name="user" size={14} />
			{/if}
		</span>
		<input
			bind:value={usernameDraft}
			aria-label="Display name"
			maxlength={40}
			onblur={saveUsername}
		/>
	</form>

	<div class="workspace-menu-heading">Workspaces</div>
	<div class="workspace-menu-list">
		{#each identity.workspaces as workspace (workspace.id)}
			<div class="ws-row">
				{#if renamingId === workspace.id}
					<span class="ws-rename">
						<input
							bind:this={renameInputEl}
							bind:value={renameDraft}
							aria-label="Workspace name"
							maxlength={40}
							onkeydown={(event) => {
								if (event.key === "Enter") commitRename(workspace.id);
								if (event.key === "Escape") renamingId = null;
							}}
						/>
						<button
							type="button"
							class="ws-icon-button"
							aria-label="Save workspace name"
							onclick={() => commitRename(workspace.id)}
						>
							<Icon name="check" size={13} />
						</button>
					</span>
				{:else}
					<button
						type="button"
						class={`workspace-menu-item ${workspace.id === identity.activeWorkspaceId ? "is-active" : ""}`}
						role="menuitemradio"
						aria-checked={workspace.id === identity.activeWorkspaceId}
						onclick={() => {
							onActivate(workspace.id);
							onClose();
						}}
					>
						<span class="workspace-menu-name">{workspace.name}</span>
						{#if workspace.id === identity.activeWorkspaceId}
							<Icon name="check" size={13} />
						{/if}
					</button>
					<button
						type="button"
						class="ws-icon-button"
						aria-label={`Rename ${workspace.name}`}
						title="Rename workspace"
						onclick={() => startRename(workspace.id, workspace.name)}
					>
						<Icon name="pencil" size={13} />
					</button>
					{#if identity.workspaces.length > 1}
						{#if confirmDeleteId === workspace.id}
							<button
								type="button"
								class="ws-icon-button is-confirm"
								aria-label={`Confirm delete workspace ${workspace.name}`}
								onclick={() => {
									confirmDeleteId = null;
									onDeleteWorkspace(workspace.id);
								}}
							>
								Sure?
							</button>
						{:else}
							<button
								type="button"
								class="ws-icon-button"
								aria-label={`Delete workspace ${workspace.name}`}
								title="Delete workspace"
								onclick={() => (confirmDeleteId = workspace.id)}
							>
								<Icon name="trash" size={13} />
							</button>
						{/if}
					{/if}
				{/if}
			</div>
		{/each}
	</div>

	<div class="workspace-add-row">
		<button
			type="button"
			class="workspace-add-button"
			onclick={() => {
				onAddWorkspace();
				onClose();
			}}
		>
			<Icon name="plus" size={14} /> Add workspace
		</button>
	</div>

	<p class="ws-note">Each workspace is a separate library on this device.</p>
</div>

<style>
	.ws-user-row {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 2px 8px 8px;
	}

	.ws-user-row input {
		flex: 1;
		min-width: 0;
		height: 28px;
		padding: 0 8px;
		border: 1px solid transparent;
		border-radius: 6px;
		background: transparent;
		color: var(--ink);
		font-size: 12.5px;
		font-weight: 600;
		outline: none;
	}

	.ws-user-row input:hover {
		border-color: var(--line);
	}

	.ws-user-row input:focus {
		border-color: var(--accent);
		background: var(--surface);
	}

	.ws-row {
		display: flex;
		align-items: center;
		gap: 2px;
	}

	.ws-row .workspace-menu-item {
		flex: 1;
		min-width: 0;
	}

	.ws-icon-button {
		display: grid;
		flex: 0 0 auto;
		place-items: center;
		width: 24px;
		height: 24px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--ink-faint);
		opacity: 0;
	}

	.ws-row:hover .ws-icon-button,
	.ws-icon-button:focus-visible {
		opacity: 1;
	}

	.ws-icon-button:hover {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.ws-icon-button.is-confirm {
		width: auto;
		padding: 0 7px;
		background: var(--danger-soft);
		color: var(--danger);
		font-size: 10px;
		font-weight: 650;
		opacity: 1;
	}

	.ws-rename {
		display: flex;
		flex: 1;
		gap: 4px;
		min-width: 0;
		align-items: center;
	}

	.ws-rename input {
		flex: 1;
		min-width: 0;
		height: 28px;
		padding: 0 8px;
		border: 1px solid var(--accent);
		border-radius: 6px;
		background: var(--surface);
		color: var(--ink);
		font-size: 12px;
		outline: none;
	}

	.workspace-add-row {
		display: flex;
		justify-content: flex-end;
		margin-top: 10px;
		padding: 0 8px;
	}

	.workspace-add-button {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 29px;
		padding: 0 11px;
		border: 1px solid var(--line);
		border-radius: 6px;
		background: var(--surface);
		color: var(--ink-soft);
		font-size: 11.5px;
		font-weight: 600;
		cursor: pointer;
	}

	.workspace-add-button:hover {
		background: var(--accent-soft);
		color: var(--accent-strong);
	}

	.ws-note {
		margin: 8px 8px 2px;
		color: var(--ink-faint);
		font-size: 10.5px;
		line-height: 1.45;
	}
</style>
