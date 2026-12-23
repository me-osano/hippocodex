// Single source for the shortcut reference, rendered both by the
// sidebar shortcut sheet (ShortcutHelp.svelte) and by
// Settings → Shortcuts. Only list shortcuts actually wired in this
// build; `mod` is "⌘" on macOS and "Ctrl" elsewhere.

export interface ShortcutEntry {
	keys: string[];
	label: string;
}

export interface ShortcutGroup {
	title: string;
	shortcuts: ShortcutEntry[];
}

export function shortcutGroups(mod: string): ShortcutGroup[] {
	return [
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
		{
			title: "PDF selection",
			shortcuts: [
				{ keys: ["Shift", "←", "→", "↑", "↓"], label: "Extend selection by character or line" },
				{ keys: [mod, "←", "→"], label: "Extend selection by word" },
				{ keys: ["Home", "End"], label: "Selection to line start / end (with Shift to extend)" },
				{ keys: [mod, "A"], label: "Select all text in the document" },
				{ keys: ["Double-click"], label: "Select word" },
				{ keys: ["Triple-click"], label: "Select line" },
			],
		},
		{
			title: "Notes",
			shortcuts: [
				{ keys: ["/"], label: "Open the insert-block menu (in an empty paragraph)" },
				{ keys: [mod, "S"], label: "Save note now" },
				{ keys: [mod, "T"], label: "Toggle typewriter mode" },
				{ keys: [mod, "Shift", "L"], label: "Show/hide the note list" },
				{ keys: [mod, "B"], label: "Bold" },
				{ keys: [mod, "I"], label: "Italic" },
				{ keys: [mod, "Z"], label: "Undo" },
				{ keys: [mod, "Shift", "Z"], label: "Redo" },
				{ keys: [mod, "Y"], label: "Redo" },
				{ keys: ["Shift", "Enter"], label: "Line break without new paragraph" },
				{ keys: ["Tab", "Shift", "Tab"], label: "Indent / outdent, or move through table cells" },
			],
		},
		{
			title: "Library",
			shortcuts: [
				{ keys: ["↑", "↓"], label: "Move between documents (one row in grid view)" },
				{ keys: ["←", "→"], label: "Step sideways in grid view" },
				{ keys: ["Double-click"], label: "Open the selected document" },
				{ keys: ["Delete"], label: "Move selected document to trash" },
				{ keys: ["F2"], label: "Rename selected document" },
			],
		},
	];
}
