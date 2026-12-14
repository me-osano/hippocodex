/**
 * Local identity and workspace metadata. This is identity, not authentication:
 * it never leaves the device and has no credential or network flow.
 */

export const DEFAULT_ACCOUNT_NAME = "User";
export const DEFAULT_WORKSPACE_ID = "default";
export const DEFAULT_WORKSPACE_NAME = "Personal";
export const UNTITLED_WORKSPACE_NAME = "Untitled workspace";
export const MAX_NAME_LENGTH = 40;
export const MAX_AVATAR_BYTES = 512 * 1024;
export const IDENTITY_STORAGE_KEY = "hippocodex.identity.v1";

export interface LocalAccount {
  username: string;
  avatarDataUrl: string | null;
}

export interface LocalWorkspace {
  id: string;
  name: string;
  isDefault: boolean;
  encrypted: boolean;
  locked: boolean;
}

export type Workspace = LocalWorkspace;

export interface LocalIdentity {
  account: LocalAccount;
  workspaces: LocalWorkspace[];
  activeWorkspaceId: string;
}

const WORKSPACE_ID_PATTERN = /^[A-Za-z0-9_-]{1,64}$/;

const AVATAR_PATTERN = /^data:image\/(png|jpeg|webp);base64,([A-Za-z0-9+/]+={0,2})$/;

export function normalizeName(value: unknown, fallback: string): string {
  if (typeof value !== "string") return fallback;
  const collapsed = value.trim().replace(/\s+/g, " ");
  if (!collapsed) return fallback;
  return collapsed.slice(0, MAX_NAME_LENGTH);
}

export function normalizeUsername(value: unknown): string {
  const name = normalizeName(value, DEFAULT_ACCOUNT_NAME);
  // Stored identities from before the rename carry the old default.
  return name.toLowerCase() === "local user" ? DEFAULT_ACCOUNT_NAME : name;
}

export function normalizeWorkspaceName(value: unknown): string {
  return normalizeName(value, UNTITLED_WORKSPACE_NAME);
}

/** Approximate the decoded size without creating another large string. */
function base64ByteLength(encoded: string): number {
  const padding = encoded.endsWith("==") ? 2 : encoded.endsWith("=") ? 1 : 0;
  return Math.floor((encoded.length * 3) / 4) - padding;
}

/** Only small PNG/JPEG/WebP data URLs are accepted as profile pictures. */
export function normalizeAvatarDataUrl(value: unknown): string | null {
  if (typeof value !== "string" || value.length > MAX_AVATAR_BYTES * 2) return null;
  const match = AVATAR_PATTERN.exec(value);
  if (!match || base64ByteLength(match[2]) > MAX_AVATAR_BYTES) return null;
  return value;
}

export function defaultWorkspace(): LocalWorkspace {
  return {
    id: DEFAULT_WORKSPACE_ID,
    name: DEFAULT_WORKSPACE_NAME,
    isDefault: true,
    encrypted: false,
    locked: false,
  };
}

export function defaultIdentity(): LocalIdentity {
  return {
    account: { username: DEFAULT_ACCOUNT_NAME, avatarDataUrl: null },
    workspaces: [defaultWorkspace()],
    activeWorkspaceId: DEFAULT_WORKSPACE_ID,
  };
}

function normalizeWorkspaces(value: unknown): LocalWorkspace[] {
  if (!Array.isArray(value)) return [defaultWorkspace()];
  const seen = new Set<string>();
  const workspaces: LocalWorkspace[] = [];
  for (const item of value) {
    if (!item || typeof item !== "object") continue;
    const record = item as Partial<LocalWorkspace>;
    if (
      typeof record.id !== "string" ||
      !WORKSPACE_ID_PATTERN.test(record.id) ||
      seen.has(record.id)
    ) {
      continue;
    }
    seen.add(record.id);
    const encrypted = record.encrypted === true;
    workspaces.push({
      id: record.id,
      name: normalizeWorkspaceName(record.name),
      isDefault: record.isDefault === true,
      encrypted,
      // A missing lock flag on an encrypted workspace must fail closed.
      locked: encrypted && record.locked !== false,
    });
  }
  if (workspaces.length === 0) return [defaultWorkspace()];
  if (!workspaces.some((workspace) => workspace.isDefault)) {
    workspaces[0] = { ...workspaces[0], isDefault: true };
  }
  return workspaces;
}

export function normalizeIdentity(value: unknown): LocalIdentity {
  if (!value || typeof value !== "object") return defaultIdentity();
  const record = value as Partial<LocalIdentity>;
  const account =
    record.account && typeof record.account === "object" ? record.account : undefined;
  const workspaces = normalizeWorkspaces(record.workspaces);
  const active = workspaces.some((workspace) => workspace.id === record.activeWorkspaceId)
    ? (record.activeWorkspaceId as string)
    : (workspaces.find((workspace) => workspace.isDefault) ?? workspaces[0]).id;
  return {
    account: {
      username: normalizeUsername(account?.username),
      avatarDataUrl: normalizeAvatarDataUrl(account?.avatarDataUrl),
    },
    workspaces,
    activeWorkspaceId: active,
  };
}

export function activeWorkspace(identity: LocalIdentity): LocalWorkspace {
  return (
    identity.workspaces.find((workspace) => workspace.id === identity.activeWorkspaceId) ??
    identity.workspaces.find((workspace) => workspace.isDefault) ??
    identity.workspaces[0] ??
    defaultWorkspace()
  );
}

export function readIdentity(): LocalIdentity {
  try {
    const raw = window.localStorage.getItem(IDENTITY_STORAGE_KEY);
    if (!raw) return defaultIdentity();
    return normalizeIdentity(JSON.parse(raw));
  } catch {
    return defaultIdentity();
  }
}

export function persistIdentity(identity: LocalIdentity): void {
  try {
    window.localStorage.setItem(IDENTITY_STORAGE_KEY, JSON.stringify(identity));
  } catch {
    // Storage may be unavailable; the in-memory identity still applies.
  }
}
