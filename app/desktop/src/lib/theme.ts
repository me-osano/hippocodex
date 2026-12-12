/**
 * Appearance state. The six palettes live in styles/app.css; this module keeps the
 * IDs, storage key and pre-paint behaviour in sync with the reference build.
 */

export type ThemeId = "light" | "dark" | "amoled" | "paper" | "darkish" | "whitish";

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
    description: "Clean and minimal.",
    color: "#ffffff",
    swatch: { bg: "#ffffff", surface: "#f7f7f7", ink: "#141414", accent: "#262626" },
  },
  {
    id: "dark",
    label: "Dark",
    description: "Muted graphite with a pearl highlight.",
    color: "#16171b",
    swatch: { bg: "#16171b", surface: "#121316", ink: "#dcdfe5", accent: "#dcdfe5" },
  },
  {
    id: "amoled",
    label: "AMOLED black",
    description: "True black with a void violet highlight.",
    color: "#000000",
    swatch: { bg: "#000000", surface: "#07050d", ink: "#f5f1ff", accent: "#b48cff" },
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
  {
    id: "whitish",
    label: "Whitish",
    description: "Bright neutral surfaces with an ink highlight.",
    color: "#ffffff",
    swatch: { bg: "#ffffff", surface: "#f8f8f9", ink: "#18181b", accent: "#18181b" },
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
}

export const DEFAULT_APPEARANCE: Appearance = {
  theme: "dark",
  reduceEffects: false,
  showTabs: false,
  tabSession: "clear",
  tabContainers: "individual",
  tabBorders: "focused",
};

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && THEME_OPTIONS.some((option) => option.id === value);
}

export function normalizeThemeId(value: unknown): ThemeId {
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
