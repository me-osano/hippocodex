# Security & privacy

## Posture

Offline-first, no accounts, no telemetry, no network in core flows. The only
outbound traffic ever planned is an **opt-in, off-by-default** manual update
check (GitHub releases). Threat model priority #1 is not a network attacker —
it is a **malicious or corrupt document file** the user opens.

## Reporting a vulnerability

Do not open a public issue for security reports. Use GitHub Private
Vulnerability Reporting (Security → Advisories → Report a vulnerability)
or contact the maintainer privately via their GitHub profile; include a
reproduction (malformed file/bundle) if you have one — parser crashes on
crafted documents are in scope. This section is inert until the repo is
public; enabling private reporting is part of the M5 release checklist.

## Supported versions

Only the latest release receives fixes. Older databases migrate forward
in place on open; a database stamped with a *newer* schema than the
build is refused rather than rewritten. Export a Hippobundle backup
before upgrading anyway — migration is tested, backups are the recovery
path if it fails. (H SECURITY.md pattern, adapted.)

## Hostile-document rules (non-negotiable)

| Rule | Detail | Lineage |
|---|---|---|
| Caps everywhere | Input ≤128 MiB default, output ≤200 MiB; page/file/part counts capped; ZIP parts ≤8 MiB with node/size caps | v1 tools/zipguard |
| Guarded ZIP preflight | Central-directory scan + part allowlist *before* decompressing anything; path-traversal entries rejected | v1 `zipguard` |
| Pixel budgets | Per-render-job max pixels; a 500%-zoom map renders as soft page + sharp visible tiles, never a full-page mega-bitmap | K tiles + v1 scheduler |
| Note document caps | body_json ≤2 MiB (store-enforced, JSON-object validated); engine caps on import/transactions: ≤10k nodes, nesting ≤128, tables ≤256×64 (NOTESEDITOR §10) | ADR-0004 |
| Off-thread + quarantined | Parse/render/index on workers under `catch_unwind` + timeouts; 2 panics → document quarantined with a visible error | K worker pool |
| Hayro robustness honesty | Hayro admits remaining timeout/OOM paths on untrusted input — caps and worker isolation are load-bearing, fuzzing is mandatory (TESTING.md) | hayro README |
| Sanitised Markdown | HTML allow-list (K `kitab-md` pattern: no scripts, safe link schemes); remote images off unless user opts in | K |
| No JS execution, ever | PDF JavaScript actions are never run; annotations are data, rendered as overlays | both |
| Destination guards | Writes refuse targets inside workspace/blob trees; exports always create new files | v1 |

## Secrets

- PDF passwords: OS credential store only (DPAPI/Keychain/libsecret via a
  small leaf crate). Never in SQLite, backups, bundles, logs, or crash dumps.
- Vault keys (P2): Argon2id-wrapped data key, XChaCha20-Poly1305 blobs,
  key-loss = data loss, stated plainly in UX. Nothing crypto lands before
  its test plan (known-answer tests, wrong-password, tamper cases).
- Signing keys (P2, if ever): referenced by path/env, never copied into the
  workspace; CLI takes `--key-password-env`, not plaintext flags (K pattern).

## Supply chain

- `cargo deny` in CI: licences (MIT/Apache allowlist), bans, yanked,
  git-source policy, **and advisories** (Kitab's CI omits advisories — we
  do not). `multiple-versions` warns; advisories fail.
- `cargo audit` equivalent coverage is via deny; no Dependabot-less drift —
  enable Dependabot (v1 TODO) from the first GitHub remote.
- No fetch-scripts downloading binaries (v1's pinned+hashed `fetch-pdfium.sh`
  was good hygiene for a bad necessity; pure-Rust deps remove the need).
- Fuzz targets are owed (M6): parse/render entry points first, nightly
  campaigns with committed corpus (see TESTING.md). Until campaigns run,
  coverage claims must say compile-only where that is all that exists
  (H's honesty rule — their campaigns are manual today, ours are absent).
- Releases: SHA-256 sums for every artifact; signed updater only once key
  custody is documented (RELEASING.md). Unsigned ≠ silent: README states it.

## Licence clean-room (legal posture, not legal advice)

- v2 is **MIT OR Apache-2.0** (ADR-0002). Hayro, lopdf, GPUI, gpui-pdf (MIT)
  are compatible. MuPDF (AGPL) is excluded from the shipped binary for this
  reason, not just build reasons.
- **Kitab (AGPL-3.0) is a design reference only.** No code, test fixtures
  with creative content, or long identifiers copied over; patterns are
  reimplemented from the docs/behaviour. When in doubt: write it fresh and
  note the Kitab *pattern name* in a comment, nothing more.
- Hippocodex v1 code (MIT/Apache) may be ported, attributed per its licence.

## Privacy statements to keep true

Update check off by default; no analytics SDKs; library search indexes only
local files; “Convert/export” never uploads. Any future network feature
(remote images, OCSP) needs a PRIVACY.md entry *before* it ships.
