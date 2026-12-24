<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import type { ChangelogEntry } from "../../lib/changelog";

	interface ChangelogWizardProps {
		open: boolean;
		/** Release pages to step through, newest first. */
		entries: ChangelogEntry[];
		currentVersion: string;
		/** Finish (marks the version seen and closes). */
		onFinish: () => void;
	}

	let { open, entries, currentVersion, onFinish }: ChangelogWizardProps = $props();

	let step = $state(0);
	let dialogRef: HTMLDivElement | null = $state(null);
	let primaryRef: HTMLButtonElement | null = $state(null);

	const total = $derived(entries.length);
	const entry = $derived(entries[step] ?? null);
	const isFirst = $derived(step === 0);
	const isLast = $derived(step >= total - 1);

	// Restart at the first page every time the wizard opens, and
	// keep focus inside it while open.
	$effect(() => {
		if (!open) return;
		step = 0;
		const previous =
			document.activeElement instanceof HTMLElement ? document.activeElement : null;
		const raf = requestAnimationFrame(() => primaryRef?.focus());
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				event.preventDefault();
				onFinish();
				return;
			}
			if (event.key === "ArrowRight" || event.key === "ArrowDown") {
				event.preventDefault();
				next();
				return;
			}
			if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
				event.preventDefault();
				back();
				return;
			}
			if (event.key !== "Tab" || !dialogRef) return;
			const focusable = Array.from(
				dialogRef.querySelectorAll<HTMLElement>(
					'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
				),
			).filter((el) => el.getClientRects().length > 0);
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
		};
		document.addEventListener("keydown", onKeyDown, true);
		return () => {
			cancelAnimationFrame(raf);
			document.removeEventListener("keydown", onKeyDown, true);
			if (previous?.isConnected) previous.focus();
		};
	});

	function next() {
		if (isLast) onFinish();
		else step += 1;
	}

	function back() {
		if (!isFirst) step -= 1;
	}
</script>

{#if open && entry}
	<div
		class="changelog-overlay"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget) onFinish();
		}}
	>
		<div
			bind:this={dialogRef}
			class="changelog-dialog"
			role="dialog"
			aria-modal="true"
			aria-label={`What's new in Hippocodex ${currentVersion}`}
		>
			<div class="changelog-header">
				<div>
					<span class="library-eyebrow">What's new</span>
					<h2>Hippocodex {entry.version}</h2>
					{#if entry.date}
						<p class="changelog-date">{entry.date}</p>
					{:else if entry.version === currentVersion}
						<p class="changelog-date">This release</p>
					{/if}
				</div>
				<button
					type="button"
					class="changelog-close"
					aria-label="Finish and close"
					onclick={onFinish}
				>
					<Icon name="close" size={15} />
				</button>
			</div>

			<ul class="changelog-items">
				{#each entry.items as item (item.title)}
					<li>
						<strong>{item.title}</strong>
						<span>{item.body}</span>
					</li>
				{/each}
			</ul>

			<div class="changelog-footer">
				{#if total > 1}
					<div class="changelog-dots" role="tablist" aria-label="Release pages">
						{#each entries as page, i (page.version)}
							<button
								type="button"
								role="tab"
								aria-selected={i === step}
								aria-label={`Version ${page.version}`}
								class={`changelog-dot ${i === step ? "is-active" : ""}`}
								onclick={() => (step = i)}
							></button>
						{/each}
					</div>
					<span class="changelog-step-label">Page {step + 1} of {total}</span>
				{:else}
					<span class="changelog-step-label">Version {entry.version}</span>
				{/if}
				<div class="changelog-actions">
					{#if total > 1 && !isLast}
						<button type="button" class="btn-secondary" onclick={onFinish}>
							Skip
						</button>
					{/if}
					{#if !isFirst}
						<button type="button" class="btn-secondary" onclick={back}>Back</button>
					{/if}
					<button
						bind:this={primaryRef}
						type="button"
						class="btn-primary"
						onclick={next}
					>
						{isLast ? (total > 1 ? "Get started" : "Continue") : "Next"}
					</button>
				</div>
			</div>
		</div>
	</div>
{/if}

<style>
	.changelog-overlay {
		position: fixed;
		inset: 0;
		z-index: 1300;
		display: grid;
		place-items: center;
		padding: 24px;
		background: color-mix(in srgb, var(--bg) 26%, rgb(10 10 12 / 58%));
	}

	.changelog-dialog {
		width: min(560px, 100%);
		max-height: calc(100dvh - 48px);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 22px 24px 16px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--bg-elevated);
		color: var(--ink);
		box-shadow: var(--shadow-float);
	}

	.changelog-header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 6px;
	}

	.changelog-header h2 {
		margin: 7px 0 0;
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 600;
		letter-spacing: -0.02em;
		line-height: 1.3;
	}

	.changelog-date {
		margin: 4px 0 0;
		color: var(--ink-faint);
		font-size: 12px;
	}

	.changelog-close {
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

	.changelog-close:hover {
		background: color-mix(in srgb, var(--ink) 8%, transparent);
		color: var(--ink);
	}

	.changelog-items {
		display: flex;
		flex-direction: column;
		gap: 12px;
		margin: 14px 0 4px;
		padding: 0;
		list-style: none;
	}

	.changelog-items li {
		display: flex;
		flex-direction: column;
		gap: 2px;
		font-size: 13px;
		line-height: 1.55;
		color: var(--ink-soft);
	}

	.changelog-items strong {
		color: var(--ink);
		font-weight: 600;
	}

	.changelog-footer {
		display: flex;
		align-items: center;
		gap: 14px;
		margin-top: 18px;
		padding-top: 14px;
		border-top: 1px solid var(--line);
	}

	.changelog-dots {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	.changelog-dot {
		width: 8px;
		height: 8px;
		padding: 0;
		border: 0;
		border-radius: 999px;
		background: var(--line);
		cursor: pointer;
	}

	.changelog-dot.is-active {
		background: var(--accent);
	}

	.changelog-step-label {
		color: var(--ink-faint);
		font-size: 12px;
		white-space: nowrap;
	}

	.changelog-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-left: auto;
	}

	/* Focus is placed programmatically on open and moved by the
	   arrow/tab handling above — ring it explicitly like the
	   shared dialogs. */
	.changelog-actions button:focus,
	.changelog-close:focus,
	.changelog-dot:focus {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
</style>
