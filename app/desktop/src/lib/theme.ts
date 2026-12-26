/**
 * Appearance state. The seven palettes live in styles/app.css; this module keeps the
 * IDs, storage key and pre-paint behaviour in sync with the reference build.
 */

export type ThemeId =
  | "light"
  | "dark"
  | "hippocodex"
  | "matte-lavish"
  | "pure-black"
  | "paper"
  | "darkish";

export const APPEARANCE_STORAGE_KEY = "hippocodex.appearance.v1";

export interface ThemeSwatch {
  bg: string;
  surface: string;
  ink: string;
  accent: string;
}

export interface ThemeOption {
  id: ThemeId;
  label: string;
  description: string;
  color: string;
  swatch: ThemeSwatch;
}

/** The only theme catalog. The pre-paint script mirrors these IDs and colors. */
export const THEME_OPTIONS: readonly ThemeOption[] = [
  {
    id: "light",
    label: "Light",
    description: "Bright neutral surfaces with an ink highlight.",
    color: "#ffffff",
    swatch: { bg: "#ffffff", surface: "#f8f8f9", ink: "#18181b", accent: "#18181b" },
  },
  {
    id: "dark",
    label: "Dark",
    description: "Muted graphite with a pearl highlight.",
    color: "#16171b",
    swatch: { bg: "#16171b", surface: "#121316", ink: "#dcdfe5", accent: "#dcdfe5" },
  },
  {
    id: "hippocodex",
    label: "Hippocodex",
    description: "Obsidian plum — the Hippocodex brand palette: deep violet surfaces, lavender highlights, teal for search and indexing status.",
    color: "#1b102b",
    swatch: { bg: "#1b102b", surface: "#302044", ink: "#f5f0ff", accent: "#a98cff" },
  },
  {
    id: "matte-lavish",
    label: "Matte lavish",
    description: "Matte true black with a lavish violet highlight.",
    color: "#000000",
    swatch: { bg: "#000000", surface: "#07050d", ink: "#f5f1ff", accent: "#b48cff" },
  },
  {
    id: "pure-black",
    label: "Pure black",
    description: "True black, neutral monochrome.",
    color: "#000000",
    swatch: { bg: "#000000", surface: "#050505", ink: "#f5f5f5", accent: "#f5f5f5" },
  },
  {
    id: "paper",
    label: "Paper",
    description: "Calm daylight reading palette.",
    color: "#f5f2ea",
    swatch: { bg: "#f5f2ea", surface: "#efebe1", ink: "#292721", accent: "#2f6b63" },
  },
  {
    id: "darkish",
    label: "Darkish",
    description: "Easy on the eyes.",
    color: "#15161a",
    swatch: { bg: "#15161a", surface: "#1c1e24", ink: "#ececf1", accent: "#a9c7ff" },
  },
];

export type TabSessionMode = "clear" | "restore";
export type TabContainerMode = "individual" | "grouped";
export type TabBorderMode = "focused" | "all";

export interface Appearance {
  theme: ThemeId;
  reduceEffects: boolean;
  showTabs: boolean;
  tabSession: TabSessionMode;
  tabContainers: TabContainerMode;
  tabBorders: TabBorderMode;
  resumeReading: boolean;
  /** OCR language code (tessdata stem, e.g. "eng"); displayed as "English (en-US)" in UI. See docs/OCR.md. */
  ocrLanguage: string;
  /** Check for app updates on startup (default off: offline-first). */
  autoUpdateCheck: boolean;
}

export const DEFAULT_APPEARANCE: Appearance = {
  theme: "dark",
  reduceEffects: false,
  showTabs: false,
  tabSession: "clear",
  tabContainers: "individual",
  tabBorders: "focused",
  resumeReading: true,
  ocrLanguage: "eng",
  autoUpdateCheck: false,
};

/** Editor defaults for created notes (Settings → Editor). Consumed by
 * the Notes workspace; persisted locally like Appearance. */
export type NoteFontFamily =
  | "system"
  | "serif"
  | "sans"
  | "mono"
  | "handwriting"
  | "inter"
  | "geist"
  | "manrope"
  | "google-sans";
export type NoteDefaultMode = "editing" | "reading";
export type ReadingWidth = "comfortable" | "wide" | "full";
/** Light/dark page surface for Word and Excel previews (previous-build
 *  Reading settings: "Word document background" / "Excel sheet background"). */
