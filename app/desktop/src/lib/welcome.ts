import welcomeMarkdown from "../../../../docs/Welcome.md?raw";

/**
 * The welcome note shipped with every workspace: the repo-root
 * Welcome.md is bundled into the app by Vite (?raw) and seeded as a
 * regular note (deterministic id) the first time a workspace opens
 * unlocked, so it is distributed with the app yet editable/deletable
 * like any other note afterwards.
 */
export const WELCOME_NOTE_ID = "welcome";
export const WELCOME_MARKDOWN: string = welcomeMarkdown;
