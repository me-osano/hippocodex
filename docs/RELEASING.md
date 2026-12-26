# Releasing & packaging

## Versioning

- Single source of truth: `version` in workspace `Cargo.toml`
  `[workspace.package]`; every crate inherits it (v1's 5-manifest manual
  bump ritual is banned). SemVer; pre-1.0 policy (only latest supported,
  DBs migrate forward in place) until v1.0 criteria in ROADMAP are met.
- Tags `vX.Y.Z` trigger release.yml. `CHANGELOG.md` gets an entry for every
  user-visible change in the same PR (K's contributing rule).

## Platforms (in order — v1 shipped Linux-only and left macOS/Windows unverified)

1. **Linux**: `.deb`, `.tar.gz`, AppImage. (Flatpak only once the offline
   build is proven — K's Flatpak builds from a fully offline manifest; do
   not promise it early.)
2. **macOS**: `.dmg` (Apple silicon + Intel). Unsigned initially → README
   must carry the `xattr -cr` / Open Anyway instructions until signing lands.
3. **Windows**: portable zip + installer (Inno Setup pattern from K).
   Microsoft Store submission is a US$ decision, not a default.

Per-platform overlays verify on real runners from the *first* release —
“bundles exist but unverified” (v1) is not an acceptable end state.

## Signing & updates (honest sequencing)

- Every release publishes `SHA256SUMS` regardless of signing status.
- Code signing certs (Apple $99/yr, Windows pricier) are a funding decision;
  until then downloads are unsigned and the README says so with checksums
  as the mitigation (K's posture, copied as *policy*).
- Update check: manual button in Settings → About; startup check exists
  only behind an opt-in setting, default **off** (v1's default). A signed
  self-updater (minisign-style) is P2 — key custody documented in this file
  before any key is generated (v1's RELEASING key-sanitisation war notes
  are required reading).

## Release checklist (per tag)

- [ ] CI green on the tag commit (all PR gates, TESTING.md)
- [ ] `cargo deny check` clean incl. advisories; lockfile committed
- [ ] CHANGELOG entry; version bumped in workspace Cargo.toml only
- [ ] Bench nightly within budget (PERFORMANCE.md) or variance explained
- [ ] Clean-machine install test per platform (file associations work)
- [ ] SHA256SUMS published; unsigned status stated in release notes if applicable
- [ ] First-ever hosted-CI green run recorded here (date + run link) — v1 debt, closed at first release
