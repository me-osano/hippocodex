<script lang="ts">
	import Icon from "./Icons.svelte";
	import Tooltip from "./Tooltip.svelte";

	import "../styles/shortcuts.css";

	interface ShortcutHelpProps {
		open: boolean;
		onClose: () => void;
	}

	let { open, onClose }: ShortcutHelpProps = $props();

	const mod =
		typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || "")
			? "⌘"
			: "Ctrl";

	// Only shortcuts that are actually wired in this build.
	const GROUPS: Array<{ title: string; shortcuts: Array<{ keys: string[]; label: string }> }> = [
		{
			title: "General",
			shortcuts: [
				{ keys: [mod, "O"], label: "Open a local document" },
				{ keys: [mod, "K"], label: "Open the command palette" },
				{ keys: [mod, "P"], label: "Toggle palette preview (while the palette is open)" },
				{ keys: [mod, ","], label: "Open settings" },
				{ keys: [mod, "Shift", "F"], label: "Toggle focus mode" },
				{ keys: ["F11"], label: "Toggle fullscreen" },
				{ keys: ["?"], label: "Show this shortcut sheet" },
				{ keys: ["Esc"], label: "Close panels and dialogs" },
			],
		},
		{
			title: "PDF viewer",
			shortcuts: [
				{ keys: [mod, "F"], label: "Search the document" },
				{ keys: [mod, "G"], label: "Go to page" },
				{ keys: [mod, "D"], label: "Bookmark the current page" },
				{ keys: [mod, "+"], label: "Zoom in" },
				{ keys: [mod, "−"], label: "Zoom out" },
				{ keys: [mod, "0"], label: "Fit page" },
				{ keys: ["←", "→"], label: "Previous / next page" },
				{ keys: ["PgUp", "PgDn"], label: "Previous / next page" },
				{ keys: ["Home", "End"], label: "First / last page" },
			],
		},
	];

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
