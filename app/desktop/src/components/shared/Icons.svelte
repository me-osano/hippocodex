<script lang="ts">
	import {
		AlignCenterHorizontal,
		AlignCenterVertical,
		AlignEndVertical,
		AlignLeft,
		AlignRight,
		AlignStartVertical,
		ArrowRight,
		ArrowUpDown,
		Bell,
		BookOpen,
		Briefcase,
		Calendar,
		Check,
		ChevronDown,
		ChevronLeft,
		ChevronRight,
		ChevronUp,
		Clock,
		Code,
		Copy,
		Database,
		Ellipsis,
		EllipsisVertical,
		ExternalLink,
		Eye,
		EyeOff,
		FileText,
		Folder,
		FolderOpen,
		Hash,
		Highlighter,
		House,
		Image as ImageIcon,
		Keyboard,
		LayoutGrid,
		Link,
		Library,
	List,
		ListChecks,
		ListFilter,
		ListOrdered,
		Lock,
		Minus,
	MousePointer2,
		NotebookText,
		PanelLeft,
	Pencil,
		Plus,
	Presentation,
		Redo,
		RefreshCw,
		RotateCcw,
		RotateCw,
		Save,
		Search,
		Settings,
		Sigma,
		SlidersHorizontal,
		Strikethrough,
		Subscript,
		Superscript,
		Table,
		Tag,
		Trash2,
		TriangleAlert,
		Undo,
		Underline,
		User,
		Vault,
		WrapText,
		X,
		ZoomIn,
		ZoomOut,
	} from "@lucide/svelte";

	export type IconName =
		| "alert"
		| "align-bottom"
		| "align-center"
		| "align-left"
		| "align-middle"
		| "align-right"
		| "align-top"
		| "arrow-right"
		| "bell"
		| "book"
		| "check"
		| "copy"
		| "calendar"
		| "chevron-down"
		| "chevron-left"
		| "chevron-right"
		| "chevron-up"
		| "clock"
		| "close"
		| "code"
		| "cursor"
		| "database"
		| "doc"
		| "eye"
		| "eye-off"
		| "file-pdf"
		| "filter"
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
		| "library"
		| "list"
		| "list-check"
		| "list-ordered"
		| "link"
		| "lock"
		| "maximize"
		| "minus"
		| "minimize"
		| "more"
		| "more-horizontal"
		| "note"
		| "open"
		| "panel-left"
		| "panel-hide"
		| "panel-show"
		| "pencil"
		| "plus"
		| "presentation"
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

	// Lucide-backed names (the vast majority): same names as before, so
	// call sites are untouched. Stroke width stays 1.7 to preserve the
	// app's existing visual weight (Lucide defaults to 2).
	const LUCIDE: Partial<Record<IconName, typeof TriangleAlert>> = {
		alert: TriangleAlert,
		"align-bottom": AlignEndVertical,
		"align-center": AlignCenterHorizontal,
		"align-left": AlignLeft,
		"align-middle": AlignCenterVertical,
		"align-right": AlignRight,
		"align-top": AlignStartVertical,
		"arrow-right": ArrowRight,
		bell: Bell,
		book: BookOpen,
		check: Check,
		copy: Copy,
		calendar: Calendar,
		"chevron-down": ChevronDown,
		"chevron-left": ChevronLeft,
		"chevron-right": ChevronRight,
		"chevron-up": ChevronUp,
		clock: Clock,
		close: X,
		code: Code,
		cursor: MousePointer2,
		database: Database,
		doc: FileText,
		note: NotebookText,
		eye: Eye,
		"eye-off": EyeOff,
		filter: ListFilter,
		folder: Folder,
		"folder-open": FolderOpen,
		gear: Settings,
		grid: LayoutGrid,
		hash: Hash,
		home: House,
		highlight: Highlighter,
		image: ImageIcon,
		keyboard: Keyboard,
		library: Library,
		list: List,
		"list-check": ListChecks,
		"list-ordered": ListOrdered,
		link: Link,
		lock: Lock,
		minus: Minus,
		more: EllipsisVertical,
		"more-horizontal": Ellipsis,
		open: ExternalLink,
		"panel-left": PanelLeft,
		pencil: Pencil,
		plus: Plus,
		presentation: Presentation,
		redo: Redo,
		refresh: RefreshCw,
		restore: RotateCcw,
		rotate: RotateCw,
		save: Save,
		search: Search,
		settings: SlidersHorizontal,
		sort: ArrowUpDown,
		sigma: Sigma,
		strikethrough: Strikethrough,
		subscript: Subscript,
		superscript: Superscript,
		table: Table,
		tag: Tag,
		tools: Briefcase,
		trash: Trash2,
		underline: Underline,
		undo: Undo,
		user: User,
		vault: Vault,
		wrap: WrapText,
		"zoom-in": ZoomIn,
		"zoom-out": ZoomOut,
	};

	// Bespoke glyphs with no Lucide equivalent (or where ours is the
	// established look): kept as hand-drawn single paths.
	const PATHS: Partial<Record<IconName, string>> = {
		"file-pdf":
			"M6 3.5h7l5 5v12H6zM13 3.5v5h5M8.6 17.5c.9-2.5 1.2-5.4 1.4-7.3.2-1.4 1.4-1.5 1.4-.4 0 1.9-2 6.1-1.7 7.3.2 1 2.1-1 3.4-2.1",
		fit: "M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3",
		unfit: "M8 3v3a2 2 0 0 1-2 2H3M16 3v3a2 2 0 0 1 2 2h3M16 21v-3a2 2 0 0 0 2-2h3M8 21v-3a2 2 0 0 0-2-2H3",
		"fit-width":
			"M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2M8 12h8M8 12l2-2M8 12l2 2M16 12l-2-2M16 12l-2 2",
		maximize: "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z",
		minimize: "M4 12h16",
		"reading-width":
			"M4 5v14M20 5v14M7 12h10M9.5 9.5 7 12l2.5 2.5M14.5 9.5 17 12l-2.5 2.5",
		squiggly: "M2 12c2.5-3.5 5-3.5 7.5 0s5 3.5 7.5 0 5-3.5 5-3.5",
		"text-color": "m5 20 6-16h2l6 16M7.5 14h9M4 20h16",
		// Note-list panel toggles: hide = |<- (bar at the panel edge,
		// arrow pointing into it), show = ->| (mirror image).
		"panel-hide": "M21 12H7m4-4-4 4 4 4M3 4v16",
		"panel-show": "M3 12h14m-4-4 4 4-4 4M21 4v16",
	};
</script>

{#if LUCIDE[name]}
	{@const LucideIcon = LUCIDE[name] as typeof TriangleAlert}
	<LucideIcon {size} strokeWidth={1.7} class={className} aria-hidden="true" />
{:else}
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
		<path d={PATHS[name]} />
	</svg>
{/if}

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
