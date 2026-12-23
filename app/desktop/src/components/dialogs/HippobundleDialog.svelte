<script lang="ts">
	import { onMount, untrack } from "svelte";
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";
	import MenuSelect from "../shared/MenuSelect.svelte";
	import PasswordInput from "../shared/PasswordInput.svelte";
	import type { ExportReport, ImportReport } from "../../lib/api";
	import { formatBytes } from "../../lib/format";

	import "../../styles/hippobundle.css";

	export interface HippobundleExportResult extends ExportReport {
		path: string;
	}

	interface HippobundleDialogProps {
		workspaceName: string;
		workspaceEncrypted: boolean;
		collections: Array<{ id: string; name: string }>;
		busy: boolean;
		onClose: () => void;
		onExport: (
			collection: string | null,
			passphrase: string | null,
		) => Promise<HippobundleExportResult | null>;
		onImport: (passphrase: string | null) => Promise<ImportReport | null>;
	}

	let {
		workspaceName,
		workspaceEncrypted,
		collections,
		busy,
		onClose,
		onExport,
		onImport,
	}: HippobundleDialogProps = $props();

	let error = $state<string | null>(null);
	let exportResult = $state<HippobundleExportResult | null>(null);
	let importResult = $state<ImportReport | null>(null);
	let collection = $state("");
	// Captured once at mount: the dialog remounts for each open.
	let encryptExport = $state(untrack(() => workspaceEncrypted));
	let exportPassphrase = $state("");
	let exportConfirm = $state("");
	let importPassphrase = $state("");
	let closeEl: HTMLButtonElement | null = $state(null);

	const collectionOptions = $derived([
		{ value: "", label: "Whole library" },
		...collections.map((c) => ({ value: c.name, label: c.name })),
	]);

	onMount(() => {
		closeEl?.focus();
	});

	function onKeyDown(event: KeyboardEvent) {
		if (event.key !== "Escape" || busy) return;
		if (document.activeElement?.closest('[role="menu"]')) return;
		event.preventDefault();
		onClose();
	}

	async function run<T>(
		action: () => Promise<T | null>,
		apply: (value: T) => void,
	) {
		if (busy) return;
		error = null;
		try {
			const result = await action();
			if (result) apply(result);
		} catch (cause) {
			error = String(cause);
		}
	}

	function startExport() {
		if (encryptExport) {
			if (!exportPassphrase) {
				error = "Enter a passphrase to create an encrypted backup.";
				return;
			}
			if (Array.from(exportPassphrase).length < 12) {
				error = "Encrypted backups need a passphrase of at least 12 characters.";
				return;
			}
			if (exportPassphrase !== exportConfirm) {
				error = "The export passphrases do not match.";
				return;
			}
		}
		void run(
			() => onExport(collection || null, encryptExport ? exportPassphrase : null),
			(value) => (exportResult = value),
		);
	}

	function fileName(path: string): string {
		return path.split("/").pop() ?? path;
	}
</script>

<svelte:window onkeydown={onKeyDown} />

<div
	class="hippobundle-overlay"
	role="presentation"
	onpointerdown={(event) => {
		if (event.target === event.currentTarget && !busy) onClose();
	}}
