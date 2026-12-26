# ADR-0003: Content-addressed blobs + SQLite/FTS5; vault deferred

Status: accepted.

## Decision

- Library storage = **content-addressed blob store** (SHA-256) +
  **one SQLite DB per workspace** (documents, state, notes, marks) with
  **FTS5** maintained transactionally with `page_texts`.
- Portable backup = versioned **Hippobundle** (manifest + verified blobs),
  encryption layered on later as a format version, not a DB coupling.
- **Encrypted vault workspaces are deferred to P2** (FEATURES.md), despite
  v1 having shipped them. No SQLCipher, no custom crypto in M1–M4.

## Rationale

- v1 proved the model (immutable originals, dedupe, disposable index,
  10k-doc search at 198 ms measured). The rebuild keeps the proven part.
- Vault crypto in v1 was specced well (Argon2id-wrapped key, ChaCha20-
  Poly1305 blobs) but shipping it in a rewrite's first release multiplies
  the audit surface before the plain store has earned trust. Deferral is
  sequencing, not abandonment: DATA_MODEL.md reserves the workspace-level
  plain/encrypted split so adding vaults later is additive.

## Consequences / obligations carried forward

- Forward-only migrations + per-version snapshot tests from schema v1
  (right-sized where v1 drifted: doc claims must be generated from the
  schema constant, not hand-typed).
- Bundle import is all-or-nothing with hash verification (SECURITY.md).
- Re-entry criteria for vaults: plain store stable ≥1 release + dedicated
  crypto test plan (known-answer, tamper, wrong-passphrase, key-loss UX).