export type DocumentSurfaceTheme = "light" | "dark";

export const DOCUMENT_SURFACE_OPTIONS: Array<{ value: DocumentSurfaceTheme; label: string }> = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

export const READING_WIDTHS: Record<ReadingWidth, string> = {
  comfortable: "896px",
  wide: "1152px",
  full: "100%",
};

export interface NotesSettings {
  showNoteListByDefault: boolean;
  /** Hairline divider under a note's opening heading (title block). */
  showTitleDivider: boolean;
  /** Floating table-of-contents button/panel in the note editor. */
  showTableOfContents: boolean;
  autosave: boolean;
  /** Pause after the last keystroke before an autosave runs (ms). */
  autosaveDelayMs: number;
  typewriterMode: boolean;
  maxVersions: number;
  fontFamily: NoteFontFamily;
  fontSize: number;
  lineHeight: number;
  /** Trailing space below the last line in the note editor (px).
   *  Typewriter mode adds its own half-viewport padding on top. */
  bottomPadding: number;
  tableCornerRadius: number;
  defaultMode: NoteDefaultMode;
  tabSize: number;
  readingWidth: ReadingWidth;
  wordDocumentTheme: DocumentSurfaceTheme;
  sheetDocumentTheme: DocumentSurfaceTheme;
}

export const NOTES_SETTINGS_STORAGE_KEY = "hippocodex.notes-settings.v1";

export const DEFAULT_NOTES_SETTINGS: NotesSettings = {
  showNoteListByDefault: true,
  showTitleDivider: false,
  showTableOfContents: true,
  autosave: false,
  autosaveDelayMs: 1000,
  typewriterMode: false,
  maxVersions: 25,
  fontFamily: "system",
  fontSize: 13,
  lineHeight: 1.5,
  bottomPadding: 72,
  tableCornerRadius: 4,
  defaultMode: "editing",
  tabSize: 2,
  readingWidth: "comfortable",
  wordDocumentTheme: "light",
  sheetDocumentTheme: "light",
};

/** Lists and tables sit this much tighter than the body line
 *  spacing (the user-facing `lineHeight` setting, which is the
 *  default body spacing). Floored at 1 so a tight body setting
 *  never crushes list/table text. */
export const COMPACT_LINE_HEIGHT_DELTA = 0.2;

export function compactLineHeight(bodyLineHeight: number): number {
	return Math.round(Math.max(1, bodyLineHeight - COMPACT_LINE_HEIGHT_DELTA) * 100) / 100;
}

function clampNumber(value: unknown, fallback: number, min: number, max: number): number {
  const n = typeof value === "number" && Number.isFinite(value) ? value : fallback;
  return Math.min(max, Math.max(min, n));
}

export function readNotesSettings(): NotesSettings {
  try {
    const raw = window.localStorage.getItem(NOTES_SETTINGS_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_NOTES_SETTINGS };
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return { ...DEFAULT_NOTES_SETTINGS };
    const value = parsed as Partial<NotesSettings>;
    const families: NoteFontFamily[] = [
      "system",
      "serif",
      "sans",
      "mono",
      "handwriting",
      "inter",
      "geist",
      "manrope",
      "google-sans",
    ];
    const modes: NoteDefaultMode[] = ["editing", "reading"];
    const widths: ReadingWidth[] = ["comfortable", "wide", "full"];
    return {
      showNoteListByDefault: value.showNoteListByDefault !== false,
      showTitleDivider: value.showTitleDivider === true,
      showTableOfContents: value.showTableOfContents !== false,
      autosave: value.autosave === true,
      autosaveDelayMs: Math.round(
        clampNumber(value.autosaveDelayMs, DEFAULT_NOTES_SETTINGS.autosaveDelayMs, 100, 10000),
      ),
      typewriterMode: value.typewriterMode === true,
      maxVersions: Math.round(clampNumber(value.maxVersions, DEFAULT_NOTES_SETTINGS.maxVersions, 1, 100)),
      fontFamily: families.includes(value.fontFamily as NoteFontFamily)
        ? (value.fontFamily as NoteFontFamily)
        : DEFAULT_NOTES_SETTINGS.fontFamily,
      fontSize: clampNumber(value.fontSize, DEFAULT_NOTES_SETTINGS.fontSize, 10, 24),
      lineHeight: clampNumber(value.lineHeight, DEFAULT_NOTES_SETTINGS.lineHeight, 1, 2.5),
      bottomPadding: Math.round(
        clampNumber(value.bottomPadding, DEFAULT_NOTES_SETTINGS.bottomPadding, 0, 240),
      ),
      tableCornerRadius: Math.round(
        clampNumber(value.tableCornerRadius, DEFAULT_NOTES_SETTINGS.tableCornerRadius, 0, 20),
      ),
      defaultMode: modes.includes(value.defaultMode as NoteDefaultMode)
        ? (value.defaultMode as NoteDefaultMode)
        : DEFAULT_NOTES_SETTINGS.defaultMode,
      tabSize: Math.round(clampNumber(value.tabSize, DEFAULT_NOTES_SETTINGS.tabSize, 2, 8)),
      readingWidth: widths.includes(value.readingWidth as ReadingWidth)
        ? (value.readingWidth as ReadingWidth)
        : DEFAULT_NOTES_SETTINGS.readingWidth,
      wordDocumentTheme:
        value.wordDocumentTheme === "dark" ? "dark" : DEFAULT_NOTES_SETTINGS.wordDocumentTheme,
      sheetDocumentTheme:
        value.sheetDocumentTheme === "dark" ? "dark" : DEFAULT_NOTES_SETTINGS.sheetDocumentTheme,
    };
  } catch {
    return { ...DEFAULT_NOTES_SETTINGS };
  }
}