>
	<div
		class="hippobundle-dialog"
		role="dialog"
		aria-modal="true"
		aria-labelledby="hippobundle-title"
		aria-describedby="hippobundle-lede"
	>
		<header class="hippobundle-header">
			<div>
				<span class="library-eyebrow">Portable workspace archive</span>
				<h1 id="hippobundle-title">Hippobundle</h1>
				<p id="hippobundle-lede">
					One desktop file holds this library’s documents, labels, annotations and page
					texts. Export and import work in one place.
				</p>
			</div>
			<Tooltip label="Close">
					<button
				bind:this={closeEl}
				type="button"
				class="library-detail-close"
				aria-label="Close hippobundles"
				disabled={busy}
				onclick={onClose}
			>
				<Icon name="close" size={16} />
			</button>
				</Tooltip>
		</header>

		{#if error}
			<p class="hippobundle-error" role="alert">{error}</p>
		{/if}
		{#if busy}
			<div class="hippobundle-progress" role="status" aria-live="polite" aria-busy="true">
				<span class="progress-circle" aria-hidden="true"></span>
				<div style="flex:1;min-width:0">
					Working on the hippobundle… This can take a moment for large libraries.
				</div>
			</div>
		{/if}

		<div class="hippobundle-sections">
			<section class="hippobundle-section" aria-labelledby="hippobundle-export-heading">
				<h2 id="hippobundle-export-heading">Export</h2>
				<p>
					Scope: <strong>{workspaceName}</strong> only. The local profile and workspace
					list are never included.
				</p>
				<div class="hippobundle-scope">
					<span>Collection</span>
					<MenuSelect
						value={collection}
						options={collectionOptions}
						label="Export collection"
						buttonClass="hippobundle-scope-button"
						disabled={busy}
						onChange={(value) => (collection = value)}
					/>
				</div>
				<label class="hippobundle-check">
					<input
						type="checkbox"
						checked={encryptExport}
						disabled={busy || workspaceEncrypted}
						onchange={(event) => (encryptExport = event.currentTarget.checked)}
					/>
					<span>Encrypt this export with a passphrase</span>
				</label>
				{#if workspaceEncrypted}
					<p class="hippobundle-warning">
						This workspace is encrypted, so exports must also be encrypted.
					</p>
				{/if}
				{#if encryptExport}
					<div class="hippobundle-passphrase">
						<label for="hippobundle-export-passphrase">Passphrase</label>
						<PasswordInput
							id="hippobundle-export-passphrase"
							bind:value={exportPassphrase}
							disabled={busy}
							autocomplete="new-password"
						/>
						<label for="hippobundle-export-confirm">Confirm passphrase</label>
						<PasswordInput
							id="hippobundle-export-confirm"
							bind:value={exportConfirm}
							disabled={busy}
							autocomplete="new-password"
						/>
						<p class="hippobundle-warning">
							Encrypted backups need this passphrase to restore. Keep it somewhere safe.
						</p>
					</div>
				{:else}
					<p class="hippobundle-warning">
						Unencrypted Hippobundles can expose documents and metadata to anyone with the
						file. Store them somewhere private.
					</p>
				{/if}
				<button type="button" class="btn-primary" disabled={busy} onclick={startExport}>
					{busy ? "Working…" : "Choose export location…"}
				</button>
				{#if exportResult}
					<dl class="hippobundle-report">
						<div>
							<dt>Saved</dt>
							<dd title={exportResult.path}>{fileName(exportResult.path)}</dd>
						</div>
						<div>
							<dt>Documents</dt>
							<dd>{exportResult.documents}</dd>
						</div>
						<div>
							<dt>Annotations</dt>
							<dd>{exportResult.annotations}</dd>
						</div>
						<div>
							<dt>Pages</dt>
							<dd>{exportResult.pages}</dd>
						</div>
						<div>
							<dt>Stored bytes</dt>
							<dd>{formatBytes(exportResult.bytes)}</dd>
						</div>
						{#if exportResult.notes > 0}
							<div>
								<dt>Notes</dt>
								<dd>{exportResult.notes}</dd>
							</div>
						{/if}
						{#if exportResult.attachments > 0}
							<div>
								<dt>Attachments</dt>
								<dd>{exportResult.attachments}</dd>
							</div>
						{/if}
					</dl>
				{/if}
			</section>

			<section class="hippobundle-section" aria-labelledby="hippobundle-import-heading">
				<h2 id="hippobundle-import-heading">Import</h2>
				<p>
					Merge into <strong>{workspaceName}</strong>. Stored originals are never
					overwritten; matching content is deduplicated by hash and refreshed from the
					bundle.
				</p>
				<div class="hippobundle-passphrase">
					<label for="hippobundle-import-passphrase">Passphrase (encrypted bundles only)</label>
					<PasswordInput
						id="hippobundle-import-passphrase"
						bind:value={importPassphrase}
						disabled={busy}
						autocomplete="current-password"
					/>
					<p class="hippobundle-warning">
						If the selected file is an unencrypted Hippobundle, leave this blank. For an
						encrypted one, enter its passphrase before choosing it (or after being asked,
						then choose again — the same file is reused).
					</p>
				</div>
				<button
					type="button"
					class="btn-secondary"
					disabled={busy}
					onclick={() =>
						void run(
							() => onImport(importPassphrase.trim() ? importPassphrase : null),
							(value) => (importResult = value),
						)}
				>
					{busy ? "Working…" : "Choose hippobundle…"}
				</button>
				{#if importResult}
					<dl class="hippobundle-report">
						<div>
							<dt>Imported</dt>
							<dd>{importResult.imported}</dd>
						</div>
						<div>
							<dt>Deduplicated</dt>
							<dd>{importResult.deduped}</dd>
						</div>
						{#if importResult.skipped > 0}
							<div>
								<dt>Skipped</dt>
								<dd>{importResult.skipped} (missing file data)</dd>
							</div>
						{/if}
						<div>
							<dt>Annotations</dt>
							<dd>{importResult.annotations}</dd>
						</div>
						<div>
							<dt>Pages</dt>
							<dd>{importResult.pages}</dd>
						</div>
						{#if importResult.notes > 0}
							<div>
								<dt>Notes</dt>
								<dd>{importResult.notes}</dd>
							</div>
						{/if}
						{#if importResult.attachments > 0}
							<div>
								<dt>Attachments</dt>
								<dd>{importResult.attachments}</dd>
							</div>
						{/if}
						<div>
							<dt>Labels linked</dt>
							<dd>{importResult.labelsLinked}</dd>
						</div>
					</dl>
				{/if}
			</section>
		</div>
	</div>
</div>
