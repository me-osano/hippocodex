# Security policy

Hippocodex is pre-1.0 software handling personal documents entirely
on-device. This file says how to report vulnerabilities and what the
trust boundaries actually are — residual risks are named, not hidden.

## Reporting a vulnerability

Please do **not** open a public issue for security reports. Use
GitHub Private Vulnerability Reporting on this repository
(Security → Advisories → Report a vulnerability), or contact the
maintainer privately through their GitHub profile. Include a
reproduction (malformed file, bundle, or steps) if you have one;
parser crashes on crafted documents are in scope.

## Supported versions

Only the latest release receives fixes. Older databases are migrated
in place on open (`crates/storage/src/schema.rs::migrate`); a database
stamped with a *newer* schema than the build is refused rather than
rewritten. Export a Hippobundle backup before upgrading anyway —
migration is tested, but backups are the recovery path if it fails.

## Trust boundaries

- **Untrusted input:** every imported file (PDF via PDFium/lopdf,
  Office/EPUB ZIP packages, images, CSV/HTML) is parsed as hostile.
  ZIP packages are validated before inflation and inflated parts are
  size-capped (`crates/document/src/zipguard.rs`); bundle imports are
  allow-listed by entry name and verified by content hash
  (`crates/operations/src/bundle.rs`).
- **Webview boundary:** the frontend never chooses filesystem paths
  for managed data — it sends content-hash IDs and bounded text over
  IPC. The `pdfpage://`, `hippodoc://`, and `hippo-attach://`
  protocols serve only already-approved, validated resources. The
  CSP is `default-src 'self'` with `script-src 'self'`
  (`style-src 'unsafe-inline'` remains — a known, accepted gap).
  Markdown rendering passes through DOMPurify before reaching
  `{@html}` sinks.
- **Encryption:** vaults use SQLCipher plus whole-blob
  XChaCha20-Poly1305 under a random data key wrapped with
  Argon2id-derived keys (`crates/storage/src/vault.rs`); encrypted
  Hippobundles use the same primitives
  (`crates/operations/src/crypto.rs`). Blob filenames remain content
  hashes or keyed opaque IDs — a documented metadata limit.
- **Updates:** the Tauri updater verifies minisign signatures and is
  manual/opt-in (no startup check by default). Losing the signing
  key permanently prevents updates for shipped installs (see
  `docs/RELEASING.md`).
- **Known gaps:** CI audits dependencies (`cargo audit`) and compiles
  the libFuzzer targets in `fuzz/` (zipguard, Office/EPUB parsers,
  search query, envelopes) on nightly, but fuzzing campaigns are run
  manually — compile coverage is not campaign coverage. Native
  fetches are pinned by SHA-256 (`scripts/fetch-pdfium.sh`,
  `scripts/fetch-tesseract.sh` both verify before installing).