export function persistNotesSettings(settings: NotesSettings): void {
  try {
    window.localStorage.setItem(NOTES_SETTINGS_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Storage may be unavailable; the in-memory choice still applies.
  }
}

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && THEME_OPTIONS.some((option) => option.id === value);
}

/** Stored prefs from before the theme renames (Whitish -> Light,
 * AMOLED black -> Matte lavish) migrate instead of resetting. */
const LEGACY_THEME_IDS: Record<string, ThemeId> = {
  whitish: "light",
  amoled: "matte-lavish",
};

export function normalizeThemeId(value: unknown): ThemeId {
  if (typeof value === "string" && value in LEGACY_THEME_IDS) return LEGACY_THEME_IDS[value];
  return isThemeId(value) ? value : DEFAULT_APPEARANCE.theme;
}

export function themeColor(theme: ThemeId): string {
  return THEME_OPTIONS.find((option) => option.id === theme)?.color ?? "#16171b";
}

export function nextTheme(theme: ThemeId): ThemeId {
  const index = THEME_OPTIONS.findIndex((option) => option.id === theme);
  return THEME_OPTIONS[(index + 1) % THEME_OPTIONS.length].id;
}

export function readAppearance(): Appearance {
  try {
    const raw = window.localStorage.getItem(APPEARANCE_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_APPEARANCE };
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return { ...DEFAULT_APPEARANCE };
    const value = parsed as Partial<Appearance>;
    return {
      theme: normalizeThemeId(value.theme),
      reduceEffects: value.reduceEffects === true,
      showTabs: value.showTabs === true,
      tabSession: value.tabSession === "restore" ? "restore" : "clear",
      tabContainers: value.tabContainers === "grouped" ? "grouped" : "individual",
      tabBorders: value.tabBorders === "all" ? "all" : "focused",
      resumeReading: value.resumeReading !== false,
      ocrLanguage:
        typeof value.ocrLanguage === "string" && /^[a-z][a-z_]{0,19}$/.test(value.ocrLanguage)
          ? value.ocrLanguage
          : "eng",
      autoUpdateCheck: value.autoUpdateCheck === true,
    };
  } catch {
    return { ...DEFAULT_APPEARANCE };
  }
}

export function persistAppearance(appearance: Appearance): void {
  try {
    window.localStorage.setItem(APPEARANCE_STORAGE_KEY, JSON.stringify(appearance));
  } catch {
    // Storage may be unavailable; the in-memory choice still applies.
  }
}

export function applyAppearance(appearance: Appearance): void {
  const theme = normalizeThemeId(appearance.theme);
  document.documentElement.dataset.theme = theme;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) meta.content = themeColor(theme);
  if (appearance.reduceEffects) document.documentElement.dataset.reduceEffects = "true";
  else delete document.documentElement.dataset.reduceEffects;
}
