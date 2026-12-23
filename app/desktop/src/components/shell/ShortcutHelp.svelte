<script lang="ts">
	import Icon from "../shared/Icons.svelte";
	import Tooltip from "../shared/Tooltip.svelte";

	import "../../styles/shortcuts.css";
	import { shortcutGroups } from "../../lib/shortcuts";

	interface ShortcutHelpProps {
		open: boolean;
		onClose: () => void;
	}

	let { open, onClose }: ShortcutHelpProps = $props();

	const mod =
		typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "")
			? "⌘"
			: "Ctrl";

	const GROUPS = shortcutGroups(mod);

	let dialogRef: HTMLDivElement | null = $state(null);
	let closeRef: HTMLButtonElement | null = $state(null);

	$effect(() => {
		if (!open) return;
		const previous =
			document.activeElement instanceof HTMLElement ? document.activeElement : null;
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key === "Escape") {
				event.preventDefault();
				onClose();
				return;
			}
			if (event.key !== "Tab") return;
			const dialog = dialogRef;
			if (!dialog) return;
			const focusable = Array.from(
				dialog.querySelectorAll<HTMLElement>(
					'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
				),
			).filter((el) => el.getClientRects().length > 0);
			if (focusable.length === 0) {
				event.preventDefault();
				dialog.focus();
				return;
			}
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
		requestAnimationFrame(() => closeRef?.focus());
		return () => {
			document.removeEventListener("keydown", onKeyDown, true);
			if (previous?.isConnected) previous.focus();
		};
	});
</script>

{#if open}
	<div
		class="shortcut-backdrop"
		role="presentation"
		onmousedown={(event) => {
			if (event.target === event.currentTarget) onClose();
		}}
	>
		<div
			bind:this={dialogRef}
			id="shortcut-panel"
			class="shortcut-modal"
			role="dialog"
			aria-modal="true"
			aria-labelledby="shortcut-title"
			tabindex="-1"
		>
			<div class="shortcut-header">
				<div>
					<span class="shortcut-eyebrow">
						<Icon name="keyboard" size={14} /> Keyboard
					</span>
					<h2 id="shortcut-title">Move without the mouse.</h2>
				</div>
				<Tooltip label="Close">
					<button
						bind:this={closeRef}
						type="button"
						class="shortcut-close"
						onclick={onClose}
						aria-label="Close shortcuts"
					>
						<Icon name="close" size={16} />
					</button>
				</Tooltip>
			</div>

			<div class="shortcut-groups">
				{#each GROUPS as group (group.title)}
					<section>
						<h3>{group.title}</h3>
						<dl>
							{#each group.shortcuts as shortcut, i (`${shortcut.label}-${i}`)}
								<div class="shortcut-row">
									<dt>{shortcut.label}</dt>
									<dd>
										{#each shortcut.keys as key, j (`${key}-${j}`)}
											<kbd>{key}</kbd>
										{/each}
									</dd>
								</div>
							{/each}
						</dl>
					</section>
				{/each}
			</div>

			<p class="shortcut-footnote">
				Most shortcuts are inactive while typing in a text field. Everything runs locally.
			</p>
		</div>
	</div>
{/if}
