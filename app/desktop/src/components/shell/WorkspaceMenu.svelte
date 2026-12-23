<script lang="ts">
	import { untrack } from "svelte";
	import Icon from "../shared/Icons.svelte";
	import type { LocalIdentity } from "../../lib/identity";

	interface WorkspaceMenuProps {
		identity: LocalIdentity;
		onActivate: (id: string) => void;
		onAddWorkspace: () => void;
		onRenameUser: (name: string) => void;
		onClose: () => void;
	}

	let {
		identity,
		onActivate,
		onAddWorkspace,
		onRenameUser,
		onClose,
	}: WorkspaceMenuProps = $props();

	let usernameDraft = $state(untrack(() => identity.account.username));

	function saveUsername() {
		const name = usernameDraft.trim();
		if (name && name !== identity.account.username) onRenameUser(name);
		else usernameDraft = identity.account.username;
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
				<Icon name="user" size={17} />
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

	.workspace-menu-item {
		width: 100%;
	}

	.workspace-add-row {
		display: flex;
		justify-content: flex-start;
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
