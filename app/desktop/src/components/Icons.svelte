<script lang="ts">
	export type IconName =
		| "alert"
		| "align-center"
		| "align-left"
		| "align-right"
		| "arrow-right"
		| "bell"
		| "book"
		| "check"
		| "copy"
		| "calendar"
		| "chevron-down"
		| "chevron-left"
		| "chevron-right"
		| "close"
		| "code"
		| "cursor"
		| "database"
		| "doc"
		| "eye"
		| "eye-off"
		| "file-pdf"
		| "fit"
		| "folder"
		| "folder-open"
		| "gear"
		| "grid"
		| "hash"
		| "home"
		| "highlight"
		| "image"
		| "keyboard"
		| "list"
		| "list-check"
		| "list-ordered"
		| "link"
		| "lock"
		| "maximize"
		| "minimize"
		| "more"
		| "more-horizontal"
		| "note"
		| "open"
		| "pencil"
		| "plus"
		| "reading-width"
		| "redo"
		| "refresh"
		| "restore"
		| "rotate"
		| "save"
		| "search"
		| "settings"
		| "sort"
		| "sigma"
		| "squiggly"
		| "strikethrough"
		| "subscript"
		| "superscript"
		| "table"
		| "tag"
		| "text-color"
		| "tools"
		| "trash"
		| "underline"
		| "unfit"
		| "undo"
		| "user"
		| "vault"
		| "wrap"
		| "zoom-in"
		| "zoom-out"
		| "fit-width";

	interface IconProps {
		name: IconName;
		size?: number;
		class?: string;
	}

	let { name, size = 16, class: className = "" }: IconProps = $props();

	const PATHS: Record<IconName, string> = {
		alert: "M12 8v5m0 3h.01M10.3 3.6 2.6 17a2 2 0 0 0 1.7 3h15.4a2 2 0 0 0 1.7-3L13.7 3.6a2 2 0 0 0-3.4 0Z",
		"align-left": "M4 6h16M4 10h10M4 14h16M4 18h10",
		"align-center": "M4 6h16M7 10h10M4 14h16M7 18h10",
		"align-right": "M4 6h16M10 10h10M4 14h16M10 18h10",
		"arrow-right": "M4 12h16M14 6l6 6-6 6",
		bell: "M18 8a6 6 0 1 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9ZM10 21h4",
		book: "M12 6.4C9.7 4.6 6.8 4 3 4.2v14c3.8-.2 6.7.4 9 2.2 2.3-1.8 5.2-2.4 9-2.2v-14c-3.8-.2-6.7.4-9 2.2Zm0 0v14",
		check: "m5 12 4.5 4.5L19 7",
		copy: "M8 8V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-3M5 8h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z",
		calendar: "M8 3v3M16 3v3M4 8h16M5 5h14a1 1 0 0 1 1 1v13H4V6a1 1 0 0 1 1-1ZM8 12h.01M12 12h.01M16 12h.01M8 16h.01M12 16h.01",
		"chevron-down": "m6 9 6 6 6-6",
		"chevron-left": "m15 18-6-6 6-6",
		"chevron-right": "m9 18 6-6-6-6",
		home: "m3 10 9-7 9 7v10a1 1 0 0 1-1 1h-5v-7H9v7H4a1 1 0 0 1-1-1V10Z",
		close: "M18 6 6 18M6 6l12 12",
		code: "m16 18 6-6-6-6M8 6l-6 6 6 6",
		cursor: "M5.5 3.2 18.8 12l-6.2 1.1-2.7 6.1-4.4-16Z",
		database:
			"M3 5a9 3 0 0 1 18 0 9 3 0 0 1-18 0ZM3 5v14a9 3 0 0 0 18 0V5M3 12a9 3 0 0 0 18 0",
		doc: "M6 3.5h7l5 5v12H6zM13 3.5v5h5M9 12h6M9 15h6M9 18h4",
		note: "M6 3.5h7l5 5v12H6zM13 3.5v5h5M9 12h6M9 15h6",
		eye: "M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6ZM12 12c0-2.2 1.8-4 4-4s4 1.8 4 4-1.8 4-4 4-4-1.8-4-4Z",
		"eye-off": "M9.88 9.88a3 3 0 1 0 4.24 4.24M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 11 8 11 8a13.16 13.16 0 0 1-1.67 2.68M6.61 6.61A13.526 13.526 0 0 0 1 12s4 8 11 8a9.74 9.74 0 0 0 5.39-1.61M2 2l20 20",
		"file-pdf": "M6 3.5h7l5 5v12H6zM13 3.5v5h5M8.6 17.5c.9-2.5 1.2-5.4 1.4-7.3.2-1.4 1.4-1.5 1.4-.4 0 1.9-2 6.1-1.7 7.3.2 1 2.1-1 3.4-2.1",
		fit: "M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3",
		folder: "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z",
		"folder-open": "M3 8V7a2 2 0 0 1 2-2h4l2 2h5a2 2 0 0 1 2 2v1M3 9l2.1 8.4A2 2 0 0 0 7 19h11.3a2 2 0 0 0 1.9-1.4L21.5 10H6a2 2 0 0 0-2 1.6L3.3 15",
		gear: "M19.3 14.3a1.6 1.6 0 0 0 .32 1.77l.05.05a1.9 1.9 0 1 1-2.7 2.7l-.05-.05a1.6 1.6 0 0 0-1.77-.32 1.6 1.6 0 0 0-.96 1.47V20a1.9 1.9 0 1 1-3.8 0v-.08a1.6 1.6 0 0 0-1.05-1.47 1.6 1.6 0 0 0-1.77.32l-.05.05a1.9 1.9 0 1 1-2.7-2.7l.05-.05a1.6 1.6 0 0 0 .32-1.77 1.6 1.6 0 0 0-1.47-.96H4a1.9 1.9 0 1 1 0-3.8h.08a1.6 1.6 0 0 0 1.47-1.05 1.6 1.6 0 0 0-.32-1.77l-.05-.05a1.9 1.9 0 1 1 2.7-2.7l.05.05a1.6 1.6 0 0 0 1.77.32h.08A1.6 1.6 0 0 0 10.2 3.4V3a1.9 1.9 0 1 1 3.8 0v.08a1.6 1.6 0 0 0 .96 1.47 1.6 1.6 0 0 0 1.77-.32l.05-.05a1.9 1.9 0 1 1 2.7 2.7l-.05.05a1.6 1.6 0 0 0-.32 1.77v.08a1.6 1.6 0 0 0 1.47.96H21a1.9 1.9 0 1 1 0 3.8h-.08a1.6 1.6 0 0 0-1.59.96ZM12 8.8a3.2 3.2 0 1 0 0 6.4 3.2 3.2 0 1 0 0-6.4Z",
		grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
		hash: "M4 9h16M4 15h16M10 3 8 21M16 3l-2 18",
		highlight:
			"m9 11-6 6v3h9l3-3m22 12-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4",
		squiggly: "M2 12c2.5-3.5 5-3.5 7.5 0s5 3.5 7.5 0 5-3.5 5-3.5",
		image: "M3 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5Zm4 9 3.5-3.5L16 17M8.5 8.5h.01",
		keyboard: "M2.5 5.5h19a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2h-19a2 2 0 0 1-2-2v-13a2 2 0 0 1 2-2ZM6 9h.01M9.5 9h.01M13 9h.01M16.5 9h.01M6 12.2h.01M9.5 12.2h.01M13 12.2h.01M16.5 12.2h.01M8 15h8",
		list: "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01",
		"list-check": "m2.5 6.8 1.7 1.7L8 4.7M11 7h10M2.5 15.8l1.7 1.7L8 13.7M11 16h10",
		"list-ordered": "M10 6h11M10 12h11M10 18h11M3 5h2v4H3M3 13h3l-3 4h3",
		link: "M10 13a5 5 0 0 0 7.07 0l3-3A5 5 0 0 0 13 2.93l-1.72 1.71m2.72 6.36a5 5 0 0 0-7.07 0l-3 3A5 5 0 0 0 11 21.07l1.71-1.71",
		lock: "M5 10h14v10H5zM8 10V7.5a4 4 0 0 1 8 0V10M12 14v2.5",
		maximize: "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z",
		minimize: "M4 12h16",
		more: "M12 5a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4ZM12 12a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4ZM12 19a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4Z",
		"more-horizontal": "M5 12a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4ZM12 12a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4ZM19 12a1.7 1.7 0 1 1 0-3.4 1.7 1.7 0 0 1 0 3.4Z",
		open: "M14 3h7v7M21 3l-9 9M19 14v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5",
		pencil: "M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4 11.5-11.5Z",
		plus: "M12 5v14M5 12h14",
		"reading-width": "M4 5v14M20 5v14M7 12h10M9.5 9.5 7 12l2.5 2.5M14.5 9.5 17 12l-2.5 2.5",
		redo: "m15 14 5-5-5-5M20 9h-9a7 7 0 0 0 0 14h2",
		refresh: "M20 11a8 8 0 0 0-14.3-4.9L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.9L20 16M20 20v-4h-4",
		restore: "M3 12a9 9 0 1 0 3-6.7M3 4v5h5",
		rotate: "M20 12a8 8 0 1 1-2.4-5.7M20 4v5h-5",
		save: "M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2ZM17 21v-8H7v8M7 3v5h8",
		search: "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16ZM21 21l-4.3-4.3",
		settings: "M4 6h16M4 12h16M4 18h16M9 4v4M16 10v4M7 16v4",
		sort: "M7 4v16m0 0-3-3m3 3 3-3M17 20V4m0 0-3 3m3-3 3 3",
		sigma: "M18 4H6l6 8-6 8h12",
		strikethrough: "M4 12h16M8 8a4 4 0 0 1 8 0M8 16a4 4 0 0 0 8 0",
		subscript: "m5 19 6-14 6 14M7.2 14h7.6M17 21h4M19 19v4",
		superscript: "m5 19 6-14 6 14M7.2 14h7.6M17 5h4M19 3v4",
		table: "M3 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5Zm0 5h18M9 3v18M15 3v18",
		tag: "M20.6 13.4 12 22l-9-9V3h10l7.6 7.6a2 2 0 0 1 0 2.8ZM7.5 7.5a1.2 1.2 0 1 1 0-2.4 1.2 1.2 0 0 1 0 2.4Z",
		"text-color": "m5 20 6-16h2l6 16M7.5 14h9M4 20h16",
		tools: "M3 7h18v12H3zM9 7V5.5A2.5 2.5 0 0 1 11.5 3h1A2.5 2.5 0 0 1 15 5.5V7M3 12h18M10 12v2h4v-2",
		trash: "M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",
		underline: "M6 4v7a6 6 0 0 0 12 0V4M4 20h16",
		unfit: "M8 3v3a2 2 0 0 1-2 2H3M16 3v3a2 2 0 0 1 2 2h3M16 21v-3a2 2 0 0 0 2-2h3M8 21v-3a2 2 0 0 0-2-2H3",
		undo: "M9 14 4 9l5-5M4 9h9a7 7 0 0 1 0 14H11",
		user: "M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM4 21a8 8 0 0 1 16 0",
		vault: "M3 4h18v16H3zM8.6 12a3.4 3.4 0 1 0 6.8 0 3.4 3.4 0 0 0-6.8 0ZM12 8.6V7M12 17v-1.6M8.6 12H7M17 12h-1.6M6.5 6.5h2M15.5 6.5h2M6.5 17.5h2M15.5 17.5h2",
		wrap: "M4 6h16M4 12h13a4 4 0 0 1 0 8h-2m0 0-3-3m3 3-3 3M4 18h4",
		"zoom-in": "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16ZM21 21l-4.3-4.3M11 8v6M8 11h6",
		"zoom-out": "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16ZM21 21l-4.3-4.3M8 11h6",
		"fit-width": "M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2M8 12h8M8 12l2-2M8 12l2 2M16 12l-2-2M16 12l-2 2"
	};

	const path = $derived(PATHS[name]);
</script>

<svg
	width={size}
	height={size}
	viewBox="0 0 24 24"
	fill="none"
	stroke="currentColor"
	stroke-width="1.7"
	stroke-linecap="round"
	stroke-linejoin="round"
	aria-hidden="true"
	focusable="false"
	class={className}
>
	<path d={path} />
</svg>

<!-- Named icon components for convenience -->
<script lang="ts" module>
	export function createIcon(name: IconName) {
		return (props: Omit<IconProps, "name"> & { class?: string }) => {
			return {
				name,
				...props
			};
		};
	}
</script>