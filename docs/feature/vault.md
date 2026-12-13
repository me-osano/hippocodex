# Encrypted vaults

A workspace can be encrypted at rest with a passphrase. Everything
about it — database (SQLCipher) and stored files (ChaCha20-Poly1305
blobs) — is unreadable without the passphrase. Keys never leave the
device; there is no account or recovery service.

## Creating an encrypted workspace

**Add workspace** → enable encryption → set a passphrase (min.
12 characters). You can also encrypt the active workspace later from
Settings → Workspaces; conversion is resumable if interrupted.

## Locking and unlocking

- The sidebar lock button (or relaunching) shows the unlock screen;
  the library stays hidden until the passphrase is supplied.
- Locking wipes session-decrypted temporary blobs immediately.
- **Change passphrase** lives in Settings → Workspaces (vault
  section) for the active encrypted workspace.

## What to know

- The passphrase is the only key: losing it loses the workspace
  (the envelope is Argon2id-wrapped on disk in `vault.json`).
- Bundles exported from an encrypted workspace can be passphrase-
  protected independently; a whole-library export always respects
  the workspace encryption state at export time.
- Switching workspaces re-locks the previous vault automatically.

## Where things live

`crates/storage/src/vault.rs` (envelope, HKDF subkeys, blob
framing), desktop vault lifecycle in `app/desktop/src-tauri/src/lib.rs`
(unlock/lock/convert commands, locked placeholder storage); design
reference in `../LIBRARY.md` §11.7.
